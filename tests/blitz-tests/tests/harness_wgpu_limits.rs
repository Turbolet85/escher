//! Display-free headless WGPU device limit negotiation integration tests.
//!
//! Verifies source compatibility for existing `HeadlessWgpuOptions` struct literals alongside
//! additive negotiation APIs (`LimitNegotiation`, `HeadlessWgpuContext::select_with_limits`,
//! `HeadlessWgpuOptions::with_adapter_intersected_limits`, `with_required_limits`), 4K-capped
//! adapter-intersected device limits (`4096x16`, `16x4096`, and `4096x2160` offscreen readback),
//! panic-free refusals for unattainable (`DeviceRequestFailed`), invalid/out-of-range
//! (`InvalidConfig`), and adapter-less (`NoAdapter`) configurations within the closed 5-variant
//! `HeadlessWgpuError` set, 0-byte `stderr` when `DISPLAY`/`WAYLAND_DISPLAY`/`RUST_LOG` are
//! unset, closed 8-field `escher_driver` `command` span sterility on `Cause::RenderFailed`, and
//! an unconditional Linux Lavapipe 4K witness (`ci_linux_4k_limits_lavapipe_strict`).

use std::process::{Command, Output};
use std::sync::{Arc, Mutex};

use blitz_test_harness::{
    AdapterClass, AdapterPolicy, AdapterSummary, BackendKind, BackendMask, DEFAULT_DEVICE_TIMEOUT,
    DEFAULT_POLL_TIMEOUT, HeadlessWgpuContext, HeadlessWgpuError, HeadlessWgpuOptions,
    LimitNegotiation, MAX_HEADLESS_TEXTURE_DIMENSION, MAX_OFFSCREEN_DIMENSION, MAX_READBACK_BYTES,
    OffscreenReadbackError, OffscreenRenderTarget, OffscreenTargetOptions, Raster,
    WgpuViewportOptions, WgpuViewportWidget, default_headless_desired_limits,
    enumerate_headless_adapters, negotiate_adapter_limits, raster_has_non_blank_pixels,
    validate_limit_floor, wgpu,
};
use dioxus::prelude::*;
use dioxus_native_dom::CustomWidgetAttr;
use escher_driver::{Cause, Session};
use seven_guis::stand;
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

mod session_common;
use session_common::{canvas, refused, screenshot};
mod wgpu_common;
use wgpu_common::{
    FORBIDDEN_HOST_TOKENS, SinkBuf, SpanRecorder, assert_host_sterile_no_adapter_error,
    lock_unpoison,
};

const RATIFIED_COMMAND_FIELDS: [&str; 8] = [
    "verb", "cause", "settled", "busy", "passes", "added", "removed", "changed",
];

fn spawn_isolated_child(child: &str, extra_env: &[(&str, &str)]) -> Output {
    let mut cmd = Command::new(std::env::current_exe().expect("test binary path"));
    cmd.args(["--ignored", "--exact", child, "--nocapture"])
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("RUST_LOG");
    for &(key, value) in extra_env {
        cmd.env(key, value);
    }
    cmd.output().expect("isolated child test process runs")
}

#[track_caller]
fn assert_child_succeeded_with_zero_stderr(label: &str, output: &Output) {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "{label} failed (status={:?})\nstdout:\n{stdout}\nstderr:\n{stderr}",
        output.status.code(),
    );
    assert!(
        output.stderr.is_empty(),
        "{label} must emit 0 bytes on stderr with DISPLAY/WAYLAND_DISPLAY/RUST_LOG unset, got {} bytes:\n{stderr}",
        output.stderr.len(),
    );
}

#[track_caller]
fn assert_host_sterile_error(err: HeadlessWgpuError, expected: HeadlessWgpuError) {
    assert_eq!(err, expected);
    let meaning = err.meaning();
    let remedy = err.remedy();
    let display = err.to_string();
    assert!(!meaning.is_empty() && !remedy.is_empty() && meaning != remedy);
    assert!(display.contains(meaning) && display.contains(remedy));
    for text in [meaning, remedy, display.as_str()] {
        assert!(!text.contains('/') && !text.contains('\\'), "{text}");
        for forbidden in FORBIDDEN_HOST_TOKENS {
            assert!(!text.contains(forbidden), "{forbidden:?} in {text}");
        }
        for raw_num in ["4097", "16384", "4294967295", "268435456"] {
            assert!(!text.contains(raw_num), "{raw_num:?} in {text}");
        }
    }
}

#[track_caller]
fn pixel_at(raster: &Raster, x: u32, y: u32) -> [u8; 4] {
    assert!(x < raster.width && y < raster.height);
    let offset = ((y * raster.width + x) * 4) as usize;
    [
        raster.rgba[offset],
        raster.rgba[offset + 1],
        raster.rgba[offset + 2],
        raster.rgba[offset + 3],
    ]
}

#[track_caller]
fn assert_rgba_near(actual: [u8; 4], expected: [u8; 4]) {
    for ch in 0..4 {
        assert!(
            actual[ch].abs_diff(expected[ch]) <= 1,
            "channel {ch} mismatch: actual={actual:?} expected={expected:?}"
        );
    }
}

#[track_caller]
fn verify_4k_offscreen_readbacks(ctx: &HeadlessWgpuContext) {
    assert_eq!(
        ctx.device().limits().max_texture_dimension_2d,
        MAX_OFFSCREEN_DIMENSION,
        "4K-capable adapter must negotiate 4096 2D texture ceiling"
    );

    let opts_4k = OffscreenTargetOptions {
        max_dimension: MAX_OFFSCREEN_DIMENSION,
        max_readback_bytes: MAX_READBACK_BYTES,
        ..Default::default()
    };
    let clear = wgpu::Color {
        r: 0.25,
        g: 0.5,
        b: 0.75,
        a: 1.0,
    };
    let expected_px = [64u8, 128, 191, 255];

    for (width, height) in [(4096, 16), (16, 4096), (4096, 2160)] {
        let target = OffscreenRenderTarget::new(ctx, width, height, opts_4k)
            .unwrap_or_else(|e| panic!("{width}x{height} target must allocate on 4K device: {e}"));
        let raster = target
            .clear_and_readback(ctx, clear)
            .unwrap_or_else(|e| panic!("{width}x{height} clear_and_readback must succeed: {e}"));
        assert_eq!((raster.width, raster.height), (width, height));
        assert_eq!(raster.rgba.len(), (width * height * 4) as usize);
        assert!(
            raster_has_non_blank_pixels(&raster),
            "{width}x{height} frame must be non-blank"
        );
        assert_rgba_near(pixel_at(&raster, 0, 0), expected_px);
        assert_rgba_near(pixel_at(&raster, width - 1, height - 1), expected_px);
    }

    assert_eq!(
        OffscreenRenderTarget::new(ctx, 4097, 16, opts_4k).err(),
        Some(OffscreenReadbackError::DimensionsTooLarge),
        "4097x16 must be rejected as DimensionsTooLarge"
    );
    assert_eq!(
        OffscreenRenderTarget::new(ctx, 16, 4097, opts_4k).err(),
        Some(OffscreenReadbackError::DimensionsTooLarge),
        "16x4097 must be rejected as DimensionsTooLarge"
    );
}

#[track_caller]
fn verify_invalid_and_unattainable_floors_live(policy: AdapterPolicy, backends: BackendMask) {
    // Out-of-range floor (> 4096) and zero alignment reject pre-flight as InvalidConfig.
    let over_4k = LimitNegotiation::with_floor(wgpu::Limits {
        max_texture_dimension_2d: 4097,
        ..wgpu::Limits::downlevel_defaults()
    });
    assert_host_sterile_error(
        HeadlessWgpuContext::select_with_limits(
            HeadlessWgpuOptions {
                policy,
                backends,
                ..Default::default()
            },
            over_4k,
        )
        .expect_err("floor > 4096 must fail as InvalidConfig"),
        HeadlessWgpuError::InvalidConfig,
    );

    let zero_align = LimitNegotiation::with_floor(wgpu::Limits {
        min_uniform_buffer_offset_alignment: 0,
        ..wgpu::Limits::downlevel_defaults()
    });
    assert_host_sterile_error(
        HeadlessWgpuContext::select_with_limits(
            HeadlessWgpuOptions {
                policy,
                backends,
                ..Default::default()
            },
            zero_align,
        )
        .expect_err("zero alignment floor must fail as InvalidConfig"),
        HeadlessWgpuError::InvalidConfig,
    );

    // Unattainable floor refuses cleanly via both select_with_limits and explicit required_limits.
    let unattainable_floor = wgpu::Limits {
        max_bind_groups: u32::MAX,
        ..wgpu::Limits::downlevel_defaults()
    };
    assert_host_sterile_error(
        HeadlessWgpuContext::select_with_limits(
            HeadlessWgpuOptions {
                policy,
                backends,
                ..Default::default()
            },
            LimitNegotiation::with_floor(unattainable_floor.clone()),
        )
        .expect_err("unattainable floor must refuse as DeviceRequestFailed"),
        HeadlessWgpuError::DeviceRequestFailed,
    );

    assert_host_sterile_error(
        HeadlessWgpuContext::select(HeadlessWgpuOptions {
            policy,
            backends,
            required_limits: Some(unattainable_floor),
            ..Default::default()
        })
        .expect_err("unattainable explicit required_limits must refuse as DeviceRequestFailed"),
        HeadlessWgpuError::DeviceRequestFailed,
    );
}

#[test]
fn headless_wgpu_options_struct_literals_and_additive_api_remain_source_compatible() {
    // FRU struct literal stays 100% source-compatible.
    let fru = HeadlessWgpuOptions {
        policy: AdapterPolicy::PreferSoftware,
        ..Default::default()
    };
    assert_eq!(fru.validate(), Ok(()));

    // Exhaustive 6-field struct literal stays 100% source-compatible (no added pub or private fields).
    let exhaustive = HeadlessWgpuOptions {
        policy: AdapterPolicy::PreferHardware,
        backends: BackendMask::PRIMARY,
        device_timeout: DEFAULT_DEVICE_TIMEOUT,
        poll_timeout: DEFAULT_POLL_TIMEOUT,
        required_features: wgpu::Features::empty(),
        required_limits: None,
    };
    assert_eq!(exhaustive.validate(), Ok(()));

    // Additive builders and negotiation exports work cleanly and format host-sterile Debug/Display.
    let with_explicit = exhaustive
        .clone()
        .with_required_limits(default_headless_desired_limits());
    assert!(with_explicit.required_limits.is_some());
    let dbg_explicit = format!("{with_explicit:?}");
    assert!(dbg_explicit.contains("explicit"), "{dbg_explicit}");
    assert!(!dbg_explicit.contains("max_buffer_size"), "{dbg_explicit}");
    assert!(!dbg_explicit.contains("268435456"), "{dbg_explicit}");

    let back_to_intersected = with_explicit.with_adapter_intersected_limits();
    assert!(back_to_intersected.required_limits.is_none());
    let dbg_intersected = format!("{back_to_intersected:?}");
    assert!(
        dbg_intersected.contains("adapter-intersected"),
        "{dbg_intersected}"
    );

    assert_eq!(MAX_HEADLESS_TEXTURE_DIMENSION, MAX_OFFSCREEN_DIMENSION);
    assert_eq!(
        validate_limit_floor(&wgpu::Limits::downlevel_defaults()),
        Ok(())
    );
    let negotiated =
        negotiate_adapter_limits(&wgpu::Limits::defaults(), &LimitNegotiation::require_4k())
            .expect("8K defaults adapter satisfies require_4k and clamps to 4096");
    assert_eq!(negotiated.max_texture_dimension_2d, 4096);

    // Closed 5-variant HeadlessWgpuError coverage remains exhaustive.
    for variant in [
        HeadlessWgpuError::InvalidConfig,
        HeadlessWgpuError::NoAdapter,
        HeadlessWgpuError::DeviceRequestFailed,
        HeadlessWgpuError::TimedOut,
        HeadlessWgpuError::PollFailed,
    ] {
        assert_host_sterile_error(variant, variant);
    }
}

#[test]
fn headless_wgpu_limits_display_free_zero_stderr_and_4k_readback() {
    let output = spawn_isolated_child("child_headless_wgpu_limits_probe", &[]);
    assert_child_succeeded_with_zero_stderr("child_headless_wgpu_limits_probe", &output);
}

#[test]
#[ignore = "spawned by headless_wgpu_limits_display_free_zero_stderr_and_4k_readback"]
fn child_headless_wgpu_limits_probe() {
    // Always verify pre-flight InvalidConfig and empty-backend NoAdapter cleanly.
    let err_empty = HeadlessWgpuContext::select_with_limits(
        HeadlessWgpuOptions {
            backends: BackendMask::EMPTY,
            ..Default::default()
        },
        LimitNegotiation::up_to_4k(),
    )
    .expect_err("BackendMask::EMPTY must refuse as NoAdapter");
    assert_host_sterile_no_adapter_error(err_empty);

    let err_conflict = HeadlessWgpuContext::select_with_limits(
        HeadlessWgpuOptions::default().with_required_limits(wgpu::Limits::downlevel_defaults()),
        LimitNegotiation::up_to_4k(),
    )
    .expect_err("required_limits + select_with_limits must fail as InvalidConfig");
    assert_host_sterile_error(err_conflict, HeadlessWgpuError::InvalidConfig);

    let adapters = enumerate_headless_adapters(BackendMask::PRIMARY, DEFAULT_DEVICE_TIMEOUT)
        .expect("headless adapter enumeration succeeds");
    if adapters.is_empty() {
        for policy in [
            AdapterPolicy::PreferHardware,
            AdapterPolicy::PreferSoftware,
            AdapterPolicy::HardwareOnly,
            AdapterPolicy::SoftwareOnly,
        ] {
            let err = HeadlessWgpuContext::select(HeadlessWgpuOptions {
                policy,
                ..Default::default()
            })
            .expect_err("adapter-less host must refuse as NoAdapter");
            assert_host_sterile_no_adapter_error(err);
        }
        return;
    }

    // Default HeadlessWgpuOptions::default() negotiates adapter-intersected limits capped at 4096.
    let default_ctx = HeadlessWgpuContext::select(HeadlessWgpuOptions::default())
        .expect("default HeadlessWgpuOptions initializes on available adapter");
    let default_adapter_max = default_ctx.adapter().limits().max_texture_dimension_2d;
    assert_eq!(
        default_ctx.device().limits().max_texture_dimension_2d,
        default_adapter_max.min(MAX_OFFSCREEN_DIMENSION)
    );
    let ctx_dbg = format!("{default_ctx:?}");
    assert!(ctx_dbg.contains("HeadlessWgpuContext"), "{ctx_dbg}");
    for forbidden in FORBIDDEN_HOST_TOKENS {
        assert!(!ctx_dbg.contains(forbidden), "{forbidden:?} in {ctx_dbg}");
    }

    let policy = if adapters.iter().any(|a| a.class.is_software()) {
        AdapterPolicy::PreferSoftware
    } else {
        AdapterPolicy::PreferHardware
    };
    let ctx = HeadlessWgpuContext::select(HeadlessWgpuOptions {
        policy,
        ..Default::default()
    })
    .expect("selected adapter initializes");
    let adapter_max = ctx.adapter().limits().max_texture_dimension_2d;
    assert_eq!(
        ctx.device().limits().max_texture_dimension_2d,
        adapter_max.min(MAX_OFFSCREEN_DIMENSION)
    );

    if adapter_max >= MAX_OFFSCREEN_DIMENSION {
        verify_4k_offscreen_readbacks(&ctx);
        let req_4k_ctx = HeadlessWgpuContext::select_with_limits(
            HeadlessWgpuOptions {
                policy,
                ..Default::default()
            },
            LimitNegotiation::require_4k(),
        )
        .expect("4K-capable adapter satisfies LimitNegotiation::require_4k");
        verify_4k_offscreen_readbacks(&req_4k_ctx);
    } else {
        assert_host_sterile_error(
            HeadlessWgpuContext::select_with_limits(
                HeadlessWgpuOptions {
                    policy,
                    ..Default::default()
                },
                LimitNegotiation::require_4k(),
            )
            .expect_err("sub-4K adapter must refuse LimitNegotiation::require_4k"),
            HeadlessWgpuError::DeviceRequestFailed,
        );
    }

    verify_invalid_and_unattainable_floors_live(policy, BackendMask::PRIMARY);
}

#[test]
fn zero_adapter_and_null_icd_refuse_honestly_with_zero_stderr() {
    for negotiation in [LimitNegotiation::up_to_4k(), LimitNegotiation::require_4k()] {
        let err = HeadlessWgpuContext::select_with_limits(
            HeadlessWgpuOptions {
                backends: BackendMask::EMPTY,
                ..Default::default()
            },
            negotiation,
        )
        .expect_err("BackendMask::EMPTY must return NoAdapter");
        assert_host_sterile_no_adapter_error(err);
    }

    #[cfg(target_os = "linux")]
    {
        let output = spawn_isolated_child(
            "child_limits_linux_null_icd_refusal",
            &[
                ("VK_ICD_FILENAMES", "/dev/null"),
                ("VK_DRIVER_FILES", "/dev/null"),
            ],
        );
        assert_child_succeeded_with_zero_stderr("child_limits_linux_null_icd_refusal", &output);
    }
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "spawned by zero_adapter_and_null_icd_refuse_honestly_with_zero_stderr"]
fn child_limits_linux_null_icd_refusal() {
    let adapters = enumerate_headless_adapters(BackendMask::PRIMARY, DEFAULT_DEVICE_TIMEOUT)
        .expect("enumeration succeeds without panicking when Vulkan ICD is absent");
    assert!(adapters.is_empty(), "expected 0 adapters, got {adapters:?}");

    for policy in [
        AdapterPolicy::PreferHardware,
        AdapterPolicy::PreferSoftware,
        AdapterPolicy::HardwareOnly,
        AdapterPolicy::SoftwareOnly,
    ] {
        assert_host_sterile_no_adapter_error(
            HeadlessWgpuContext::select(HeadlessWgpuOptions {
                policy,
                ..Default::default()
            })
            .expect_err("select must refuse as NoAdapter"),
        );
        assert_host_sterile_no_adapter_error(
            HeadlessWgpuContext::select_with_limits(
                HeadlessWgpuOptions {
                    policy,
                    ..Default::default()
                },
                LimitNegotiation::require_4k(),
            )
            .expect_err("select_with_limits must refuse as NoAdapter"),
        );
    }
}

fn boot_negotiation_fail_session(incremental: bool) -> Session {
    Session::start("lim-rf", || {
        stand::boot_alone(
            || {
                let attr = use_hook(|| {
                    let widget = WgpuViewportWidget::from_raster_fn(
                        WgpuViewportOptions::default(),
                        |_, _, _, _| {
                            let unattainable = LimitNegotiation::with_floor(wgpu::Limits {
                                max_bind_groups: u32::MAX,
                                ..wgpu::Limits::downlevel_defaults()
                            });
                            let err = negotiate_adapter_limits(
                                &wgpu::Limits::downlevel_defaults(),
                                &unattainable,
                            )
                            .expect_err("unattainable floor must refuse");
                            assert_eq!(err, HeadlessWgpuError::DeviceRequestFailed);
                            Err(OffscreenReadbackError::GpuInternalError)
                        },
                    );
                    CustomWidgetAttr::new(widget)
                });
                rsx! {
                    div { id: "lim-root", style: "position: fixed; left: 0; top: 0; width: 400px; height: 300px;",
                        object {
                            id: "lim-vp",
                            style: "position: absolute; left: 20px; top: 20px; display: block; width: 64px; height: 64px;",
                            "data": attr,
                        }
                    }
                }
            },
            || (),
            stand::options(incremental),
        )
    })
    .expect("negotiation-fail session boots")
}

#[derive(Clone, Default)]
struct CommandMetadataRecorder {
    inner: SpanRecorder,
    command_field_schemas: Arc<Mutex<Vec<Vec<&'static str>>>>,
}

impl Subscriber for CommandMetadataRecorder {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        self.inner.enabled(metadata)
    }

    fn new_span(&self, attrs: &Attributes<'_>) -> Id {
        if attrs.metadata().target() == "escher_driver" && attrs.metadata().name() == "command" {
            let names: Vec<&'static str> = attrs
                .metadata()
                .fields()
                .iter()
                .map(|field| field.name())
                .collect();
            lock_unpoison(&self.command_field_schemas).push(names);
        }
        self.inner.new_span(attrs)
    }

    fn record(&self, span: &Id, values: &Record<'_>) {
        self.inner.record(span, values);
    }

    fn record_follows_from(&self, span: &Id, follows: &Id) {
        self.inner.record_follows_from(span, follows);
    }

    fn event(&self, event: &Event<'_>) {
        self.inner.event(event);
    }

    fn enter(&self, span: &Id) {
        self.inner.enter(span);
    }

    fn exit(&self, span: &Id) {
        self.inner.exit(span);
    }
}

#[test]
fn negotiation_failure_in_driver_session_preserves_closed_command_span_and_sterility() {
    for incremental in [false, true] {
        let at = format!("incremental={incremental}");
        let recorder = CommandMetadataRecorder::default();

        tracing::subscriber::with_default(recorder.clone(), || {
            tracing::callsite::rebuild_interest_cache();
            let mut session = boot_negotiation_fail_session(incremental);
            assert_eq!(
                refused(&mut session, &canvas("lim-vp")),
                Some(Cause::RenderFailed),
                "{at}: canvas refuses RenderFailed"
            );
            assert_eq!(
                refused(&mut session, &screenshot()),
                Some(Cause::RenderFailed),
                "{at}: screenshot refuses RenderFailed"
            );
        });

        let schemas = lock_unpoison(&recorder.command_field_schemas);
        assert_eq!(schemas.len(), 2, "{at}: two command spans recorded");
        for fields in schemas.iter() {
            assert_eq!(
                fields.as_slice(),
                &RATIFIED_COMMAND_FIELDS,
                "{at}: command span must keep exact 8 ratified fields"
            );
        }

        let log = lock_unpoison(&recorder.inner.0);
        assert_eq!(log.driver_events, 0, "{at}: zero driver log events");
        let cmd_spans: Vec<_> = log
            .spans
            .iter()
            .enumerate()
            .filter(|(_, s)| s.target == "escher_driver" && s.name == "command")
            .collect();
        assert_eq!(cmd_spans.len(), 2, "{at}: two command spans");
        for (idx, span) in cmd_spans {
            assert!(
                span.fields
                    .iter()
                    .any(|(k, v)| *k == "cause" && v == "render-failed"),
                "{at}: span must record cause=render-failed: {:?}",
                span.fields
            );
            for (k, v) in &span.fields {
                assert!(
                    RATIFIED_COMMAND_FIELDS.contains(k),
                    "{at}: unexpected span field {k:?}"
                );
                for forbidden in FORBIDDEN_HOST_TOKENS {
                    assert!(!v.contains(forbidden), "{at}: {forbidden:?} in {v}");
                }
                assert!(!v.contains("4294967295") && !v.contains("max_bind_groups"));
            }
            let children = log.spans.iter().filter(|s| s.parent == Some(idx)).count();
            assert_eq!(children, 0, "{at}: zero sub-spans under command");
        }
    }

    for rust_log in ["info", "trace"] {
        let output = Command::new(std::env::current_exe().expect("test exe"))
            .args([
                "--ignored",
                "--exact",
                "child_limits_render_failed_telemetry_sink",
                "--nocapture",
            ])
            .env("RUST_LOG", rust_log)
            .output()
            .expect("telemetry sink child runs");
        assert!(
            output.status.success(),
            "RUST_LOG={rust_log} telemetry sink child failed\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
        );
    }
}

#[test]
#[ignore = "spawned by negotiation_failure_in_driver_session_preserves_closed_command_span_and_sterility"]
fn child_limits_render_failed_telemetry_sink() {
    let sink = SinkBuf::default();
    let writer = sink.clone();
    assert_eq!(
        escher_telemetry::init_with_writer(escher_telemetry::service_identity!(), move || {
            writer.clone()
        }),
        Ok(escher_telemetry::InitOutcome::Installed)
    );

    let mut session = boot_negotiation_fail_session(false);
    let start = lock_unpoison(&sink.0).len();
    assert_eq!(
        refused(&mut session, &canvas("lim-vp")),
        Some(Cause::RenderFailed)
    );
    assert_eq!(
        refused(&mut session, &screenshot()),
        Some(Cause::RenderFailed)
    );

    let written = String::from_utf8_lossy(&lock_unpoison(&sink.0)[start..]).into_owned();
    let driver_lines: Vec<&str> = written
        .lines()
        .filter(|line| line.split(' ').nth(2) == Some("escher_driver"))
        .collect();
    assert_eq!(driver_lines.len(), 2, "two command span lines: {written}");
    for line in &driver_lines {
        assert!(line.contains(" span=\"command\" "), "{line}");
        assert!(line.contains(" cause=\"render-failed\" "), "{line}");
        for forbidden in [
            "max_bind_groups",
            "max_buffer_size",
            "4294967295",
            "NVIDIA",
            "llvmpipe",
            "Mesa",
            "/home/",
            "/usr/",
            "\x1b",
        ] {
            assert!(!line.contains(forbidden), "{forbidden:?} in {line}");
        }
    }
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "unconditional Linux Lavapipe 4K limit negotiation witness invoked via -- --ignored --exact"]
fn ci_linux_4k_limits_lavapipe_strict() {
    let output = spawn_isolated_child("child_ci_linux_4k_limits_lavapipe_probe", &[]);
    assert_child_succeeded_with_zero_stderr("child_ci_linux_4k_limits_lavapipe_probe", &output);
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "spawned by ci_linux_4k_limits_lavapipe_strict"]
fn child_ci_linux_4k_limits_lavapipe_probe() {
    let lavapipe = AdapterSummary {
        class: AdapterClass::Software,
        backend: BackendKind::Vulkan,
    };
    let default_ctx = HeadlessWgpuContext::select(HeadlessWgpuOptions {
        policy: AdapterPolicy::SoftwareOnly,
        backends: BackendMask::VULKAN,
        ..Default::default()
    })
    .expect("Linux CI must expose Software Vulkan (Lavapipe) adapter");
    assert_eq!(default_ctx.summary(), lavapipe);
    assert!(
        default_ctx.adapter().limits().max_texture_dimension_2d >= MAX_OFFSCREEN_DIMENSION,
        "Lavapipe must advertise >= 4096 2D texture limit"
    );
    verify_4k_offscreen_readbacks(&default_ctx);

    let strict_ctx = HeadlessWgpuContext::select_with_limits(
        HeadlessWgpuOptions {
            policy: AdapterPolicy::SoftwareOnly,
            backends: BackendMask::VULKAN,
            ..Default::default()
        },
        LimitNegotiation::require_4k(),
    )
    .expect("Lavapipe must satisfy LimitNegotiation::require_4k");
    assert_eq!(strict_ctx.summary(), lavapipe);
    verify_4k_offscreen_readbacks(&strict_ctx);

    verify_invalid_and_unattainable_floors_live(AdapterPolicy::SoftwareOnly, BackendMask::VULKAN);
}
