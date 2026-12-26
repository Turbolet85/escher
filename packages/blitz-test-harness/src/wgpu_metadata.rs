//! Host-sterile WGPU viewport metadata, render-pass/draw-call tracking, and unwind-safe
//! thread-local read-only inspection scopes.
//!
//! All metadata fields are closed enums, numeric counters, or booleans: zero host GPU names,
//! vendor/device IDs, PCI bus IDs, driver strings, host paths, or pixel bytes are stored or
//! formatted. Zero `tracing`, `style`, or process environment reads occur anywhere in this module.

use std::cell::RefCell;
use std::fmt;
use std::ops::Range;
use std::sync::Arc;

use wgpu::{
    BindGroup, Buffer, BufferAddress, BufferSlice, CommandEncoder, Device, DynamicOffset,
    IndexFormat, Queue, RenderPass, RenderPassDescriptor, RenderPipeline, TextureView,
};

use crate::headless_wgpu::{AdapterClass, AdapterSummary, BackendKind, HeadlessWgpuContext};
use crate::offscreen_wgpu::{OffscreenFormat, OffscreenReadbackError, OffscreenRenderTarget};
use crate::screenshot::Raster;
use crate::wgpu_viewport::{
    ViewportFrameSource, WgpuViewportOptions, WgpuViewportWidget, format_wgpu_source_debug,
};

/// Cumulative render-pass and draw-call counts recorded while encoding a single WGPU frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub struct RenderPassStats {
    /// Number of render passes begun during the frame.
    pub passes: u64,
    /// Number of draw calls issued across all render passes during the frame.
    pub draws: u64,
}

impl RenderPassStats {
    /// Creates a [`RenderPassStats`] with explicit pass and draw counts.
    pub const fn new(passes: u64, draws: u64) -> Self {
        Self { passes, draws }
    }

    /// Increments the recorded render-pass count with saturating arithmetic.
    pub fn record_pass(&mut self) {
        self.passes = self.passes.saturating_add(1);
    }

    /// Increments the recorded draw-call count with saturating arithmetic.
    pub fn record_draw(&mut self) {
        self.draws = self.draws.saturating_add(1);
    }

    /// Accumulates `other` into `self` using saturating arithmetic.
    pub fn merge(&mut self, other: Self) {
        self.passes = self.passes.saturating_add(other.passes);
        self.draws = self.draws.saturating_add(other.draws);
    }
}

/// Host-sterile metadata snapshot of a [`WgpuViewportWidget`](crate::WgpuViewportWidget) frame.
///
/// Every field is a closed enum, dimension, counter, or boolean; no adapter name, vendor/device
/// ID, PCI bus ID, driver version string, host path, or pixel byte is carried or formatted.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct WgpuViewportMetadata {
    /// Closed device class of the adapter driving the viewport.
    pub adapter: AdapterClass,
    /// Closed graphics backend driving the viewport.
    pub backend: BackendKind,
    /// Closed offscreen RGBA8 pixel format configured for the viewport.
    pub format: OffscreenFormat,
    /// Physical surface width in device pixels (`0` on a soft bounds error).
    pub width: u32,
    /// Physical surface height in device pixels (`0` on a soft bounds error).
    pub height: u32,
    /// Cumulative painted frames recorded by the viewport prior to read-only inspection.
    pub frames: u64,
    /// Render passes recorded for the inspected frame.
    pub passes: u64,
    /// Draw calls recorded across render passes for the inspected frame.
    pub draws: u64,
    /// Whether the inspected frame contains at least one non-zero RGBA pixel.
    pub non_blank: bool,
}

impl WgpuViewportMetadata {
    /// Constructs metadata for a successfully inspected viewport frame.
    pub const fn from_frame(
        summary: AdapterSummary,
        format: OffscreenFormat,
        width: u32,
        height: u32,
        frames: u64,
        stats: RenderPassStats,
        non_blank: bool,
    ) -> Self {
        Self {
            adapter: summary.class,
            backend: summary.backend,
            format,
            width,
            height,
            frames,
            passes: stats.passes,
            draws: stats.draws,
            non_blank,
        }
    }

    /// Constructs zeroed metadata when read-only inspection meets a soft layout/config bounds
    /// error (`width = 0`, `height = 0`, `passes = 0`, `draws = 0`, `non_blank = false`).
    pub const fn soft_error(summary: AdapterSummary, format: OffscreenFormat, frames: u64) -> Self {
        Self {
            adapter: summary.class,
            backend: summary.backend,
            format,
            width: 0,
            height: 0,
            frames,
            passes: 0,
            draws: 0,
            non_blank: false,
        }
    }

    /// Returns `true` when every metadata field except [`Self::adapter`] matches `other`.
    ///
    /// Used by opt-in cross-adapter replay to allow differing adapter classes while rejecting any
    /// backend, format, dimension, frame, render-pass, draw-call, or non-blank divergence.
    pub const fn matches_cross_adapter(&self, other: &Self) -> bool {
        same_backend(self.backend, other.backend)
            && same_format(self.format, other.format)
            && self.width == other.width
            && self.height == other.height
            && self.frames == other.frames
            && self.passes == other.passes
            && self.draws == other.draws
            && self.non_blank == other.non_blank
    }
}

const fn same_backend(lhs: BackendKind, rhs: BackendKind) -> bool {
    matches!(
        (lhs, rhs),
        (BackendKind::Vulkan, BackendKind::Vulkan)
            | (BackendKind::Metal, BackendKind::Metal)
            | (BackendKind::Dx12, BackendKind::Dx12)
            | (BackendKind::Gl, BackendKind::Gl)
            | (BackendKind::BrowserWebGpu, BackendKind::BrowserWebGpu)
            | (BackendKind::Noop, BackendKind::Noop)
            | (BackendKind::Other, BackendKind::Other)
    )
}

const fn same_format(lhs: OffscreenFormat, rhs: OffscreenFormat) -> bool {
    matches!(
        (lhs, rhs),
        (OffscreenFormat::Rgba8Unorm, OffscreenFormat::Rgba8Unorm)
            | (
                OffscreenFormat::Rgba8UnormSrgb,
                OffscreenFormat::Rgba8UnormSrgb
            )
    )
}

impl fmt::Debug for WgpuViewportMetadata {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WgpuViewportMetadata")
            .field("adapter", &self.adapter)
            .field("backend", &self.backend)
            .field("format", &self.format)
            .field("width", &self.width)
            .field("height", &self.height)
            .field("frames", &self.frames)
            .field("passes", &self.passes)
            .field("draws", &self.draws)
            .field("non_blank", &self.non_blank)
            .finish()
    }
}

thread_local! {
    static VIEWPORT_INSPECTION: RefCell<Vec<Option<WgpuViewportMetadata>>> =
        const { RefCell::new(Vec::new()) };
}

struct ViewportInspectionGuard {
    depth: usize,
}

impl ViewportInspectionGuard {
    fn push() -> Self {
        let depth = VIEWPORT_INSPECTION.with(|stack| {
            let mut stack = stack.borrow_mut();
            stack.push(None);
            stack.len()
        });
        Self { depth }
    }

    fn finish(self) -> Option<WgpuViewportMetadata> {
        let recorded = VIEWPORT_INSPECTION.with(|stack| {
            let mut stack = stack.borrow_mut();
            stack.truncate(self.depth);
            stack.pop().flatten()
        });
        std::mem::forget(self);
        recorded
    }
}

impl Drop for ViewportInspectionGuard {
    fn drop(&mut self) {
        let _ = VIEWPORT_INSPECTION.try_with(|stack| {
            if let Ok(mut stack) = stack.try_borrow_mut() {
                stack.truncate(self.depth.saturating_sub(1));
            }
        });
    }
}

/// Runs `f` inside a thread-local read-only viewport inspection scope and returns its value
/// together with the first [`WgpuViewportMetadata`] recorded during `f`, if any.
///
/// While this scope is active, [`WgpuViewportWidget`](crate::WgpuViewportWidget) paints without
/// mutating its [`ViewportPaintState`](crate::ViewportPaintState). Enclosing scopes are restored
/// cleanly even when `f` unwinds.
pub fn capture_viewport_inspection<T>(f: impl FnOnce() -> T) -> (T, Option<WgpuViewportMetadata>) {
    let guard = ViewportInspectionGuard::push();
    let value = f();
    (value, guard.finish())
}

pub(crate) fn is_inspecting_viewport() -> bool {
    VIEWPORT_INSPECTION
        .try_with(|stack| stack.try_borrow().is_ok_and(|s| !s.is_empty()))
        .unwrap_or(false)
}

pub(crate) fn record_viewport_metadata(meta: WgpuViewportMetadata) {
    let _ = VIEWPORT_INSPECTION.try_with(|stack| {
        if let Ok(mut stack) = stack.try_borrow_mut()
            && let Some(slot) = stack.last_mut()
            && slot.is_none()
        {
            *slot = Some(meta);
        }
    });
}

/// Thin [`wgpu::CommandEncoder`] wrapper that counts render passes and draw calls in
/// [`RenderPassStats`].
pub struct TrackedCommandEncoder<'a> {
    encoder: &'a mut CommandEncoder,
    stats: &'a mut RenderPassStats,
}

macro_rules! tracked_encoder_fn {
    ($doc:literal, $(const $(@$c:tt)?)? fn $name:ident $(<$lt:lifetime>)? ($($args:tt)*) -> $ret:ty $body:block) => {
        #[doc = $doc]
        pub $(const $($c)?)? fn $name $(<$lt>)? ($($args)*) -> $ret $body
    };
}

impl<'a> TrackedCommandEncoder<'a> {
    tracked_encoder_fn!(
        "Wraps `encoder` and records pass/draw statistics into `stats`.",
        fn new(encoder: &'a mut CommandEncoder, stats: &'a mut RenderPassStats) -> Self {
            Self { encoder, stats }
        }
    );
    tracked_encoder_fn!(
        "Begins a tracked render pass, incrementing [`RenderPassStats::passes`].",
        fn begin_render_pass<'p>(
            &'p mut self,
            desc: &RenderPassDescriptor<'_>,
        ) -> TrackedRenderPass<'p> {
            self.stats.record_pass();
            TrackedRenderPass {
                pass: self.encoder.begin_render_pass(desc),
                stats: self.stats,
            }
        }
    );
    tracked_encoder_fn!(
        "Returns the pass and draw counts recorded so far.",
        const fn stats(&self) -> RenderPassStats {
            *self.stats
        }
    );
    tracked_encoder_fn!(
        "Provides mutable access to the wrapped [`wgpu::CommandEncoder`].",
        fn inner_mut(&mut self) -> &mut CommandEncoder {
            self.encoder
        }
    );
}

/// Thin [`wgpu::RenderPass`] wrapper that increments [`RenderPassStats::draws`] on draw commands.
pub struct TrackedRenderPass<'pass> {
    pass: RenderPass<'pass>,
    stats: &'pass mut RenderPassStats,
}

macro_rules! tracked_pass_fn {
    ($doc:literal, $name:ident($($arg:ident: $ty:ty),*)) => {
        #[doc = $doc]
        pub fn $name(&mut self, $($arg: $ty),*) { self.pass.$name($($arg),*); }
    };
    ($doc:literal, $name:ident<$lt:lifetime, $t:ident>($($arg:ident: $ty:ty),*) where $bound:ty: From<$t2:ident>) => {
        #[doc = $doc]
        pub fn $name<$lt, $t>(&mut self, $($arg: $ty),*) where $bound: From<$t2> { self.pass.$name($($arg),*); }
    };
    ($doc:literal, draw $name:ident($($arg:ident: $ty:ty),*)) => {
        #[doc = $doc]
        pub fn $name(&mut self, $($arg: $ty),*) { self.stats.record_draw(); self.pass.$name($($arg),*); }
    };
}

macro_rules! impl_wgpu_source_delegates {
    ($($extra:item)*) => {
        fn target_allocations(&self) -> u64 { self.cache.allocations() }
        fn release_resources(&mut self) { self.cache.clear(); }
        fn adapter_summary(&self) -> AdapterSummary { self.ctx.summary() }
        $($extra)*
    };
}
pub(crate) use impl_wgpu_source_delegates;

impl<'pass> TrackedRenderPass<'pass> {
    tracked_pass_fn!(
        "Sets the active render pipeline.",
        set_pipeline(pipeline: &RenderPipeline)
    );
    tracked_pass_fn!(
        "Sets the active bind group for `index`.",
        set_bind_group<'a, BG>(index: u32, bg: BG, offsets: &[DynamicOffset]) where Option<&'a BindGroup>: From<BG>
    );
    tracked_pass_fn!(
        "Sets the active vertex buffer slice for `slot`.",
        set_vertex_buffer<'b, B>(slot: u32, slice: B) where Option<BufferSlice<'b>>: From<B>
    );
    tracked_pass_fn!(
        "Sets the active index buffer slice and index format.",
        set_index_buffer(slice: BufferSlice<'_>, format: IndexFormat)
    );
    tracked_pass_fn!(
        "Draws primitives and increments [`RenderPassStats::draws`].",
        draw draw(vertices: Range<u32>, instances: Range<u32>)
    );
    tracked_pass_fn!(
        "Draws indexed primitives and increments [`RenderPassStats::draws`].",
        draw draw_indexed(indices: Range<u32>, base_vertex: i32, instances: Range<u32>)
    );
    tracked_pass_fn!(
        "Draws primitives indirectly and increments [`RenderPassStats::draws`].",
        draw draw_indirect(buf: &Buffer, offset: BufferAddress)
    );
    tracked_pass_fn!(
        "Draws indexed primitives indirectly and increments [`RenderPassStats::draws`].",
        draw draw_indexed_indirect(buf: &Buffer, offset: BufferAddress)
    );

    /// Provides mutable access to the wrapped [`wgpu::RenderPass`].
    pub fn raw_mut(&mut self) -> &mut RenderPass<'pass> {
        &mut self.pass
    }
}

pub(crate) fn format_tracked_source_debug(
    f: &mut fmt::Formatter<'_>,
    summary: AdapterSummary,
    cached: Option<(u32, u32, OffscreenFormat)>,
    allocations: u64,
    last_stats: RenderPassStats,
) -> fmt::Result {
    let mut dbg = f.debug_struct("TrackedOffscreenWgpuSource");
    dbg.field("adapter", &summary.class)
        .field("backend", &summary.backend);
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
    dbg.field("allocations", &allocations)
        .field("last_stats", &last_stats)
        .finish()
}

/// Live headless WGPU [`ViewportFrameSource`] backed by a cached [`OffscreenRenderTarget`] that
/// tracks render passes and draw calls via [`TrackedCommandEncoder`].
pub struct TrackedOffscreenWgpuSource<F> {
    ctx: Arc<HeadlessWgpuContext>,
    render: F,
    cache: TargetCache<OffscreenRenderTarget>,
    last_stats: RenderPassStats,
}

impl<F> TrackedOffscreenWgpuSource<F>
where
    F: FnMut(&Device, &Queue, &mut TrackedCommandEncoder<'_>, &TextureView, u32, u32, f64),
{
    /// Creates a new tracked offscreen WGPU frame source bound to `ctx` and recording commands
    /// through `render`.
    pub fn new(ctx: Arc<HeadlessWgpuContext>, render: F) -> Self {
        Self {
            ctx,
            render,
            cache: TargetCache::new(),
            last_stats: RenderPassStats::default(),
        }
    }
}

impl<F> fmt::Debug for TrackedOffscreenWgpuSource<F> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.cache
            .fmt_tracked_debug(f, self.ctx.summary(), target_spec, self.last_stats)
    }
}

impl<F> ViewportFrameSource for TrackedOffscreenWgpuSource<F>
where
    F: FnMut(&Device, &Queue, &mut TrackedCommandEncoder<'_>, &TextureView, u32, u32, f64),
{
    fn render_frame(
        &mut self,
        w: u32,
        h: u32,
        s: f64,
        o: &WgpuViewportOptions,
    ) -> Result<Raster, OffscreenReadbackError> {
        let (ctx, render) = (&self.ctx, &mut self.render);
        self.cache.render_tracked(
            &mut self.last_stats,
            (w, h, o.target.format),
            target_spec,
            || OffscreenRenderTarget::new(ctx, w, h, o.target),
            |t, st| {
                t.render_and_readback(ctx, |d, q, e, v| {
                    render(d, q, &mut TrackedCommandEncoder::new(e, st), v, w, h, s);
                })
            },
        )
    }
    impl_wgpu_source_delegates!(
        fn last_pass_stats(&self) -> RenderPassStats {
            self.last_stats
        }
    );
}

impl<F> WgpuViewportWidget<TrackedOffscreenWgpuSource<F>>
where
    F: FnMut(&Device, &Queue, &mut TrackedCommandEncoder<'_>, &TextureView, u32, u32, f64),
{
    /// Constructs a [`WgpuViewportWidget`] driven by a live [`HeadlessWgpuContext`] and
    /// [`TrackedOffscreenWgpuSource`] that counts render passes and draw calls.
    pub fn from_wgpu_tracked(
        ctx: Arc<HeadlessWgpuContext>,
        opts: WgpuViewportOptions,
        f: F,
    ) -> Self {
        Self::new(TrackedOffscreenWgpuSource::new(ctx, f), opts)
    }
}

pub(crate) fn should_reallocate_target(
    cached: Option<(u32, u32, OffscreenFormat)>,
    width: u32,
    height: u32,
    format: OffscreenFormat,
) -> bool {
    cached != Some((width, height, format))
}

pub(crate) struct TargetCache<T> {
    pub(crate) target: Option<T>,
    allocations: u64,
}

impl<T> TargetCache<T> {
    pub(crate) const fn new() -> Self {
        Self {
            target: None,
            allocations: 0,
        }
    }

    pub(crate) const fn allocations(&self) -> u64 {
        self.allocations
    }

    pub(crate) fn clear(&mut self) {
        self.target = None;
    }

    pub(crate) fn cached_spec(
        &self,
        spec_of: fn(&T) -> (u32, u32, OffscreenFormat),
    ) -> Option<(u32, u32, OffscreenFormat)> {
        self.target.as_ref().map(spec_of)
    }

    pub(crate) fn fmt_debug(
        &self,
        f: &mut fmt::Formatter<'_>,
        spec_of: fn(&T) -> (u32, u32, OffscreenFormat),
    ) -> fmt::Result {
        format_wgpu_source_debug(f, self.cached_spec(spec_of), self.allocations)
    }

    pub(crate) fn fmt_tracked_debug(
        &self,
        f: &mut fmt::Formatter<'_>,
        summary: AdapterSummary,
        spec_of: fn(&T) -> (u32, u32, OffscreenFormat),
        last_stats: RenderPassStats,
    ) -> fmt::Result {
        format_tracked_source_debug(
            f,
            summary,
            self.cached_spec(spec_of),
            self.allocations,
            last_stats,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn render<Alloc, Render>(
        &mut self,
        width: u32,
        height: u32,
        format: OffscreenFormat,
        spec_of: fn(&T) -> (u32, u32, OffscreenFormat),
        allocate: Alloc,
        render: Render,
    ) -> Result<Raster, OffscreenReadbackError>
    where
        Alloc: FnOnce() -> Result<T, OffscreenReadbackError>,
        Render: FnOnce(&T) -> Result<Raster, OffscreenReadbackError>,
    {
        if let Some(active) = self.target.as_ref()
            && !should_reallocate_target(Some(spec_of(active)), width, height, format)
        {
            return render(active);
        }
        let next = allocate()?;
        self.allocations = self.allocations.saturating_add(1);
        let active = self.target.insert(next);
        render(active)
    }

    pub(crate) fn render_tracked<Alloc, Render>(
        &mut self,
        last_stats: &mut RenderPassStats,
        (width, height, format): (u32, u32, OffscreenFormat),
        spec_of: fn(&T) -> (u32, u32, OffscreenFormat),
        allocate: Alloc,
        render: Render,
    ) -> Result<Raster, OffscreenReadbackError>
    where
        Alloc: FnOnce() -> Result<T, OffscreenReadbackError>,
        Render: FnOnce(&T, &mut RenderPassStats) -> Result<Raster, OffscreenReadbackError>,
    {
        let mut stats = RenderPassStats::default();
        let result = self.render(width, height, format, spec_of, allocate, |t| {
            render(t, &mut stats)
        });
        *last_stats = if result.is_ok() {
            stats
        } else {
            RenderPassStats::default()
        };
        result
    }
}

pub(crate) fn target_spec(target: &OffscreenRenderTarget) -> (u32, u32, OffscreenFormat) {
    (target.width(), target.height(), target.format())
}

#[cfg(test)]
#[path = "wgpu_metadata_tests.rs"]
mod tests;
