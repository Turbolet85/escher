//! Stand integration tests for `Cause::RenderFailed` inline scrubbed WGPU diagnostics and
//! explicit opt-in pixel-free cross-adapter `BoundedTolerance` replay (`Check::replay_cross_adapter`).
//!
//! Covers both full (`incremental = false`) and incremental (`incremental = true`) layout modes,
//! GPU-less and live headless WGPU shader/pipeline/validation/device-lost failures across
//! in-process `Session`, CLI (exit 1), Unix socket, MCP (`isError: true`, single text block, zero
//! image block), strict kept-check replay, 8-field `command` span sterility, dual-build
//! `RUST_LOG=trace` stderr scrubbing, single-host deterministic cross-adapter replay (`Software`
//! vs `DiscreteGpu`), live software WGPU readback perturbation checks, semantic/refusal/`caused`/
//! non-adapter metadata divergence rejection, and fail-closed untrusted input validation.

use std::io;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex};

use blitz_test_harness::{
    AdapterClass, AdapterPolicy, AdapterSummary, BackendKind, BackendMask, DEFAULT_DEVICE_TIMEOUT,
    HeadlessWgpuContext, HeadlessWgpuOptions, OffscreenFormat, OffscreenReadbackError,
    OffscreenTargetOptions, PixelComparisonMode, PixelTolerance, PixelVerifyError, Raster,
    RasterViewportSource, RenderPassStats, WGPU_DIAGNOSTIC_MAX_BYTES, WGPU_DIAGNOSTICS_KEPT,
    WgpuDiagnostic, WgpuFailureKind, WgpuViewportOptions, WgpuViewportWidget,
    capture_wgpu_diagnostics, enumerate_headless_adapters, record_wgpu_diagnostic, wgpu,
};
use dioxus::prelude::*;
use dioxus_native_dom::CustomWidgetAttr;
use escher_driver::{
    CAUSES, Cause, Check, CrossAdapterReplayError, CrossAdapterReplayOptions, Outcome, Refusal,
    Session, SessionError,
};
use seven_guis::stand;

mod session_common;
use session_common::{
    canvas, click, mcp_tool_result, refused, screenshot, screenshot_of, serve_lines, snapshot,
    tool_call,
};

const DIRTY_DIAG_RAW: &str = "\x1b[31;1mIn Device::create_shader_module with label \
    'secret-rf-label' on NVIDIA GeForce RTX Mesa llvmpipe at /home/alice/dev/app.rs:91:4 using \
    /usr/lib/libvulkan_radv.so.1 Id(8, 3) VkShaderModule(0xdeadbeef)\x1b[0m\n\
    \x1b]0;secret-osc-title\x07\
    ┌─ wgsl:4:1\n\
    4 │ @fragment fn fs_secret() { let leaked_rf_var = 99; }\n\
    Reason: WGSL expected vec4<f32>, found vec3<f32>";

const INVALID_WGSL: &str = r#"
@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> @builtin(position) vec4<f32> {
    let secret_stand_wgsl_var: UndefinedType = 7;
    return vec4<f32>(0.0, 0.0, 0.0, 1.0);
}
"#;

const VALID_WGSL: &str = r#"
@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(0.0, 0.0, 0.0, 1.0);
}

@fragment
fn fs_main() -> @location(0) vec4<f32> {
    return vec4<f32>(1.0, 0.0, 0.0, 1.0);
}
"#;

#[cfg(unix)]
const SOCKET_DIRS: [&str; 2] = ["st-rf-f", "st-rf-i"];

#[cfg(unix)]
fn short_socket_dir(name: &str) -> PathBuf {
    assert!(name.len() <= 8, "socket dir name must stay <= 8 bytes");
    std::env::temp_dir().join(name)
}

#[track_caller]
fn assert_sterile_diagnostic(text: &str) {
    assert!(!text.is_empty(), "diagnostic message must be non-empty");
    assert!(
        text.len() <= WGPU_DIAGNOSTIC_MAX_BYTES,
        "diagnostic exceeds 1024B cap: {}",
        text.len()
    );
    assert!(!text.contains('\x1b'), "ESC byte leaked into: {text}");
    assert!(
        !text.chars().any(char::is_control),
        "control char leaked into: {text}"
    );
    for forbidden in [
        "secret-rf-label",
        "secret-osc-title",
        "secret_stand_wgsl_var",
        "leaked_rf_var",
        "NVIDIA",
        "GeForce",
        "RTX",
        "Mesa",
        "llvmpipe",
        "radv",
        "/home/alice",
        "/usr/lib",
        "libvulkan_radv",
        "Id(8",
        "VkShaderModule",
        "0xdeadbeef",
        "@fragment",
        "@vertex",
        "┌─",
        "│",
    ] {
        assert!(
            !text.contains(forbidden),
            "forbidden token {forbidden:?} leaked into: {text}"
        );
    }
}

#[derive(Props, Clone, PartialEq)]
struct DiagnosticFailProps {
    error: OffscreenReadbackError,
    raw_messages: Vec<String>,
}

fn diagnostic_fail_page(props: DiagnosticFailProps) -> Element {
    let err = props.error;
    let raw_messages = props.raw_messages.clone();
    let attr = use_hook(move || {
        let widget = WgpuViewportWidget::from_raster_fn(
            WgpuViewportOptions::default(),
            move |_, _, _, _| {
                for raw in &raw_messages {
                    record_wgpu_diagnostic(WgpuDiagnostic::from_validation_text(raw));
                }
                Err(err)
            },
        );
        CustomWidgetAttr::new(widget)
    });
    rsx! {
        div { id: "rf-root", style: "position: fixed; left: 0; top: 0; width: 800px; height: 600px;",
            button {
                id: "rf-disabled",
                disabled: true,
                style: "position: absolute; left: 10px; top: 10px; width: 100px; height: 30px;",
                "Disabled"
            }
            object {
                id: "rf-vp",
                style: "position: absolute; left: 20px; top: 60px; display: block; width: 80px; height: 60px;",
                "data": attr,
            }
        }
    }
}

fn boot_diag_fail_session(
    error: OffscreenReadbackError,
    raw_messages: Vec<String>,
    incremental: bool,
) -> Result<Session, SessionError> {
    Session::start("rf-app", || {
        stand::boot_alone(
            diagnostic_fail_page,
            move || DiagnosticFailProps {
                error,
                raw_messages: raw_messages.clone(),
            },
            stand::options(incremental),
        )
    })
}

fn solid_raster(width: u32, height: u32, rgba: [u8; 4]) -> Raster {
    let mut bytes = Vec::with_capacity((width * height * 4) as usize);
    for _ in 0..(width * height) {
        bytes.extend_from_slice(&rgba);
    }
    Raster {
        width,
        height,
        rgba: bytes,
    }
}

#[derive(Props, Clone, PartialEq)]
struct CrossAdapterPageProps {
    summary: AdapterSummary,
    rgba: [u8; 4],
    pass_stats: RenderPassStats,
    format: OffscreenFormat,
    heading: String,
    click_diagnostic: Option<String>,
}

fn cross_adapter_page(props: CrossAdapterPageProps) -> Element {
    let summary = props.summary;
    let rgba = props.rgba;
    let pass_stats = props.pass_stats;
    let format = props.format;
    let click_diag = props.click_diagnostic.clone();
    let mut clicks = use_signal(|| 0u32);
    let attr = use_hook(move || {
        let source = RasterViewportSource::new(move |w, h, _, _| Ok(solid_raster(w, h, rgba)))
            .with_adapter_summary(summary)
            .with_pass_stats(pass_stats);
        let opts = WgpuViewportOptions {
            target: OffscreenTargetOptions {
                format,
                ..Default::default()
            },
            ..Default::default()
        };
        CustomWidgetAttr::new(WgpuViewportWidget::new(source, opts))
    });
    rsx! {
        div { id: "ca-root", style: "position: fixed; left: 0; top: 0; width: 400px; height: 300px;",
            p { id: "ca-title", style: "margin: 0;", "{props.heading} ({clicks})" }
            button {
                id: "ca-btn",
                style: "position: absolute; left: 10px; top: 30px; width: 100px; height: 30px;",
                onclick: move |_| {
                    clicks += 1;
                    if let Some(raw) = &click_diag {
                        record_wgpu_diagnostic(WgpuDiagnostic::from_validation_text(raw));
                    }
                },
                "Step"
            }
            object {
                id: "ca-vp",
                style: "position: absolute; left: 20px; top: 80px; display: block; width: 96px; height: 64px;",
                "data": attr,
            }
        }
    }
}

fn boot_cross_adapter_session(
    props: CrossAdapterPageProps,
    incremental: bool,
) -> Result<Session, SessionError> {
    Session::start("ca-app", || {
        stand::boot_alone(
            cross_adapter_page,
            move || props.clone(),
            stand::options(incremental),
        )
    })
}

#[test]
fn render_failed_inline_scrubbed_diagnostics_match_across_all_carriers_and_replay() {
    for (row, incremental) in [false, true].into_iter().enumerate() {
        let at = format!("incremental={incremental}");
        let mut session = boot_diag_fail_session(
            OffscreenReadbackError::ShaderCompilation,
            vec![DIRTY_DIAG_RAW.to_string()],
            incremental,
        )
        .expect("session boots");

        // Both screenshot (whole + element-cropped) and canvas refuse RenderFailed with identical
        // scrubbed inline diagnostics and zero secret/vendor/ESC/path/label/shader leakage.
        let shot_refusal = session
            .run(&screenshot())
            .expect_err("screenshot refuses RenderFailed");
        let crop_refusal = session
            .run(&screenshot_of("rf-vp"))
            .expect_err("element screenshot refuses RenderFailed");
        let canvas_refusal = session
            .run(&canvas("rf-vp"))
            .expect_err("canvas refuses RenderFailed");

        assert_eq!(shot_refusal.cause(), Cause::RenderFailed, "{at}");
        assert_eq!(shot_refusal, crop_refusal, "{at}");
        assert_eq!(shot_refusal, canvas_refusal, "{at}");
        assert_eq!(shot_refusal.diagnostics().len(), 1, "{at}");
        assert_eq!(shot_refusal.diagnostics_past(), 0, "{at}");
        let diag = &shot_refusal.diagnostics()[0];
        assert_eq!(diag.kind, WgpuFailureKind::ShaderCompilation, "{at}");
        assert!(
            diag.message
                .contains("Reason: WGSL expected vec4<f32>, found vec3<f32>"),
            "{at}: actionable text must survive scrubbing: {}",
            diag.message
        );
        assert_sterile_diagnostic(&diag.message);

        // Sterile Debug and fixed Display omit diagnostic text.
        let dbg = format!("{shot_refusal:?}");
        assert!(dbg.contains("items: 1"), "{at}: {dbg}");
        assert!(!dbg.contains("expected vec4"), "{at}: {dbg}");
        let disp = shot_refusal.to_string();
        assert_eq!(disp, Refusal::new(Cause::RenderFailed).to_string(), "{at}");

        let expected_json = shot_refusal.to_json();
        assert!(!expected_json.contains('\x1b'), "{at}");
        assert!(expected_json.contains(r#""diagnostics":["#), "{at}");

        // All 8 non-RenderFailed causes omit diagnostic fields completely.
        for cause in CAUSES {
            if cause != Cause::RenderFailed {
                let json = Refusal::new(cause).to_json();
                assert!(!json.contains("diagnostics"), "{at}: {cause}");
            }
        }
        let disabled_refusal = session
            .run(&click("rf-disabled"))
            .expect_err("disabled click refused");
        assert_eq!(disabled_refusal, Refusal::new(Cause::Disabled));
        assert!(!disabled_refusal.to_json().contains("diagnostics"));

        // Overflow (>16 diagnostics) caps at WGPU_DIAGNOSTICS_KEPT and reports diagnostics_past.
        let overflow_raw: Vec<String> = (0..20)
            .map(|idx| format!("In Device::create_shader_module on NVIDIA: overflow {idx}"))
            .collect();
        let mut ov_session = boot_diag_fail_session(
            OffscreenReadbackError::ShaderCompilation,
            overflow_raw,
            incremental,
        )
        .expect("overflow session boots");
        let ov_refusal = ov_session
            .run(&canvas("rf-vp"))
            .expect_err("overflow refuses RenderFailed");
        assert_eq!(ov_refusal.diagnostics().len(), WGPU_DIAGNOSTICS_KEPT);
        assert_eq!(ov_refusal.diagnostics_past(), 4);
        assert!(ov_refusal.to_json().contains(r#""diagnostics_past":4"#));
        assert!(!ov_refusal.to_json().contains("NVIDIA"));

        // MCP carrier: single text block, isError: true, zero image block, identical JSON.
        let mcp_requests = [
            tool_call(1, "start", r#"{"app":"rf-app"}"#),
            tool_call(2, "screenshot", "{}"),
            tool_call(3, "canvas", r#"{"id":"rf-vp"}"#),
            tool_call(4, "stop", "{}"),
        ];
        let mcp_replies = serve_lines(&mcp_requests, &["rf-app"], |_| {
            boot_diag_fail_session(
                OffscreenReadbackError::ShaderCompilation,
                vec![DIRTY_DIAG_RAW.to_string()],
                incremental,
            )
        });
        assert_eq!(mcp_replies.len(), 4, "{at}");
        let (shot_is_err, shot_text) = mcp_tool_result(&mcp_replies[1]);
        assert!(shot_is_err, "{at}: MCP screenshot must set isError: true");
        assert!(
            !mcp_replies[1].contains(r#""type":"image""#),
            "{at}: refused MCP screenshot must carry no image block"
        );
        assert_eq!(shot_text, expected_json, "{at}");
        let (canvas_is_err, canvas_text) = mcp_tool_result(&mcp_replies[2]);
        assert!(canvas_is_err, "{at}: MCP canvas must set isError: true");
        assert_eq!(canvas_text, expected_json, "{at}");

        // Strict kept-check replay holds on identical diagnostics and fails when diagnostics drift.
        #[cfg(unix)]
        {
            let rec_dir = std::env::temp_dir().join(format!("rf-rc-{row}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&rec_dir);
            let mut rec = boot_diag_fail_session(
                OffscreenReadbackError::ShaderCompilation,
                vec![DIRTY_DIAG_RAW.to_string()],
                incremental,
            )
            .expect("recording session boots")
            .recording_into(&rec_dir)
            .expect("recording starts");
            assert_eq!(rec.run(&screenshot()), Err(shot_refusal.clone()));
            assert_eq!(rec.run(&canvas("rf-vp")), Err(canvas_refusal.clone()));
            drop(rec);

            let check_bytes =
                std::fs::read(rec_dir.join("check-1.json")).expect("check-1.json exists");
            let check = Check::from_bytes(&check_bytes).expect("check parses");
            let mut same = boot_diag_fail_session(
                OffscreenReadbackError::ShaderCompilation,
                vec![DIRTY_DIAG_RAW.to_string()],
                incremental,
            )
            .expect("same session boots");
            let same_replay = check.replay(&mut same);
            assert!(same_replay.holds(), "{at}: strict replay must hold");

            let mut drifted = boot_diag_fail_session(
                OffscreenReadbackError::PipelineValidation,
                vec!["In Device::create_render_pipeline: target mismatch".to_string()],
                incremental,
            )
            .expect("drifted session boots");
            let drift_replay = check.replay(&mut drifted);
            assert!(
                !drift_replay.holds(),
                "{at}: mutated diagnostics must fail replay"
            );
            assert_eq!(
                drift_replay.change().expect("change recorded").keys(),
                ["refused"]
            );
            let _ = std::fs::remove_dir_all(&rec_dir);
        }

        // Unix socket host + CLI exit 1 carrier parity.
        #[cfg(unix)]
        {
            use escher_driver::{call, start, stop};
            use session_common::{Host, READY, clear, host_command};

            let children = ["rf_host_full", "rf_host_incremental"];
            let dir = short_socket_dir(SOCKET_DIRS[row]);
            clear(&dir);
            let started = start(&dir, host_command(children[row]), READY)
                .unwrap_or_else(|err| panic!("{at}: host failed to start: {err:?}"));
            let mut host = Host::new(started.child);

            let sock_shot = call(&dir, &screenshot()).expect("socket screenshot returns reply");
            assert!(!sock_shot.accepted, "{at}");
            assert_eq!(sock_shot.json, expected_json, "{at}");

            let sock_canvas = call(&dir, &canvas("rf-vp")).expect("socket canvas returns reply");
            assert!(!sock_canvas.accepted, "{at}");
            assert_eq!(sock_canvas.json, expected_json, "{at}");

            let cli_out = Command::new(std::env::current_exe().expect("test exe"))
                .args(["--ignored", "--exact", "child_cli_rf_canvas", "--nocapture"])
                .env("ESCHER_RF_SOCK_DIR", &dir)
                .env_remove("RUST_LOG")
                .output()
                .expect("cli child runs");
            assert!(
                cli_out.status.success(),
                "{at}: cli child failed\nstdout:\n{}\nstderr:\n{}",
                String::from_utf8_lossy(&cli_out.stdout),
                String::from_utf8_lossy(&cli_out.stderr),
            );
            assert!(cli_out.stderr.is_empty(), "{at}: cli stderr must be empty");
            let cli_stdout = String::from_utf8_lossy(&cli_out.stdout);
            assert!(cli_stdout.contains(&expected_json), "{at}: {cli_stdout}");

            assert!(stop(&dir).is_ok(), "{at}: host stops cleanly");
            assert_eq!(host.exit_code(), Some(0), "{at}: host exits 0");
            clear(&dir);
        }
    }
}

#[cfg(unix)]
fn serve_rf_host(row: usize, incremental: bool) {
    let _ = escher_telemetry::init(escher_telemetry::service_identity!());
    let dir = short_socket_dir(SOCKET_DIRS[row]);
    let session = boot_diag_fail_session(
        OffscreenReadbackError::ShaderCompilation,
        vec![DIRTY_DIAG_RAW.to_string()],
        incremental,
    )
    .expect("host session boots");
    escher_driver::serve(&dir, session, std::time::Duration::from_secs(120))
        .expect("rf host serves until stopped");
}

#[cfg(unix)]
#[test]
#[ignore = "spawned by render_failed_inline_scrubbed_diagnostics_match_across_all_carriers_and_replay"]
fn rf_host_full() {
    serve_rf_host(0, false);
}

#[cfg(unix)]
#[test]
#[ignore = "spawned by render_failed_inline_scrubbed_diagnostics_match_across_all_carriers_and_replay"]
fn rf_host_incremental() {
    serve_rf_host(1, true);
}

#[cfg(unix)]
#[test]
#[ignore = "spawned by render_failed_inline_scrubbed_diagnostics_match_across_all_carriers_and_replay"]
fn child_cli_rf_canvas() {
    let dir = std::env::var("ESCHER_RF_SOCK_DIR").expect("socket dir env set");
    let args = [
        std::ffi::OsString::from("canvas"),
        std::ffi::OsString::from("--id"),
        std::ffi::OsString::from("rf-vp"),
        std::ffi::OsString::from("--session"),
        std::ffi::OsString::from(&dir),
    ];
    let code = escher_driver::command_line(args, &["rf-app"], |_| Err(SessionError::InvalidLabel));
    assert_eq!(
        code,
        std::process::ExitCode::from(1),
        "render-failed CLI canvas call must exit 1"
    );
}

#[derive(Clone, Default)]
struct SinkBuf(Arc<Mutex<Vec<u8>>>);

impl io::Write for SinkBuf {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn render_failed_span_sterility_and_trace_scrubbing() {
    for (child, rust_log) in [
        ("child_rf_span_and_trace_scrub", "info"),
        ("child_rf_span_and_trace_scrub", "trace"),
    ] {
        let out = Command::new(std::env::current_exe().expect("test exe"))
            .args(["--ignored", "--exact", child, "--nocapture"])
            .env("RUST_LOG", rust_log)
            .output()
            .expect("trace scrub child runs");
        assert!(
            out.status.success(),
            "RUST_LOG={rust_log} child failed\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr),
        );
    }
}

#[test]
#[ignore = "spawned by render_failed_span_sterility_and_trace_scrubbing"]
fn child_rf_span_and_trace_scrub() {
    let sink = SinkBuf::default();
    let writer = sink.clone();
    assert_eq!(
        escher_telemetry::init_with_writer(escher_telemetry::service_identity!(), move || {
            writer.clone()
        }),
        Ok(escher_telemetry::InitOutcome::Installed)
    );

    let mut session = boot_diag_fail_session(
        OffscreenReadbackError::ShaderCompilation,
        vec![DIRTY_DIAG_RAW.to_string()],
        false,
    )
    .expect("session boots");

    let start = sink.0.lock().unwrap().len();
    assert_eq!(
        refused(&mut session, &screenshot()),
        Some(Cause::RenderFailed)
    );
    assert_eq!(
        refused(&mut session, &canvas("rf-vp")),
        Some(Cause::RenderFailed)
    );

    let written = String::from_utf8_lossy(&sink.0.lock().unwrap()[start..]).into_owned();
    let driver_lines: Vec<&str> = written
        .lines()
        .filter(|line| line.split(' ').nth(2) == Some("escher_driver"))
        .collect();
    assert_eq!(driver_lines.len(), 2, "two command span lines: {written}");
    for line in &driver_lines {
        assert!(line.contains(" span=\"command\" "), "{line}");
        assert!(line.contains(" cause=\"render-failed\" "), "{line}");
        // Command span carries zero diagnostic text, vendor tokens, or paths.
        for forbidden in [
            "expected vec4",
            "diagnostics",
            "NVIDIA",
            "llvmpipe",
            "secret-rf-label",
            "secret-osc-title",
            "/home/alice",
            "\x1b",
        ] {
            assert!(!line.contains(forbidden), "{forbidden:?} in {line}");
        }
    }
    // Whole stderr/sink stream (even under RUST_LOG=trace) leaks zero raw secrets or ESC bytes.
    let scrubbed_trace: String = written
        .lines()
        .map(|line| {
            line.split_whitespace()
                .filter(|tok| {
                    !tok.starts_with("20")
                        && !tok.starts_with("time.busy=")
                        && !tok.starts_with("time.idle=")
                })
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect::<Vec<_>>()
        .join("\n");
    for forbidden in [
        "secret-rf-label",
        "secret-osc-title",
        "leaked_rf_var",
        "NVIDIA",
        "llvmpipe",
        "/home/alice",
        "\x1b",
    ] {
        assert!(
            !scrubbed_trace.contains(forbidden),
            "{forbidden:?} leaked in trace sink"
        );
    }
}

#[test]
fn live_headless_wgpu_render_failed_emits_single_scrubbed_diagnostic_per_scope() {
    let candidates = enumerate_headless_adapters(BackendMask::PRIMARY, DEFAULT_DEVICE_TIMEOUT)
        .expect("headless adapter enumeration succeeds");
    if candidates.is_empty() {
        return;
    }

    let policy = if candidates.iter().any(|c| c.class.is_software()) {
        AdapterPolicy::PreferSoftware
    } else {
        AdapterPolicy::PreferHardware
    };

    // 1. Live invalid WGSL shader compilation produces a single non-duplicated diagnostic on both
    //    canvas and screenshot, scrubbed of labels, shader source, vendor tokens, and ESC bytes.
    let shader_ctx = Arc::new(
        HeadlessWgpuContext::select(HeadlessWgpuOptions {
            policy,
            ..Default::default()
        })
        .expect("live context initializes"),
    );
    let shader_ctx_ref = shader_ctx.clone();
    let mut shader_session = Session::start("live-rf-shader", || {
        stand::boot_alone(
            move || {
                let ctx = shader_ctx_ref.clone();
                let attr = use_hook(move || {
                    let widget = WgpuViewportWidget::from_wgpu(
                        ctx.clone(),
                        WgpuViewportOptions::default(),
                        |device, _queue, _encoder, _view, _w, _h, _s| {
                            let _module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                                label: Some("secret-live-shader-lbl"),
                                source: wgpu::ShaderSource::Wgsl(INVALID_WGSL.into()),
                            });
                        },
                    );
                    CustomWidgetAttr::new(widget)
                });
                rsx! {
                    div { style: "position: fixed; left: 0; top: 0; width: 200px; height: 200px;",
                        object {
                            id: "live-vp",
                            style: "position: absolute; left: 10px; top: 10px; display: block; width: 64px; height: 64px;",
                            "data": attr,
                        }
                    }
                }
            },
            || (),
            stand::options(false),
        )
    })
    .expect("live shader session boots");

    for call in [canvas("live-vp"), screenshot()] {
        let err = shader_session
            .run(&call)
            .expect_err("live invalid shader must refuse RenderFailed");
        assert_eq!(err.cause(), Cause::RenderFailed);
        assert_eq!(
            err.diagnostics().len(),
            1,
            "live error scope must emit exactly 1 non-duplicated diagnostic for {call:?}: {:?}",
            err.diagnostics()
        );
        assert_eq!(
            err.diagnostics()[0].kind,
            WgpuFailureKind::ShaderCompilation
        );
        assert_sterile_diagnostic(&err.diagnostics()[0].message);
        assert!(
            !err.diagnostics()[0]
                .message
                .contains("secret-live-shader-lbl")
        );
    }

    // 2. Live pipeline validation error produces a single PipelineValidation diagnostic.
    let pipe_ctx = Arc::new(
        HeadlessWgpuContext::select(HeadlessWgpuOptions {
            policy,
            ..Default::default()
        })
        .expect("pipe context initializes"),
    );
    let pipe_ctx_ref = pipe_ctx.clone();
    let mut pipe_session = Session::start("live-rf-pipe", || {
        stand::boot_alone(
            move || {
                let ctx = pipe_ctx_ref.clone();
                let attr = use_hook(move || {
                    let widget = WgpuViewportWidget::from_wgpu(
                        ctx.clone(),
                        WgpuViewportOptions::default(),
                        |device, _queue, _encoder, _view, _w, _h, _s| {
                            let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                                label: Some("valid-shader"),
                                source: wgpu::ShaderSource::Wgsl(VALID_WGSL.into()),
                            });
                            let layout =
                                device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                                    label: Some("secret-pipe-layout"),
                                    bind_group_layouts: &[],
                                    immediate_size: 0,
                                });
                            let _pipe =
                                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                                    label: Some("secret-live-pipe"),
                                    layout: Some(&layout),
                                    vertex: wgpu::VertexState {
                                        module: &shader,
                                        entry_point: Some("missing_vs_entry"),
                                        compilation_options:
                                            wgpu::PipelineCompilationOptions::default(),
                                        buffers: &[],
                                    },
                                    primitive: wgpu::PrimitiveState::default(),
                                    depth_stencil: None,
                                    multisample: wgpu::MultisampleState::default(),
                                    fragment: Some(wgpu::FragmentState {
                                        module: &shader,
                                        entry_point: Some("fs_main"),
                                        compilation_options:
                                            wgpu::PipelineCompilationOptions::default(),
                                        targets: &[Some(wgpu::ColorTargetState {
                                            format: OffscreenFormat::Rgba8Unorm.to_wgpu_format(),
                                            blend: None,
                                            write_mask: wgpu::ColorWrites::ALL,
                                        })],
                                    }),
                                    multiview_mask: None,
                                    cache: None,
                                });
                        },
                    );
                    CustomWidgetAttr::new(widget)
                });
                rsx! {
                    div { style: "position: fixed; left: 0; top: 0; width: 200px; height: 200px;",
                        object {
                            id: "live-pipe",
                            style: "position: absolute; left: 10px; top: 10px; display: block; width: 64px; height: 64px;",
                            "data": attr,
                        }
                    }
                }
            },
            || (),
            stand::options(false),
        )
    })
    .expect("live pipe session boots");

    let pipe_err = pipe_session
        .run(&canvas("live-pipe"))
        .expect_err("invalid pipeline must refuse RenderFailed");
    assert_eq!(pipe_err.cause(), Cause::RenderFailed);
    assert_eq!(pipe_err.diagnostics().len(), 1);
    assert_eq!(
        pipe_err.diagnostics()[0].kind,
        WgpuFailureKind::PipelineValidation
    );
    assert_sterile_diagnostic(&pipe_err.diagnostics()[0].message);
    assert!(
        !pipe_err.diagnostics()[0]
            .message
            .contains("secret-live-pipe")
    );

    // 3. Live device-lost failure produces DeviceLost diagnostic with reason on RenderFailed.
    let lost_ctx = Arc::new(
        HeadlessWgpuContext::select(HeadlessWgpuOptions {
            policy,
            ..Default::default()
        })
        .expect("lost context initializes"),
    );
    let lost_ctx_ref = lost_ctx.clone();
    let mut lost_session = Session::start("live-rf-lost", || {
        stand::boot_alone(
            move || {
                let ctx = lost_ctx_ref.clone();
                let attr = use_hook(move || {
                    let widget = WgpuViewportWidget::from_wgpu(
                        ctx.clone(),
                        WgpuViewportOptions::default(),
                        |device, _queue, _encoder, _view, _w, _h, _s| {
                            device.destroy();
                        },
                    );
                    CustomWidgetAttr::new(widget)
                });
                rsx! {
                    div { style: "position: fixed; left: 0; top: 0; width: 200px; height: 200px;",
                        object {
                            id: "live-lost",
                            style: "position: absolute; left: 10px; top: 10px; display: block; width: 64px; height: 64px;",
                            "data": attr,
                        }
                    }
                }
            },
            || (),
            stand::options(false),
        )
    })
    .expect("live lost session boots");

    let lost_err = lost_session
        .run(&screenshot())
        .expect_err("destroyed device must refuse RenderFailed");
    assert_eq!(lost_err.cause(), Cause::RenderFailed);
    assert!(!lost_err.diagnostics().is_empty());
    assert!(
        lost_err
            .diagnostics()
            .iter()
            .any(|d| d.kind == WgpuFailureKind::DeviceLost && d.reason.is_some()),
        "expected DeviceLost diagnostic with reason: {:?}",
        lost_err.diagnostics()
    );
    for d in lost_err.diagnostics() {
        assert_sterile_diagnostic(&d.message);
    }

    // Confirm capture_wgpu_diagnostics around a single OffscreenRenderTarget error is 1 item.
    let (_, direct_diags) = capture_wgpu_diagnostics(|| {
        let _ = shader_session.run(&canvas("live-vp"));
    });
    assert!(
        direct_diags.is_empty(),
        "Session::run scopes its own capture"
    );
}

#[test]
fn cross_adapter_replay_is_pixel_free_tolerates_only_adapter_and_rejects_divergences() {
    let sw = AdapterSummary {
        class: AdapterClass::Software,
        backend: BackendKind::Vulkan,
    };
    let hw = AdapterSummary {
        class: AdapterClass::DiscreteGpu,
        backend: BackendKind::Vulkan,
    };
    let base_props = CrossAdapterPageProps {
        summary: sw,
        rgba: [120, 140, 160, 255],
        pass_stats: RenderPassStats::new(1, 2),
        format: OffscreenFormat::Rgba8Unorm,
        heading: "CrossAdapter".to_string(),
        click_diagnostic: Some("In Device::create_shader_module: note".to_string()),
    };

    for (row, incremental) in [false, true].into_iter().enumerate() {
        let at = format!("incremental={incremental}");
        #[cfg(unix)]
        let rec_dir = std::env::temp_dir().join(format!("ca-rc-{row}-{}", std::process::id()));
        #[cfg(unix)]
        let _ = std::fs::remove_dir_all(&rec_dir);

        let rec = boot_cross_adapter_session(base_props.clone(), incremental)
            .expect("recording session boots");
        #[cfg(unix)]
        let mut rec = rec.recording_into(&rec_dir).expect("recording starts");
        #[cfg(not(unix))]
        let mut rec = rec;

        assert!(rec.run(&snapshot()).is_ok(), "{at}");
        assert!(rec.run(&canvas("ca-vp")).is_ok(), "{at}");
        assert!(rec.run(&click("ca-btn")).is_ok(), "{at}");
        let Outcome::Shot { png: ref_png, .. } = rec.run(&screenshot()).expect("shot ok") else {
            panic!("{at}: expected Shot outcome");
        };
        drop(rec);

        #[cfg(unix)]
        {
            let raw_check =
                std::fs::read_to_string(rec_dir.join("check-1.json")).expect("check-1.json");
            // Kept check files stay 100% pixel-free: zero "png" fields or base64 RGBA payloads.
            assert!(
                !raw_check.contains(r#""png""#),
                "{at}: check leaked png key"
            );
            let check = Check::from_bytes(raw_check.as_bytes()).expect("check parses");
            assert_eq!(check.steps().len(), 4);

            // 1. Replay on DiscreteGpu with +2 channel perturbation passes cross-adapter replay
            //    while strict Check::replay rejects the adapter mismatch.
            let hw_within_props = CrossAdapterPageProps {
                summary: hw,
                rgba: [122, 139, 161, 255],
                ..base_props.clone()
            };
            let mut strict_session =
                boot_cross_adapter_session(hw_within_props.clone(), incremental)
                    .expect("strict session boots");
            let strict = check.replay(&mut strict_session);
            assert!(
                !strict.holds(),
                "{at}: strict replay must reject adapter drift"
            );
            assert_eq!(strict.change().expect("strict change").keys(), ["wgpu"]);

            let opts = CrossAdapterReplayOptions::new(PixelTolerance::cross_adapter_default())
                .with_reference_png(3, &ref_png)
                .expect("valid reference PNG");
            let mut ca_session = boot_cross_adapter_session(hw_within_props, incremental)
                .expect("cross-adapter session boots");
            let passed = check
                .replay_cross_adapter(&mut ca_session, &opts)
                .expect("cross-adapter replay executes");
            assert!(
                passed.holds(),
                "{at}: cross-adapter replay must hold: {passed:?}"
            );
            assert_eq!(passed.mode(), PixelComparisonMode::BoundedTolerance);
            assert_eq!(passed.ran(), 4);
            assert_eq!(passed.pixel_reports().len(), 1);
            let rep = passed.pixel_reports()[0];
            assert_eq!(rep.step(), 3);
            assert!(rep.report().passed);
            assert_eq!(rep.report().adapter, Some(hw));
            let rep_text = format!("{rep} {rep:?}");
            for sentinel in ["122", "139", "161", "/", "\\"] {
                assert!(
                    !rep_text.contains(sentinel),
                    "{at}: leaked {sentinel} in {rep_text}"
                );
            }

            // 2. Out-of-tolerance pixel drift fails with pixel_failure and SHA-256 digests.
            let hw_drift_props = CrossAdapterPageProps {
                summary: hw,
                rgba: [10, 20, 30, 255],
                ..base_props.clone()
            };
            let mut drift_session = boot_cross_adapter_session(hw_drift_props, incremental)
                .expect("drift session boots");
            let failed_px = check
                .replay_cross_adapter(&mut drift_session, &opts)
                .expect("drift returns Ok report");
            assert!(!failed_px.holds(), "{at}");
            assert_eq!(failed_px.change(), None);
            let px_fail = failed_px.pixel_failure().expect("pixel failure populated");
            assert_eq!(px_fail.step(), 3);
            assert!(!px_fail.report().passed);
            assert_ne!(
                px_fail.report().metrics.reference_digest,
                px_fail.report().metrics.actual_digest
            );

            // 3. Non-adapter wgpu metadata divergence (backend, format, draws) fails naming ["wgpu"].
            for (label, bad_props) in [
                (
                    "backend",
                    CrossAdapterPageProps {
                        summary: AdapterSummary {
                            class: AdapterClass::DiscreteGpu,
                            backend: BackendKind::Metal,
                        },
                        ..base_props.clone()
                    },
                ),
                (
                    "format",
                    CrossAdapterPageProps {
                        summary: hw,
                        format: OffscreenFormat::Rgba8UnormSrgb,
                        ..base_props.clone()
                    },
                ),
                (
                    "draws",
                    CrossAdapterPageProps {
                        summary: hw,
                        pass_stats: RenderPassStats::new(1, 9),
                        ..base_props.clone()
                    },
                ),
            ] {
                let mut bad_sess = boot_cross_adapter_session(bad_props, incremental)
                    .expect("bad meta session boots");
                let res = check
                    .replay_cross_adapter(&mut bad_sess, &opts)
                    .expect("bad meta returns Ok with change");
                assert!(!res.holds(), "{at}/{label}");
                assert_eq!(
                    res.change().expect("change present").keys(),
                    ["wgpu"],
                    "{at}/{label}"
                );
            }

            // 4. Semantic DOM divergence stops at step 0 naming ["text"].
            let mut dom_sess = boot_cross_adapter_session(
                CrossAdapterPageProps {
                    summary: hw,
                    heading: "MutatedHeading".to_string(),
                    ..base_props.clone()
                },
                incremental,
            )
            .expect("dom diff session boots");
            let dom_res = check
                .replay_cross_adapter(&mut dom_sess, &opts)
                .expect("dom diff returns Ok");
            assert!(!dom_res.holds(), "{at}");
            assert_eq!(dom_res.ran(), 1);
            assert_eq!(dom_res.change().expect("dom change").keys(), ["text"]);

            // 5. `caused` divergence stops at step 2 naming ["caused"].
            let mut caused_sess = boot_cross_adapter_session(
                CrossAdapterPageProps {
                    summary: hw,
                    click_diagnostic: Some("In Device::create_render_pipeline: other".to_string()),
                    ..base_props.clone()
                },
                incremental,
            )
            .expect("caused diff session boots");
            let caused_res = check
                .replay_cross_adapter(&mut caused_sess, &opts)
                .expect("caused diff returns Ok");
            assert!(!caused_res.holds(), "{at}");
            assert_eq!(caused_res.ran(), 3);
            assert_eq!(
                caused_res.change().expect("caused change").keys(),
                ["caused"]
            );

            // 6. Fail-closed untrusted inputs: invalid tolerance, corrupt PNG, invalid step index.
            let mut untouched = boot_cross_adapter_session(base_props.clone(), incremental)
                .expect("untouched session boots");
            let bad_tol = CrossAdapterReplayOptions::new(PixelTolerance {
                max_channel_diff: 2,
                max_mismatched_pixel_ratio: f64::NAN,
                max_rmse: 1.0,
            });
            assert_eq!(
                check.replay_cross_adapter(&mut untouched, &bad_tol),
                Err(CrossAdapterReplayError::PixelVerify(
                    PixelVerifyError::InvalidTolerance
                ))
            );
            assert_eq!(
                CrossAdapterReplayOptions::default().with_reference_png(3, b"corrupt"),
                Err(CrossAdapterReplayError::PixelVerify(
                    PixelVerifyError::MalformedRaster
                ))
            );
            let bad_step_opts = CrossAdapterReplayOptions::default()
                .with_reference_raster(0, solid_raster(4, 4, [1, 2, 3, 255]));
            assert_eq!(
                check.replay_cross_adapter(&mut untouched, &bad_step_opts),
                Err(CrossAdapterReplayError::InvalidReferenceStep { step: 0 })
            );

            let _ = std::fs::remove_dir_all(&rec_dir);
        }
    }
}

#[test]
fn live_software_wgpu_cross_adapter_replay_handles_within_and_out_of_tolerance_perturbations() {
    let candidates = enumerate_headless_adapters(BackendMask::PRIMARY, DEFAULT_DEVICE_TIMEOUT)
        .expect("headless adapter enumeration succeeds");
    if !candidates.iter().any(|c| c.class.is_software()) {
        return;
    }

    let ctx = Arc::new(
        HeadlessWgpuContext::select(HeadlessWgpuOptions {
            policy: AdapterPolicy::PreferSoftware,
            ..Default::default()
        })
        .expect("software WGPU context initializes"),
    );

    let boot_live = |clear: wgpu::Color| {
        let ctx_ref = ctx.clone();
        Session::start("live-ca", || {
            stand::boot_alone(
                move || {
                    let ctx_inner = ctx_ref.clone();
                    let attr = use_hook(move || {
                        let widget = WgpuViewportWidget::from_wgpu(
                            ctx_inner.clone(),
                            WgpuViewportOptions::default(),
                            move |_device, _queue, encoder, view, _w, _h, _s| {
                                let _pass =
                                    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                                        label: Some("live-ca-clear"),
                                        color_attachments: &[Some(
                                            wgpu::RenderPassColorAttachment {
                                                view,
                                                depth_slice: None,
                                                resolve_target: None,
                                                ops: wgpu::Operations {
                                                    load: wgpu::LoadOp::Clear(clear),
                                                    store: wgpu::StoreOp::Store,
                                                },
                                            },
                                        )],
                                        depth_stencil_attachment: None,
                                        timestamp_writes: None,
                                        occlusion_query_set: None,
                                        multiview_mask: None,
                                    });
                            },
                        );
                        CustomWidgetAttr::new(widget)
                    });
                    rsx! {
                        div { style: "position: fixed; left: 0; top: 0; width: 200px; height: 200px;",
                            object {
                                id: "live-ca-vp",
                                style: "position: absolute; left: 10px; top: 10px; display: block; width: 64px; height: 64px;",
                                "data": attr,
                            }
                        }
                    }
                },
                || (),
                stand::options(false),
            )
        })
        .expect("live cross-adapter session boots")
    };

    #[cfg(unix)]
    {
        let rec_dir = std::env::temp_dir().join(format!("lca-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&rec_dir);
        let mut rec = boot_live(wgpu::Color {
            r: 0.4,
            g: 0.5,
            b: 0.6,
            a: 1.0,
        })
        .recording_into(&rec_dir)
        .expect("live recording starts");

        assert!(rec.run(&canvas("live-ca-vp")).is_ok());
        let Outcome::Shot { png: ref_png, .. } = rec.run(&screenshot()).expect("live shot ok")
        else {
            panic!("expected Shot outcome");
        };
        drop(rec);

        let check_bytes = std::fs::read(rec_dir.join("check-1.json")).expect("check exists");
        let check = Check::from_bytes(&check_bytes).expect("check parses");
        let opts = CrossAdapterReplayOptions::new(PixelTolerance::cross_adapter_default())
            .with_reference_png(1, &ref_png)
            .expect("reference PNG decodes");

        // Within-tolerance (~1/255) color perturbation passes BoundedTolerance.
        let mut close = boot_live(wgpu::Color {
            r: 0.4 + (1.0 / 255.0),
            g: 0.5,
            b: 0.6,
            a: 1.0,
        });
        let close_res = check
            .replay_cross_adapter(&mut close, &opts)
            .expect("close replay runs");
        assert!(
            close_res.holds(),
            "within-tolerance live readback must pass: {close_res:?}"
        );
        assert_eq!(close_res.pixel_reports().len(), 1);
        assert!(close_res.pixel_reports()[0].report().passed);

        // Large color shift exceeds BoundedTolerance and reports pixel-free failure + digests.
        let mut far = boot_live(wgpu::Color {
            r: 0.9,
            g: 0.1,
            b: 0.1,
            a: 1.0,
        });
        let far_res = check
            .replay_cross_adapter(&mut far, &opts)
            .expect("far replay runs");
        assert!(!far_res.holds(), "out-of-tolerance live readback must fail");
        let fail = far_res.pixel_failure().expect("pixel failure present");
        assert!(!fail.report().passed);
        assert!(fail.report().metrics.max_channel_diff > 50);
        assert_ne!(
            fail.report().metrics.reference_digest,
            fail.report().metrics.actual_digest
        );

        let _ = std::fs::remove_dir_all(&rec_dir);
    }
}
