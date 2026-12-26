//! Host-sterile WGPU error classification, diagnostic scrubbing, poison-safe error state
//! tracking, and thread-local capture scopes.
//!
//! Zero `tracing`, `style`, or process environment reads are performed anywhere in this module,
//! and no untrusted GPU/driver string can trigger a panic or leak host paths, driver library
//! paths, raw shader source, debug labels, or internal handles.

use std::cell::RefCell;
use std::fmt;
use std::sync::{Mutex, MutexGuard};

/// Maximum kept byte length for a scrubbed WGPU diagnostic message.
pub const WGPU_DIAGNOSTIC_MAX_BYTES: usize = 1024;

/// Maximum number of WGPU diagnostics kept per capture scope or context buffer before counting
/// overflow in `dropped`.
pub const WGPU_DIAGNOSTICS_KEPT: usize = 16;

/// Closed, host-sterile classification of a WGPU failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WgpuFailureKind {
    /// Shader compilation or WGSL/GLSL/SPIR-V validation failure.
    ShaderCompilation,
    /// Render or compute pipeline creation or layout validation failure.
    PipelineValidation,
    /// General GPU command or resource validation failure.
    Validation,
    /// GPU allocation or command execution ran out of memory.
    OutOfMemory,
    /// Internal graphics backend or driver error.
    Internal,
    /// Graphics device was lost or destroyed.
    DeviceLost,
    /// Offscreen readback timeout, poll failure, or staging-buffer mapping failure.
    ReadbackFailed,
}

impl WgpuFailureKind {
    /// Returns the stable kebab-case identifier for this failure kind.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ShaderCompilation => "shader-compilation",
            Self::PipelineValidation => "pipeline-validation",
            Self::Validation => "validation",
            Self::OutOfMemory => "out-of-memory",
            Self::Internal => "internal",
            Self::DeviceLost => "device-lost",
            Self::ReadbackFailed => "readback-failed",
        }
    }

    /// Returns a fixed, host-sterile summary sentence for this failure kind.
    pub const fn summary(self) -> &'static str {
        match self {
            Self::ShaderCompilation => "WGPU shader compilation failed",
            Self::PipelineValidation => "WGPU pipeline validation failed",
            Self::Validation => "WGPU validation error",
            Self::OutOfMemory => "WGPU out of memory",
            Self::Internal => "WGPU internal error",
            Self::DeviceLost => "WGPU graphics device was lost",
            Self::ReadbackFailed => "WGPU offscreen readback failed",
        }
    }
}

impl fmt::Display for WgpuFailureKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Closed, host-sterile classification of a WGPU device-lost reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WgpuDeviceLostReason {
    /// Device loss for an unspecified or driver-reported reason.
    Unknown,
    /// Device was explicitly destroyed by the caller.
    Destroyed,
}

impl WgpuDeviceLostReason {
    /// Converts a [`wgpu::DeviceLostReason`] into the closed [`WgpuDeviceLostReason`] enum.
    pub const fn from_wgpu(reason: wgpu::DeviceLostReason) -> Self {
        match reason {
            wgpu::DeviceLostReason::Unknown => Self::Unknown,
            wgpu::DeviceLostReason::Destroyed => Self::Destroyed,
        }
    }

    /// Returns the stable kebab-case identifier for this device-lost reason.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Destroyed => "destroyed",
        }
    }
}

impl fmt::Display for WgpuDeviceLostReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Scrubbed, bounded diagnostic record for a single WGPU failure.
#[derive(Clone, PartialEq, Eq)]
pub struct WgpuDiagnostic {
    /// Closed failure classification.
    pub kind: WgpuFailureKind,
    /// Optional device-lost reason when `kind == WgpuFailureKind::DeviceLost`.
    pub reason: Option<WgpuDeviceLostReason>,
    /// Scrubbed diagnostic message capped at [`WGPU_DIAGNOSTIC_MAX_BYTES`] bytes.
    pub message: String,
    /// Bytes truncated from the end of the scrubbed message (`0` when kept whole).
    pub cut: usize,
}

impl WgpuDiagnostic {
    /// Builds a diagnostic with the fixed summary for `kind`.
    pub fn from_kind(kind: WgpuFailureKind) -> Self {
        let reason = match kind {
            WgpuFailureKind::DeviceLost => Some(WgpuDeviceLostReason::Unknown),
            _ => None,
        };
        Self {
            kind,
            reason,
            message: kind.summary().to_string(),
            cut: 0,
        }
    }

    /// Builds a scrubbed device-lost diagnostic from `reason` and raw backend text.
    pub fn from_device_lost(reason: WgpuDeviceLostReason, raw: &str) -> Self {
        let (mut message, cut) = scrub_wgpu_message(raw);
        if message.is_empty() {
            message = match reason {
                WgpuDeviceLostReason::Destroyed => "WGPU graphics device was destroyed".to_string(),
                WgpuDeviceLostReason::Unknown => WgpuFailureKind::DeviceLost.summary().to_string(),
            };
        }
        Self {
            kind: WgpuFailureKind::DeviceLost,
            reason: Some(reason),
            message,
            cut,
        }
    }

    /// Builds a scrubbed diagnostic for a validation message, classifying shader, pipeline,
    /// device-lost, and general validation failures.
    pub fn from_validation_text(raw: &str) -> Self {
        let kind = classify_validation_message(raw);
        let reason = match kind {
            WgpuFailureKind::DeviceLost => Some(WgpuDeviceLostReason::Unknown),
            _ => None,
        };
        let (mut message, cut) = scrub_wgpu_message(raw);
        if message.is_empty() {
            message = kind.summary().to_string();
        }
        Self {
            kind,
            reason,
            message,
            cut,
        }
    }

    /// Builds a scrubbed diagnostic for an internal GPU error message.
    pub fn from_internal_text(raw: &str) -> Self {
        let (mut message, cut) = scrub_wgpu_message(raw);
        if message.is_empty() {
            message = WgpuFailureKind::Internal.summary().to_string();
        }
        Self {
            kind: WgpuFailureKind::Internal,
            reason: None,
            message,
            cut,
        }
    }

    /// Builds a fixed diagnostic for an out-of-memory GPU failure.
    pub fn out_of_memory() -> Self {
        Self::from_kind(WgpuFailureKind::OutOfMemory)
    }
}

impl fmt::Debug for WgpuDiagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WgpuDiagnostic")
            .field("kind", &self.kind)
            .field("reason", &self.reason)
            .field("bytes", &self.message.len())
            .field("cut", &self.cut)
            .finish()
    }
}

impl fmt::Display for WgpuDiagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.reason {
            Some(reason) => write!(f, "{} ({}): {}", self.kind, reason, self.message),
            None => write!(f, "{}: {}", self.kind, self.message),
        }
    }
}

/// Bounded collection of scrubbed [`WgpuDiagnostic`] items captured during a step or drained from
/// a [`HeadlessWgpuContext`](crate::HeadlessWgpuContext).
#[derive(Clone, Default, PartialEq, Eq)]
pub struct WgpuCapturedDiagnostics {
    /// Kept diagnostics in chronological order (at most [`WGPU_DIAGNOSTICS_KEPT`]).
    pub items: Vec<WgpuDiagnostic>,
    /// Number of diagnostics dropped after reaching [`WGPU_DIAGNOSTICS_KEPT`].
    pub dropped: u32,
}

impl WgpuCapturedDiagnostics {
    /// Returns `true` when no diagnostic was kept or dropped.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty() && self.dropped == 0
    }

    /// Pushes `diag` while enforcing [`WGPU_DIAGNOSTICS_KEPT`], counting overflow in `dropped`.
    pub fn push(&mut self, diag: WgpuDiagnostic) {
        if self.items.len() < WGPU_DIAGNOSTICS_KEPT {
            self.items.push(diag);
        } else {
            self.dropped = self.dropped.saturating_add(1);
        }
    }

    /// Appends every diagnostic and overflow count from `other` into `self` under the same bound.
    pub fn extend_from(&mut self, other: WgpuCapturedDiagnostics) {
        for diag in other.items {
            self.push(diag);
        }
        self.dropped = self.dropped.saturating_add(other.dropped);
    }
}

impl fmt::Debug for WgpuCapturedDiagnostics {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WgpuCapturedDiagnostics")
            .field("items", &self.items.len())
            .field("dropped", &self.dropped)
            .finish()
    }
}

fn contains_any_lower(lower: &str, needles: &[&str]) -> bool {
    needles.iter().any(|needle| lower.contains(needle))
}

/// Classifies a raw WGPU validation description into a closed [`WgpuFailureKind`].
pub fn classify_validation_message(raw: &str) -> WgpuFailureKind {
    let lower = raw.to_ascii_lowercase();
    const PIPELINE_MARKERS: &[&str] = &[
        "create_render_pipeline",
        "create_compute_pipeline",
        "render pipeline",
        "compute pipeline",
        "pipeline layout",
        "bind group layout",
        "color target",
        "vertex buffer",
        "fragment state",
        "vertex state",
        "stage output",
        "against the pipeline",
        "entry point",
    ];
    const SHADER_MARKERS: &[&str] = &[
        "create_shader_module",
        "shader",
        "wgsl",
        "glsl",
        "spir-v",
        "spirv",
        "naga",
    ];
    const DEVICE_LOST_MARKERS: &[&str] = &[
        "device is lost",
        "device lost",
        "device was lost",
        "device has been destroyed",
        "has been destroyed",
    ];
    if contains_any_lower(&lower, PIPELINE_MARKERS) {
        WgpuFailureKind::PipelineValidation
    } else if contains_any_lower(&lower, SHADER_MARKERS) {
        WgpuFailureKind::ShaderCompilation
    } else if contains_any_lower(&lower, DEVICE_LOST_MARKERS) {
        WgpuFailureKind::DeviceLost
    } else {
        WgpuFailureKind::Validation
    }
}

/// Classifies and scrubs a [`wgpu::Error`] into a bounded [`WgpuDiagnostic`].
pub fn classify_wgpu_error(err: &wgpu::Error) -> WgpuDiagnostic {
    match err {
        wgpu::Error::OutOfMemory { .. } => WgpuDiagnostic::out_of_memory(),
        wgpu::Error::Validation { description, .. } => {
            WgpuDiagnostic::from_validation_text(description)
        }
        wgpu::Error::Internal { description, .. } => {
            WgpuDiagnostic::from_internal_text(description)
        }
    }
}

/// Scrubs raw WGPU/Naga diagnostic text, stripping raw WGSL/GLSL shader source lines, host and
/// driver paths, debug labels, and internal handles, collapsing whitespace, and capping the
/// result at [`WGPU_DIAGNOSTIC_MAX_BYTES`] bytes on a UTF-8 character boundary.
///
/// Returns `(scrubbed_message, bytes_cut)`.
pub fn scrub_wgpu_message(raw: &str) -> (String, usize) {
    escher_wgpu_scrub::scrub_wgpu_message(raw, WGPU_DIAGNOSTIC_MAX_BYTES)
}

#[derive(Default)]
struct WgpuErrorStateInner {
    device_lost: Option<WgpuDeviceLostReason>,
    last_diagnostic: Option<WgpuDiagnostic>,
    diagnostics: WgpuCapturedDiagnostics,
}

/// Poison-safe per-context WGPU error and device-lost state shared between
/// [`HeadlessWgpuContext`](crate::HeadlessWgpuContext) and its WGPU device callbacks.
pub struct WgpuErrorState {
    inner: Mutex<WgpuErrorStateInner>,
}

impl WgpuErrorState {
    /// Creates an empty, healthy [`WgpuErrorState`].
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(WgpuErrorStateInner::default()),
        }
    }

    fn lock_state(&self) -> MutexGuard<'_, WgpuErrorStateInner> {
        match self.inner.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    /// Records a scrubbed [`WgpuDiagnostic`] into the bounded buffer and updates `last_diagnostic`.
    pub fn record_diagnostic(&self, diag: WgpuDiagnostic) {
        let mut guard = self.lock_state();
        if diag.kind == WgpuFailureKind::DeviceLost && guard.device_lost.is_none() {
            guard.device_lost = Some(match diag.reason {
                Some(reason) => reason,
                None => WgpuDeviceLostReason::Unknown,
            });
        }
        guard.last_diagnostic = Some(diag.clone());
        guard.diagnostics.push(diag);
    }

    /// Classifies and records a [`wgpu::Error`], returning the scrubbed [`WgpuDiagnostic`].
    pub fn record_error(&self, err: &wgpu::Error) -> WgpuDiagnostic {
        let diag = classify_wgpu_error(err);
        self.record_diagnostic(diag.clone());
        diag
    }

    /// Records a device-lost callback event, marking the state lost and storing a scrubbed
    /// diagnostic.
    pub fn record_device_lost(
        &self,
        reason: wgpu::DeviceLostReason,
        raw_message: &str,
    ) -> WgpuDiagnostic {
        let closed_reason = WgpuDeviceLostReason::from_wgpu(reason);
        let diag = WgpuDiagnostic::from_device_lost(closed_reason, raw_message);
        let mut guard = self.lock_state();
        guard.device_lost = Some(closed_reason);
        guard.last_diagnostic = Some(diag.clone());
        guard.diagnostics.push(diag.clone());
        diag
    }

    /// Returns `true` once a device-lost event has been observed on this context.
    pub fn is_device_lost(&self) -> bool {
        self.lock_state().device_lost.is_some()
    }

    /// Returns the closed [`WgpuDeviceLostReason`] if the device has been lost.
    pub fn device_lost_reason(&self) -> Option<WgpuDeviceLostReason> {
        self.lock_state().device_lost
    }

    /// Returns the most recent scrubbed [`WgpuDiagnostic`] recorded on this context.
    pub fn last_diagnostic(&self) -> Option<WgpuDiagnostic> {
        self.lock_state().last_diagnostic.clone()
    }

    /// Drains all buffered diagnostics (and their overflow count) recorded since the previous
    /// drain, leaving `device_lost` and `last_diagnostic` intact.
    pub fn drain_diagnostics(&self) -> WgpuCapturedDiagnostics {
        let mut guard = self.lock_state();
        std::mem::take(&mut guard.diagnostics)
    }
}

impl Default for WgpuErrorState {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for WgpuErrorState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let guard = self.lock_state();
        f.debug_struct("WgpuErrorState")
            .field("device_lost", &guard.device_lost)
            .field("buffered", &guard.diagnostics.items.len())
            .field("dropped", &guard.diagnostics.dropped)
            .finish()
    }
}

thread_local! {
    static STEP_DIAGNOSTICS: RefCell<Vec<WgpuCapturedDiagnostics>> = const { RefCell::new(Vec::new()) };
    static PAINT_ERROR: RefCell<Vec<Option<WgpuFailureKind>>> = const { RefCell::new(Vec::new()) };
}

struct DiagnosticsScopeGuard {
    depth: usize,
}

impl DiagnosticsScopeGuard {
    fn push() -> Self {
        let depth = STEP_DIAGNOSTICS.with(|stack| {
            let mut stack = stack.borrow_mut();
            stack.push(WgpuCapturedDiagnostics::default());
            stack.len()
        });
        Self { depth }
    }

    fn finish(self) -> WgpuCapturedDiagnostics {
        let mut captured = WgpuCapturedDiagnostics::default();
        STEP_DIAGNOSTICS.with(|stack| {
            let mut stack = stack.borrow_mut();
            stack.truncate(self.depth);
            if let Some(frame) = stack.pop() {
                captured = frame;
            }
        });
        std::mem::forget(self);
        captured
    }
}

impl Drop for DiagnosticsScopeGuard {
    fn drop(&mut self) {
        let _ = STEP_DIAGNOSTICS.try_with(|stack| {
            if let Ok(mut stack) = stack.try_borrow_mut() {
                stack.truncate(self.depth.saturating_sub(1));
            }
        });
    }
}

/// Runs `f` inside a thread-local WGPU diagnostic capture scope and returns its value alongside
/// all scrubbed diagnostics recorded on this thread during `f`.
///
/// Restores enclosing scopes cleanly even when `f` unwinds.
pub fn capture_wgpu_diagnostics<T>(f: impl FnOnce() -> T) -> (T, WgpuCapturedDiagnostics) {
    let guard = DiagnosticsScopeGuard::push();
    let value = f();
    (value, guard.finish())
}

/// Records `diag` into the innermost active [`capture_wgpu_diagnostics`] scope on the current
/// thread, if any.
pub fn record_wgpu_diagnostic(diag: WgpuDiagnostic) {
    let _ = STEP_DIAGNOSTICS.try_with(|stack| {
        if let Ok(mut stack) = stack.try_borrow_mut()
            && let Some(frame) = stack.last_mut()
        {
            frame.push(diag);
        }
    });
}

/// Appends every diagnostic and overflow count in `diags` into the innermost active
/// [`capture_wgpu_diagnostics`] scope on the current thread, if any.
pub fn record_wgpu_diagnostics(diags: WgpuCapturedDiagnostics) {
    if diags.is_empty() {
        return;
    }
    let _ = STEP_DIAGNOSTICS.try_with(|stack| {
        if let Ok(mut stack) = stack.try_borrow_mut()
            && let Some(frame) = stack.last_mut()
        {
            frame.extend_from(diags);
        }
    });
}

pub(crate) fn current_wgpu_diagnostic_total() -> u64 {
    let mut total = 0u64;
    let _ = STEP_DIAGNOSTICS.try_with(|stack| {
        if let Ok(stack) = stack.try_borrow()
            && let Some(frame) = stack.last()
        {
            total = (frame.items.len() as u64).saturating_add(u64::from(frame.dropped));
        }
    });
    total
}

struct PaintErrorScopeGuard {
    depth: usize,
}

impl PaintErrorScopeGuard {
    fn push() -> Self {
        let depth = PAINT_ERROR.with(|stack| {
            let mut stack = stack.borrow_mut();
            stack.push(None);
            stack.len()
        });
        Self { depth }
    }

    fn finish(self) -> Option<WgpuFailureKind> {
        let recorded = PAINT_ERROR.with(|stack| {
            let mut stack = stack.borrow_mut();
            stack.truncate(self.depth);
            stack.pop().flatten()
        });
        std::mem::forget(self);
        recorded
    }
}

impl Drop for PaintErrorScopeGuard {
    fn drop(&mut self) {
        let _ = PAINT_ERROR.try_with(|stack| {
            if let Ok(mut stack) = stack.try_borrow_mut() {
                stack.truncate(self.depth.saturating_sub(1));
            }
        });
    }
}

/// Runs `f` inside a thread-local paint-error scope and returns its value together with the first
/// fatal [`WgpuFailureKind`] reported during `f`, if any.
///
/// Restores enclosing scopes cleanly even when `f` unwinds.
pub fn capture_paint_wgpu_error<T>(f: impl FnOnce() -> T) -> (T, Option<WgpuFailureKind>) {
    let guard = PaintErrorScopeGuard::push();
    let value = f();
    (value, guard.finish())
}

/// Signals a fatal [`WgpuFailureKind`] to the innermost active [`capture_paint_wgpu_error`] scope
/// on the current thread, keeping the first failure recorded in that scope.
pub fn record_paint_wgpu_error(kind: WgpuFailureKind) {
    let _ = PAINT_ERROR.try_with(|stack| {
        if let Ok(mut stack) = stack.try_borrow_mut()
            && let Some(slot) = stack.last_mut()
            && slot.is_none()
        {
            *slot = Some(kind);
        }
    });
}

#[cfg(test)]
#[path = "wgpu_error_tests.rs"]
mod tests;
