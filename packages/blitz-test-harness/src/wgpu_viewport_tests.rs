use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use anyrender::render_to_buffer;
use anyrender_vello_cpu::VelloCpuImageRenderer;
use blitz_dom::Widget;

use super::*;
use crate::Harness;
use crate::offscreen_wgpu::{DEFAULT_MAX_OFFSCREEN_DIMENSION, DEFAULT_MAX_READBACK_BYTES};

fn solid_raster(width: u32, height: u32, rgba: [u8; 4]) -> Raster {
    let mut bytes = Vec::with_capacity((width * height * BYTES_PER_PIXEL) as usize);
    for _ in 0..(width * height) {
        bytes.extend_from_slice(&rgba);
    }
    Raster {
        width,
        height,
        rgba: bytes,
    }
}

fn pixel_at(rgba: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
    let offset = ((y * width + x) * BYTES_PER_PIXEL) as usize;
    [
        rgba[offset],
        rgba[offset + 1],
        rgba[offset + 2],
        rgba[offset + 3],
    ]
}

fn render_scene(scene: &anyrender::Scene, width: u32, height: u32) -> Vec<u8> {
    render_to_buffer::<VelloCpuImageRenderer, _>(
        |target| {
            use anyrender::PaintScene as _;
            target.append_scene(scene.clone(), peniko::kurbo::Affine::IDENTITY);
        },
        width,
        height,
    )
}

fn dummy_styles() -> Harness {
    Harness::from_html("<html><body><div id=\"box\"></div></body></html>")
}

struct CountingSource {
    allocations: u64,
    releases: Arc<AtomicU64>,
    fail_with: Option<OffscreenReadbackError>,
    custom_raster: Option<Raster>,
}

impl ViewportFrameSource for CountingSource {
    fn render_frame(
        &mut self,
        width: u32,
        height: u32,
        _scale: f64,
        _options: &WgpuViewportOptions,
    ) -> Result<Raster, OffscreenReadbackError> {
        if let Some(err) = self.fail_with {
            return Err(err);
        }
        self.allocations += 1;
        if let Some(raster) = self.custom_raster.take() {
            return Ok(raster);
        }
        Ok(solid_raster(width, height, [10, 200, 30, 255]))
    }

    fn target_allocations(&self) -> u64 {
        self.allocations
    }

    fn release_resources(&mut self) {
        self.releases.fetch_add(1, Ordering::SeqCst);
    }
}

struct WgpuSourceDebugWrapper {
    cached: Option<(u32, u32, OffscreenFormat)>,
    allocations: u64,
}

impl fmt::Debug for WgpuSourceDebugWrapper {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        format_wgpu_source_debug(f, self.cached, self.allocations)
    }
}

#[test]
fn viewport_alpha_mode_mappings_strings_and_display() {
    assert_eq!(ViewportAlphaMode::default(), ViewportAlphaMode::Straight);
    let cases = [
        (
            ViewportAlphaMode::Straight,
            peniko::ImageAlphaType::Alpha,
            "straight",
        ),
        (
            ViewportAlphaMode::Premultiplied,
            peniko::ImageAlphaType::AlphaPremultiplied,
            "premultiplied",
        ),
    ];
    for (mode, expected_type, text) in cases {
        assert_eq!(mode.to_image_alpha_type(), expected_type);
        assert_eq!(mode.as_str(), text);
        assert_eq!(mode.to_string(), text);
    }
}

#[test]
fn viewport_sampling_mappings_strings_and_display() {
    assert_eq!(ViewportSampling::default(), ViewportSampling::Nearest);
    let cases = [
        (
            ViewportSampling::Nearest,
            peniko::ImageQuality::Low,
            "nearest",
        ),
        (
            ViewportSampling::Linear,
            peniko::ImageQuality::Medium,
            "linear",
        ),
    ];
    for (sampling, expected_quality, text) in cases {
        assert_eq!(sampling.to_image_quality(), expected_quality);
        assert_eq!(sampling.as_str(), text);
        assert_eq!(sampling.to_string(), text);
    }
}

#[test]
fn viewport_options_defaults_and_validation() {
    let defaults = WgpuViewportOptions::default();
    assert_eq!(defaults.target.format, OffscreenFormat::Rgba8Unorm);
    assert_eq!(
        defaults.target.max_dimension,
        DEFAULT_MAX_OFFSCREEN_DIMENSION
    );
    assert_eq!(
        defaults.target.max_readback_bytes,
        DEFAULT_MAX_READBACK_BYTES
    );
    assert_eq!(defaults.alpha_mode, ViewportAlphaMode::Straight);
    assert_eq!(defaults.sampling, ViewportSampling::Nearest);
    assert_eq!(defaults.validate(), Ok(()));

    let bad_dim = WgpuViewportOptions {
        target: OffscreenTargetOptions {
            max_dimension: 0,
            ..Default::default()
        },
        ..Default::default()
    };
    assert_eq!(
        bad_dim.validate(),
        Err(OffscreenReadbackError::InvalidConfig)
    );

    let bad_bytes = WgpuViewportOptions {
        target: OffscreenTargetOptions {
            max_readback_bytes: 0,
            ..Default::default()
        },
        ..Default::default()
    };
    assert_eq!(
        bad_bytes.validate(),
        Err(OffscreenReadbackError::InvalidConfig)
    );
}

#[test]
fn should_reallocate_target_detects_cache_hits_and_misses() {
    let cached = Some((128, 64, OffscreenFormat::Rgba8Unorm));
    assert!(should_reallocate_target(
        None,
        128,
        64,
        OffscreenFormat::Rgba8Unorm
    ));
    assert!(!should_reallocate_target(
        cached,
        128,
        64,
        OffscreenFormat::Rgba8Unorm
    ));
    assert!(should_reallocate_target(
        cached,
        129,
        64,
        OffscreenFormat::Rgba8Unorm
    ));
    assert!(should_reallocate_target(
        cached,
        128,
        65,
        OffscreenFormat::Rgba8Unorm
    ));
    assert!(should_reallocate_target(
        cached,
        128,
        64,
        OffscreenFormat::Rgba8UnormSrgb
    ));
}

#[test]
fn validate_raster_bytes_checks_dimensions_exact_length_and_overflow() {
    assert_eq!(
        validate_raster_bytes(&solid_raster(1, 1, [1, 2, 3, 255])),
        Ok(())
    );
    assert_eq!(
        validate_raster_bytes(&solid_raster(4, 3, [9, 8, 7, 255])),
        Ok(())
    );

    for (width, height) in [(0, 0), (0, 4), (4, 0)] {
        assert_eq!(
            validate_raster_bytes(&Raster {
                width,
                height,
                rgba: Vec::new(),
            }),
            Err(OffscreenReadbackError::EmptyDimensions)
        );
    }

    assert_eq!(
        validate_raster_bytes(&Raster {
            width: 4,
            height: 2,
            rgba: vec![0u8; 31],
        }),
        Err(OffscreenReadbackError::MappingFailed)
    );
    assert_eq!(
        validate_raster_bytes(&Raster {
            width: 4,
            height: 2,
            rgba: vec![0u8; 33],
        }),
        Err(OffscreenReadbackError::MappingFailed)
    );
    assert_eq!(
        validate_raster_bytes(&Raster {
            width: u32::MAX,
            height: u32::MAX,
            rgba: Vec::new(),
        }),
        Err(OffscreenReadbackError::MappingFailed)
    );
}

#[test]
fn compute_viewport_transform_returns_identity_on_match_and_scale_on_mismatch() {
    assert_eq!(
        compute_viewport_transform(100, 60, 100, 60),
        peniko::kurbo::Affine::IDENTITY
    );
    assert_eq!(
        compute_viewport_transform(50, 30, 100, 60),
        peniko::kurbo::Affine::scale_non_uniform(2.0, 2.0)
    );
    assert_eq!(
        compute_viewport_transform(100, 50, 25, 100),
        peniko::kurbo::Affine::scale_non_uniform(0.25, 2.0)
    );
    assert_eq!(
        compute_viewport_transform(100, 30, 100, 60),
        peniko::kurbo::Affine::scale_non_uniform(1.0, 2.0)
    );
    assert_eq!(
        compute_viewport_transform(50, 60, 100, 60),
        peniko::kurbo::Affine::scale_non_uniform(2.0, 1.0)
    );
}

#[test]
fn raster_to_scene_renders_straight_premultiplied_nearest_linear_and_scaled() {
    assert_eq!(
        raster_to_scene(
            solid_raster(2, 2, [255, 0, 0, 255]),
            0,
            2,
            ViewportAlphaMode::Straight,
            ViewportSampling::Nearest,
        )
        .err(),
        Some(OffscreenReadbackError::EmptyDimensions)
    );
    assert_eq!(
        raster_to_scene(
            solid_raster(2, 2, [255, 0, 0, 255]),
            2,
            0,
            ViewportAlphaMode::Straight,
            ViewportSampling::Nearest,
        )
        .err(),
        Some(OffscreenReadbackError::EmptyDimensions)
    );
    assert_eq!(
        raster_to_scene(
            Raster {
                width: 2,
                height: 2,
                rgba: vec![0u8; 4],
            },
            2,
            2,
            ViewportAlphaMode::Straight,
            ViewportSampling::Nearest,
        )
        .err(),
        Some(OffscreenReadbackError::MappingFailed)
    );

    // Straight half-alpha red ([200, 0, 0, 128]) premultiplies to ~[100, 0, 0, 128] in VelloCpu.
    let straight_scene = raster_to_scene(
        solid_raster(4, 4, [200, 0, 0, 128]),
        4,
        4,
        ViewportAlphaMode::Straight,
        ViewportSampling::Nearest,
    )
    .expect("straight raster_to_scene succeeds");
    let straight_buf = render_scene(&straight_scene, 4, 4);
    let straight_px = pixel_at(&straight_buf, 4, 2, 2);
    assert!(
        (98..=102).contains(&straight_px[0]) && straight_px[3] == 128,
        "unexpected straight pixel: {straight_px:?}"
    );

    // Premultiplied half-alpha red ([100, 0, 0, 128]) stays ~[100, 0, 0, 128] without double-scaling.
    let premul_scene = raster_to_scene(
        solid_raster(4, 4, [100, 0, 0, 128]),
        4,
        4,
        ViewportAlphaMode::Premultiplied,
        ViewportSampling::Linear,
    )
    .expect("premultiplied raster_to_scene succeeds");
    let premul_buf = render_scene(&premul_scene, 4, 4);
    let premul_px = pixel_at(&premul_buf, 4, 2, 2);
    assert!(
        (98..=102).contains(&premul_px[0]) && premul_px[3] == 128,
        "unexpected premultiplied pixel: {premul_px:?}"
    );

    // 2x1 [red, blue] scaled to 8x4 with nearest sampling and Extend::Pad has no wraparound bleed.
    let two_tone = Raster {
        width: 2,
        height: 1,
        rgba: vec![255, 0, 0, 255, 0, 0, 255, 255],
    };
    let scaled_scene = raster_to_scene(
        two_tone,
        8,
        4,
        ViewportAlphaMode::Straight,
        ViewportSampling::Nearest,
    )
    .expect("scaled raster_to_scene succeeds");
    let scaled_buf = render_scene(&scaled_scene, 8, 4);
    assert_eq!(pixel_at(&scaled_buf, 8, 0, 0), [255, 0, 0, 255]);
    assert_eq!(pixel_at(&scaled_buf, 8, 3, 3), [255, 0, 0, 255]);
    assert_eq!(pixel_at(&scaled_buf, 8, 4, 0), [0, 0, 255, 255]);
    assert_eq!(pixel_at(&scaled_buf, 8, 7, 3), [0, 0, 255, 255]);
}

#[test]
fn widget_lifecycle_tracks_state_errors_allocations_and_surface_release() {
    let harness = dummy_styles();
    let div_id = harness.node("#box");
    let base = harness.base();
    let styles = base
        .get_node(div_id)
        .and_then(|node| node.primary_styles())
        .expect("div has primary styles");

    let releases = Arc::new(AtomicU64::new(0));
    let source = CountingSource {
        allocations: 0,
        releases: Arc::clone(&releases),
        fail_with: None,
        custom_raster: None,
    };
    assert_eq!(
        source.adapter_summary(),
        AdapterSummary {
            class: AdapterClass::Software,
            backend: BackendKind::Other,
        }
    );
    assert_eq!(source.last_pass_stats(), RenderPassStats::default());
    let options = WgpuViewportOptions {
        target: OffscreenTargetOptions {
            max_dimension: 64,
            max_readback_bytes: 16 * 1024,
            ..Default::default()
        },
        alpha_mode: ViewportAlphaMode::Straight,
        sampling: ViewportSampling::Nearest,
    };
    let mut widget = WgpuViewportWidget::new(source, options);
    let handle = widget.state_handle();
    assert_eq!(widget.options(), options);
    assert_eq!(widget.state(), ViewportPaintState::default());

    let mut ctx = anyrender::Scene::new();

    // Valid paint succeeds and updates state + allocations.
    let scene = widget.paint(&mut ctx, &styles, 16, 8, 1.0);
    let rendered = render_scene(&scene, 16, 8);
    assert_eq!(pixel_at(&rendered, 16, 0, 0), [10, 200, 30, 255]);
    assert_eq!(
        handle.get(),
        ViewportPaintState {
            painted_frames: 1,
            last_size: Some((16, 8)),
            last_raster_size: Some((16, 8)),
            last_error: None,
            last_failure_kind: None,
            target_allocations: 1,
            last_non_blank: Some(true),
            last_pass_stats: RenderPassStats::default(),
        }
    );

    // Zero dimensions record EmptyDimensions without panicking.
    let empty_scene = widget.paint(&mut ctx, &styles, 0, 8, 1.0);
    assert_eq!(
        pixel_at(&render_scene(&empty_scene, 4, 4), 4, 0, 0),
        [0, 0, 0, 0]
    );
    assert_eq!(
        handle.get().last_error,
        Some(OffscreenReadbackError::EmptyDimensions)
    );
    assert_eq!(handle.get().painted_frames, 1);

    // Non-finite and non-positive scales record InvalidConfig.
    for bad_scale in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        let _ = widget.paint(&mut ctx, &styles, 16, 8, bad_scale);
        assert_eq!(
            handle.get().last_error,
            Some(OffscreenReadbackError::InvalidConfig)
        );
    }

    // Oversized dimensions above options.target.max_dimension record DimensionsTooLarge.
    let _ = widget.paint(&mut ctx, &styles, 65, 8, 1.0);
    assert_eq!(
        handle.get().last_error,
        Some(OffscreenReadbackError::DimensionsTooLarge)
    );

    // Oversized readback bytes record ReadbackTooLarge (64x65 -> wait 64x64 is 256*64=16384;
    // tighten bytes via a second widget).
    let tight_options = WgpuViewportOptions {
        target: OffscreenTargetOptions {
            max_dimension: 64,
            max_readback_bytes: 512,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut tight_widget = WgpuViewportWidget::from_raster_fn(tight_options, |w, h, _, _| {
        Ok(solid_raster(w, h, [1, 2, 3, 255]))
    });
    let ok_scene = tight_widget.paint(&mut ctx, &styles, 4, 2, 1.0);
    assert_eq!(
        pixel_at(&render_scene(&ok_scene, 4, 2), 4, 0, 0),
        [1, 2, 3, 255]
    );
    assert_eq!(tight_widget.state().painted_frames, 1);
    assert_eq!(tight_widget.state().last_error, None);
    let _ = tight_widget.paint(&mut ctx, &styles, 13, 3, 1.0);
    assert_eq!(
        tight_widget.state().last_error,
        Some(OffscreenReadbackError::ReadbackTooLarge)
    );
    // Default release_resources / target_allocations on RasterViewportSource.
    tight_widget.destroy_surfaces();
    assert_eq!(tight_widget.state().target_allocations, 0);

    // Source error is recorded, then cleared on next valid paint.
    widget.source.fail_with = Some(OffscreenReadbackError::TimedOut);
    let _ = widget.paint(&mut ctx, &styles, 16, 8, 1.0);
    assert_eq!(
        handle.get().last_error,
        Some(OffscreenReadbackError::TimedOut)
    );

    // Malformed raster from source records MappingFailed.
    widget.source.fail_with = None;
    widget.source.custom_raster = Some(Raster {
        width: 16,
        height: 8,
        rgba: vec![0u8; 4],
    });
    let _ = widget.paint(&mut ctx, &styles, 16, 8, 1.0);
    assert_eq!(
        handle.get().last_error,
        Some(OffscreenReadbackError::MappingFailed)
    );

    // Subsequent valid paint clears last_error and increments painted_frames.
    let _ = widget.paint(&mut ctx, &styles, 16, 8, 2.0);
    assert_eq!(handle.get().last_error, None);
    assert_eq!(handle.get().painted_frames, 2);

    // Invalid options fail pre-flight.
    let mut invalid_widget = WgpuViewportWidget::from_raster_fn(
        WgpuViewportOptions {
            target: OffscreenTargetOptions {
                max_dimension: 0,
                ..Default::default()
            },
            ..Default::default()
        },
        |w, h, _, _| Ok(solid_raster(w, h, [255, 255, 255, 255])),
    );
    let _ = invalid_widget.paint(&mut ctx, &styles, 8, 8, 1.0);
    assert_eq!(
        invalid_widget.state().last_error,
        Some(OffscreenReadbackError::InvalidConfig)
    );

    // destroy_surfaces delegates to source.release_resources().
    assert_eq!(releases.load(Ordering::SeqCst), 0);
    widget.destroy_surfaces();
    assert_eq!(releases.load(Ordering::SeqCst), 1);
}

#[test]
fn target_cache_reuses_reallocates_clears_formats_and_handles_errors() {
    struct CacheDebug<'a>(&'a TargetCache<(u32, u32, OffscreenFormat)>);
    impl fmt::Debug for CacheDebug<'_> {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            self.0.fmt_debug(f, |t| *t)
        }
    }

    let mut cache: TargetCache<(u32, u32, OffscreenFormat)> = TargetCache::new();
    assert_eq!(cache.allocations(), 0);
    assert!(format!("{:?}", CacheDebug(&cache)).contains("cached_target: None"));

    // Initial miss allocates once.
    let first = cache
        .render(
            16,
            8,
            OffscreenFormat::Rgba8Unorm,
            |t| *t,
            || Ok((16, 8, OffscreenFormat::Rgba8Unorm)),
            |t| Ok(solid_raster(t.0, t.1, [10, 20, 30, 255])),
        )
        .expect("initial cache miss allocates");
    assert_eq!((first.width, first.height), (16, 8));
    assert_eq!(cache.allocations(), 1);
    assert!(format!("{:?}", CacheDebug(&cache)).contains("cached_width: 16"));

    // Same size & format reuses cached target without incrementing allocations.
    let second = cache
        .render(
            16,
            8,
            OffscreenFormat::Rgba8Unorm,
            |t| *t,
            || Err(OffscreenReadbackError::GpuOutOfMemory),
            |t| Ok(solid_raster(t.0, t.1, [40, 50, 60, 255])),
        )
        .expect("cache hit reuses target");
    assert_eq!((second.width, second.height), (16, 8));
    assert_eq!(cache.allocations(), 1);

    // Failed reallocation propagates error and leaves previous cache intact.
    let err = cache
        .render(
            32,
            16,
            OffscreenFormat::Rgba8Unorm,
            |t| *t,
            || Err(OffscreenReadbackError::DimensionsTooLarge),
            |t| Ok(solid_raster(t.0, t.1, [0, 0, 0, 255])),
        )
        .expect_err("failed alloc propagates error");
    assert_eq!(err, OffscreenReadbackError::DimensionsTooLarge);
    assert_eq!(cache.allocations(), 1);
    assert_eq!(cache.target, Some((16, 8, OffscreenFormat::Rgba8Unorm)));

    // Resize allocates a second target.
    let third = cache
        .render(
            32,
            16,
            OffscreenFormat::Rgba8UnormSrgb,
            |t| *t,
            || Ok((32, 16, OffscreenFormat::Rgba8UnormSrgb)),
            |t| Ok(solid_raster(t.0, t.1, [70, 80, 90, 255])),
        )
        .expect("resize reallocates");
    assert_eq!((third.width, third.height), (32, 16));
    assert_eq!(cache.allocations(), 2);

    // Clear drops cached target and subsequent render reallocates.
    cache.clear();
    assert!(cache.target.is_none());
    let fourth = cache
        .render(
            32,
            16,
            OffscreenFormat::Rgba8UnormSrgb,
            |t| *t,
            || Ok((32, 16, OffscreenFormat::Rgba8UnormSrgb)),
            |t| Ok(solid_raster(t.0, t.1, [1, 2, 3, 255])),
        )
        .expect("post-clear render reallocates");
    assert_eq!((fourth.width, fourth.height), (32, 16));
    assert_eq!(cache.allocations(), 3);
}

#[test]
fn state_lock_helpers_recover_cleanly_from_poisoned_mutex() {
    let lock = Mutex::new(ViewportPaintState::default());
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let mut guard = lock.lock().expect("lock acquired");
        guard.painted_frames = 7;
        panic!("intentional poison");
    }));
    assert!(lock.is_poisoned());
    assert_eq!(read_state_lock(&lock).painted_frames, 7);

    let updated = ViewportPaintState {
        painted_frames: 9,
        last_size: Some((32, 16)),
        last_raster_size: Some((32, 16)),
        last_error: None,
        last_failure_kind: None,
        target_allocations: 2,
        last_non_blank: Some(true),
        last_pass_stats: RenderPassStats::new(2, 4),
    };
    write_state_lock(&lock, updated);
    assert_eq!(read_state_lock(&lock), updated);
}

#[test]
fn debug_formatting_is_host_sterile_across_viewport_types() {
    let source = RasterViewportSource::new(|w, h, _, _| Ok(solid_raster(w, h, [0, 0, 0, 255])));
    let source_dbg = format!("{source:?}");
    assert!(source_dbg.contains("RasterViewportSource"));
    assert!(!source_dbg.contains('/'));
    assert!(!source_dbg.contains('\\'));

    let widget = WgpuViewportWidget::new(source, WgpuViewportOptions::default());
    let handle = widget.state_handle();
    for repr in [format!("{widget:?}"), format!("{handle:?}")] {
        assert!(!repr.contains('/'), "{repr}");
        assert!(!repr.contains('\\'), "{repr}");
    }
    assert!(format!("{widget:?}").contains("WgpuViewportWidget"));
    assert!(format!("{handle:?}").contains("ViewportStateHandle"));

    let empty_wgpu_dbg = format!(
        "{:?}",
        WgpuSourceDebugWrapper {
            cached: None,
            allocations: 0,
        }
    );
    assert!(empty_wgpu_dbg.contains("OffscreenWgpuSource"));
    assert!(empty_wgpu_dbg.contains("cached_target: None"));
    assert!(empty_wgpu_dbg.contains("allocations: 0"));
    assert!(!empty_wgpu_dbg.contains('/'));

    let active_wgpu_dbg = format!(
        "{:?}",
        WgpuSourceDebugWrapper {
            cached: Some((64, 32, OffscreenFormat::Rgba8UnormSrgb)),
            allocations: 2,
        }
    );
    assert!(active_wgpu_dbg.contains("OffscreenWgpuSource"));
    assert!(active_wgpu_dbg.contains("cached_width: 64"));
    assert!(active_wgpu_dbg.contains("cached_height: 32"));
    assert!(active_wgpu_dbg.contains("Rgba8UnormSrgb"));
    assert!(active_wgpu_dbg.contains("allocations: 2"));
    assert!(!active_wgpu_dbg.contains('/'));
}

#[test]
fn fatal_gpu_errors_signal_paint_and_diagnostic_scopes_while_soft_bounds_stay_non_fatal() {
    use crate::wgpu_error::{capture_paint_wgpu_error, capture_wgpu_diagnostics};

    let harness = dummy_styles();
    let div_id = harness.node("#box");
    let base = harness.base();
    let styles = base
        .get_node(div_id)
        .and_then(|node| node.primary_styles())
        .expect("div has primary styles");

    let mut ctx = anyrender::Scene::new();

    // Fatal GPU errors signal both paint_wgpu_error and step diagnostics.
    let fatal_cases = [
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
    ];

    for (err, expected_kind) in fatal_cases {
        let mut widget = WgpuViewportWidget::from_raster_fn(
            WgpuViewportOptions::default(),
            move |_, _, _, _| Err(err),
        );
        let ((_, paint_err), diags) = capture_wgpu_diagnostics(|| {
            capture_paint_wgpu_error(|| widget.paint(&mut ctx, &styles, 16, 8, 1.0))
        });
        assert_eq!(paint_err, Some(expected_kind), "{err:?}");
        assert_eq!(widget.state().last_error, Some(err), "{err:?}");
        assert_eq!(
            widget.state().last_failure_kind,
            Some(expected_kind),
            "{err:?}"
        );
        assert_eq!(diags.items.len(), 1, "{err:?}");
        assert_eq!(diags.items[0].kind, expected_kind, "{err:?}");
    }

    // When a source already recorded a richer diagnostic, paint does not duplicate it.
    let mut rich_widget =
        WgpuViewportWidget::from_raster_fn(WgpuViewportOptions::default(), |_, _, _, _| {
            record_wgpu_diagnostic(WgpuDiagnostic::from_validation_text(
                "In Device::create_shader_module: bad WGSL syntax",
            ));
            Err(OffscreenReadbackError::ShaderCompilation)
        });
    let ((_, paint_err), rich_diags) = capture_wgpu_diagnostics(|| {
        capture_paint_wgpu_error(|| rich_widget.paint(&mut ctx, &styles, 16, 8, 1.0))
    });
    assert_eq!(paint_err, Some(WgpuFailureKind::ShaderCompilation));
    assert_eq!(rich_diags.items.len(), 1);
    assert!(rich_diags.items[0].message.contains("bad WGSL syntax"));

    // Soft layout/config bounds do NOT signal paint_wgpu_error or diagnostic scopes.
    let tight = WgpuViewportOptions {
        target: OffscreenTargetOptions {
            max_dimension: 32,
            max_readback_bytes: 512,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut soft_widget = WgpuViewportWidget::from_raster_fn(tight, |w, h, _, _| {
        Ok(solid_raster(w, h, [1, 2, 3, 255]))
    });
    for (w, h, expected_err) in [
        (0u32, 8u32, OffscreenReadbackError::EmptyDimensions),
        (64, 8, OffscreenReadbackError::DimensionsTooLarge),
        (13, 3, OffscreenReadbackError::ReadbackTooLarge),
    ] {
        let ((_, paint_err), diags) = capture_wgpu_diagnostics(|| {
            capture_paint_wgpu_error(|| soft_widget.paint(&mut ctx, &styles, w, h, 1.0))
        });
        assert_eq!(paint_err, None, "{expected_err:?}");
        assert!(diags.is_empty(), "{expected_err:?}");
        assert_eq!(soft_widget.state().last_error, Some(expected_err));
        assert_eq!(soft_widget.state().last_failure_kind, None);
    }
}

#[test]
fn clocked_raster_widget_repeats_at_fixed_virtual_time_and_rejects_extreme_bounds() {
    use blitz_dom::{Clock as _, VirtualClock};

    let harness = dummy_styles();
    let div_id = harness.node("#box");
    let base = harness.base();
    let styles = base
        .get_node(div_id)
        .and_then(|node| node.primary_styles())
        .expect("div has primary styles");

    let clock = VirtualClock::new();
    let mut widget = WgpuViewportWidget::from_clocked_raster_fn(
        clock.clone(),
        WgpuViewportOptions::default(),
        |now, w, h, _, _| {
            let red = (now.as_millis() % 256) as u8;
            Ok(solid_raster(w, h, [red, 40, 200, 255]))
        },
    );

    let source_dbg = format!("{:?}", widget.source);
    assert!(source_dbg.contains("ClockedRasterViewportSource"));
    assert!(source_dbg.contains("clock_ms: 0"));
    assert!(!source_dbg.contains('/') && !source_dbg.contains('\\'));

    let mut ctx = anyrender::Scene::new();

    // Repeated paints at fixed virtual time yield bit-identical frames and never mutate the clock.
    let s1 = render_scene(&widget.paint(&mut ctx, &styles, 8, 8, 1.0), 8, 8);
    let s2 = render_scene(&widget.paint(&mut ctx, &styles, 8, 8, 1.0), 8, 8);
    assert_eq!(s1, s2);
    assert_eq!(pixel_at(&s1, 8, 0, 0), [0, 40, 200, 255]);
    assert_eq!(clock.now(), Duration::ZERO);

    // Advancing the shared VirtualClock updates the rendered frame deterministically.
    clock.advance(Duration::from_millis(125));
    let s3 = render_scene(&widget.paint(&mut ctx, &styles, 8, 8, 1.0), 8, 8);
    let s4 = render_scene(&widget.paint(&mut ctx, &styles, 8, 8, 1.0), 8, 8);
    assert_eq!(s3, s4);
    assert_ne!(s3, s1);
    assert_eq!(pixel_at(&s3, 8, 0, 0), [125, 40, 200, 255]);
    assert_eq!(clock.now(), Duration::from_millis(125));

    // Extreme dimensions and invalid DPR reject safely pre-flight with target_allocations == 0.
    let tight_opts = WgpuViewportOptions {
        target: OffscreenTargetOptions {
            max_dimension: 64,
            max_readback_bytes: 1024,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bounded =
        WgpuViewportWidget::from_clocked_raster_fn(clock.clone(), tight_opts, |_, w, h, _, _| {
            Ok(solid_raster(w, h, [10, 20, 30, 255]))
        });
    let extreme_cases = [
        (0u32, 16u32, 1.0, OffscreenReadbackError::EmptyDimensions),
        (16, 0, 1.0, OffscreenReadbackError::EmptyDimensions),
        (16, 16, 0.0, OffscreenReadbackError::InvalidConfig),
        (16, 16, -4.0, OffscreenReadbackError::InvalidConfig),
        (16, 16, f64::NAN, OffscreenReadbackError::InvalidConfig),
        (16, 16, f64::INFINITY, OffscreenReadbackError::InvalidConfig),
        (
            u32::MAX,
            16,
            16.0,
            OffscreenReadbackError::DimensionsTooLarge,
        ),
        (65, 16, 4.0, OffscreenReadbackError::DimensionsTooLarge),
        (64, 64, 4.0, OffscreenReadbackError::ReadbackTooLarge),
    ];
    for (w, h, scale, expected_err) in extreme_cases {
        let _ = bounded.paint(&mut ctx, &styles, w, h, scale);
        let state = bounded.state();
        assert_eq!(
            state.last_error,
            Some(expected_err),
            "case ({w}, {h}, {scale})"
        );
        assert_eq!(state.target_allocations, 0);
        assert_eq!(state.painted_frames, 0);
        assert_eq!(state.last_failure_kind, None);
    }
    assert_eq!(clock.now(), Duration::from_millis(125));
}

#[test]
fn metadata_builders_read_only_inspection_blank_soft_and_fatal_errors() {
    use crate::wgpu_error::{capture_paint_wgpu_error, capture_wgpu_diagnostics};
    use crate::wgpu_metadata::capture_viewport_inspection;

    let harness = dummy_styles();
    let div_id = harness.node("#box");
    let base = harness.base();
    let styles = base
        .get_node(div_id)
        .and_then(|node| node.primary_styles())
        .expect("div has primary styles");
    let mut ctx = anyrender::Scene::new();

    // RasterViewportSource builders and read-only inspection invariance.
    let summary = AdapterSummary {
        class: AdapterClass::DiscreteGpu,
        backend: BackendKind::Vulkan,
    };
    let stats = RenderPassStats::new(2, 5);
    let source = RasterViewportSource::new(|w, h, _, _| Ok(solid_raster(w, h, [0, 0, 0, 0])))
        .with_adapter_summary(summary)
        .with_pass_stats(stats);
    assert_eq!(source.adapter_summary(), summary);
    assert_eq!(source.last_pass_stats(), stats);

    let options = WgpuViewportOptions {
        target: OffscreenTargetOptions {
            format: OffscreenFormat::Rgba8UnormSrgb,
            max_dimension: 64,
            max_readback_bytes: 16 * 1024,
        },
        ..Default::default()
    };
    let mut blank_widget = WgpuViewportWidget::new(source, options);
    let handle = blank_widget.state_handle();

    // Inspection before any paint keeps painted_frames == 0 and reports blank (non_blank == false).
    let (_, meta0) =
        capture_viewport_inspection(|| blank_widget.paint(&mut ctx, &styles, 16, 8, 1.0));
    assert_eq!(handle.get(), ViewportPaintState::default());
    assert_eq!(
        meta0,
        Some(WgpuViewportMetadata::from_frame(
            summary,
            OffscreenFormat::Rgba8UnormSrgb,
            16,
            8,
            0,
            stats,
            false,
        ))
    );

    // Normal paint increments painted_frames to 1 and records last_non_blank + last_pass_stats.
    let _ = blank_widget.paint(&mut ctx, &styles, 16, 8, 1.0);
    let after_commit = handle.get();
    assert_eq!(after_commit.painted_frames, 1);
    assert_eq!(after_commit.last_non_blank, Some(false));
    assert_eq!(after_commit.last_pass_stats, stats);

    // Repeated read-only inspections leave ViewportPaintState completely unchanged.
    for _ in 0..3 {
        let (_, meta) =
            capture_viewport_inspection(|| blank_widget.paint(&mut ctx, &styles, 16, 8, 1.0));
        assert_eq!(handle.get(), after_commit);
        assert_eq!(meta.map(|m| (m.frames, m.non_blank)), Some((1, false)));
    }

    // Soft bounds error during inspection yields zeroed metadata without mutating state.
    let ((_, soft_meta), soft_err) = capture_paint_wgpu_error(|| {
        capture_viewport_inspection(|| blank_widget.paint(&mut ctx, &styles, 65, 8, 1.0))
    });
    assert_eq!(soft_err, None);
    assert_eq!(handle.get(), after_commit);
    assert_eq!(
        soft_meta,
        Some(WgpuViewportMetadata::soft_error(
            summary,
            OffscreenFormat::Rgba8UnormSrgb,
            1,
        ))
    );

    // ClockedRasterViewportSource builders + non-blank detection on a single non-zero byte.
    let clock = VirtualClock::new();
    let clocked_summary = AdapterSummary {
        class: AdapterClass::IntegratedGpu,
        backend: BackendKind::Metal,
    };
    let clocked_stats = RenderPassStats::new(1, 3);
    let clocked_src = ClockedRasterViewportSource::new(
        clock.clone(),
        |_: Duration, w: u32, h: u32, _: f64, _: &WgpuViewportOptions| -> RasterResult {
            let mut r = solid_raster(w, h, [0, 0, 0, 0]);
            r.rgba[3] = 1;
            Ok(r)
        },
    )
    .with_adapter_summary(clocked_summary)
    .with_pass_stats(clocked_stats);
    assert_eq!(clocked_src.adapter_summary(), clocked_summary);
    assert_eq!(clocked_src.last_pass_stats(), clocked_stats);
    let mut clocked_widget = WgpuViewportWidget::new(clocked_src, WgpuViewportOptions::default());
    let (_, clocked_meta) =
        capture_viewport_inspection(|| clocked_widget.paint(&mut ctx, &styles, 8, 4, 1.0));
    assert_eq!(clocked_widget.state(), ViewportPaintState::default());
    assert_eq!(clock.now(), Duration::ZERO);
    assert_eq!(
        clocked_meta,
        Some(WgpuViewportMetadata::from_frame(
            clocked_summary,
            OffscreenFormat::Rgba8Unorm,
            8,
            4,
            0,
            clocked_stats,
            true,
        ))
    );

    // Fatal error during inspection surfaces WgpuFailureKind + diagnostic without mutating state.
    let mut fatal_widget =
        WgpuViewportWidget::from_raster_fn(WgpuViewportOptions::default(), |_, _, _, _| {
            Err(OffscreenReadbackError::PipelineValidation)
        });
    let (((_, fatal_meta), fatal_err), diags) = capture_wgpu_diagnostics(|| {
        capture_paint_wgpu_error(|| {
            capture_viewport_inspection(|| fatal_widget.paint(&mut ctx, &styles, 8, 8, 1.0))
        })
    });
    assert_eq!(fatal_meta, None);
    assert_eq!(fatal_err, Some(WgpuFailureKind::PipelineValidation));
    assert_eq!(fatal_widget.state(), ViewportPaintState::default());
    assert_eq!(diags.items.len(), 1);
    assert_eq!(diags.items[0].kind, WgpuFailureKind::PipelineValidation);
}

#[test]
fn viewport_source_and_interaction_composition_order_redraw_debug_and_inspection() {
    use blitz_dom::{BoundingRect, VirtualNodeDeclaration, VirtualNodeRole};
    use blitz_traits::events::{UiEvent, UiEventData};

    use crate::mouse_pointer_event;
    use crate::wgpu_interaction::ViewportInteractionCallbacks;
    use crate::wgpu_metadata::capture_viewport_inspection;

    let sample_event = UiEvent::untimed(UiEventData::PointerDown(mouse_pointer_event(10.0, 12.0)));

    // Default ViewportFrameSource interaction hooks on CountingSource are inert.
    let mut default_source = CountingSource {
        allocations: 0,
        releases: Arc::new(AtomicU64::new(0)),
        fail_with: None,
        custom_raster: None,
    };
    assert!(default_source.virtual_nodes().is_empty());
    assert!(!default_source.requires_redraw());
    default_source.handle_event(&sample_event);
    default_source.attribute_changed("data-x", None, Some("1"));

    // Widget without interaction reports has_interaction: false and delegates to source only.
    let mut plain_widget = WgpuViewportWidget::new(default_source, WgpuViewportOptions::default());
    let plain_dbg = format!("{plain_widget:?}");
    assert!(plain_dbg.contains("has_interaction: false"));
    assert!(plain_widget.virtual_nodes().is_empty());
    assert!(!plain_widget.requires_redraw());
    plain_widget.handle_event(&sample_event);
    plain_widget.attribute_changed("data-x", Some("1"), Some("2"));

    struct InteractiveSource {
        log: Arc<Mutex<Vec<&'static str>>>,
        redraw: Arc<std::sync::atomic::AtomicBool>,
    }

    impl ViewportFrameSource for InteractiveSource {
        fn render_frame(
            &mut self,
            width: u32,
            height: u32,
            _scale: f64,
            _options: &WgpuViewportOptions,
        ) -> Result<Raster, OffscreenReadbackError> {
            Ok(solid_raster(width, height, [10, 20, 30, 255]))
        }

        fn virtual_nodes(&self) -> Vec<VirtualNodeDeclaration> {
            vec![VirtualNodeDeclaration {
                key: "src-node".to_string(),
                role: VirtualNodeRole::Button,
                name: "Source / Secret".to_string(),
                region: BoundingRect {
                    x: 0.0,
                    y: 0.0,
                    width: 20.0,
                    height: 20.0,
                },
                disabled: false,
                selected: None,
            }]
        }

        fn handle_event(&mut self, _event: &UiEvent) {
            self.log.lock().expect("log").push("src:event");
        }

        fn attribute_changed(
            &mut self,
            _name: &str,
            _old_value: Option<&str>,
            _new_value: Option<&str>,
        ) {
            self.log.lock().expect("log").push("src:attr");
        }

        fn requires_redraw(&self) -> bool {
            self.redraw.load(Ordering::SeqCst)
        }
    }

    let log = Arc::new(Mutex::new(Vec::<&'static str>::new()));
    let src_redraw = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let int_redraw = Arc::new(std::sync::atomic::AtomicBool::new(false));

    let log_ev = Arc::clone(&log);
    let log_attr = Arc::clone(&log);
    let int_rd = Arc::clone(&int_redraw);
    let interaction = ViewportInteractionCallbacks::new()
        .on_virtual_nodes(|| {
            vec![VirtualNodeDeclaration {
                key: "int-node".to_string(),
                role: VirtualNodeRole::CheckBox,
                name: "Interaction / Private".to_string(),
                region: BoundingRect {
                    x: 24.0,
                    y: 0.0,
                    width: 20.0,
                    height: 20.0,
                },
                disabled: false,
                selected: Some(true),
            }]
        })
        .on_event(move |_| {
            log_ev.lock().expect("log").push("int:event");
        })
        .on_attribute_changed(move |_, _, _| {
            log_attr.lock().expect("log").push("int:attr");
        })
        .on_requires_redraw(move || int_rd.load(Ordering::SeqCst));

    let mut widget = WgpuViewportWidget::new(
        InteractiveSource {
            log: Arc::clone(&log),
            redraw: Arc::clone(&src_redraw),
        },
        WgpuViewportOptions::default(),
    )
    .with_interaction(interaction);

    // Host-sterile Debug includes has_interaction: true and leaks no declared names/keys/paths.
    let dbg = format!("{widget:?}");
    assert!(dbg.contains("has_interaction: true"));
    assert!(!dbg.contains("src-node") && !dbg.contains("int-node"));
    assert!(!dbg.contains("Source") && !dbg.contains("Private"));
    assert!(!dbg.contains('/') && !dbg.contains('\\'));

    // virtual_nodes collects source then interaction in order.
    let keys: Vec<String> = widget
        .virtual_nodes()
        .into_iter()
        .map(|node| node.key)
        .collect();
    assert_eq!(keys, vec!["src-node".to_string(), "int-node".to_string()]);

    // handle_event and attribute_changed forward to source then interaction.
    widget.handle_event(&sample_event);
    widget.attribute_changed("data-state", None, Some("on"));
    assert_eq!(
        *log.lock().expect("log"),
        vec!["src:event", "int:event", "src:attr", "int:attr"]
    );

    // requires_redraw is logical OR across all 4 boolean combinations.
    for (s, i, expected) in [
        (false, false, false),
        (true, false, true),
        (false, true, true),
        (true, true, true),
    ] {
        src_redraw.store(s, Ordering::SeqCst);
        int_redraw.store(i, Ordering::SeqCst);
        assert_eq!(widget.requires_redraw(), expected, "({s}, {i})");
    }

    // Read-only capture_viewport_inspection leaves state and interaction log untouched.
    let harness = dummy_styles();
    let div_id = harness.node("#box");
    let base = harness.base();
    let styles = base
        .get_node(div_id)
        .and_then(|node| node.primary_styles())
        .expect("div has primary styles");
    let mut ctx = anyrender::Scene::new();
    let log_len_before = log.lock().expect("log").len();
    let (_, meta) = capture_viewport_inspection(|| widget.paint(&mut ctx, &styles, 16, 8, 1.0));
    assert_eq!(widget.state(), ViewportPaintState::default());
    assert_eq!(log.lock().expect("log").len(), log_len_before);
    assert_eq!(
        meta.map(|m| (m.width, m.height, m.non_blank)),
        Some((16, 8, true))
    );
}
