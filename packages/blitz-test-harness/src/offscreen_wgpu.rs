//! Offscreen WGPU render-target creation and bounded RGBA8 pixel readback without requiring a
//! display server.
//!
//! All limits and formats are supplied programmatically through [`OffscreenTargetOptions`]; zero
//! process environment variables are read, zero logging subscribers are installed, and every
//! error variant exposes fixed, host-sterile diagnostic text.

use std::error::Error;
use std::fmt;
use std::sync::mpsc;

use crate::headless_wgpu::{HeadlessWgpuContext, HeadlessWgpuError};
use crate::screenshot::Raster;
use crate::wgpu_error::{
    WgpuCapturedDiagnostics, WgpuDeviceLostReason, WgpuDiagnostic, WgpuFailureKind,
    classify_wgpu_error, record_wgpu_diagnostic, record_wgpu_diagnostics,
};

/// Bytes per pixel in the closed RGBA8 offscreen target formats.
pub const BYTES_PER_PIXEL: u32 = 4;

/// Default maximum offscreen texture width or height, matching WGPU downlevel 2D texture limits.
pub const DEFAULT_MAX_OFFSCREEN_DIMENSION: u32 = 2048;

/// Hard upper bound for [`OffscreenTargetOptions::max_dimension`].
pub const MAX_OFFSCREEN_DIMENSION: u32 = 4096;

/// Default maximum readback staging-buffer size in bytes (16 MiB, fitting a `2048x2048` RGBA8 frame).
pub const DEFAULT_MAX_READBACK_BYTES: u64 = 16 * 1024 * 1024;

/// Hard upper bound for [`OffscreenTargetOptions::max_readback_bytes`] (64 MiB).
pub const MAX_READBACK_BYTES: u64 = 64 * 1024 * 1024;

/// Closed RGBA8 texture formats supported by [`OffscreenRenderTarget`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum OffscreenFormat {
    /// Linear 8-bit unsigned normalized RGBA (`wgpu::TextureFormat::Rgba8Unorm`).
    #[default]
    Rgba8Unorm,
    /// sRGB-encoded 8-bit unsigned normalized RGBA (`wgpu::TextureFormat::Rgba8UnormSrgb`).
    Rgba8UnormSrgb,
}

impl OffscreenFormat {
    /// Converts this closed format into the corresponding [`wgpu::TextureFormat`].
    pub const fn to_wgpu_format(self) -> wgpu::TextureFormat {
        match self {
            Self::Rgba8Unorm => wgpu::TextureFormat::Rgba8Unorm,
            Self::Rgba8UnormSrgb => wgpu::TextureFormat::Rgba8UnormSrgb,
        }
    }

    /// Returns the stable kebab-case identifier for this format.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Rgba8Unorm => "rgba8-unorm",
            Self::Rgba8UnormSrgb => "rgba8-unorm-srgb",
        }
    }

    /// Returns the fixed byte width of one pixel in this format (`4`).
    pub const fn bytes_per_pixel(self) -> u32 {
        BYTES_PER_PIXEL
    }
}

impl fmt::Display for OffscreenFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Programmatic configuration for [`OffscreenRenderTarget::new`] and [`compute_offscreen_layout`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct OffscreenTargetOptions {
    /// Closed RGBA8 pixel format for the offscreen texture.
    pub format: OffscreenFormat,
    /// Maximum permitted texture width or height in pixels.
    pub max_dimension: u32,
    /// Maximum permitted row-aligned staging-buffer size in bytes.
    pub max_readback_bytes: u64,
}

impl Default for OffscreenTargetOptions {
    fn default() -> Self {
        Self {
            format: OffscreenFormat::Rgba8Unorm,
            max_dimension: DEFAULT_MAX_OFFSCREEN_DIMENSION,
            max_readback_bytes: DEFAULT_MAX_READBACK_BYTES,
        }
    }
}

impl OffscreenTargetOptions {
    /// Validates that configured dimension and readback byte bounds are non-zero and within
    /// their documented hard ceilings.
    pub fn validate(&self) -> Result<(), OffscreenReadbackError> {
        let min_readback_bytes = u64::from(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        if self.max_dimension == 0
            || self.max_dimension > MAX_OFFSCREEN_DIMENSION
            || self.max_readback_bytes < min_readback_bytes
            || self.max_readback_bytes > MAX_READBACK_BYTES
        {
            return Err(OffscreenReadbackError::InvalidConfig);
        }
        Ok(())
    }
}

/// Closed, host-sterile error type returned by offscreen target validation, allocation,
/// rendering, and bounded readback operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OffscreenReadbackError {
    /// Configured dimension or staging-buffer option bounds were outside allowed limits.
    InvalidConfig,
    /// Requested texture width or height was zero.
    EmptyDimensions,
    /// Requested texture width or height exceeded option or device texture limits.
    DimensionsTooLarge,
    /// Row-aligned staging buffer or tightly packed raster size exceeded configured or device caps.
    ReadbackTooLarge,
    /// Shader compilation or WGSL/GLSL/SPIR-V validation failed during rendering.
    ShaderCompilation,
    /// Render or compute pipeline creation or layout validation failed during rendering.
    PipelineValidation,
    /// GPU device reported a validation error during offscreen allocation or readback.
    GpuValidationError,
    /// GPU device reported an out-of-memory error during offscreen allocation or readback.
    GpuOutOfMemory,
    /// GPU device reported an internal driver error during offscreen allocation or readback.
    GpuInternalError,
    /// GPU graphics device was lost or destroyed.
    DeviceLost,
    /// Bounded GPU poll or staging-buffer mapping exceeded its configured timeout.
    TimedOut,
    /// Device polling rejected the submitted readback work.
    PollFailed,
    /// Staging-buffer async mapping, range access, or row-stride unpadding failed.
    MappingFailed,
}

impl OffscreenReadbackError {
    /// Returns the stable kebab-case identifier for this error variant.
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::InvalidConfig => "invalid-config",
            Self::EmptyDimensions => "empty-dimensions",
            Self::DimensionsTooLarge => "dimensions-too-large",
            Self::ReadbackTooLarge => "readback-too-large",
            Self::ShaderCompilation => "shader-compilation",
            Self::PipelineValidation => "pipeline-validation",
            Self::GpuValidationError => "gpu-validation-error",
            Self::GpuOutOfMemory => "gpu-out-of-memory",
            Self::GpuInternalError => "gpu-internal-error",
            Self::DeviceLost => "device-lost",
            Self::TimedOut => "timed-out",
            Self::PollFailed => "poll-failed",
            Self::MappingFailed => "mapping-failed",
        }
    }

    /// Returns the fatal [`WgpuFailureKind`] when this error represents a GPU, shader, pipeline,
    /// device-lost, or readback failure, or `None` for soft layout/config option rejections.
    pub const fn failure_kind(&self) -> Option<WgpuFailureKind> {
        match self {
            Self::InvalidConfig
            | Self::EmptyDimensions
            | Self::DimensionsTooLarge
            | Self::ReadbackTooLarge => None,
            Self::ShaderCompilation => Some(WgpuFailureKind::ShaderCompilation),
            Self::PipelineValidation => Some(WgpuFailureKind::PipelineValidation),
            Self::GpuValidationError => Some(WgpuFailureKind::Validation),
            Self::GpuOutOfMemory => Some(WgpuFailureKind::OutOfMemory),
            Self::GpuInternalError => Some(WgpuFailureKind::Internal),
            Self::DeviceLost => Some(WgpuFailureKind::DeviceLost),
            Self::TimedOut | Self::PollFailed | Self::MappingFailed => {
                Some(WgpuFailureKind::ReadbackFailed)
            }
        }
    }

    /// Returns a fixed, host-sterile explanation of the error variant.
    pub const fn meaning(&self) -> &'static str {
        match self {
            Self::InvalidConfig => "offscreen target options are outside documented bounds",
            Self::EmptyDimensions => "offscreen target dimensions must be non-zero",
            Self::DimensionsTooLarge => {
                "offscreen target dimensions exceed configured or device texture limits"
            }
            Self::ReadbackTooLarge => {
                "offscreen readback buffer size exceeds configured or device byte limits"
            }
            Self::ShaderCompilation => "GPU shader compilation failed during offscreen rendering",
            Self::PipelineValidation => "GPU pipeline validation failed during offscreen rendering",
            Self::GpuValidationError => "GPU validation rejected an offscreen render or copy step",
            Self::GpuOutOfMemory => "GPU ran out of memory during offscreen allocation or readback",
            Self::GpuInternalError => {
                "GPU reported an internal error during offscreen allocation or readback"
            }
            Self::DeviceLost => "GPU graphics device was lost or destroyed",
            Self::TimedOut => "offscreen GPU readback exceeded its bounded poll timeout",
            Self::PollFailed => "offscreen GPU device poll failed for the readback submission",
            Self::MappingFailed => {
                "offscreen staging buffer mapping or row unpadding failed to produce a raster"
            }
        }
    }

    /// Returns a fixed, host-sterile remediation hint for the error variant.
    pub const fn remedy(&self) -> &'static str {
        match self {
            Self::InvalidConfig => {
                "pass non-zero dimension and aligned byte caps within the documented maximums"
            }
            Self::EmptyDimensions => "request both a positive width and a positive height",
            Self::DimensionsTooLarge => {
                "reduce width and height to stay within option and device texture dimension limits"
            }
            Self::ReadbackTooLarge => {
                "reduce target dimensions or raise max_readback_bytes within allowed limits"
            }
            Self::ShaderCompilation => {
                "fix the viewport shader syntax or type error and re-render the frame"
            }
            Self::PipelineValidation => {
                "align pipeline target formats, entry points, and layouts with the offscreen target"
            }
            Self::GpuValidationError => {
                "check recorded render commands against the target texture format and usage"
            }
            Self::GpuOutOfMemory => {
                "reduce offscreen target size or release unused GPU allocations before retrying"
            }
            Self::GpuInternalError => {
                "retry on a fresh headless context or select another available adapter class"
            }
            Self::DeviceLost => {
                "re-create the headless GPU context and offscreen render target before retrying"
            }
            Self::TimedOut => {
                "simplify recorded GPU work or increase poll_timeout within allowed bounds"
            }
            Self::PollFailed => {
                "submit work only through the headless context paired with this offscreen target"
            }
            Self::MappingFailed => {
                "ensure the staging buffer is unmapped and matches the computed offscreen layout"
            }
        }
    }
}

impl fmt::Display for OffscreenReadbackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}. {}", self.meaning(), self.remedy())
    }
}

impl Error for OffscreenReadbackError {}

/// Checked dimensions, 256-byte row alignment stride, and byte sizes for an offscreen RGBA8
/// target and its staging readback buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct OffscreenLayout {
    width: u32,
    height: u32,
    unpadded_bytes_per_row: u32,
    padded_bytes_per_row: u32,
    staging_buffer_bytes: u64,
    raster_bytes: usize,
}

impl OffscreenLayout {
    /// Texture width in pixels.
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// Texture height in pixels.
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// Tightly packed RGBA8 row length in bytes (`width * 4`).
    pub const fn unpadded_bytes_per_row(&self) -> u32 {
        self.unpadded_bytes_per_row
    }

    /// Staging-buffer row stride aligned up to [`wgpu::COPY_BYTES_PER_ROW_ALIGNMENT`].
    pub const fn padded_bytes_per_row(&self) -> u32 {
        self.padded_bytes_per_row
    }

    /// Total staging-buffer allocation size in bytes (`padded_bytes_per_row * height`).
    pub const fn staging_buffer_bytes(&self) -> u64 {
        self.staging_buffer_bytes
    }

    /// Total tightly packed [`Raster::rgba`] byte length (`unpadded_bytes_per_row * height`).
    pub const fn raster_bytes(&self) -> usize {
        self.raster_bytes
    }
}

fn align_up_u32(value: u32, alignment: u32) -> Option<u32> {
    if alignment == 0 {
        return None;
    }
    let rem = value % alignment;
    if rem == 0 {
        Some(value)
    } else {
        value.checked_add(alignment - rem)
    }
}

/// Validates requested offscreen dimensions and options against both `options` and device limits,
/// returning the checked [`OffscreenLayout`] before any GPU allocation occurs.
pub fn compute_offscreen_layout(
    width: u32,
    height: u32,
    options: &OffscreenTargetOptions,
    device_max_dimension: u32,
    device_max_buffer_size: u64,
) -> Result<OffscreenLayout, OffscreenReadbackError> {
    options.validate()?;
    if width == 0 || height == 0 {
        return Err(OffscreenReadbackError::EmptyDimensions);
    }
    let max_dim = options.max_dimension.min(device_max_dimension);
    if width > max_dim || height > max_dim {
        return Err(OffscreenReadbackError::DimensionsTooLarge);
    }
    let unpadded_bytes_per_row = width
        .checked_mul(BYTES_PER_PIXEL)
        .ok_or(OffscreenReadbackError::ReadbackTooLarge)?;
    let padded_bytes_per_row =
        align_up_u32(unpadded_bytes_per_row, wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            .ok_or(OffscreenReadbackError::ReadbackTooLarge)?;
    let staging_buffer_bytes = u64::from(padded_bytes_per_row)
        .checked_mul(u64::from(height))
        .ok_or(OffscreenReadbackError::ReadbackTooLarge)?;
    let max_bytes = options.max_readback_bytes.min(device_max_buffer_size);
    if staging_buffer_bytes > max_bytes {
        return Err(OffscreenReadbackError::ReadbackTooLarge);
    }
    let raster_bytes_u64 = u64::from(unpadded_bytes_per_row)
        .checked_mul(u64::from(height))
        .ok_or(OffscreenReadbackError::ReadbackTooLarge)?;
    let raster_bytes =
        usize::try_from(raster_bytes_u64).map_err(|_| OffscreenReadbackError::ReadbackTooLarge)?;
    Ok(OffscreenLayout {
        width,
        height,
        unpadded_bytes_per_row,
        padded_bytes_per_row,
        staging_buffer_bytes,
        raster_bytes,
    })
}

/// Strips per-row WGPU copy-alignment padding from `padded` according to `layout`, returning a
/// tightly packed RGBA8 [`Raster`].
pub fn unpad_rgba_rows(
    layout: &OffscreenLayout,
    padded: &[u8],
) -> Result<Raster, OffscreenReadbackError> {
    if u64::try_from(padded.len()).ok() != Some(layout.staging_buffer_bytes()) {
        return Err(OffscreenReadbackError::MappingFailed);
    }
    let padded_row = usize::try_from(layout.padded_bytes_per_row())
        .map_err(|_| OffscreenReadbackError::MappingFailed)?;
    let unpadded_row = usize::try_from(layout.unpadded_bytes_per_row())
        .map_err(|_| OffscreenReadbackError::MappingFailed)?;
    let height =
        usize::try_from(layout.height()).map_err(|_| OffscreenReadbackError::MappingFailed)?;
    if padded_row == 0 || unpadded_row > padded_row {
        return Err(OffscreenReadbackError::MappingFailed);
    }
    let mut rgba = Vec::with_capacity(layout.raster_bytes());
    for row in padded.chunks_exact(padded_row).take(height) {
        let pixels = row
            .get(..unpadded_row)
            .ok_or(OffscreenReadbackError::MappingFailed)?;
        rgba.extend_from_slice(pixels);
    }
    if rgba.len() != layout.raster_bytes() {
        return Err(OffscreenReadbackError::MappingFailed);
    }
    Ok(Raster {
        width: layout.width(),
        height: layout.height(),
        rgba,
    })
}

/// Returns `true` when at least one 4-byte RGBA pixel in `raster` is non-zero (`[0, 0, 0, 0]`).
pub fn raster_has_non_blank_pixels(raster: &Raster) -> bool {
    raster
        .rgba
        .as_chunks::<{ BYTES_PER_PIXEL as usize }>()
        .0
        .iter()
        .any(|pixel| *pixel != [0, 0, 0, 0])
}

fn map_poll_error(err: HeadlessWgpuError) -> OffscreenReadbackError {
    match err {
        HeadlessWgpuError::TimedOut => OffscreenReadbackError::TimedOut,
        HeadlessWgpuError::PollFailed => OffscreenReadbackError::PollFailed,
        HeadlessWgpuError::InvalidConfig => OffscreenReadbackError::InvalidConfig,
        HeadlessWgpuError::NoAdapter | HeadlessWgpuError::DeviceRequestFailed => {
            OffscreenReadbackError::GpuInternalError
        }
    }
}

fn map_validation_kind(kind: WgpuFailureKind) -> OffscreenReadbackError {
    match kind {
        WgpuFailureKind::ShaderCompilation => OffscreenReadbackError::ShaderCompilation,
        WgpuFailureKind::PipelineValidation => OffscreenReadbackError::PipelineValidation,
        WgpuFailureKind::DeviceLost => OffscreenReadbackError::DeviceLost,
        WgpuFailureKind::OutOfMemory => OffscreenReadbackError::GpuOutOfMemory,
        WgpuFailureKind::Internal => OffscreenReadbackError::GpuInternalError,
        WgpuFailureKind::Validation | WgpuFailureKind::ReadbackFailed => {
            OffscreenReadbackError::GpuValidationError
        }
    }
}

fn map_scope_diagnostics(
    oom: Option<&WgpuDiagnostic>,
    validation: Option<&WgpuDiagnostic>,
    internal: Option<&WgpuDiagnostic>,
) -> Result<(), OffscreenReadbackError> {
    if validation.is_some_and(|d| d.kind == WgpuFailureKind::DeviceLost)
        || internal.is_some_and(|d| d.kind == WgpuFailureKind::DeviceLost)
    {
        Err(OffscreenReadbackError::DeviceLost)
    } else if oom.is_some() {
        Err(OffscreenReadbackError::GpuOutOfMemory)
    } else if let Some(val) = validation {
        Err(map_validation_kind(val.kind))
    } else if internal.is_some() {
        Err(OffscreenReadbackError::GpuInternalError)
    } else {
        Ok(())
    }
}

fn ensure_device_lost_diagnostic(
    mut drained: WgpuCapturedDiagnostics,
    reason: Option<WgpuDeviceLostReason>,
) -> WgpuCapturedDiagnostics {
    if !drained
        .items
        .iter()
        .any(|diag| diag.kind == WgpuFailureKind::DeviceLost)
    {
        drained.push(WgpuDiagnostic::from_device_lost(
            reason.unwrap_or(WgpuDeviceLostReason::Unknown),
            "",
        ));
    }
    drained
}

fn upgrade_readback_if_device_lost<T>(
    result: Result<T, OffscreenReadbackError>,
    device_lost: bool,
    reason: Option<WgpuDeviceLostReason>,
    has_lost_diagnostic: bool,
) -> Result<T, OffscreenReadbackError> {
    if device_lost {
        if !has_lost_diagnostic {
            record_wgpu_diagnostic(WgpuDiagnostic::from_device_lost(
                reason.unwrap_or(WgpuDeviceLostReason::Unknown),
                "",
            ));
        }
        return Err(OffscreenReadbackError::DeviceLost);
    }
    result
}

fn combine_scope_result<T>(
    work: Result<T, OffscreenReadbackError>,
    scope: Result<(), OffscreenReadbackError>,
) -> Result<T, OffscreenReadbackError> {
    scope?;
    work
}

fn map_async_channel_result(
    received: Result<Result<(), wgpu::BufferAsyncError>, mpsc::TryRecvError>,
) -> Result<(), OffscreenReadbackError> {
    match received {
        Ok(Ok(())) => Ok(()),
        Ok(Err(_)) | Err(mpsc::TryRecvError::Disconnected) => {
            Err(OffscreenReadbackError::MappingFailed)
        }
        Err(mpsc::TryRecvError::Empty) => Err(OffscreenReadbackError::TimedOut),
    }
}

struct ErrorScopes {
    internal: wgpu::ErrorScopeGuard,
    validation: wgpu::ErrorScopeGuard,
    oom: wgpu::ErrorScopeGuard,
}

impl ErrorScopes {
    fn push(device: &wgpu::Device) -> Self {
        Self {
            internal: device.push_error_scope(wgpu::ErrorFilter::Internal),
            validation: device.push_error_scope(wgpu::ErrorFilter::Validation),
            oom: device.push_error_scope(wgpu::ErrorFilter::OutOfMemory),
        }
    }

    fn pop(self, ctx: &HeadlessWgpuContext) -> Result<(), OffscreenReadbackError> {
        let oom = pollster::block_on(self.oom.pop()).map(|err| record_scope_err(ctx, &err));
        let validation =
            pollster::block_on(self.validation.pop()).map(|err| record_scope_err(ctx, &err));
        let internal =
            pollster::block_on(self.internal.pop()).map(|err| record_scope_err(ctx, &err));
        map_scope_diagnostics(oom.as_ref(), validation.as_ref(), internal.as_ref())
    }
}

fn record_scope_err(ctx: &HeadlessWgpuContext, err: &wgpu::Error) -> WgpuDiagnostic {
    let diag = classify_wgpu_error(err);
    ctx.record_diagnostic(diag.clone());
    diag
}

fn texture_extent(layout: &OffscreenLayout) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width: layout.width(),
        height: layout.height(),
        depth_or_array_layers: 1,
    }
}

fn texture_descriptor(
    layout: &OffscreenLayout,
    format: OffscreenFormat,
) -> wgpu::TextureDescriptor<'static> {
    wgpu::TextureDescriptor {
        label: Some("offscreen-wgpu-target"),
        size: texture_extent(layout),
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: format.to_wgpu_format(),
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    }
}

fn staging_buffer_descriptor(layout: &OffscreenLayout) -> wgpu::BufferDescriptor<'static> {
    wgpu::BufferDescriptor {
        label: Some("offscreen-wgpu-staging"),
        size: layout.staging_buffer_bytes(),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    }
}

fn readback_encoder_descriptor() -> wgpu::CommandEncoderDescriptor<'static> {
    wgpu::CommandEncoderDescriptor {
        label: Some("offscreen-wgpu-readback"),
    }
}

fn copy_buffer_layout(layout: &OffscreenLayout) -> wgpu::TexelCopyBufferLayout {
    wgpu::TexelCopyBufferLayout {
        offset: 0,
        bytes_per_row: Some(layout.padded_bytes_per_row()),
        rows_per_image: Some(layout.height()),
    }
}

fn clear_color_ops(color: wgpu::Color) -> wgpu::Operations<wgpu::Color> {
    wgpu::Operations {
        load: wgpu::LoadOp::Clear(color),
        store: wgpu::StoreOp::Store,
    }
}

fn clear_render_pass_descriptor<'a>(
    color_attachments: &'a [Option<wgpu::RenderPassColorAttachment<'a>>],
) -> wgpu::RenderPassDescriptor<'a> {
    wgpu::RenderPassDescriptor {
        label: Some("offscreen-wgpu-clear"),
        color_attachments,
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    }
}

fn format_target_debug(
    f: &mut fmt::Formatter<'_>,
    layout: &OffscreenLayout,
    format: OffscreenFormat,
) -> fmt::Result {
    f.debug_struct("OffscreenRenderTarget")
        .field("layout", layout)
        .field("format", &format)
        .finish()
}

fn recv_map_result(
    rx: &mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>,
    poll_fallback: &mut dyn FnMut() -> Result<bool, HeadlessWgpuError>,
) -> Result<(), OffscreenReadbackError> {
    let received = match rx.try_recv() {
        Err(mpsc::TryRecvError::Empty) => {
            poll_fallback().map_err(map_poll_error)?;
            rx.try_recv()
        }
        other => other,
    };
    map_async_channel_result(received)
}

struct StagingUnmapGuard<'a>(&'a wgpu::Buffer);

impl Drop for StagingUnmapGuard<'_> {
    fn drop(&mut self) {
        self.0.unmap();
    }
}

/// Reusable display-free offscreen WGPU 2D RGBA8 render target paired with its row-aligned
/// readback staging buffer.
pub struct OffscreenRenderTarget {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    staging_buffer: wgpu::Buffer,
    layout: OffscreenLayout,
    format: OffscreenFormat,
}

impl fmt::Debug for OffscreenRenderTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        format_target_debug(f, &self.layout, self.format)
    }
}

impl OffscreenRenderTarget {
    /// Validates `width`, `height`, and `options` against `ctx.device().limits()` before
    /// allocating an offscreen 2D texture and staging buffer inside scoped GPU error capture.
    pub fn new(
        ctx: &HeadlessWgpuContext,
        width: u32,
        height: u32,
        options: OffscreenTargetOptions,
    ) -> Result<Self, OffscreenReadbackError> {
        if ctx.is_device_lost() {
            record_wgpu_diagnostics(ensure_device_lost_diagnostic(
                ctx.drain_diagnostics(),
                ctx.device_lost_reason(),
            ));
            return Err(OffscreenReadbackError::DeviceLost);
        }
        let device = ctx.device();
        let l = device.limits();
        let layout = compute_offscreen_layout(
            width,
            height,
            &options,
            l.max_texture_dimension_2d,
            l.max_buffer_size,
        )?;
        let format = options.format;
        let scopes = ErrorScopes::push(device);
        let texture = device.create_texture(&texture_descriptor(&layout, format));
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let staging_buffer = device.create_buffer(&staging_buffer_descriptor(&layout));
        let created = Ok(Self {
            texture,
            view,
            staging_buffer,
            layout,
            format,
        });
        let scope_res = scopes.pop(ctx);
        let lost = ctx.is_device_lost();
        let drained = ctx.drain_diagnostics();
        let has_lost_diag = drained
            .items
            .iter()
            .any(|diag| diag.kind == WgpuFailureKind::DeviceLost)
            || matches!(scope_res, Err(OffscreenReadbackError::DeviceLost));
        record_wgpu_diagnostics(drained);
        let res = combine_scope_result(created, scope_res);
        upgrade_readback_if_device_lost(res, lost, ctx.device_lost_reason(), has_lost_diag)
    }

    /// Target width in pixels.
    pub const fn width(&self) -> u32 {
        self.layout.width()
    }

    /// Target height in pixels.
    pub const fn height(&self) -> u32 {
        self.layout.height()
    }

    /// Closed RGBA8 pixel format configured for this target.
    pub const fn format(&self) -> OffscreenFormat {
        self.format
    }

    /// Corresponding [`wgpu::TextureFormat`] for pipeline target configuration.
    pub const fn wgpu_format(&self) -> wgpu::TextureFormat {
        self.format.to_wgpu_format()
    }

    /// Checked layout and row-stride metadata for this target.
    pub const fn layout(&self) -> OffscreenLayout {
        self.layout
    }

    /// Underlying offscreen [`wgpu::Texture`].
    pub fn texture(&self) -> &wgpu::Texture {
        &self.texture
    }

    /// Default [`wgpu::TextureView`] attached to the offscreen texture.
    pub fn view(&self) -> &wgpu::TextureView {
        &self.view
    }

    /// Records caller rendering work via `record`, copies the rendered texture into the staging
    /// buffer, waits within `ctx.poll_timeout()`, unpads rows into a [`Raster`], and unmaps the
    /// staging buffer cleanly for reuse.
    pub fn render_and_readback<F>(
        &self,
        ctx: &HeadlessWgpuContext,
        record: F,
    ) -> Result<Raster, OffscreenReadbackError>
    where
        F: FnOnce(&wgpu::Device, &wgpu::Queue, &mut wgpu::CommandEncoder, &wgpu::TextureView),
    {
        let mut record = Some(record);
        self.render_and_readback_dyn(ctx, &mut |d, q, e, v| {
            if let Some(f) = record.take() {
                f(d, q, e, v);
            }
        })
    }

    fn render_and_readback_dyn(
        &self,
        ctx: &HeadlessWgpuContext,
        record: &mut dyn FnMut(
            &wgpu::Device,
            &wgpu::Queue,
            &mut wgpu::CommandEncoder,
            &wgpu::TextureView,
        ),
    ) -> Result<Raster, OffscreenReadbackError> {
        if ctx.is_device_lost() {
            record_wgpu_diagnostics(ensure_device_lost_diagnostic(
                ctx.drain_diagnostics(),
                ctx.device_lost_reason(),
            ));
            return Err(OffscreenReadbackError::DeviceLost);
        }
        let (device, queue) = (ctx.device(), ctx.queue());
        let scopes = ErrorScopes::push(device);
        let mut encoder = device.create_command_encoder(&readback_encoder_descriptor());
        record(device, queue, &mut encoder, &self.view);
        let dst = wgpu::TexelCopyBufferInfo {
            buffer: &self.staging_buffer,
            layout: copy_buffer_layout(&self.layout),
        };
        encoder.copy_texture_to_buffer(
            self.texture.as_image_copy(),
            dst,
            texture_extent(&self.layout),
        );
        let submission = queue.submit(Some(encoder.finish()));
        let scope_res = scopes.pop(ctx);
        let lost_after_scope = ctx.is_device_lost();
        let drained = ctx.drain_diagnostics();
        let has_lost_diag = drained
            .items
            .iter()
            .any(|diag| diag.kind == WgpuFailureKind::DeviceLost)
            || matches!(scope_res, Err(OffscreenReadbackError::DeviceLost));
        record_wgpu_diagnostics(drained);
        // Re-check device loss before propagating scope errors or mapping so `device.destroy()`
        // inside `record(...)` deterministically yields `DeviceLost`.
        upgrade_readback_if_device_lost(
            scope_res,
            lost_after_scope,
            ctx.device_lost_reason(),
            has_lost_diag,
        )?;
        let readback_start = crate::phase_timings::phase_timing_now();
        let readback = self.map_and_unpad(ctx, submission);
        if let Some(start) = readback_start {
            crate::phase_timings::record_readback_phase(start.elapsed());
        }
        let lost_after_map = ctx.is_device_lost();
        let post_drained = ctx.drain_diagnostics();
        let post_has_lost = post_drained
            .items
            .iter()
            .any(|diag| diag.kind == WgpuFailureKind::DeviceLost);
        record_wgpu_diagnostics(post_drained);
        upgrade_readback_if_device_lost(
            readback,
            lost_after_map,
            ctx.device_lost_reason(),
            post_has_lost,
        )
    }

    /// Clears the offscreen render target to `color` in a single render pass and reads back the
    /// resulting tightly packed RGBA8 [`Raster`].
    pub fn clear_and_readback(
        &self,
        ctx: &HeadlessWgpuContext,
        color: wgpu::Color,
    ) -> Result<Raster, OffscreenReadbackError> {
        self.render_and_readback_dyn(ctx, &mut |_, _, encoder, view| {
            let attachments = [Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: clear_color_ops(color),
            })];
            let _pass = encoder.begin_render_pass(&clear_render_pass_descriptor(&attachments));
        })
    }

    /// Copies the target texture's current contents into the staging buffer and reads them back
    /// into a tightly packed RGBA8 [`Raster`].
    pub fn readback(&self, ctx: &HeadlessWgpuContext) -> Result<Raster, OffscreenReadbackError> {
        self.render_and_readback_dyn(ctx, &mut |_, _, _, _| {})
    }

    fn map_and_unpad(
        &self,
        ctx: &HeadlessWgpuContext,
        submission: wgpu::SubmissionIndex,
    ) -> Result<Raster, OffscreenReadbackError> {
        let (tx, rx) = mpsc::sync_channel(1);
        self.staging_buffer
            .map_async(wgpu::MapMode::Read, .., move |res| {
                let _ = tx.send(res);
            });
        ctx.poll_bounded(Some(submission)).map_err(map_poll_error)?;
        recv_map_result(&rx, &mut || ctx.poll_bounded(None))?;
        let _unmap = StagingUnmapGuard(&self.staging_buffer);
        let mapped = self
            .staging_buffer
            .get_mapped_range(..)
            .map_err(|_| OffscreenReadbackError::MappingFailed)?;
        unpad_rgba_rows(&self.layout, &mapped)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn offscreen_format_mappings_strings_and_display() {
        assert_eq!(OffscreenFormat::default(), OffscreenFormat::Rgba8Unorm);

        let cases = [
            (
                OffscreenFormat::Rgba8Unorm,
                wgpu::TextureFormat::Rgba8Unorm,
                "rgba8-unorm",
            ),
            (
                OffscreenFormat::Rgba8UnormSrgb,
                wgpu::TextureFormat::Rgba8UnormSrgb,
                "rgba8-unorm-srgb",
            ),
        ];

        for (format, wgpu_fmt, name) in cases {
            assert_eq!(format.to_wgpu_format(), wgpu_fmt);
            assert_eq!(format.as_str(), name);
            assert_eq!(format.to_string(), name);
            assert_eq!(format.bytes_per_pixel(), BYTES_PER_PIXEL);
        }
    }

    #[test]
    fn options_defaults_and_validation_bounds() {
        let defaults = OffscreenTargetOptions::default();
        assert_eq!(defaults.format, OffscreenFormat::Rgba8Unorm);
        assert_eq!(defaults.max_dimension, DEFAULT_MAX_OFFSCREEN_DIMENSION);
        assert_eq!(defaults.max_readback_bytes, DEFAULT_MAX_READBACK_BYTES);
        assert_eq!(defaults.validate(), Ok(()));

        let at_max = OffscreenTargetOptions {
            format: OffscreenFormat::Rgba8UnormSrgb,
            max_dimension: MAX_OFFSCREEN_DIMENSION,
            max_readback_bytes: MAX_READBACK_BYTES,
        };
        assert_eq!(at_max.validate(), Ok(()));

        let at_min_bytes = OffscreenTargetOptions {
            max_readback_bytes: u64::from(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT),
            ..Default::default()
        };
        assert_eq!(at_min_bytes.validate(), Ok(()));

        for invalid in [
            OffscreenTargetOptions {
                max_dimension: 0,
                ..Default::default()
            },
            OffscreenTargetOptions {
                max_dimension: MAX_OFFSCREEN_DIMENSION + 1,
                ..Default::default()
            },
            OffscreenTargetOptions {
                max_readback_bytes: u64::from(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) - 1,
                ..Default::default()
            },
            OffscreenTargetOptions {
                max_readback_bytes: MAX_READBACK_BYTES + 1,
                ..Default::default()
            },
        ] {
            assert_eq!(
                invalid.validate(),
                Err(OffscreenReadbackError::InvalidConfig)
            );
        }
    }

    #[test]
    fn align_up_u32_handles_zero_exact_unaligned_and_overflow() {
        assert_eq!(align_up_u32(0, 256), Some(0));
        assert_eq!(align_up_u32(1, 256), Some(256));
        assert_eq!(align_up_u32(4, 256), Some(256));
        assert_eq!(align_up_u32(52, 256), Some(256));
        assert_eq!(align_up_u32(256, 256), Some(256));
        assert_eq!(align_up_u32(257, 256), Some(512));
        assert_eq!(align_up_u32(1024, 256), Some(1024));
        assert_eq!(align_up_u32(16, 0), None);
        assert_eq!(align_up_u32(u32::MAX, 256), None);
        assert_eq!(align_up_u32(u32::MAX - 100, 256), None);
    }

    #[test]
    fn compute_offscreen_layout_rejects_degenerate_and_invalid_inputs() {
        let options = OffscreenTargetOptions::default();

        for (w, h) in [(0, 0), (0, 16), (16, 0)] {
            assert_eq!(
                compute_offscreen_layout(w, h, &options, 4096, MAX_READBACK_BYTES),
                Err(OffscreenReadbackError::EmptyDimensions)
            );
        }

        let invalid = OffscreenTargetOptions {
            max_dimension: 0,
            ..Default::default()
        };
        assert_eq!(
            compute_offscreen_layout(16, 16, &invalid, 4096, MAX_READBACK_BYTES),
            Err(OffscreenReadbackError::InvalidConfig)
        );
    }

    #[test]
    fn compute_offscreen_layout_calculates_aligned_strides_and_clamps_limits() {
        let options = OffscreenTargetOptions::default();

        let one = compute_offscreen_layout(1, 1, &options, 2048, MAX_READBACK_BYTES).unwrap();
        assert_eq!(one.width(), 1);
        assert_eq!(one.height(), 1);
        assert_eq!(one.unpadded_bytes_per_row(), 4);
        assert_eq!(one.padded_bytes_per_row(), 256);
        assert_eq!(one.staging_buffer_bytes(), 256);
        assert_eq!(one.raster_bytes(), 4);

        let unaligned =
            compute_offscreen_layout(13, 7, &options, 2048, MAX_READBACK_BYTES).unwrap();
        assert_eq!(unaligned.width(), 13);
        assert_eq!(unaligned.height(), 7);
        assert_eq!(unaligned.unpadded_bytes_per_row(), 52);
        assert_eq!(unaligned.padded_bytes_per_row(), 256);
        assert_eq!(unaligned.staging_buffer_bytes(), 256 * 7);
        assert_eq!(unaligned.raster_bytes(), 52 * 7);

        let aligned = compute_offscreen_layout(64, 32, &options, 2048, MAX_READBACK_BYTES).unwrap();
        assert_eq!(aligned.unpadded_bytes_per_row(), 256);
        assert_eq!(aligned.padded_bytes_per_row(), 256);
        assert_eq!(aligned.staging_buffer_bytes(), 256 * 32);
        assert_eq!(aligned.raster_bytes(), 256 * 32);

        let max_default =
            compute_offscreen_layout(2048, 2048, &options, 2048, DEFAULT_MAX_READBACK_BYTES)
                .unwrap();
        assert_eq!(max_default.padded_bytes_per_row(), 8192);
        assert_eq!(
            max_default.staging_buffer_bytes(),
            DEFAULT_MAX_READBACK_BYTES
        );
        assert_eq!(
            max_default.raster_bytes(),
            DEFAULT_MAX_READBACK_BYTES as usize
        );

        assert_eq!(
            compute_offscreen_layout(2049, 1, &options, 4096, MAX_READBACK_BYTES),
            Err(OffscreenReadbackError::DimensionsTooLarge)
        );
        assert_eq!(
            compute_offscreen_layout(1, 2049, &options, 4096, MAX_READBACK_BYTES),
            Err(OffscreenReadbackError::DimensionsTooLarge)
        );
        assert_eq!(
            compute_offscreen_layout(513, 1, &options, 512, MAX_READBACK_BYTES),
            Err(OffscreenReadbackError::DimensionsTooLarge)
        );
        assert_eq!(
            compute_offscreen_layout(1, 513, &options, 512, MAX_READBACK_BYTES),
            Err(OffscreenReadbackError::DimensionsTooLarge)
        );

        let tight_bytes = OffscreenTargetOptions {
            max_readback_bytes: 512,
            ..Default::default()
        };
        assert_eq!(
            compute_offscreen_layout(13, 3, &tight_bytes, 2048, MAX_READBACK_BYTES),
            Err(OffscreenReadbackError::ReadbackTooLarge)
        );
        assert_eq!(
            compute_offscreen_layout(13, 3, &options, 2048, 512),
            Err(OffscreenReadbackError::ReadbackTooLarge)
        );
    }

    #[test]
    fn unpad_rgba_rows_strips_sentinel_padding_and_rejects_mismatched_lengths() {
        let options = OffscreenTargetOptions::default();

        let padded_layout =
            compute_offscreen_layout(13, 7, &options, 2048, MAX_READBACK_BYTES).unwrap();
        let stride = padded_layout.padded_bytes_per_row() as usize;
        let row_len = padded_layout.unpadded_bytes_per_row() as usize;
        let mut padded = vec![0xEEu8; padded_layout.staging_buffer_bytes() as usize];
        for y in 0..7usize {
            for x in 0..13usize {
                let offset = y * stride + x * 4;
                padded[offset] = (x * 10) as u8;
                padded[offset + 1] = (y * 30) as u8;
                padded[offset + 2] = ((x + y) * 5) as u8;
                padded[offset + 3] = 255;
            }
        }

        let raster = unpad_rgba_rows(&padded_layout, &padded).unwrap();
        assert_eq!(raster.width, 13);
        assert_eq!(raster.height, 7);
        assert_eq!(raster.rgba.len(), row_len * 7);
        assert!(!raster.rgba.contains(&0xEE));
        for y in 0..7usize {
            for x in 0..13usize {
                let offset = (y * 13 + x) * 4;
                assert_eq!(
                    &raster.rgba[offset..offset + 4],
                    &[(x * 10) as u8, (y * 30) as u8, ((x + y) * 5) as u8, 255]
                );
            }
        }

        let aligned_layout =
            compute_offscreen_layout(64, 2, &options, 2048, MAX_READBACK_BYTES).unwrap();
        let aligned_bytes = vec![0x42u8; aligned_layout.staging_buffer_bytes() as usize];
        let aligned_raster = unpad_rgba_rows(&aligned_layout, &aligned_bytes).unwrap();
        assert_eq!(aligned_raster.rgba, aligned_bytes);

        assert_eq!(
            unpad_rgba_rows(&padded_layout, &padded[..padded.len() - 1]),
            Err(OffscreenReadbackError::MappingFailed)
        );
        let mut oversized = padded.clone();
        oversized.push(0);
        assert_eq!(
            unpad_rgba_rows(&padded_layout, &oversized),
            Err(OffscreenReadbackError::MappingFailed)
        );

        let broken_layout = OffscreenLayout {
            width: 1,
            height: 1,
            unpadded_bytes_per_row: 4,
            padded_bytes_per_row: 0,
            staging_buffer_bytes: 0,
            raster_bytes: 4,
        };
        assert_eq!(
            unpad_rgba_rows(&broken_layout, &[]),
            Err(OffscreenReadbackError::MappingFailed)
        );

        let inverted_stride_layout = OffscreenLayout {
            width: 100,
            height: 1,
            unpadded_bytes_per_row: 400,
            padded_bytes_per_row: 256,
            staging_buffer_bytes: 256,
            raster_bytes: 400,
        };
        assert_eq!(
            unpad_rgba_rows(&inverted_stride_layout, &[0u8; 256]),
            Err(OffscreenReadbackError::MappingFailed)
        );

        let mismatched_raster_len = OffscreenLayout {
            width: 1,
            height: 1,
            unpadded_bytes_per_row: 4,
            padded_bytes_per_row: 256,
            staging_buffer_bytes: 256,
            raster_bytes: 8,
        };
        assert_eq!(
            unpad_rgba_rows(&mismatched_raster_len, &[0u8; 256]),
            Err(OffscreenReadbackError::MappingFailed)
        );
    }

    #[test]
    fn raster_has_non_blank_pixels_detects_empty_blank_and_colored_rasters() {
        assert!(!raster_has_non_blank_pixels(&Raster {
            width: 0,
            height: 0,
            rgba: Vec::new(),
        }));
        assert!(!raster_has_non_blank_pixels(&Raster {
            width: 2,
            height: 2,
            rgba: vec![0; 16],
        }));

        for channel in 0..4 {
            let mut rgba = vec![0u8; 16];
            rgba[8 + channel] = 1;
            assert!(raster_has_non_blank_pixels(&Raster {
                width: 2,
                height: 2,
                rgba,
            }));
        }
    }

    #[test]
    fn offscreen_readback_errors_are_distinct_non_empty_and_host_sterile() {
        let all = [
            OffscreenReadbackError::InvalidConfig,
            OffscreenReadbackError::EmptyDimensions,
            OffscreenReadbackError::DimensionsTooLarge,
            OffscreenReadbackError::ReadbackTooLarge,
            OffscreenReadbackError::ShaderCompilation,
            OffscreenReadbackError::PipelineValidation,
            OffscreenReadbackError::GpuValidationError,
            OffscreenReadbackError::GpuOutOfMemory,
            OffscreenReadbackError::GpuInternalError,
            OffscreenReadbackError::DeviceLost,
            OffscreenReadbackError::TimedOut,
            OffscreenReadbackError::PollFailed,
            OffscreenReadbackError::MappingFailed,
        ];

        let mut names = HashSet::new();
        let mut meanings = HashSet::new();
        let mut remedies = HashSet::new();
        for err in all {
            let name = err.as_str();
            let meaning = err.meaning();
            let remedy = err.remedy();
            let displayed = err.to_string();
            assert!(!name.is_empty());
            assert!(!meaning.is_empty());
            assert!(!remedy.is_empty());
            assert_ne!(meaning, remedy);
            assert!(names.insert(name));
            assert!(meanings.insert(meaning));
            assert!(remedies.insert(remedy));
            assert_eq!(displayed, format!("{meaning}. {remedy}"));
            for text in [name, meaning, remedy, displayed.as_str()] {
                assert!(!text.contains('/'), "{text}");
                assert!(!text.contains('\\'), "{text}");
            }
            let as_error: &dyn Error = &err;
            assert!(as_error.source().is_none());
        }
        assert_eq!(names.len(), 13);
        assert_eq!(meanings.len(), 13);
        assert_eq!(remedies.len(), 13);

        // Verify failure_kind() partitioning: 4 soft bounds return None, 9 GPU/readback failures return Some.
        for soft in [
            OffscreenReadbackError::InvalidConfig,
            OffscreenReadbackError::EmptyDimensions,
            OffscreenReadbackError::DimensionsTooLarge,
            OffscreenReadbackError::ReadbackTooLarge,
        ] {
            assert_eq!(soft.failure_kind(), None, "{soft:?}");
        }
        let fatal = [
            (
                OffscreenReadbackError::ShaderCompilation,
                WgpuFailureKind::ShaderCompilation,
            ),
            (
                OffscreenReadbackError::PipelineValidation,
                WgpuFailureKind::PipelineValidation,
            ),
            (
                OffscreenReadbackError::GpuValidationError,
                WgpuFailureKind::Validation,
            ),
            (
                OffscreenReadbackError::GpuOutOfMemory,
                WgpuFailureKind::OutOfMemory,
            ),
            (
                OffscreenReadbackError::GpuInternalError,
                WgpuFailureKind::Internal,
            ),
            (
                OffscreenReadbackError::DeviceLost,
                WgpuFailureKind::DeviceLost,
            ),
            (
                OffscreenReadbackError::TimedOut,
                WgpuFailureKind::ReadbackFailed,
            ),
            (
                OffscreenReadbackError::PollFailed,
                WgpuFailureKind::ReadbackFailed,
            ),
            (
                OffscreenReadbackError::MappingFailed,
                WgpuFailureKind::ReadbackFailed,
            ),
        ];
        for (err, expected_kind) in fatal {
            assert_eq!(err.failure_kind(), Some(expected_kind), "{err:?}");
        }
    }

    #[test]
    fn internal_error_mapping_helpers_follow_precedence() {
        assert_eq!(
            map_poll_error(HeadlessWgpuError::TimedOut),
            OffscreenReadbackError::TimedOut
        );
        assert_eq!(
            map_poll_error(HeadlessWgpuError::PollFailed),
            OffscreenReadbackError::PollFailed
        );
        assert_eq!(
            map_poll_error(HeadlessWgpuError::InvalidConfig),
            OffscreenReadbackError::InvalidConfig
        );
        assert_eq!(
            map_poll_error(HeadlessWgpuError::NoAdapter),
            OffscreenReadbackError::GpuInternalError
        );
        assert_eq!(
            map_poll_error(HeadlessWgpuError::DeviceRequestFailed),
            OffscreenReadbackError::GpuInternalError
        );

        let oom = WgpuDiagnostic::out_of_memory();
        let val = WgpuDiagnostic::from_kind(WgpuFailureKind::Validation);
        let shader = WgpuDiagnostic::from_kind(WgpuFailureKind::ShaderCompilation);
        let pipeline = WgpuDiagnostic::from_kind(WgpuFailureKind::PipelineValidation);
        let int = WgpuDiagnostic::from_kind(WgpuFailureKind::Internal);
        let lost = WgpuDiagnostic::from_kind(WgpuFailureKind::DeviceLost);

        assert_eq!(map_scope_diagnostics(None, None, None), Ok(()));
        assert_eq!(
            map_scope_diagnostics(Some(&oom), Some(&val), Some(&int)),
            Err(OffscreenReadbackError::GpuOutOfMemory)
        );
        assert_eq!(
            map_scope_diagnostics(None, Some(&val), Some(&int)),
            Err(OffscreenReadbackError::GpuValidationError)
        );
        assert_eq!(
            map_scope_diagnostics(None, Some(&shader), None),
            Err(OffscreenReadbackError::ShaderCompilation)
        );
        assert_eq!(
            map_scope_diagnostics(None, Some(&pipeline), None),
            Err(OffscreenReadbackError::PipelineValidation)
        );
        assert_eq!(
            map_scope_diagnostics(Some(&oom), Some(&lost), Some(&int)),
            Err(OffscreenReadbackError::DeviceLost)
        );
        assert_eq!(
            map_scope_diagnostics(None, None, Some(&lost)),
            Err(OffscreenReadbackError::DeviceLost)
        );
        assert_eq!(
            map_scope_diagnostics(None, None, Some(&int)),
            Err(OffscreenReadbackError::GpuInternalError)
        );
        assert_eq!(
            map_validation_kind(WgpuFailureKind::OutOfMemory),
            OffscreenReadbackError::GpuOutOfMemory
        );
        assert_eq!(
            map_validation_kind(WgpuFailureKind::Internal),
            OffscreenReadbackError::GpuInternalError
        );
        assert_eq!(
            map_validation_kind(WgpuFailureKind::DeviceLost),
            OffscreenReadbackError::DeviceLost
        );
        assert_eq!(
            map_validation_kind(WgpuFailureKind::ReadbackFailed),
            OffscreenReadbackError::GpuValidationError
        );

        assert_eq!(combine_scope_result(Ok(7u8), Ok(())), Ok(7u8));
        assert_eq!(
            combine_scope_result(Ok(7u8), Err(OffscreenReadbackError::GpuValidationError)),
            Err(OffscreenReadbackError::GpuValidationError)
        );
        assert_eq!(
            combine_scope_result(Err::<u8, _>(OffscreenReadbackError::TimedOut), Ok(())),
            Err(OffscreenReadbackError::TimedOut)
        );
        assert_eq!(
            combine_scope_result(
                Err::<u8, _>(OffscreenReadbackError::MappingFailed),
                Err(OffscreenReadbackError::GpuOutOfMemory),
            ),
            Err(OffscreenReadbackError::GpuOutOfMemory)
        );

        assert_eq!(map_async_channel_result(Ok(Ok(()))), Ok(()));
        assert_eq!(
            map_async_channel_result(Ok(Err(wgpu::BufferAsyncError))),
            Err(OffscreenReadbackError::MappingFailed)
        );
        assert_eq!(
            map_async_channel_result(Err(mpsc::TryRecvError::Disconnected)),
            Err(OffscreenReadbackError::MappingFailed)
        );
        assert_eq!(
            map_async_channel_result(Err(mpsc::TryRecvError::Empty)),
            Err(OffscreenReadbackError::TimedOut)
        );
    }

    #[test]
    fn descriptor_and_debug_builders_match_layout_and_stay_host_sterile() {
        let layout = compute_offscreen_layout(
            13,
            7,
            &OffscreenTargetOptions::default(),
            2048,
            MAX_READBACK_BYTES,
        )
        .unwrap();

        let extent = texture_extent(&layout);
        assert_eq!(extent.width, 13);
        assert_eq!(extent.height, 7);
        assert_eq!(extent.depth_or_array_layers, 1);

        let tex = texture_descriptor(&layout, OffscreenFormat::Rgba8UnormSrgb);
        assert_eq!(tex.label, Some("offscreen-wgpu-target"));
        assert_eq!(tex.size, extent);
        assert_eq!(tex.mip_level_count, 1);
        assert_eq!(tex.sample_count, 1);
        assert_eq!(tex.dimension, wgpu::TextureDimension::D2);
        assert_eq!(tex.format, wgpu::TextureFormat::Rgba8UnormSrgb);
        assert_eq!(
            tex.usage,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC
        );
        assert!(tex.view_formats.is_empty());

        let buf = staging_buffer_descriptor(&layout);
        assert_eq!(buf.label, Some("offscreen-wgpu-staging"));
        assert_eq!(buf.size, layout.staging_buffer_bytes());
        assert_eq!(
            buf.usage,
            wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ
        );
        assert!(!buf.mapped_at_creation);

        let enc = readback_encoder_descriptor();
        assert_eq!(enc.label, Some("offscreen-wgpu-readback"));

        let copy = copy_buffer_layout(&layout);
        assert_eq!(copy.offset, 0);
        assert_eq!(copy.bytes_per_row, Some(256));
        assert_eq!(copy.rows_per_image, Some(7));

        let color = wgpu::Color {
            r: 0.25,
            g: 0.5,
            b: 0.75,
            a: 1.0,
        };
        let ops = clear_color_ops(color);
        assert!(matches!(ops.load, wgpu::LoadOp::Clear(_)));
        assert_eq!(ops.store, wgpu::StoreOp::Store);

        let pass = clear_render_pass_descriptor(&[]);
        assert_eq!(pass.label, Some("offscreen-wgpu-clear"));
        assert!(pass.color_attachments.is_empty());
        assert!(pass.depth_stencil_attachment.is_none());
        assert!(pass.timestamp_writes.is_none());
        assert!(pass.occlusion_query_set.is_none());
        assert!(pass.multiview_mask.is_none());

        struct DebugProbe(OffscreenLayout, OffscreenFormat);
        impl fmt::Debug for DebugProbe {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                format_target_debug(f, &self.0, self.1)
            }
        }
        let formatted = format!("{:?}", DebugProbe(layout, OffscreenFormat::Rgba8Unorm));
        assert!(formatted.contains("OffscreenRenderTarget"));
        assert!(formatted.contains("Rgba8Unorm"));
        assert!(!formatted.contains('/'));
    }

    #[test]
    fn recv_map_result_handles_immediate_fallback_timeout_and_poll_errors() {
        let fallback_count = std::cell::Cell::new(0usize);
        let (tx, rx) = mpsc::sync_channel(1);
        tx.send(Ok(())).unwrap();
        let mut count_poll = || {
            fallback_count.set(fallback_count.get() + 1);
            Ok(true)
        };
        assert_eq!(recv_map_result(&rx, &mut count_poll), Ok(()));
        assert_eq!(fallback_count.get(), 0);

        let (_tx_empty, rx_empty) = mpsc::sync_channel(1);
        assert_eq!(
            recv_map_result(&rx_empty, &mut count_poll),
            Err(OffscreenReadbackError::TimedOut)
        );
        assert_eq!(fallback_count.get(), 1);

        let (tx, rx) = mpsc::sync_channel(1);
        assert_eq!(
            recv_map_result(&rx, &mut || {
                tx.send(Ok(())).unwrap();
                Ok(true)
            }),
            Ok(())
        );

        let (tx, rx) = mpsc::sync_channel(1);
        assert_eq!(
            recv_map_result(&rx, &mut || {
                tx.send(Err(wgpu::BufferAsyncError)).unwrap();
                Ok(true)
            }),
            Err(OffscreenReadbackError::MappingFailed)
        );

        assert_eq!(
            recv_map_result(&rx_empty, &mut || Err(HeadlessWgpuError::PollFailed)),
            Err(OffscreenReadbackError::PollFailed)
        );
        assert_eq!(
            recv_map_result(&rx_empty, &mut || Err(HeadlessWgpuError::TimedOut)),
            Err(OffscreenReadbackError::TimedOut)
        );

        let (tx, rx) = mpsc::sync_channel(1);
        drop(tx);
        assert_eq!(
            recv_map_result(&rx, &mut || Ok(true)),
            Err(OffscreenReadbackError::MappingFailed)
        );
    }

    #[test]
    fn layout_stride_boundaries_and_max_ceiling_are_exact() {
        let max_opts = OffscreenTargetOptions {
            format: OffscreenFormat::Rgba8Unorm,
            max_dimension: MAX_OFFSCREEN_DIMENSION,
            max_readback_bytes: MAX_READBACK_BYTES,
        };
        let ceiling =
            compute_offscreen_layout(4096, 4096, &max_opts, 4096, MAX_READBACK_BYTES).unwrap();
        assert_eq!(ceiling.unpadded_bytes_per_row(), 16_384);
        assert_eq!(ceiling.padded_bytes_per_row(), 16_384);
        assert_eq!(ceiling.staging_buffer_bytes(), MAX_READBACK_BYTES);
        assert_eq!(ceiling.raster_bytes(), MAX_READBACK_BYTES as usize);

        let default_cap_ceiling = OffscreenTargetOptions {
            max_dimension: MAX_OFFSCREEN_DIMENSION,
            ..Default::default()
        };
        assert_eq!(
            compute_offscreen_layout(4096, 4096, &default_cap_ceiling, 4096, MAX_READBACK_BYTES),
            Err(OffscreenReadbackError::ReadbackTooLarge)
        );

        let stride_cases = [
            (63u32, 2u32, 252u32, 256u32),
            (64, 2, 256, 256),
            (65, 2, 260, 512),
            (128, 3, 512, 512),
            (129, 3, 516, 768),
        ];
        for (width, height, expected_unpadded, expected_padded) in stride_cases {
            let layout = compute_offscreen_layout(
                width,
                height,
                &OffscreenTargetOptions::default(),
                2048,
                MAX_READBACK_BYTES,
            )
            .unwrap();
            assert_eq!(layout.unpadded_bytes_per_row(), expected_unpadded);
            assert_eq!(layout.padded_bytes_per_row(), expected_padded);
            assert_eq!(
                layout.staging_buffer_bytes(),
                u64::from(expected_padded) * u64::from(height)
            );
            assert_eq!(
                layout.raster_bytes(),
                (expected_unpadded as usize) * (height as usize)
            );

            let copy = copy_buffer_layout(&layout);
            assert_eq!(copy.bytes_per_row, Some(expected_padded));
            assert_eq!(copy.rows_per_image, Some(height));
            assert_eq!(copy.offset, 0);

            let buf = staging_buffer_descriptor(&layout);
            assert_eq!(buf.size, layout.staging_buffer_bytes());
        }

        assert_eq!(
            compute_offscreen_layout(
                1,
                1,
                &OffscreenTargetOptions::default(),
                0,
                MAX_READBACK_BYTES
            ),
            Err(OffscreenReadbackError::DimensionsTooLarge)
        );
        assert_eq!(
            compute_offscreen_layout(1, 1, &OffscreenTargetOptions::default(), 2048, 0),
            Err(OffscreenReadbackError::ReadbackTooLarge)
        );
    }

    #[test]
    fn unpad_multi_block_stride_strips_padding_across_512_byte_rows() {
        let layout = compute_offscreen_layout(
            65,
            3,
            &OffscreenTargetOptions::default(),
            2048,
            MAX_READBACK_BYTES,
        )
        .unwrap();
        assert_eq!(layout.unpadded_bytes_per_row(), 260);
        assert_eq!(layout.padded_bytes_per_row(), 512);

        let mut padded = vec![0xAAu8; layout.staging_buffer_bytes() as usize];
        for y in 0..3usize {
            for x in 0..65usize {
                let off = y * 512 + x * 4;
                padded[off] = (x as u8).wrapping_mul(3);
                padded[off + 1] = (y as u8).wrapping_mul(70);
                padded[off + 2] = 0x55;
                padded[off + 3] = 255;
            }
        }

        let raster = unpad_rgba_rows(&layout, &padded).unwrap();
        assert_eq!((raster.width, raster.height), (65, 3));
        assert_eq!(raster.rgba.len(), 65 * 3 * 4);
        assert!(!raster.rgba.contains(&0xAA));
        assert!(raster_has_non_blank_pixels(&raster));
        for y in 0..3usize {
            for x in 0..65usize {
                let off = (y * 65 + x) * 4;
                assert_eq!(
                    &raster.rgba[off..off + 4],
                    &[
                        (x as u8).wrapping_mul(3),
                        (y as u8).wrapping_mul(70),
                        0x55,
                        255
                    ]
                );
            }
        }
    }

    #[test]
    fn public_types_support_hash_eq_and_sterile_diagnostics() {
        let mut formats = HashSet::new();
        assert!(formats.insert(OffscreenFormat::Rgba8Unorm));
        assert!(formats.insert(OffscreenFormat::Rgba8UnormSrgb));
        assert_eq!(formats.len(), 2);

        let mut opts = HashSet::new();
        assert!(opts.insert(OffscreenTargetOptions::default()));
        assert!(opts.insert(OffscreenTargetOptions {
            format: OffscreenFormat::Rgba8UnormSrgb,
            ..Default::default()
        }));
        assert_eq!(opts.len(), 2);

        let mut layouts = HashSet::new();
        for (w, h) in [(1, 1), (13, 7), (64, 32)] {
            let l = compute_offscreen_layout(
                w,
                h,
                &OffscreenTargetOptions::default(),
                2048,
                MAX_READBACK_BYTES,
            )
            .unwrap();
            assert!(layouts.insert(l));
            let tex = texture_descriptor(&l, OffscreenFormat::Rgba8Unorm);
            assert_eq!(tex.format, wgpu::TextureFormat::Rgba8Unorm);
            assert_eq!(tex.size.width, w);
            assert_eq!(tex.size.height, h);
        }
        assert_eq!(layouts.len(), 3);

        let trailing_bytes = Raster {
            width: 1,
            height: 1,
            rgba: vec![0, 0, 0, 0, 99, 99],
        };
        assert!(!raster_has_non_blank_pixels(&trailing_bytes));

        let mut errors = HashSet::new();
        for err in [
            OffscreenReadbackError::InvalidConfig,
            OffscreenReadbackError::EmptyDimensions,
            OffscreenReadbackError::DimensionsTooLarge,
            OffscreenReadbackError::ReadbackTooLarge,
            OffscreenReadbackError::ShaderCompilation,
            OffscreenReadbackError::PipelineValidation,
            OffscreenReadbackError::GpuValidationError,
            OffscreenReadbackError::GpuOutOfMemory,
            OffscreenReadbackError::GpuInternalError,
            OffscreenReadbackError::DeviceLost,
            OffscreenReadbackError::TimedOut,
            OffscreenReadbackError::PollFailed,
            OffscreenReadbackError::MappingFailed,
        ] {
            assert!(errors.insert(err));
            let text = err.to_string().to_lowercase();
            for forbidden in ["/dev", "vulkan", "nvidia", "mesa", "llvmpipe", "c:\\"] {
                assert!(!text.contains(forbidden), "{text}");
            }
        }
        assert_eq!(errors.len(), 13);
    }

    #[test]
    fn padded_row_roundtrip_preserves_every_pixel_across_sizes_and_clear_channels() {
        let options = OffscreenTargetOptions::default();
        for (width, height) in [
            (1u32, 1u32),
            (2, 3),
            (7, 5),
            (13, 7),
            (31, 4),
            (64, 3),
            (65, 2),
            (127, 2),
        ] {
            let layout =
                compute_offscreen_layout(width, height, &options, 2048, MAX_READBACK_BYTES)
                    .unwrap();
            let stride = layout.padded_bytes_per_row() as usize;
            let unpadded = layout.unpadded_bytes_per_row() as usize;
            assert_eq!(stride % (wgpu::COPY_BYTES_PER_ROW_ALIGNMENT as usize), 0);
            assert!(stride >= unpadded);

            let mut padded = vec![0xDEu8; layout.staging_buffer_bytes() as usize];
            for y in 0..height as usize {
                for x in 0..width as usize {
                    let off = y * stride + x * 4;
                    padded[off] = ((x * 17 + 1) & 0x7F) as u8;
                    padded[off + 1] = ((y * 29 + 3) & 0x7F) as u8;
                    padded[off + 2] = (((x + y) * 11 + 5) & 0x7F) as u8;
                    padded[off + 3] = 255;
                }
            }

            let raster = unpad_rgba_rows(&layout, &padded).unwrap();
            assert_eq!((raster.width, raster.height), (width, height));
            assert_eq!(raster.rgba.len(), layout.raster_bytes());
            assert!(raster_has_non_blank_pixels(&raster));
            assert!(!raster.rgba.contains(&0xDE));
            for y in 0..height as usize {
                for x in 0..width as usize {
                    let off = (y * width as usize + x) * 4;
                    assert_eq!(
                        &raster.rgba[off..off + 4],
                        &[
                            ((x * 17 + 1) & 0x7F) as u8,
                            ((y * 29 + 3) & 0x7F) as u8,
                            (((x + y) * 11 + 5) & 0x7F) as u8,
                            255,
                        ]
                    );
                }
            }
        }

        for (r, g, b, a) in [
            (0.0, 0.0, 0.0, 0.0),
            (0.25, 0.5, 0.75, 1.0),
            (1.0, 1.0, 1.0, 1.0),
        ] {
            let ops = clear_color_ops(wgpu::Color { r, g, b, a });
            assert_eq!(ops.store, wgpu::StoreOp::Store);
            assert!(matches!(
                ops.load,
                wgpu::LoadOp::Clear(c) if (c.r, c.g, c.b, c.a) == (r, g, b, a)
            ));
        }
    }

    #[test]
    fn error_scope_truth_table_and_combine_precedence_are_exhaustive() {
        let oom = WgpuDiagnostic::out_of_memory();
        let val = WgpuDiagnostic::from_kind(WgpuFailureKind::Validation);
        let int = WgpuDiagnostic::from_kind(WgpuFailureKind::Internal);
        let truth_table = [
            (false, false, false, Ok(())),
            (
                false,
                false,
                true,
                Err(OffscreenReadbackError::GpuInternalError),
            ),
            (
                false,
                true,
                false,
                Err(OffscreenReadbackError::GpuValidationError),
            ),
            (
                false,
                true,
                true,
                Err(OffscreenReadbackError::GpuValidationError),
            ),
            (
                true,
                false,
                false,
                Err(OffscreenReadbackError::GpuOutOfMemory),
            ),
            (
                true,
                false,
                true,
                Err(OffscreenReadbackError::GpuOutOfMemory),
            ),
            (
                true,
                true,
                false,
                Err(OffscreenReadbackError::GpuOutOfMemory),
            ),
            (
                true,
                true,
                true,
                Err(OffscreenReadbackError::GpuOutOfMemory),
            ),
        ];
        for (has_oom, has_val, has_int, expected) in truth_table {
            assert_eq!(
                map_scope_diagnostics(
                    has_oom.then_some(&oom),
                    has_val.then_some(&val),
                    has_int.then_some(&int),
                ),
                expected
            );
        }

        // Device-lost upgrade and diagnostic fallback helpers.
        let populated = ensure_device_lost_diagnostic(
            WgpuCapturedDiagnostics::default(),
            Some(WgpuDeviceLostReason::Destroyed),
        );
        assert_eq!(populated.items.len(), 1);
        assert_eq!(populated.items[0].kind, WgpuFailureKind::DeviceLost);
        assert_eq!(
            populated.items[0].reason,
            Some(WgpuDeviceLostReason::Destroyed)
        );
        // Existing DeviceLost diagnostic is not duplicated.
        let deduped =
            ensure_device_lost_diagnostic(populated.clone(), Some(WgpuDeviceLostReason::Unknown));
        assert_eq!(deduped.items.len(), 1);

        let (res_ok, diags_ok) = crate::wgpu_error::capture_wgpu_diagnostics(|| {
            upgrade_readback_if_device_lost(Ok(7u8), false, None, false)
        });
        assert_eq!(res_ok, Ok(7u8));
        assert!(diags_ok.is_empty());

        let (res_lost, diags_lost) = crate::wgpu_error::capture_wgpu_diagnostics(|| {
            upgrade_readback_if_device_lost(
                Err::<u8, _>(OffscreenReadbackError::MappingFailed),
                true,
                Some(WgpuDeviceLostReason::Destroyed),
                false,
            )
        });
        assert_eq!(res_lost, Err(OffscreenReadbackError::DeviceLost));
        assert_eq!(diags_lost.items.len(), 1);
        assert_eq!(diags_lost.items[0].kind, WgpuFailureKind::DeviceLost);

        let (res_lost_existing, diags_lost_existing) =
            crate::wgpu_error::capture_wgpu_diagnostics(|| {
                upgrade_readback_if_device_lost(Ok(9u8), true, None, true)
            });
        assert_eq!(res_lost_existing, Err(OffscreenReadbackError::DeviceLost));
        assert!(diags_lost_existing.is_empty());

        let work_errors = [
            OffscreenReadbackError::TimedOut,
            OffscreenReadbackError::PollFailed,
            OffscreenReadbackError::MappingFailed,
            OffscreenReadbackError::InvalidConfig,
        ];
        let scope_errors = [
            OffscreenReadbackError::ShaderCompilation,
            OffscreenReadbackError::PipelineValidation,
            OffscreenReadbackError::DeviceLost,
            OffscreenReadbackError::GpuOutOfMemory,
            OffscreenReadbackError::GpuValidationError,
            OffscreenReadbackError::GpuInternalError,
        ];
        for work_err in work_errors {
            assert_eq!(
                combine_scope_result(Err::<(), _>(work_err), Ok(())),
                Err(work_err)
            );
            for scope_err in scope_errors {
                assert_eq!(combine_scope_result(Ok(()), Err(scope_err)), Err(scope_err));
                assert_eq!(
                    combine_scope_result(Err::<(), _>(work_err), Err(scope_err)),
                    Err(scope_err)
                );
            }
        }
    }

    #[test]
    fn alignment_and_option_boundary_matrix_rejects_every_out_of_range_edge() {
        for alignment in [1u32, 2, 4, 16, 64, 256, 512] {
            assert_eq!(align_up_u32(0, alignment), Some(0));
            assert_eq!(align_up_u32(alignment, alignment), Some(alignment));
            assert_eq!(align_up_u32(alignment + 1, alignment), Some(alignment * 2));
            if alignment > 1 {
                assert_eq!(align_up_u32(alignment - 1, alignment), Some(alignment));
                assert_eq!(align_up_u32(u32::MAX, alignment), None);
            }
        }

        let min_bytes = u64::from(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let valid_dims = [
            1u32,
            64,
            DEFAULT_MAX_OFFSCREEN_DIMENSION,
            MAX_OFFSCREEN_DIMENSION,
        ];
        let valid_caps = [
            min_bytes,
            min_bytes + 1,
            DEFAULT_MAX_READBACK_BYTES,
            MAX_READBACK_BYTES,
        ];
        for dim in valid_dims {
            for cap in valid_caps {
                let opts = OffscreenTargetOptions {
                    format: OffscreenFormat::Rgba8Unorm,
                    max_dimension: dim,
                    max_readback_bytes: cap,
                };
                assert_eq!(opts.validate(), Ok(()));
                let copied = opts;
                assert_eq!(copied, opts);
                let dbg = format!("{opts:?}");
                assert!(dbg.contains("OffscreenTargetOptions"));
            }
        }

        let invalid_pairs = [
            (0u32, min_bytes),
            (MAX_OFFSCREEN_DIMENSION + 1, min_bytes),
            (u32::MAX, MAX_READBACK_BYTES),
            (1, 0),
            (1, min_bytes - 1),
            (1, MAX_READBACK_BYTES + 1),
            (MAX_OFFSCREEN_DIMENSION, u64::MAX),
        ];
        for (dim, cap) in invalid_pairs {
            let opts = OffscreenTargetOptions {
                format: OffscreenFormat::Rgba8UnormSrgb,
                max_dimension: dim,
                max_readback_bytes: cap,
            };
            assert_eq!(opts.validate(), Err(OffscreenReadbackError::InvalidConfig));
            assert_eq!(
                compute_offscreen_layout(1, 1, &opts, MAX_OFFSCREEN_DIMENSION, MAX_READBACK_BYTES),
                Err(OffscreenReadbackError::InvalidConfig)
            );
        }
    }
}
