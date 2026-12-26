//! Headless WGPU viewport composition bridge for [`blitz_dom::Widget`].
//!
//! Connects [`HeadlessWgpuContext`] and [`OffscreenRenderTarget`] to [`anyrender::Scene`] image
//! drawing so custom widgets render bounded RGBA8 frames directly into headless screenshots and
//! CSS stacking contexts without requiring a display server or adding `wgpu` to `blitz-dom` or
//! `blitz-paint`.
//!
//! All configuration is programmatic through [`WgpuViewportOptions`]; zero process environment
//! variables are read, zero stderr diagnostics are emitted, and all `Debug` formatting is
//! host-sterile.

use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyrender::PaintScene as _;
use blitz_dom::node::ComputedStyles;
use blitz_dom::{Clock as _, VirtualClock, VirtualNodeDeclaration, Widget};
use blitz_traits::events::UiEvent;
use wgpu::{CommandEncoder, Device, Queue, TextureView};

use crate::headless_wgpu::{AdapterClass, AdapterSummary, BackendKind, HeadlessWgpuContext};
use crate::offscreen_wgpu::{
    BYTES_PER_PIXEL, MAX_OFFSCREEN_DIMENSION, MAX_READBACK_BYTES, OffscreenFormat,
    OffscreenReadbackError, OffscreenRenderTarget, OffscreenTargetOptions,
    compute_offscreen_layout, raster_has_non_blank_pixels,
};
use crate::screenshot::Raster;
use crate::wgpu_error::{
    WgpuDiagnostic, WgpuFailureKind, current_wgpu_diagnostic_total, record_paint_wgpu_error,
    record_wgpu_diagnostic,
};
use crate::wgpu_interaction::ViewportInteraction;
#[cfg(test)]
use crate::wgpu_metadata::should_reallocate_target;
use crate::wgpu_metadata::{
    RenderPassStats, TargetCache, WgpuViewportMetadata, impl_wgpu_source_delegates,
    is_inspecting_viewport, record_viewport_metadata, target_spec,
};

/// Alpha interpretation for RGBA8 frames composited by [`WgpuViewportWidget`] and
/// [`raster_to_scene`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ViewportAlphaMode {
    /// Straight (unpremultiplied) RGBA8 channels (`peniko::ImageAlphaType::Alpha`).
    #[default]
    Straight,
    /// Premultiplied RGBA8 channels (`peniko::ImageAlphaType::AlphaPremultiplied`).
    Premultiplied,
}

impl ViewportAlphaMode {
    /// Converts this alpha mode into the corresponding [`peniko::ImageAlphaType`].
    pub const fn to_image_alpha_type(self) -> peniko::ImageAlphaType {
        match self {
            Self::Straight => peniko::ImageAlphaType::Alpha,
            Self::Premultiplied => peniko::ImageAlphaType::AlphaPremultiplied,
        }
    }

    /// Returns the stable kebab-case identifier for this alpha mode.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Straight => "straight",
            Self::Premultiplied => "premultiplied",
        }
    }
}

impl fmt::Display for ViewportAlphaMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Sampling filter applied when compositing a viewport frame into an [`anyrender::Scene`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ViewportSampling {
    /// Nearest-neighbor sampling (`peniko::ImageQuality::Low`), preserving exact pixels at 1:1.
    #[default]
    Nearest,
    /// Bilinear sampling (`peniko::ImageQuality::Medium`) for scaled or rotated viewports.
    Linear,
}

impl ViewportSampling {
    /// Converts this sampling filter into the corresponding [`peniko::ImageQuality`].
    pub const fn to_image_quality(self) -> peniko::ImageQuality {
        match self {
            Self::Nearest => peniko::ImageQuality::Low,
            Self::Linear => peniko::ImageQuality::Medium,
        }
    }

    /// Returns the stable kebab-case identifier for this sampling filter.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Nearest => "nearest",
            Self::Linear => "linear",
        }
    }
}

impl fmt::Display for ViewportSampling {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Programmatic configuration for [`WgpuViewportWidget`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct WgpuViewportOptions {
    /// Offscreen RGBA8 render-target format and dimension/byte bounds.
    pub target: OffscreenTargetOptions,
    /// Alpha interpretation for produced RGBA8 frames.
    pub alpha_mode: ViewportAlphaMode,
    /// Sampling quality used when drawing the frame into the widget scene.
    pub sampling: ViewportSampling,
}

impl WgpuViewportOptions {
    /// Validates the embedded [`OffscreenTargetOptions`].
    pub fn validate(&self) -> Result<(), OffscreenReadbackError> {
        self.target.validate()
    }
}

/// Host-sterile snapshot of the most recent [`WgpuViewportWidget`] paint lifecycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ViewportPaintState {
    /// Number of frames successfully composited into an [`anyrender::Scene`].
    pub painted_frames: u64,
    /// Physical content-box `(width, height)` requested on the most recent paint attempt.
    pub last_size: Option<(u32, u32)>,
    /// `(width, height)` of the [`Raster`] produced on the most recent successful paint.
    pub last_raster_size: Option<(u32, u32)>,
    /// Most recent host-sterile error recorded during paint, cleared on the next successful paint.
    pub last_error: Option<OffscreenReadbackError>,
    /// Closed fatal [`WgpuFailureKind`] of `last_error`, or `None` for soft bounds or success.
    pub last_failure_kind: Option<WgpuFailureKind>,
    /// Cumulative number of offscreen render-target allocations reported by the frame source.
    pub target_allocations: u64,
    /// Truthful non-blank check result of the most recent successful paint, if any.
    pub last_non_blank: Option<bool>,
    /// Render-pass and draw-call counts reported by the source on the most recent successful paint.
    pub last_pass_stats: RenderPassStats,
}

/// Cloneable, poison-safe handle for inspecting [`ViewportPaintState`] outside the widget tree.
#[derive(Clone)]
pub struct ViewportStateHandle {
    inner: Arc<Mutex<ViewportPaintState>>,
}

impl ViewportStateHandle {
    fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(ViewportPaintState::default())),
        }
    }

    /// Returns the latest [`ViewportPaintState`] snapshot.
    pub fn get(&self) -> ViewportPaintState {
        read_state_lock(&self.inner)
    }

    fn update(&self, state: ViewportPaintState) {
        write_state_lock(&self.inner, state);
    }
}

impl fmt::Debug for ViewportStateHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ViewportStateHandle")
            .field("state", &self.get())
            .finish()
    }
}

fn read_state_lock(lock: &Mutex<ViewportPaintState>) -> ViewportPaintState {
    match lock.lock() {
        Ok(guard) => *guard,
        Err(poisoned) => *poisoned.into_inner(),
    }
}

fn write_state_lock(lock: &Mutex<ViewportPaintState>, state: ViewportPaintState) {
    match lock.lock() {
        Ok(mut guard) => *guard = state,
        Err(poisoned) => *poisoned.into_inner() = state,
    }
}

fn validate_raster_bytes(raster: &Raster) -> Result<(), OffscreenReadbackError> {
    if raster.width == 0 || raster.height == 0 {
        return Err(OffscreenReadbackError::EmptyDimensions);
    }
    let pixel_count = u64::from(raster.width) * u64::from(raster.height);
    let required_len = match pixel_count
        .checked_mul(u64::from(BYTES_PER_PIXEL))
        .and_then(|bytes| usize::try_from(bytes).ok())
    {
        Some(len) => len,
        None => return Err(OffscreenReadbackError::MappingFailed),
    };
    if raster.rgba.len() != required_len {
        return Err(OffscreenReadbackError::MappingFailed);
    }
    Ok(())
}

fn compute_viewport_transform(
    raster_width: u32,
    raster_height: u32,
    target_width: u32,
    target_height: u32,
) -> peniko::kurbo::Affine {
    if raster_width == target_width && raster_height == target_height {
        return peniko::kurbo::Affine::IDENTITY;
    }
    let sx = f64::from(target_width) / f64::from(raster_width);
    let sy = f64::from(target_height) / f64::from(raster_height);
    peniko::kurbo::Affine::scale_non_uniform(sx, sy)
}

const fn default_adapter_summary() -> AdapterSummary {
    AdapterSummary {
        class: AdapterClass::Software,
        backend: BackendKind::Other,
    }
}

fn validate_paint_inputs(
    options: &WgpuViewportOptions,
    width: u32,
    height: u32,
    scale: f64,
) -> Result<(), OffscreenReadbackError> {
    options.validate()?;
    if !scale.is_finite() || scale <= 0.0 {
        return Err(OffscreenReadbackError::InvalidConfig);
    }
    let _layout = compute_offscreen_layout(
        width,
        height,
        &options.target,
        MAX_OFFSCREEN_DIMENSION,
        MAX_READBACK_BYTES,
    )?;
    Ok(())
}

/// Converts a tightly packed RGBA8 [`Raster`] into an [`anyrender::Scene`] drawing the image
/// into a `(target_width, target_height)` box with [`peniko::Extend::Pad`] edge clamping.
pub fn raster_to_scene(
    raster: Raster,
    target_width: u32,
    target_height: u32,
    alpha_mode: ViewportAlphaMode,
    sampling: ViewportSampling,
) -> Result<anyrender::Scene, OffscreenReadbackError> {
    if target_width == 0 || target_height == 0 {
        return Err(OffscreenReadbackError::EmptyDimensions);
    }
    validate_raster_bytes(&raster)?;
    let transform =
        compute_viewport_transform(raster.width, raster.height, target_width, target_height);
    let brush = peniko::ImageBrush {
        image: peniko::ImageData {
            data: peniko::Blob::from(raster.rgba),
            format: peniko::ImageFormat::Rgba8,
            alpha_type: alpha_mode.to_image_alpha_type(),
            width: raster.width,
            height: raster.height,
        },
        sampler: peniko::ImageSampler {
            x_extend: peniko::Extend::Pad,
            y_extend: peniko::Extend::Pad,
            quality: sampling.to_image_quality(),
            alpha: 1.0,
        },
    };
    let mut scene = anyrender::Scene::new();
    scene.draw_image(brush.as_ref(), transform);
    Ok(scene)
}

/// Frame producer driving a [`WgpuViewportWidget`].
pub trait ViewportFrameSource {
    /// Produces a tightly packed RGBA8 [`Raster`] for the requested physical content-box size and
    /// device scale factor.
    fn render_frame(
        &mut self,
        width: u32,
        height: u32,
        scale: f64,
        options: &WgpuViewportOptions,
    ) -> Result<Raster, OffscreenReadbackError>;

    /// Cumulative number of offscreen render-target allocations performed by this source.
    fn target_allocations(&self) -> u64 {
        0
    }

    /// Releases any cached render targets or surface resources owned by this source.
    fn release_resources(&mut self) {}

    /// Closed adapter classification for this frame source.
    fn adapter_summary(&self) -> AdapterSummary {
        default_adapter_summary()
    }

    /// Render-pass and draw-call counts recorded for the most recent rendered frame.
    fn last_pass_stats(&self) -> RenderPassStats {
        RenderPassStats::default()
    }

    /// Virtual nodes declared by this frame source inside the viewport's content box.
    fn virtual_nodes(&self) -> Vec<VirtualNodeDeclaration> {
        Vec::new()
    }

    /// Handles an input event routed to the [`WgpuViewportWidget`].
    fn handle_event(&mut self, event: &UiEvent) {
        let _ = event;
    }

    /// Observes a DOM attribute mutation on the viewport `<object>` element.
    fn attribute_changed(&mut self, name: &str, old_value: Option<&str>, new_value: Option<&str>) {
        let _ = (name, old_value, new_value);
    }

    /// Reports whether this frame source currently needs continuous redraws.
    fn requires_redraw(&self) -> bool {
        false
    }
}

pub(crate) fn format_wgpu_source_debug(
    f: &mut fmt::Formatter<'_>,
    cached: Option<(u32, u32, OffscreenFormat)>,
    allocations: u64,
) -> fmt::Result {
    let mut dbg = f.debug_struct("OffscreenWgpuSource");
    match cached {
        Some((width, height, format)) => {
            dbg.field("cached_width", &width)
                .field("cached_height", &height)
                .field("cached_format", &format);
        }
        None => {
            dbg.field("cached_target", &Option::<()>::None);
        }
    }
    dbg.field("allocations", &allocations).finish()
}

/// Live headless WGPU [`ViewportFrameSource`] backed by a reusable [`OffscreenRenderTarget`].
///
/// Reuses its cached offscreen target across same-size, same-format frames and reallocates only
/// when the requested physical dimensions or [`OffscreenFormat`] change.
pub struct OffscreenWgpuSource<F> {
    ctx: Arc<HeadlessWgpuContext>,
    render: F,
    cache: TargetCache<OffscreenRenderTarget>,
}

impl<F> OffscreenWgpuSource<F>
where
    F: FnMut(&Device, &Queue, &mut CommandEncoder, &TextureView, u32, u32, f64),
{
    /// Creates a new offscreen WGPU frame source bound to `ctx` and recording commands via
    /// `render`.
    pub fn new(ctx: Arc<HeadlessWgpuContext>, render: F) -> Self {
        Self {
            ctx,
            render,
            cache: TargetCache::new(),
        }
    }
}

impl<F> fmt::Debug for OffscreenWgpuSource<F> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.cache.fmt_debug(f, target_spec)
    }
}

impl<F> ViewportFrameSource for OffscreenWgpuSource<F>
where
    F: FnMut(&Device, &Queue, &mut CommandEncoder, &TextureView, u32, u32, f64),
{
    fn render_frame(
        &mut self,
        w: u32,
        h: u32,
        s: f64,
        o: &WgpuViewportOptions,
    ) -> Result<Raster, OffscreenReadbackError> {
        let (ctx, render) = (&self.ctx, &mut self.render);
        self.cache.render(
            w,
            h,
            o.target.format,
            target_spec,
            || OffscreenRenderTarget::new(ctx, w, h, o.target),
            |t| t.render_and_readback(ctx, |d, q, e, v| render(d, q, e, v, w, h, s)),
        )
    }

    impl_wgpu_source_delegates!();
}

/// Deterministic GPU-less [`ViewportFrameSource`] wrapping a closure that returns a [`Raster`].
pub struct RasterViewportSource<F> {
    render: F,
    adapter_summary: AdapterSummary,
    pass_stats: RenderPassStats,
}

impl<F> RasterViewportSource<F>
where
    F: FnMut(u32, u32, f64, &WgpuViewportOptions) -> Result<Raster, OffscreenReadbackError>,
{
    /// Creates a deterministic frame source backed by `render`.
    pub fn new(render: F) -> Self {
        Self {
            render,
            adapter_summary: default_adapter_summary(),
            pass_stats: RenderPassStats::default(),
        }
    }

    /// Overrides the closed [`AdapterSummary`] reported during read-only inspection.
    pub fn with_adapter_summary(mut self, summary: AdapterSummary) -> Self {
        self.adapter_summary = summary;
        self
    }

    /// Overrides the [`RenderPassStats`] reported during read-only inspection.
    pub fn with_pass_stats(mut self, stats: RenderPassStats) -> Self {
        self.pass_stats = stats;
        self
    }
}

impl<F> fmt::Debug for RasterViewportSource<F> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RasterViewportSource")
            .finish_non_exhaustive()
    }
}

impl<F> ViewportFrameSource for RasterViewportSource<F>
where
    F: FnMut(u32, u32, f64, &WgpuViewportOptions) -> Result<Raster, OffscreenReadbackError>,
{
    fn render_frame(
        &mut self,
        width: u32,
        height: u32,
        scale: f64,
        options: &WgpuViewportOptions,
    ) -> Result<Raster, OffscreenReadbackError> {
        (self.render)(width, height, scale, options)
    }

    fn adapter_summary(&self) -> AdapterSummary {
        self.adapter_summary
    }

    fn last_pass_stats(&self) -> RenderPassStats {
        self.pass_stats
    }
}

type RasterResult = Result<Raster, OffscreenReadbackError>;

/// Deterministic GPU-less [`ViewportFrameSource`] reading virtual time from a shared
/// [`VirtualClock`] without advancing it.
pub struct ClockedRasterViewportSource<F> {
    clock: VirtualClock,
    render: F,
    adapter_summary: AdapterSummary,
    pass_stats: RenderPassStats,
}

impl<F> ClockedRasterViewportSource<F> {
    /// Creates a deterministic time-driven frame source reading `clock` without mutating it.
    pub fn new(clock: VirtualClock, render: F) -> Self {
        Self {
            clock,
            render,
            adapter_summary: default_adapter_summary(),
            pass_stats: RenderPassStats::default(),
        }
    }

    /// Overrides the closed [`AdapterSummary`] reported during read-only inspection.
    pub fn with_adapter_summary(mut self, summary: AdapterSummary) -> Self {
        self.adapter_summary = summary;
        self
    }

    /// Overrides the [`RenderPassStats`] reported during read-only inspection.
    pub fn with_pass_stats(mut self, stats: RenderPassStats) -> Self {
        self.pass_stats = stats;
        self
    }
}

impl<F> fmt::Debug for ClockedRasterViewportSource<F> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ClockedRasterViewportSource")
            .field("clock_ms", &self.clock.now().as_millis())
            .finish_non_exhaustive()
    }
}

impl<F> ViewportFrameSource for ClockedRasterViewportSource<F>
where
    F: FnMut(Duration, u32, u32, f64, &WgpuViewportOptions) -> RasterResult,
{
    fn render_frame(
        &mut self,
        width: u32,
        height: u32,
        scale: f64,
        options: &WgpuViewportOptions,
    ) -> RasterResult {
        (self.render)(self.clock.now(), width, height, scale, options)
    }

    fn adapter_summary(&self) -> AdapterSummary {
        self.adapter_summary
    }

    fn last_pass_stats(&self) -> RenderPassStats {
        self.pass_stats
    }
}

/// Custom [`blitz_dom::Widget`] that composites bounded RGBA8 viewport frames into
/// [`anyrender::Scene`] at the element's physical content box.
pub struct WgpuViewportWidget<S: ViewportFrameSource> {
    source: S,
    options: WgpuViewportOptions,
    state: ViewportStateHandle,
    interaction: Option<Box<dyn ViewportInteraction>>,
}

impl<S: ViewportFrameSource> WgpuViewportWidget<S> {
    /// Wraps `source` with `options` into a [`blitz_dom::Widget`].
    pub fn new(source: S, options: WgpuViewportOptions) -> Self {
        Self {
            source,
            options,
            state: ViewportStateHandle::new(),
            interaction: None,
        }
    }

    /// Attaches a composable [`ViewportInteraction`] handler to this viewport widget.
    pub fn with_interaction<I: ViewportInteraction + 'static>(mut self, interaction: I) -> Self {
        self.interaction = Some(Box::new(interaction));
        self
    }

    /// Returns the latest [`ViewportPaintState`] snapshot.
    pub fn state(&self) -> ViewportPaintState {
        self.state.get()
    }

    /// Returns a cloneable handle for reading [`ViewportPaintState`] after the widget is mounted.
    pub fn state_handle(&self) -> ViewportStateHandle {
        self.state.clone()
    }

    /// Returns the configured [`WgpuViewportOptions`].
    pub fn options(&self) -> WgpuViewportOptions {
        self.options
    }

    fn paint_frame(
        &mut self,
        width: u32,
        height: u32,
        scale: f64,
    ) -> Result<(anyrender::Scene, (u32, u32), bool), OffscreenReadbackError> {
        validate_paint_inputs(&self.options, width, height, scale)?;
        let raster = self
            .source
            .render_frame(width, height, scale, &self.options)?;
        let raster_size = (raster.width, raster.height);
        let non_blank = raster_has_non_blank_pixels(&raster);
        let scene = raster_to_scene(
            raster,
            width,
            height,
            self.options.alpha_mode,
            self.options.sampling,
        )?;
        Ok((scene, raster_size, non_blank))
    }

    fn paint_inspect(&mut self, width: u32, height: u32, scale: f64) -> anyrender::Scene {
        let frames = self.state.get().painted_frames;
        let before_diags = current_wgpu_diagnostic_total();
        match self.paint_frame(width, height, scale) {
            Ok((scene, (rw, rh), non_blank)) => {
                record_viewport_metadata(WgpuViewportMetadata::from_frame(
                    self.source.adapter_summary(),
                    self.options.target.format,
                    rw,
                    rh,
                    frames,
                    self.source.last_pass_stats(),
                    non_blank,
                ));
                scene
            }
            Err(err) => {
                if let Some(kind) = err.failure_kind() {
                    report_fatal_paint_error(kind, before_diags);
                } else {
                    record_viewport_metadata(WgpuViewportMetadata::soft_error(
                        self.source.adapter_summary(),
                        self.options.target.format,
                        frames,
                    ));
                }
                anyrender::Scene::new()
            }
        }
    }

    fn paint_commit(&mut self, width: u32, height: u32, scale: f64) -> anyrender::Scene {
        let mut next = self.state.get();
        next.last_size = Some((width, height));
        let before_diags = current_wgpu_diagnostic_total();
        match self.paint_frame(width, height, scale) {
            Ok((scene, raster_size, non_blank)) => {
                next.painted_frames = next.painted_frames.saturating_add(1);
                next.last_raster_size = Some(raster_size);
                next.last_error = None;
                next.last_failure_kind = None;
                next.target_allocations = self.source.target_allocations();
                next.last_non_blank = Some(non_blank);
                next.last_pass_stats = self.source.last_pass_stats();
                self.state.update(next);
                scene
            }
            Err(err) => {
                let failure_kind = err.failure_kind();
                next.last_error = Some(err);
                next.last_failure_kind = failure_kind;
                next.target_allocations = self.source.target_allocations();
                self.state.update(next);
                if let Some(kind) = failure_kind {
                    report_fatal_paint_error(kind, before_diags);
                }
                anyrender::Scene::new()
            }
        }
    }
}

fn report_fatal_paint_error(kind: WgpuFailureKind, before_diags: u64) {
    record_paint_wgpu_error(kind);
    if current_wgpu_diagnostic_total() == before_diags {
        record_wgpu_diagnostic(WgpuDiagnostic::from_kind(kind));
    }
}

impl<F> WgpuViewportWidget<OffscreenWgpuSource<F>>
where
    F: FnMut(&Device, &Queue, &mut CommandEncoder, &TextureView, u32, u32, f64),
{
    /// Constructs a [`WgpuViewportWidget`] driven by a live [`HeadlessWgpuContext`] and cached
    /// [`OffscreenRenderTarget`].
    pub fn from_wgpu(ctx: Arc<HeadlessWgpuContext>, opts: WgpuViewportOptions, render: F) -> Self {
        Self::new(OffscreenWgpuSource::new(ctx, render), opts)
    }
}

impl<F> WgpuViewportWidget<RasterViewportSource<F>>
where
    F: FnMut(u32, u32, f64, &WgpuViewportOptions) -> Result<Raster, OffscreenReadbackError>,
{
    /// Constructs a GPU-less [`WgpuViewportWidget`] driven by a deterministic raster closure.
    pub fn from_raster_fn(options: WgpuViewportOptions, render: F) -> Self {
        Self::new(RasterViewportSource::new(render), options)
    }
}

impl<F> WgpuViewportWidget<ClockedRasterViewportSource<F>>
where
    F: FnMut(Duration, u32, u32, f64, &WgpuViewportOptions) -> RasterResult,
{
    /// Constructs a GPU-less [`WgpuViewportWidget`] receiving [`VirtualClock::now`] without advancing `clock`.
    pub fn from_clocked_raster_fn(
        clock: VirtualClock,
        options: WgpuViewportOptions,
        render: F,
    ) -> Self {
        Self::new(ClockedRasterViewportSource::new(clock, render), options)
    }
}

impl<S: ViewportFrameSource> fmt::Debug for WgpuViewportWidget<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WgpuViewportWidget")
            .field("options", &self.options)
            .field("state", &self.state())
            .field("has_interaction", &self.interaction.is_some())
            .finish()
    }
}

impl<S: ViewportFrameSource> Widget for WgpuViewportWidget<S> {
    fn attribute_changed(&mut self, name: &str, old_value: Option<&str>, new_value: Option<&str>) {
        self.source.attribute_changed(name, old_value, new_value);
        if let Some(interaction) = self.interaction.as_mut() {
            interaction.attribute_changed(name, old_value, new_value);
        }
    }

    fn destroy_surfaces(&mut self) {
        self.source.release_resources();
    }

    fn requires_redraw(&self) -> bool {
        self.source.requires_redraw()
            || self
                .interaction
                .as_ref()
                .is_some_and(|interaction| interaction.requires_redraw())
    }

    fn handle_event(&mut self, event: &UiEvent) {
        self.source.handle_event(event);
        if let Some(interaction) = self.interaction.as_mut() {
            interaction.handle_event(event);
        }
    }

    fn paint(
        &mut self,
        _render_ctx: &mut dyn anyrender::RenderContext,
        _styles: &ComputedStyles,
        width: u32,
        height: u32,
        scale: f64,
    ) -> anyrender::Scene {
        if is_inspecting_viewport() {
            self.paint_inspect(width, height, scale)
        } else {
            self.paint_commit(width, height, scale)
        }
    }

    fn virtual_nodes(&self) -> Vec<VirtualNodeDeclaration> {
        let mut nodes = self.source.virtual_nodes();
        if let Some(interaction) = self.interaction.as_ref() {
            nodes.extend(interaction.virtual_nodes());
        }
        nodes
    }
}

#[cfg(test)]
#[path = "wgpu_viewport_tests.rs"]
mod tests;
