//! Headless WGPU adapter discovery, deterministic policy-driven selection, and bounded device
//! lifecycle without requiring a display server.
//!
//! All configuration is supplied programmatically through [`HeadlessWgpuOptions`]; no process
//! environment variables are read and no host-identifying adapter metadata (names, vendor/device
//! IDs, PCI bus IDs, or driver strings) is stored, formatted, or returned.

use std::error::Error;
use std::fmt;
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError, mpsc};
use std::time::{Duration, Instant};

use crate::headless_wgpu_limits::{
    LimitNegotiation, negotiate_adapter_limits, validate_explicit_limits,
};
use crate::wgpu_error::{
    WgpuCapturedDiagnostics, WgpuDeviceLostReason, WgpuDiagnostic, WgpuErrorState,
};

/// Default maximum time allowed for headless adapter enumeration and device creation.
pub const DEFAULT_DEVICE_TIMEOUT: Duration = Duration::from_secs(10);

/// Hard upper bound for [`HeadlessWgpuOptions::device_timeout`].
pub const MAX_DEVICE_TIMEOUT: Duration = Duration::from_secs(60);

/// Default maximum time allowed for a single bounded device poll.
pub const DEFAULT_POLL_TIMEOUT: Duration = Duration::from_secs(5);

/// Hard upper bound for [`HeadlessWgpuOptions::poll_timeout`].
pub const MAX_POLL_TIMEOUT: Duration = Duration::from_secs(30);

/// Selection policy governing how candidate adapters are ranked or excluded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum AdapterPolicy {
    /// Prefer hardware GPUs over software adapters, falling back to software if no hardware
    /// adapter is available.
    #[default]
    PreferHardware,
    /// Prefer software adapters over hardware GPUs, falling back to hardware if no software
    /// adapter is available.
    PreferSoftware,
    /// Require a hardware GPU adapter; return [`HeadlessWgpuError::NoAdapter`] rather than
    /// falling back to software.
    HardwareOnly,
    /// Require a software adapter; return [`HeadlessWgpuError::NoAdapter`] rather than
    /// falling back to hardware.
    SoftwareOnly,
}

/// Closed, host-sterile classification of a WGPU adapter's device class.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AdapterClass {
    /// Discrete GPU with dedicated memory.
    DiscreteGpu,
    /// Integrated GPU sharing host memory.
    IntegratedGpu,
    /// Virtualized or paravirtualized GPU.
    VirtualGpu,
    /// CPU-backed software rasterizer.
    Software,
    /// Any other or unclassified adapter type.
    Other,
}

impl AdapterClass {
    /// Returns `true` when this class represents a hardware-accelerated GPU.
    pub const fn is_hardware(self) -> bool {
        matches!(
            self,
            Self::DiscreteGpu | Self::IntegratedGpu | Self::VirtualGpu
        )
    }

    /// Returns `true` when this class represents a software rasterizer.
    pub const fn is_software(self) -> bool {
        matches!(self, Self::Software)
    }

    /// Returns the stable kebab-case identifier for this class.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::DiscreteGpu => "discrete-gpu",
            Self::IntegratedGpu => "integrated-gpu",
            Self::VirtualGpu => "virtual-gpu",
            Self::Software => "software",
            Self::Other => "other",
        }
    }

    /// Maps a [`wgpu::DeviceType`] into the closed [`AdapterClass`] schema.
    pub const fn from_device_type(device_type: wgpu::DeviceType) -> Self {
        match device_type {
            wgpu::DeviceType::DiscreteGpu => Self::DiscreteGpu,
            wgpu::DeviceType::IntegratedGpu => Self::IntegratedGpu,
            wgpu::DeviceType::VirtualGpu => Self::VirtualGpu,
            wgpu::DeviceType::Cpu => Self::Software,
            wgpu::DeviceType::Other => Self::Other,
        }
    }
}

impl fmt::Display for AdapterClass {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Closed, host-sterile classification of a WGPU graphics backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BackendKind {
    /// Vulkan backend.
    Vulkan,
    /// Apple Metal backend.
    Metal,
    /// Direct3D 12 backend.
    Dx12,
    /// OpenGL / OpenGL ES backend.
    Gl,
    /// Browser WebGPU backend.
    BrowserWebGpu,
    /// Non-functional noop backend (always excluded from selection).
    Noop,
    /// Any other backend.
    Other,
}

impl BackendKind {
    /// Returns the stable kebab-case identifier for this backend.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Vulkan => "vulkan",
            Self::Metal => "metal",
            Self::Dx12 => "dx12",
            Self::Gl => "gl",
            Self::BrowserWebGpu => "browser-webgpu",
            Self::Noop => "noop",
            Self::Other => "other",
        }
    }

    /// Maps a [`wgpu::Backend`] into the closed [`BackendKind`] schema.
    pub const fn from_backend(backend: wgpu::Backend) -> Self {
        match backend {
            wgpu::Backend::Vulkan => Self::Vulkan,
            wgpu::Backend::Metal => Self::Metal,
            wgpu::Backend::Dx12 => Self::Dx12,
            wgpu::Backend::Gl => Self::Gl,
            wgpu::Backend::BrowserWebGpu => Self::BrowserWebGpu,
            wgpu::Backend::Noop => Self::Noop,
        }
    }
}

impl fmt::Display for BackendKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Host-sterile summary of an adapter containing only its closed class and backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AdapterSummary {
    /// Device class of the adapter.
    pub class: AdapterClass,
    /// Graphics backend driving the adapter.
    pub backend: BackendKind,
}

impl AdapterSummary {
    /// Extracts a host-sterile [`AdapterSummary`] from [`wgpu::AdapterInfo`], reading only
    /// `device_type` and `backend`.
    pub fn from_info(info: &wgpu::AdapterInfo) -> Self {
        Self {
            class: AdapterClass::from_device_type(info.device_type),
            backend: BackendKind::from_backend(info.backend),
        }
    }
}

impl fmt::Display for AdapterSummary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({})", self.class, self.backend)
    }
}

/// Pure candidate descriptor used by [`select_candidate`] for deterministic offline ranking.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AdapterCandidate {
    /// Closed class and backend summary for this candidate.
    pub summary: AdapterSummary,
}

/// Closed bitmask of native WGPU backends eligible for headless discovery.
///
/// Never requests the noop or browser WebGPU backends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BackendMask(u8);

impl BackendMask {
    /// No backends selected.
    pub const EMPTY: Self = Self(0);
    /// Vulkan backend.
    pub const VULKAN: Self = Self(1 << 0);
    /// Apple Metal backend.
    pub const METAL: Self = Self(1 << 1);
    /// Direct3D 12 backend.
    pub const DX12: Self = Self(1 << 2);
    /// OpenGL / OpenGL ES backend.
    pub const GL: Self = Self(1 << 3);
    /// Primary headless native backends (`VULKAN | METAL | DX12`), avoiding headless EGL/GL
    /// loader diagnostics by default.
    pub const PRIMARY: Self = Self(Self::VULKAN.0 | Self::METAL.0 | Self::DX12.0);
    /// All native backends including explicit opt-in OpenGL / OpenGL ES.
    pub const ALL_NATIVE: Self = Self(Self::PRIMARY.0 | Self::GL.0);

    /// Returns `true` when no backend bits are set.
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Returns `true` when every bit in `other` is present in `self`.
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    /// Returns the bitwise union of `self` and `other`.
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Converts this closed mask into [`wgpu::Backends`], never enabling noop or browser WebGPU.
    pub const fn to_wgpu_backends(self) -> wgpu::Backends {
        let mut backends = wgpu::Backends::empty();
        if self.contains(Self::VULKAN) {
            backends = backends.union(wgpu::Backends::VULKAN);
        }
        if self.contains(Self::METAL) {
            backends = backends.union(wgpu::Backends::METAL);
        }
        if self.contains(Self::DX12) {
            backends = backends.union(wgpu::Backends::DX12);
        }
        if self.contains(Self::GL) {
            backends = backends.union(wgpu::Backends::GL);
        }
        backends
    }
}

/// Programmatic configuration for [`HeadlessWgpuContext::select`] and
/// [`HeadlessWgpuContext::select_with_limits`].
///
/// `Debug` omits raw [`wgpu::Limits`] values to keep diagnostics host-sterile.
#[derive(Clone)]
pub struct HeadlessWgpuOptions {
    /// Policy controlling hardware/software adapter preference and fallback behavior.
    pub policy: AdapterPolicy,
    /// Native backend set to probe.
    pub backends: BackendMask,
    /// Maximum duration allowed for adapter enumeration and device creation.
    pub device_timeout: Duration,
    /// Maximum duration allowed for a single [`HeadlessWgpuContext::poll_bounded`] wait.
    pub poll_timeout: Duration,
    /// Required WGPU features for the created device.
    pub required_features: wgpu::Features,
    /// Optional explicit device limits; when `None`, [`HeadlessWgpuContext::select`] negotiates
    /// adapter-intersected limits capped at [`crate::MAX_HEADLESS_TEXTURE_DIMENSION`] (`4096`).
    pub required_limits: Option<wgpu::Limits>,
}

impl fmt::Debug for HeadlessWgpuOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let limits_mode = if self.required_limits.is_some() {
            "explicit"
        } else {
            "adapter-intersected"
        };
        f.debug_struct("HeadlessWgpuOptions")
            .field("policy", &self.policy)
            .field("backends", &self.backends)
            .field("device_timeout", &self.device_timeout)
            .field("poll_timeout", &self.poll_timeout)
            .field("has_required_features", &!self.required_features.is_empty())
            .field("limits_mode", &limits_mode)
            .finish()
    }
}

impl Default for HeadlessWgpuOptions {
    fn default() -> Self {
        Self {
            policy: AdapterPolicy::PreferHardware,
            backends: BackendMask::PRIMARY,
            device_timeout: DEFAULT_DEVICE_TIMEOUT,
            poll_timeout: DEFAULT_POLL_TIMEOUT,
            required_features: wgpu::Features::empty(),
            required_limits: None,
        }
    }
}

impl HeadlessWgpuOptions {
    /// Selects default adapter-intersected limits capped at `4096` (`required_limits = None`).
    pub fn with_adapter_intersected_limits(mut self) -> Self {
        self.required_limits = None;
        self
    }

    /// Configures explicit device `limits` (`required_limits = Some(limits)`).
    pub fn with_required_limits(mut self, limits: wgpu::Limits) -> Self {
        self.required_limits = Some(limits);
        self
    }

    /// Validates configured timeout bounds and, when set, structural explicit limit invariants.
    pub fn validate(&self) -> Result<(), HeadlessWgpuError> {
        validate_timeout(self.device_timeout, MAX_DEVICE_TIMEOUT)?;
        validate_timeout(self.poll_timeout, MAX_POLL_TIMEOUT)?;
        if let Some(ref limits) = self.required_limits {
            validate_explicit_limits(limits)?;
        }
        Ok(())
    }
}

pub(crate) fn validate_timeout(timeout: Duration, max: Duration) -> Result<(), HeadlessWgpuError> {
    if timeout.is_zero() || timeout > max {
        return Err(HeadlessWgpuError::InvalidConfig);
    }
    Ok(())
}

/// Closed, host-sterile error type returned by headless WGPU discovery, initialization, and
/// polling operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeadlessWgpuError {
    /// One or more option bounds (such as zero or oversized timeouts) were invalid.
    InvalidConfig,
    /// No eligible WGPU adapter matched the requested policy and backend mask.
    NoAdapter,
    /// Device initialization failed on the selected adapter or worker thread.
    DeviceRequestFailed,
    /// Adapter discovery, device creation, or device polling exceeded its configured timeout.
    TimedOut,
    /// Device polling rejected the requested submission index.
    PollFailed,
}

impl HeadlessWgpuError {
    /// Returns a fixed, host-sterile explanation of the error variant.
    pub const fn meaning(&self) -> &'static str {
        match self {
            Self::InvalidConfig => "headless WGPU configuration is outside valid bounds",
            Self::NoAdapter => "no eligible headless WGPU adapter matched the requested policy",
            Self::DeviceRequestFailed => {
                "headless WGPU device initialization failed on the selected adapter"
            }
            Self::TimedOut => "headless WGPU operation exceeded its configured timeout bound",
            Self::PollFailed => "headless WGPU device poll failed for the requested submission",
        }
    }

    /// Returns a fixed, host-sterile remediation hint for the error variant.
    pub const fn remedy(&self) -> &'static str {
        match self {
            Self::InvalidConfig => {
                "pass non-zero device and poll timeouts within the documented maximum bounds"
            }
            Self::NoAdapter => {
                "enable a matching native backend mask or relax the adapter policy on this host"
            }
            Self::DeviceRequestFailed => {
                "verify required device features and limits are supported by the selected adapter"
            }
            Self::TimedOut => {
                "increase the bounded timeout within allowed limits or inspect stalled GPU work"
            }
            Self::PollFailed => {
                "poll with None or with a submission index returned by this context's queue"
            }
        }
    }
}

impl fmt::Display for HeadlessWgpuError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}. {}", self.meaning(), self.remedy())
    }
}

impl Error for HeadlessWgpuError {}

const fn class_rank(policy: AdapterPolicy, class: AdapterClass) -> Option<u8> {
    match policy {
        AdapterPolicy::PreferHardware => Some(match class {
            AdapterClass::DiscreteGpu => 0,
            AdapterClass::IntegratedGpu => 1,
            AdapterClass::VirtualGpu => 2,
            AdapterClass::Software => 3,
            AdapterClass::Other => 4,
        }),
        AdapterPolicy::PreferSoftware => Some(match class {
            AdapterClass::Software => 0,
            AdapterClass::DiscreteGpu => 1,
            AdapterClass::IntegratedGpu => 2,
            AdapterClass::VirtualGpu => 3,
            AdapterClass::Other => 4,
        }),
        AdapterPolicy::HardwareOnly => match class {
            AdapterClass::DiscreteGpu => Some(0),
            AdapterClass::IntegratedGpu => Some(1),
            AdapterClass::VirtualGpu => Some(2),
            AdapterClass::Software | AdapterClass::Other => None,
        },
        AdapterPolicy::SoftwareOnly => match class {
            AdapterClass::Software => Some(0),
            AdapterClass::DiscreteGpu
            | AdapterClass::IntegratedGpu
            | AdapterClass::VirtualGpu
            | AdapterClass::Other => None,
        },
    }
}

const fn backend_rank(backend: BackendKind) -> u8 {
    match backend {
        BackendKind::Metal => 0,
        BackendKind::Dx12 => 1,
        BackendKind::Vulkan => 2,
        BackendKind::Gl => 3,
        BackendKind::BrowserWebGpu => 4,
        BackendKind::Other | BackendKind::Noop => 5,
    }
}

/// Deterministically chooses the best candidate index for `policy`.
///
/// Any candidate using [`BackendKind::Noop`] is unconditionally excluded. Eligible candidates are
/// ordered by `(class_rank, backend_rank, original_index)` so equal candidates break ties by
/// input order. Returns [`HeadlessWgpuError::NoAdapter`] when no candidate satisfies `policy`.
pub fn select_candidate(
    policy: AdapterPolicy,
    candidates: &[AdapterCandidate],
) -> Result<usize, HeadlessWgpuError> {
    candidates
        .iter()
        .enumerate()
        .filter_map(|(index, candidate)| {
            if candidate.summary.backend == BackendKind::Noop {
                return None;
            }
            let class_order = class_rank(policy, candidate.summary.class)?;
            let backend_order = backend_rank(candidate.summary.backend);
            Some((index, (class_order, backend_order, index)))
        })
        .min_by_key(|&(_, key)| key)
        .map(|(index, _)| index)
        .ok_or(HeadlessWgpuError::NoAdapter)
}

fn resolve_wgpu_backends(
    requested: BackendMask,
    enabled: wgpu::Backends,
) -> Result<wgpu::Backends, HeadlessWgpuError> {
    if requested.is_empty() || enabled.is_empty() {
        return Err(HeadlessWgpuError::NoAdapter);
    }
    let backends = requested.to_wgpu_backends() & enabled;
    if backends.is_empty() {
        return Err(HeadlessWgpuError::NoAdapter);
    }
    Ok(backends)
}

fn build_instance_descriptor(backends: wgpu::Backends) -> wgpu::InstanceDescriptor {
    // Programmatic display-free descriptor; avoids debug validation layers that can emit loader
    // diagnostics to stderr while keeping indirect-call validation active.
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = backends;
    desc.flags = wgpu::InstanceFlags::VALIDATION_INDIRECT_CALL;
    desc
}

fn map_device_request<T, E>(result: Result<T, E>) -> Result<T, HeadlessWgpuError> {
    result.map_err(|_| HeadlessWgpuError::DeviceRequestFailed)
}

fn recv_bounded<T>(
    rx: &mpsc::Receiver<Result<T, HeadlessWgpuError>>,
    timeout: Duration,
) -> Result<T, HeadlessWgpuError> {
    match rx.recv_timeout(timeout) {
        Ok(inner) => inner,
        Err(mpsc::RecvTimeoutError::Timeout) => Err(HeadlessWgpuError::TimedOut),
        Err(mpsc::RecvTimeoutError::Disconnected) => Err(HeadlessWgpuError::DeviceRequestFailed),
    }
}

struct InitGate {
    busy: Mutex<bool>,
    ready: Condvar,
}

struct GatePermit {
    gate: Arc<InitGate>,
}

impl Drop for GatePermit {
    fn drop(&mut self) {
        let mut busy = self
            .gate
            .busy
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        *busy = false;
        self.gate.ready.notify_one();
    }
}

impl InitGate {
    fn new() -> Self {
        Self {
            busy: Mutex::new(false),
            ready: Condvar::new(),
        }
    }

    fn acquire_until(self: &Arc<Self>, deadline: Instant) -> Option<GatePermit> {
        let mut busy = self.busy.lock().unwrap_or_else(PoisonError::into_inner);
        while *busy {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return None;
            }
            let (guard, timeout_result) = self
                .ready
                .wait_timeout(busy, remaining)
                .unwrap_or_else(PoisonError::into_inner);
            busy = guard;
            if timeout_result.timed_out() && *busy {
                return None;
            }
        }
        *busy = true;
        Some(GatePermit {
            gate: Arc::clone(self),
        })
    }
}

fn init_gate() -> &'static Arc<InitGate> {
    static INIT_GATE: OnceLock<Arc<InitGate>> = OnceLock::new();
    INIT_GATE.get_or_init(|| Arc::new(InitGate::new()))
}

fn shared_instance(backends: wgpu::Backends) -> wgpu::Instance {
    // Bounded to the 15 non-empty combinations of the 4 native `BackendMask` bits. Sharing
    // `wgpu::Instance` avoids mid-process `vkDestroyInstance` racing against concurrent
    // `vkCreateInstance`/`vkEnumeratePhysicalDevices`/`vkCreateDevice` on Vulkan ICDs.
    static INSTANCES: OnceLock<Mutex<Vec<(wgpu::Backends, wgpu::Instance)>>> = OnceLock::new();
    let cache = INSTANCES.get_or_init(|| Mutex::new(Vec::new()));
    let mut entries = cache.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((_, instance)) = entries.iter().find(|(mask, _)| *mask == backends) {
        return instance.clone();
    }
    let instance = wgpu::Instance::new(build_instance_descriptor(backends));
    entries.push((backends, instance.clone()));
    instance
}

fn run_bounded_on<T, F>(
    gate: &Arc<InitGate>,
    timeout: Duration,
    work: F,
) -> Result<T, HeadlessWgpuError>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, HeadlessWgpuError> + Send + 'static,
{
    let deadline = Instant::now()
        .checked_add(timeout)
        .unwrap_or_else(Instant::now);
    let Some(permit) = gate.acquire_until(deadline) else {
        return Err(HeadlessWgpuError::TimedOut);
    };
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        drop(permit);
        return Err(HeadlessWgpuError::TimedOut);
    }
    let (tx, rx) = mpsc::sync_channel(1);
    map_device_request(
        std::thread::Builder::new()
            .name("headless-wgpu-init".to_string())
            .spawn(move || {
                let result = work();
                drop(permit);
                let _ = tx.send(result);
            }),
    )?;
    recv_bounded(&rx, remaining)
}

fn run_bounded<T, F>(timeout: Duration, work: F) -> Result<T, HeadlessWgpuError>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, HeadlessWgpuError> + Send + 'static,
{
    run_bounded_on(init_gate(), timeout, work)
}

fn map_poll_result(
    result: Result<wgpu::PollStatus, wgpu::PollError>,
) -> Result<bool, HeadlessWgpuError> {
    match result {
        Ok(wgpu::PollStatus::QueueEmpty | wgpu::PollStatus::WaitSucceeded) => Ok(true),
        Ok(wgpu::PollStatus::Poll) => Ok(false),
        Err(wgpu::PollError::Timeout) => Err(HeadlessWgpuError::TimedOut),
        Err(wgpu::PollError::WrongSubmissionIndex(..)) => Err(HeadlessWgpuError::PollFailed),
    }
}

/// Enumerates headless WGPU adapters matching `backends` within `timeout`, returning host-sterile
/// [`AdapterSummary`] records in discovery order.
pub fn enumerate_headless_adapters(
    backends: BackendMask,
    timeout: Duration,
) -> Result<Vec<AdapterSummary>, HeadlessWgpuError> {
    validate_timeout(timeout, MAX_DEVICE_TIMEOUT)?;
    let Ok(wgpu_backends) =
        resolve_wgpu_backends(backends, wgpu::Instance::enabled_backend_features())
    else {
        return Ok(Vec::new());
    };
    run_bounded(timeout, move || {
        let instance = shared_instance(wgpu_backends);
        let adapters = pollster::block_on(instance.enumerate_adapters(wgpu_backends));
        let summaries = adapters
            .iter()
            .map(|adapter| AdapterSummary::from_info(&adapter.get_info()))
            .filter(|summary| summary.backend != BackendKind::Noop)
            .collect();
        Ok(summaries)
    })
}

/// Owns a headless [`wgpu::Instance`], selected [`wgpu::Adapter`], initialized [`wgpu::Device`],
/// and [`wgpu::Queue`] with bounded polling support.
pub struct HeadlessWgpuContext {
    instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    summary: AdapterSummary,
    poll_timeout: Duration,
    error_state: Arc<WgpuErrorState>,
}

impl fmt::Debug for HeadlessWgpuContext {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HeadlessWgpuContext")
            .field("summary", &self.summary)
            .field("poll_timeout", &self.poll_timeout)
            .field("device_lost", &self.is_device_lost())
            .finish()
    }
}

fn resolve_device_limits(
    adapter_limits: &wgpu::Limits,
    explicit: Option<wgpu::Limits>,
    negotiation: Option<LimitNegotiation>,
) -> Result<wgpu::Limits, HeadlessWgpuError> {
    if let Some(request) = negotiation {
        return negotiate_adapter_limits(adapter_limits, &request);
    }
    match explicit {
        Some(limits) => {
            if !limits.check_limits(adapter_limits) {
                return Err(HeadlessWgpuError::DeviceRequestFailed);
            }
            Ok(limits)
        }
        None => negotiate_adapter_limits(adapter_limits, &LimitNegotiation::default()),
    }
}

impl HeadlessWgpuContext {
    /// Discovers eligible adapters without a display handle, deterministically selects the best
    /// match for `options.policy`, and initializes a device and queue within
    /// `options.device_timeout`.
    ///
    /// When `options.required_limits` is `None`, device limits are negotiated by intersecting
    /// [`LimitNegotiation::up_to_4k`] with the selected adapter's limits.
    pub fn select(options: HeadlessWgpuOptions) -> Result<Self, HeadlessWgpuError> {
        options.validate()?;
        let wgpu_backends =
            resolve_wgpu_backends(options.backends, wgpu::Instance::enabled_backend_features())?;
        let device_timeout = options.device_timeout;
        run_bounded(device_timeout, move || {
            Self::select_on_worker(options, wgpu_backends, None)
        })
    }

    /// Discovers eligible adapters without a display handle and initializes a device using
    /// explicit adapter-intersected `negotiation` bounds.
    ///
    /// Returns [`HeadlessWgpuError::InvalidConfig`] when `options.required_limits` is already set
    /// (preventing ambiguous dual-limit configuration) or when `options` or `negotiation` fails
    /// validation.
    pub fn select_with_limits(
        options: HeadlessWgpuOptions,
        negotiation: LimitNegotiation,
    ) -> Result<Self, HeadlessWgpuError> {
        options.validate()?;
        if options.required_limits.is_some() {
            return Err(HeadlessWgpuError::InvalidConfig);
        }
        negotiation.validate()?;
        let wgpu_backends =
            resolve_wgpu_backends(options.backends, wgpu::Instance::enabled_backend_features())?;
        let device_timeout = options.device_timeout;
        run_bounded(device_timeout, move || {
            Self::select_on_worker(options, wgpu_backends, Some(negotiation))
        })
    }

    fn select_on_worker(
        options: HeadlessWgpuOptions,
        wgpu_backends: wgpu::Backends,
        negotiation: Option<LimitNegotiation>,
    ) -> Result<Self, HeadlessWgpuError> {
        let instance = shared_instance(wgpu_backends);
        let mut adapters = pollster::block_on(instance.enumerate_adapters(wgpu_backends));
        let candidates: Vec<AdapterCandidate> = adapters
            .iter()
            .map(|adapter| AdapterCandidate {
                summary: AdapterSummary::from_info(&adapter.get_info()),
            })
            .collect();
        let winner_index = select_candidate(options.policy, &candidates)?;
        let summary = candidates[winner_index].summary;
        let adapter = adapters.swap_remove(winner_index);
        let adapter_limits = adapter.limits();
        let required_limits =
            resolve_device_limits(&adapter_limits, options.required_limits, negotiation)?;
        let device_desc = wgpu::DeviceDescriptor {
            label: Some("headless-wgpu-device"),
            required_features: options.required_features,
            required_limits,
            experimental_features: wgpu::ExperimentalFeatures::disabled(),
            memory_hints: wgpu::MemoryHints::default(),
            trace: wgpu::Trace::Off,
        };
        let (device, queue) =
            map_device_request(pollster::block_on(adapter.request_device(&device_desc)))?;
        let error_state = Arc::new(WgpuErrorState::new());
        let uncaptured_state = Arc::clone(&error_state);
        device.on_uncaptured_error(Arc::new(move |err| {
            uncaptured_state.record_error(&err);
        }));
        let lost_state = Arc::clone(&error_state);
        device.set_device_lost_callback(move |reason, message| {
            lost_state.record_device_lost(reason, &message);
        });
        Ok(Self {
            instance,
            adapter,
            device,
            queue,
            summary,
            poll_timeout: options.poll_timeout,
            error_state,
        })
    }

    /// Returns the host-sterile summary of the selected adapter.
    pub fn summary(&self) -> AdapterSummary {
        self.summary
    }

    /// Returns the configured timeout bound used by [`Self::poll_bounded`].
    pub fn poll_timeout(&self) -> Duration {
        self.poll_timeout
    }

    /// Returns the underlying headless [`wgpu::Instance`].
    pub fn instance(&self) -> &wgpu::Instance {
        &self.instance
    }

    /// Returns the selected [`wgpu::Adapter`].
    pub fn adapter(&self) -> &wgpu::Adapter {
        &self.adapter
    }

    /// Returns the initialized [`wgpu::Device`].
    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }

    /// Returns the initialized [`wgpu::Queue`].
    pub fn queue(&self) -> &wgpu::Queue {
        &self.queue
    }

    /// Returns `true` once the underlying WGPU device has been lost or destroyed.
    ///
    /// Performs a non-blocking device maintenance poll when not yet marked lost so deferred
    /// `device.destroy()` callbacks surface immediately.
    pub fn is_device_lost(&self) -> bool {
        if !self.error_state.is_device_lost() {
            let _ = self.device.poll(wgpu::PollType::Poll);
        }
        self.error_state.is_device_lost()
    }

    /// Returns the closed [`WgpuDeviceLostReason`] when the device has been lost.
    pub fn device_lost_reason(&self) -> Option<WgpuDeviceLostReason> {
        self.error_state.device_lost_reason()
    }

    /// Returns the most recent scrubbed [`WgpuDiagnostic`] recorded on this context.
    pub fn last_diagnostic(&self) -> Option<WgpuDiagnostic> {
        self.error_state.last_diagnostic()
    }

    /// Drains all scrubbed diagnostics buffered since the last drain.
    pub fn drain_diagnostics(&self) -> WgpuCapturedDiagnostics {
        self.error_state.drain_diagnostics()
    }

    pub(crate) fn record_diagnostic(&self, diag: WgpuDiagnostic) {
        self.error_state.record_diagnostic(diag);
    }

    /// Waits for GPU work up to `self.poll_timeout()`.
    ///
    /// Returns `Ok(true)` when the queue is empty or the wait succeeded, `Ok(false)` on a
    /// non-blocking poll status, `Err(HeadlessWgpuError::TimedOut)` if the bound expired, or
    /// `Err(HeadlessWgpuError::PollFailed)` if `submission_index` was rejected or the device was
    /// lost.
    pub fn poll_bounded(
        &self,
        submission_index: Option<wgpu::SubmissionIndex>,
    ) -> Result<bool, HeadlessWgpuError> {
        if self.is_device_lost() {
            return Err(HeadlessWgpuError::PollFailed);
        }
        let polled = map_poll_result(self.device.poll(wgpu::PollType::Wait {
            submission_index,
            timeout: Some(self.poll_timeout),
        }))?;
        if self.is_device_lost() {
            return Err(HeadlessWgpuError::PollFailed);
        }
        Ok(polled)
    }
}

#[cfg(test)]
#[path = "headless_wgpu_tests.rs"]
mod tests;
