use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};

use super::*;

struct TrackedDebugWrapper {
    summary: AdapterSummary,
    cached: Option<(u32, u32, OffscreenFormat)>,
    allocations: u64,
    last_stats: RenderPassStats,
}

impl fmt::Debug for TrackedDebugWrapper {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        format_tracked_source_debug(
            f,
            self.summary,
            self.cached,
            self.allocations,
            self.last_stats,
        )
    }
}

#[test]
fn render_pass_stats_counts_merges_and_saturates() {
    let mut stats = RenderPassStats::default();
    assert_eq!(stats, RenderPassStats::new(0, 0));

    stats.record_pass();
    stats.record_draw();
    stats.record_draw();
    assert_eq!(stats, RenderPassStats::new(1, 2));

    stats.merge(RenderPassStats::new(3, 5));
    assert_eq!(stats, RenderPassStats::new(4, 7));

    let mut maxed = RenderPassStats::new(u64::MAX, u64::MAX);
    maxed.record_pass();
    maxed.record_draw();
    maxed.merge(RenderPassStats::new(10, 20));
    assert_eq!(maxed, RenderPassStats::new(u64::MAX, u64::MAX));
}

#[test]
fn viewport_metadata_from_frame_soft_error_and_host_sterile_debug() {
    let classes = [
        AdapterClass::DiscreteGpu,
        AdapterClass::IntegratedGpu,
        AdapterClass::VirtualGpu,
        AdapterClass::Software,
        AdapterClass::Other,
    ];
    let backends = [
        BackendKind::Vulkan,
        BackendKind::Metal,
        BackendKind::Dx12,
        BackendKind::Gl,
        BackendKind::BrowserWebGpu,
        BackendKind::Noop,
        BackendKind::Other,
    ];
    let formats = [OffscreenFormat::Rgba8Unorm, OffscreenFormat::Rgba8UnormSrgb];

    for class in classes {
        for backend in backends {
            for format in formats {
                let summary = AdapterSummary { class, backend };
                let meta = WgpuViewportMetadata::from_frame(
                    summary,
                    format,
                    320,
                    180,
                    5,
                    RenderPassStats::new(2, 7),
                    true,
                );
                assert_eq!(meta.adapter, class);
                assert_eq!(meta.backend, backend);
                assert_eq!(meta.format, format);
                assert_eq!((meta.width, meta.height), (320, 180));
                assert_eq!((meta.frames, meta.passes, meta.draws), (5, 2, 7));
                assert!(meta.non_blank);

                let dbg = format!("{meta:?}");
                assert!(dbg.contains("WgpuViewportMetadata"));
                assert!(dbg.contains("width: 320"));
                assert!(dbg.contains("height: 180"));
                assert!(dbg.contains("frames: 5"));
                assert!(dbg.contains("passes: 2"));
                assert!(dbg.contains("draws: 7"));
                assert!(dbg.contains("non_blank: true"));
                assert!(!dbg.contains('/') && !dbg.contains('\\'), "{dbg}");

                let soft = WgpuViewportMetadata::soft_error(summary, format, 4);
                assert_eq!(
                    soft,
                    WgpuViewportMetadata {
                        adapter: class,
                        backend,
                        format,
                        width: 0,
                        height: 0,
                        frames: 4,
                        passes: 0,
                        draws: 0,
                        non_blank: false,
                    }
                );
            }
        }
    }
}

#[test]
fn viewport_inspection_scope_captures_first_nests_and_recovers_on_unwind() {
    assert!(!is_inspecting_viewport());

    let first = WgpuViewportMetadata::from_frame(
        AdapterSummary {
            class: AdapterClass::DiscreteGpu,
            backend: BackendKind::Vulkan,
        },
        OffscreenFormat::Rgba8Unorm,
        160,
        90,
        2,
        RenderPassStats::new(1, 3),
        true,
    );
    let second = WgpuViewportMetadata::from_frame(
        AdapterSummary {
            class: AdapterClass::Software,
            backend: BackendKind::Other,
        },
        OffscreenFormat::Rgba8UnormSrgb,
        80,
        40,
        9,
        RenderPassStats::new(4, 12),
        false,
    );

    // Recording outside any active scope is a safe no-op.
    record_viewport_metadata(first);
    assert!(!is_inspecting_viewport());

    // Empty scope yields None.
    let (ret, none_meta) = capture_viewport_inspection(|| {
        assert!(is_inspecting_viewport());
        42u32
    });
    assert_eq!((ret, none_meta), (42, None));
    assert!(!is_inspecting_viewport());

    // First metadata recorded in a scope wins; nested scopes stay isolated.
    let (inner_captured, outer_captured) = capture_viewport_inspection(|| {
        assert!(is_inspecting_viewport());
        let (_, inner) = capture_viewport_inspection(|| {
            assert!(is_inspecting_viewport());
            record_viewport_metadata(second);
            record_viewport_metadata(first);
        });
        assert!(is_inspecting_viewport());
        record_viewport_metadata(first);
        record_viewport_metadata(second);
        inner
    });
    assert_eq!(inner_captured, Some(second));
    assert_eq!(outer_captured, Some(first));
    assert!(!is_inspecting_viewport());

    // Unwinding inside an inner scope cleans up its frame and restores the enclosing scope.
    let (_, recovered_outer) = capture_viewport_inspection(|| {
        let unwound = catch_unwind(AssertUnwindSafe(|| {
            let _ = capture_viewport_inspection(|| {
                assert!(is_inspecting_viewport());
                record_viewport_metadata(second);
                panic!("simulated inspection unwind");
            });
        }));
        assert!(unwound.is_err());
        assert!(is_inspecting_viewport());
        record_viewport_metadata(first);
    });
    assert_eq!(recovered_outer, Some(first));
    assert!(!is_inspecting_viewport());
}

#[test]
fn format_tracked_source_debug_is_host_sterile_for_empty_and_cached_targets() {
    let summary = AdapterSummary {
        class: AdapterClass::IntegratedGpu,
        backend: BackendKind::Metal,
    };
    let empty = format!(
        "{:?}",
        TrackedDebugWrapper {
            summary,
            cached: None,
            allocations: 0,
            last_stats: RenderPassStats::default(),
        }
    );
    assert!(empty.contains("TrackedOffscreenWgpuSource"));
    assert!(empty.contains("IntegratedGpu"));
    assert!(empty.contains("Metal"));
    assert!(empty.contains("cached_target: None"));
    assert!(empty.contains("allocations: 0"));
    assert!(empty.contains("passes: 0"));
    assert!(empty.contains("draws: 0"));
    assert!(!empty.contains('/') && !empty.contains('\\'));

    let active = format!(
        "{:?}",
        TrackedDebugWrapper {
            summary,
            cached: Some((128, 64, OffscreenFormat::Rgba8UnormSrgb)),
            allocations: 3,
            last_stats: RenderPassStats::new(2, 5),
        }
    );
    assert!(active.contains("TrackedOffscreenWgpuSource"));
    assert!(active.contains("cached_width: 128"));
    assert!(active.contains("cached_height: 64"));
    assert!(active.contains("Rgba8UnormSrgb"));
    assert!(active.contains("allocations: 3"));
    assert!(active.contains("passes: 2"));
    assert!(active.contains("draws: 5"));
    assert!(!active.contains('/') && !active.contains('\\'));
}

#[test]
fn target_cache_render_tracked_records_stats_on_ok_resets_on_err_and_formats_debug() {
    struct TrackedCacheDbg<'a> {
        cache: &'a TargetCache<(u32, u32, OffscreenFormat)>,
        summary: AdapterSummary,
        last_stats: RenderPassStats,
    }
    impl fmt::Debug for TrackedCacheDbg<'_> {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            self.cache
                .fmt_tracked_debug(f, self.summary, |t| *t, self.last_stats)
        }
    }

    let summary = AdapterSummary {
        class: AdapterClass::DiscreteGpu,
        backend: BackendKind::Vulkan,
    };
    let mut cache: TargetCache<(u32, u32, OffscreenFormat)> = TargetCache::new();
    let mut last_stats = RenderPassStats::default();
    let empty_dbg = format!(
        "{:?}",
        TrackedCacheDbg {
            cache: &cache,
            summary,
            last_stats,
        }
    );
    assert!(empty_dbg.contains("cached_target: None"));

    let ok = cache
        .render_tracked(
            &mut last_stats,
            (16, 8, OffscreenFormat::Rgba8Unorm),
            |t| *t,
            || Ok((16, 8, OffscreenFormat::Rgba8Unorm)),
            |t, stats| {
                stats.record_pass();
                stats.record_draw();
                stats.record_draw();
                Ok(Raster {
                    width: t.0,
                    height: t.1,
                    rgba: vec![255u8; (t.0 * t.1 * 4) as usize],
                })
            },
        )
        .expect("tracked cache render succeeds");
    assert_eq!((ok.width, ok.height), (16, 8));
    assert_eq!(last_stats, RenderPassStats::new(1, 2));
    assert_eq!(cache.allocations(), 1);
    let active_dbg = format!(
        "{:?}",
        TrackedCacheDbg {
            cache: &cache,
            summary,
            last_stats,
        }
    );
    assert!(active_dbg.contains("cached_width: 16") && active_dbg.contains("draws: 2"));

    let err = cache
        .render_tracked(
            &mut last_stats,
            (16, 8, OffscreenFormat::Rgba8Unorm),
            |t| *t,
            || Ok((16, 8, OffscreenFormat::Rgba8Unorm)),
            |_, stats| {
                stats.record_pass();
                Err(OffscreenReadbackError::GpuValidationError)
            },
        )
        .expect_err("tracked error propagates");
    assert_eq!(err, OffscreenReadbackError::GpuValidationError);
    assert_eq!(last_stats, RenderPassStats::default());
}

#[test]
fn matches_cross_adapter_ignores_only_adapter_and_rejects_every_other_field() {
    let classes = [
        AdapterClass::DiscreteGpu,
        AdapterClass::IntegratedGpu,
        AdapterClass::VirtualGpu,
        AdapterClass::Software,
        AdapterClass::Other,
    ];
    let backends = [
        BackendKind::Vulkan,
        BackendKind::Metal,
        BackendKind::Dx12,
        BackendKind::Gl,
        BackendKind::BrowserWebGpu,
        BackendKind::Noop,
        BackendKind::Other,
    ];
    let formats = [OffscreenFormat::Rgba8Unorm, OffscreenFormat::Rgba8UnormSrgb];

    // Differing adapter classes always match when the other 8 fields agree.
    for backend in backends {
        for format in formats {
            let base = WgpuViewportMetadata::from_frame(
                AdapterSummary {
                    class: AdapterClass::Software,
                    backend,
                },
                format,
                320,
                180,
                4,
                RenderPassStats::new(2, 9),
                true,
            );
            for class in classes {
                let other = WgpuViewportMetadata {
                    adapter: class,
                    ..base
                };
                assert!(
                    base.matches_cross_adapter(&other),
                    "{backend:?}/{format:?}/{class:?}"
                );
                assert!(
                    other.matches_cross_adapter(&base),
                    "{backend:?}/{format:?}/{class:?}"
                );
            }
        }
    }

    // Mutating any single one of the 8 non-adapter fields must be rejected.
    let base = WgpuViewportMetadata::from_frame(
        AdapterSummary {
            class: AdapterClass::Software,
            backend: BackendKind::Vulkan,
        },
        OffscreenFormat::Rgba8Unorm,
        320,
        180,
        4,
        RenderPassStats::new(2, 9),
        true,
    );
    let mismatches = [
        (
            "backend",
            WgpuViewportMetadata {
                backend: BackendKind::Metal,
                ..base
            },
        ),
        (
            "format",
            WgpuViewportMetadata {
                format: OffscreenFormat::Rgba8UnormSrgb,
                ..base
            },
        ),
        ("width", WgpuViewportMetadata { width: 321, ..base }),
        (
            "height",
            WgpuViewportMetadata {
                height: 181,
                ..base
            },
        ),
        ("frames", WgpuViewportMetadata { frames: 5, ..base }),
        ("passes", WgpuViewportMetadata { passes: 3, ..base }),
        ("draws", WgpuViewportMetadata { draws: 10, ..base }),
        (
            "non_blank",
            WgpuViewportMetadata {
                non_blank: false,
                ..base
            },
        ),
    ];
    for (field, other) in mismatches {
        assert!(
            !base.matches_cross_adapter(&other),
            "field {field} mismatch must fail"
        );
        assert!(
            !other.matches_cross_adapter(&base),
            "symmetric field {field} mismatch must fail"
        );
    }
}
