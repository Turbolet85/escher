//! Headless test harness for Blitz documents.
//!
//! [`Harness`] wraps any [`blitz_dom::Document`] (e.g. [`blitz_html::HtmlDocument`] or
//! [`dioxus_native_dom::DioxusDocument`]) and provides:
//!
//! - Document construction helpers with sensible, deterministic defaults
//!   ([`Harness::from_html`], [`Harness::from_component`])
//! - A [`pump`](Harness::pump)/[`tick`](Harness::tick) loop that polls pending async work and
//!   resolves style/layout with a controlled animation clock
//! - [`settle`](Harness::settle), which repeats that pass until no work is due and returns
//!   [`Settled`], or [`NotSettled`] naming the [`Busy`] class of work still outstanding
//! - DOM inspection helpers (selectors, layout rects, hit-testing, tree dumps)
//! - Programmatic input synthesis (clicks, taps, drags, wheel, keyboard, IME) that routes
//!   through the real event-dispatch pipeline, without requiring a window
//! - A CPU [`screenshot`](Harness::screenshot) of the viewport, or of a pixel rectangle of it
//! - The WCAG [`text_contrast`](Harness::text_contrast) of an element's text against the
//!   background it is painted on, read from computed styles
//! - Headless WGPU adapter discovery, deterministic policy-driven selection, adapter-intersected
//!   4K-capped device limit negotiation, and bounded device initialization/polling
//!   ([`HeadlessWgpuContext`], [`LimitNegotiation`], [`enumerate_headless_adapters`],
//!   [`select_candidate`], [`negotiate_adapter_limits`])
//! - Offscreen WGPU RGBA8 render-target creation and bounded pixel readback into [`Raster`]
//!   ([`OffscreenRenderTarget`], [`OffscreenTargetOptions`], [`compute_offscreen_layout`],
//!   [`unpad_rgba_rows`])
//! - Headless WGPU viewport widget composition into [`anyrender::Scene`] and screenshots
//!   ([`WgpuViewportWidget`], [`ViewportFrameSource`], [`OffscreenWgpuSource`],
//!   [`TrackedOffscreenWgpuSource`], [`RasterViewportSource`], [`ClockedRasterViewportSource`],
//!   [`raster_to_scene`])
//! - Composable GPU-less viewport interaction, virtual-node declaration, and 2D pan/zoom camera
//!   helpers ([`ViewportInteraction`], [`ViewportInteractionCallbacks`], [`ViewportCamera2d`],
//!   [`WgpuViewportWidget::with_interaction`])
//! - Read-only host-sterile WGPU viewport metadata and render-pass/draw-call tracking
//!   ([`WgpuViewportMetadata`], [`RenderPassStats`], [`TrackedCommandEncoder`],
//!   [`TrackedRenderPass`], [`capture_viewport_inspection`])
//! - Deterministic WGPU pixel verification separating pinned exact SHA-256 equality from bounded
//!   cross-adapter tolerance and pre-flight DPR-scaled readback layout bounds
//!   ([`PixelDigest`], [`PixelComparisonMode`], [`PixelTolerance`], [`verify_pinned_exact`],
//!   [`verify_pinned_digest`], [`verify_bounded_tolerance`], [`recommend_verification_mode`],
//!   [`compute_scaled_offscreen_layout`])
//!
//! No window or display server is required, so CPU and headless WGPU tests run without a
//! compositor.

mod contrast;
mod harness;
mod headless_wgpu;
mod headless_wgpu_limits;
mod input;
mod inspect;
mod offscreen_wgpu;
mod phase_timings;
mod screenshot;
mod settle;
mod wgpu_error;
mod wgpu_interaction;
mod wgpu_metadata;
mod wgpu_pixel_verify;
mod wgpu_viewport;

pub use blitz_dom::{Clock, VirtualClock};
pub use contrast::{TextContrast, contrast_ratio};
pub use harness::{Harness, HarnessOptions, vdom_alone};
pub use headless_wgpu::{
    AdapterCandidate, AdapterClass, AdapterPolicy, AdapterSummary, BackendKind, BackendMask,
    DEFAULT_DEVICE_TIMEOUT, DEFAULT_POLL_TIMEOUT, HeadlessWgpuContext, HeadlessWgpuError,
    HeadlessWgpuOptions, MAX_DEVICE_TIMEOUT, MAX_POLL_TIMEOUT, enumerate_headless_adapters,
    select_candidate,
};
pub use headless_wgpu_limits::{
    LimitNegotiation, MAX_HEADLESS_TEXTURE_DIMENSION, default_headless_desired_limits,
    negotiate_adapter_limits, validate_limit_floor,
};
pub use input::{key_event, mouse_pointer_event, pointer_event, touch_pointer_event};
pub use inspect::Rect;
pub use keyboard_types::{Key, Modifiers, NamedKey};
pub use offscreen_wgpu::{
    BYTES_PER_PIXEL, DEFAULT_MAX_OFFSCREEN_DIMENSION, DEFAULT_MAX_READBACK_BYTES,
    MAX_OFFSCREEN_DIMENSION, MAX_READBACK_BYTES, OffscreenFormat, OffscreenLayout,
    OffscreenReadbackError, OffscreenRenderTarget, OffscreenTargetOptions,
    compute_offscreen_layout, raster_has_non_blank_pixels, unpad_rgba_rows,
};
pub use phase_timings::{
    PhaseTimings, capture_phase_timings, current_readback_phase, is_phase_timing_active,
    phase_timing_now, record_paint_phase, record_readback_phase, record_settle_phase,
};
pub use screenshot::{PixelRect, Raster, ScreenshotError};
pub use settle::{Busy, NotSettled, SETTLE_PASS_LIMIT, Settled};
pub use wgpu;
pub use wgpu_error::{
    WGPU_DIAGNOSTIC_MAX_BYTES, WGPU_DIAGNOSTICS_KEPT, WgpuCapturedDiagnostics,
    WgpuDeviceLostReason, WgpuDiagnostic, WgpuErrorState, WgpuFailureKind,
    capture_paint_wgpu_error, capture_wgpu_diagnostics, classify_validation_message,
    classify_wgpu_error, record_paint_wgpu_error, record_wgpu_diagnostic, record_wgpu_diagnostics,
    scrub_wgpu_message,
};
pub use wgpu_interaction::{ViewportCamera2d, ViewportInteraction, ViewportInteractionCallbacks};
pub use wgpu_metadata::{
    RenderPassStats, TrackedCommandEncoder, TrackedOffscreenWgpuSource, TrackedRenderPass,
    WgpuViewportMetadata, capture_viewport_inspection,
};
pub use wgpu_pixel_verify::{
    PinnedDigestReport, PixelComparisonMode, PixelComparisonReport, PixelDiffMetrics, PixelDigest,
    PixelTolerance, PixelVerifyError, compare_rasters, compute_scaled_offscreen_layout,
    raster_pixel_digest, recommend_verification_mode, sha256_bytes, validate_raster,
    verify_bounded_tolerance, verify_pinned_digest, verify_pinned_exact,
};
pub use wgpu_viewport::{
    ClockedRasterViewportSource, OffscreenWgpuSource, RasterViewportSource, ViewportAlphaMode,
    ViewportFrameSource, ViewportPaintState, ViewportSampling, ViewportStateHandle,
    WgpuViewportOptions, WgpuViewportWidget, raster_to_scene,
};
