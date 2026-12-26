//! End-to-end structured WGPU error surfacing integration tests.
//!
//! Verifies that shader compilation, pipeline validation, GPU validation/OOM/internal, and
//! device-lost failures never panic and never emit silent black/blank frames across
//! `blitz-test-harness`, `escher-telemetry`, and `escher-driver` (in-process `Session`, CLI,
//! Unix socket with `LogTracer`, MCP, and recorded-check replay), with non-error WGPU/Naga
//! chatter dropped before capture, bounded scrubbed `caused` diagnostics, zero driver log events,
//! empty default stderr, and dual-build trace scrubbing.

use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;

use blitz_test_harness::{
    AdapterPolicy, BackendMask, DEFAULT_DEVICE_TIMEOUT, HeadlessWgpuContext, HeadlessWgpuError,
    HeadlessWgpuOptions, OffscreenReadbackError, OffscreenRenderTarget, OffscreenTargetOptions,
    PixelRect, ScreenshotError, WGPU_DIAGNOSTIC_MAX_BYTES, WgpuDeviceLostReason, WgpuDiagnostic,
    WgpuFailureKind, WgpuViewportOptions, WgpuViewportWidget, capture_wgpu_diagnostics,
    enumerate_headless_adapters, record_wgpu_diagnostic, wgpu,
};
use dioxus::prelude::*;
use dioxus_native_dom::CustomWidgetAttr;
use escher_driver::{
    CAUSED_KEPT, Cause, CausedKind, CausedLevel, Check, Outcome, Session, SessionError,
};
use escher_telemetry::{Source, TEXT_CUT};
use seven_guis::stand;

mod session_common;
use session_common::{
    advance, canvas, click, mcp_tool_result, refused, refused_unchanged, screenshot, screenshot_of,
    serve_lines, snapshot, tool_call,
};
mod wgpu_common;
use wgpu_common::{INVALID_WGSL, SinkBuf};

const SECRET_TOKEN: &str = "escher-wgpu-secret-94f2";

const VALID_VS_ONLY_WGSL: &str = r#"
@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(0.0, 0.0, 0.0, 1.0);
}

@fragment
fn fs_main() -> @location(0) vec4<f32> {
    return vec4<f32>(1.0, 0.0, 0.0, 1.0);
}
"#;

#[derive(Props, Clone, PartialEq)]
struct FailingViewportProps {
    error: OffscreenReadbackError,
    rich_diagnostic: Option<String>,
}

fn failing_viewport_page(props: FailingViewportProps) -> Element {
    let err = props.error;
    let rich = props.rich_diagnostic.clone();
    let attr = use_hook(move || {
        let widget = WgpuViewportWidget::from_raster_fn(
            WgpuViewportOptions::default(),
            move |_, _, _, _| {
                if let Some(raw) = &rich {
                    record_wgpu_diagnostic(WgpuDiagnostic::from_validation_text(raw));
                }
                Err(err)
            },
        );
        CustomWidgetAttr::new(widget)
    });
    let mut clicks = use_signal(|| 0u32);
    rsx! {
        div { id: "vp-root", style: "position: fixed; left: 0; top: 0; width: 800px; height: 600px;",
            button {
                id: "vp-trigger",
                style: "position: absolute; left: 10px; top: 10px; width: 120px; height: 32px;",
                onclick: move |_| {
                    clicks += 1;
                    record_wgpu_diagnostic(WgpuDiagnostic::from_validation_text(
                        "In Device::create_shader_module with label 'secret-shader-lbl' at \
                         /home/alice/dev/app.rs:42:9 using /usr/lib/libvulkan_mesa.so.1 \
                         Id(7, 2) VkShaderModule(0xdeadbeef)\n\
                         ┌─ wgsl:3:1\n\
                         3 │ @fragment fn fs_secret() { let leaked_wgsl = 1; }\n\
                         Reason: WGSL type mismatch",
                    ));
                },
                "Trigger {clicks}"
            }
            button {
                id: "vp-overflow",
                style: "position: absolute; left: 150px; top: 10px; width: 120px; height: 32px;",
                onclick: move |_| {
                    // Emit 20 harness diagnostics + 20 bridged wgpu_core log::error! events + 1 app warning
                    // to verify cross-carrier deduplication and >16 overflow parity with LogTracer active.
                    tracing::warn!(target: "stand_app", "app still present");
                    for idx in 0..20usize {
                        record_wgpu_diagnostic(WgpuDiagnostic::from_validation_text(&format!(
                            "In Device::create_shader_module: overflow shader failure {idx}"
                        )));
                        tracing::error!(
                            target: "wgpu_core::device::global",
                            "bridged duplicate error {idx} at /home/alice/wgpu.rs:1:1"
                        );
                    }
                },
                "Overflow"
            }
            object {
                id: "vp-box",
                style: "position: absolute; left: 20px; top: 60px; display: block; width: 80px; height: 60px;",
                "data": attr,
            }
        }
    }
}

fn boot_failing_session(
    error: OffscreenReadbackError,
    incremental: bool,
) -> Result<Session, SessionError> {
    Session::start("wgpu-err", || {
        stand::boot_alone(
            failing_viewport_page,
            move || FailingViewportProps {
                error,
                rich_diagnostic: None,
            },
            stand::options(incremental),
        )
    })
}

fn assert_scrubbed_diagnostic_text(text: &str) {
    assert!(!text.is_empty(), "diagnostic message must be non-empty");
    assert!(
        text.len() <= WGPU_DIAGNOSTIC_MAX_BYTES,
        "diagnostic exceeds 1024B cap: {}",
        text.len()
    );
    for forbidden in [
        "/home/alice",
        "/usr/lib",
        "libvulkan_mesa",
        "secret-shader-lbl",
        "Id(7",
        "VkShaderModule",
        "0xdeadbeef",
        "@fragment",
        "fs_secret",
        "leaked_wgsl",
        "┌─",
        "│",
        SECRET_TOKEN,
    ] {
        assert!(
            !text.contains(forbidden),
            "diagnostic leaked forbidden token {forbidden:?}: {text}"
        );
    }
}

#[test]
fn wgpu_failures_surface_cleanly_without_silent_black_frames() {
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

    for incremental in [false, true] {
        for (err, expected_kind) in fatal_cases {
            let at = format!("incremental={incremental} err={err:?}");
            let mut session = boot_failing_session(err, incremental).expect("session boots");

            // Harness::screenshot and screenshot_rect must return Err(WgpuFailure) — never a blank frame.
            assert_eq!(
                session.harness_mut().screenshot(),
                Err(ScreenshotError::WgpuFailure(expected_kind)),
                "{at}: whole harness screenshot must refuse"
            );
            assert_eq!(
                session.harness_mut().screenshot_rect(PixelRect {
                    x: 20,
                    y: 60,
                    width: 80,
                    height: 60,
                }),
                Err(ScreenshotError::WgpuFailure(expected_kind)),
                "{at}: cropped harness screenshot must refuse"
            );

            let vp_node = session.harness().node("#vp-box");
            assert_eq!(
                session.harness_mut().canvas_scene_checked(vp_node),
                Err(expected_kind),
                "{at}: canvas_scene_checked must refuse"
            );

            // Driver screenshot (whole and element-cropped) and canvas refuse RenderFailed with state unchanged.
            for call in [screenshot(), screenshot_of("vp-box"), canvas("vp-box")] {
                let (cause, unchanged) = refused_unchanged(&mut session, &call);
                assert_eq!(
                    (cause, unchanged),
                    (Some(Cause::RenderFailed), true),
                    "{at}: {call:?} must refuse RenderFailed leaving session unchanged"
                );
            }
        }

        // Soft layout bounds (DimensionsTooLarge) remain non-fatal to screenshot(), preserving Chunk 3 behavior.
        let mut soft_session = Session::start("wgpu-soft", || {
            stand::boot_alone(
                failing_viewport_page,
                || FailingViewportProps {
                    error: OffscreenReadbackError::DimensionsTooLarge,
                    rich_diagnostic: None,
                },
                stand::options(incremental),
            )
        })
        .expect("soft session boots");
        assert!(
            soft_session.harness_mut().screenshot().is_ok(),
            "incremental={incremental}: soft DimensionsTooLarge stays non-fatal"
        );
    }
}

#[cfg(unix)]
const SOCKET_DIRS: [&str; 2] = ["wg-e-f", "wg-e-i"];

#[cfg(unix)]
fn short_socket_dir(name: &str) -> PathBuf {
    assert!(name.len() <= 8, "socket dir name must stay <= 8 bytes");
    std::env::temp_dir().join(name)
}

#[test]
fn wgpu_render_failed_and_caused_match_across_cli_unix_socket_mcp_and_replay() {
    for (row, incremental) in [false, true].into_iter().enumerate() {
        let at = format!("incremental={incremental}");

        // 1. In-process Session baseline: refusal + scrubbed acting caused + overflow caused.
        let mut direct =
            boot_failing_session(OffscreenReadbackError::ShaderCompilation, incremental)
                .expect("direct session boots");
        let direct_shot_refusal = direct
            .run(&screenshot())
            .expect_err("direct screenshot refuses");
        assert_eq!(direct_shot_refusal.cause(), Cause::RenderFailed);
        assert_eq!(direct_shot_refusal.diagnostics().len(), 1);
        assert_eq!(
            direct_shot_refusal.diagnostics()[0].kind,
            WgpuFailureKind::ShaderCompilation
        );
        assert_scrubbed_diagnostic_text(&direct_shot_refusal.diagnostics()[0].message);
        let expected_refusal_json = direct_shot_refusal.to_json();
        assert!(!expected_refusal_json.contains(SECRET_TOKEN));
        assert!(!expected_refusal_json.contains('\x1b'));

        let direct_trigger = direct
            .run(&click("vp-trigger"))
            .expect("trigger click accepted");
        let Outcome::Acted {
            ref caused,
            ref caused_past,
            ..
        } = direct_trigger
        else {
            panic!("{at}: expected Acted outcome");
        };
        assert_eq!(caused.len(), 1, "{at}: one WGPU caused item");
        assert!(caused_past.is_empty());
        let item = &caused[0];
        assert_eq!(item.kind, CausedKind::Log);
        assert_eq!(item.level, CausedLevel::Error);
        assert_eq!(item.source, Some(Source::Engine));
        assert_eq!(item.target.as_deref(), Some("wgpu"));
        assert_eq!(item.file, None);
        assert_eq!(item.line, None);
        assert_eq!(item.id.as_deref(), Some("vp-trigger"));
        assert_eq!(item.event.as_deref(), Some("click"));
        assert_scrubbed_diagnostic_text(&item.message.text);
        assert!(item.message.text.contains("Reason: WGSL type mismatch"));
        assert_eq!(item.fields[0].name, "kind");
        assert_eq!(item.fields[0].value.text, "shader-compilation");
        let direct_trigger_json = direct_trigger.to_json();

        let direct_overflow = direct
            .run(&click("vp-overflow"))
            .expect("overflow click accepted");
        let Outcome::Acted {
            caused: ref ov_caused,
            caused_past: ref ov_past,
            ..
        } = direct_overflow
        else {
            panic!("{at}: expected Acted outcome for overflow");
        };
        assert_eq!(ov_caused.len(), CAUSED_KEPT);
        assert_eq!(ov_caused[0].target.as_deref(), Some("stand_app"));
        assert_eq!(ov_caused[1].target.as_deref(), Some("wgpu"));
        assert_eq!(ov_past.len(), 1);
        assert_eq!(ov_past[0].kind, CausedKind::Log);
        assert_eq!(ov_past[0].source, Some(Source::Engine));
        // 1 app + 20 WGPU = 21 total -> 16 kept, 5 engine past.
        assert_eq!(ov_past[0].count, 5);
        let direct_overflow_json = direct_overflow.to_json();

        // 2. MCP carrier: single text block, isError: true, zero image block, identical JSON.
        let mcp_requests = [
            tool_call(1, "start", r#"{"app":"wgpu-err"}"#),
            tool_call(2, "screenshot", "{}"),
            tool_call(3, "click", r#"{"id":"vp-trigger"}"#),
            tool_call(4, "click", r#"{"id":"vp-overflow"}"#),
            tool_call(5, "stop", "{}"),
        ];
        let mcp_replies = serve_lines(&mcp_requests, &["wgpu-err"], |_| {
            boot_failing_session(OffscreenReadbackError::ShaderCompilation, incremental)
        });
        assert_eq!(mcp_replies.len(), 5, "{at}: five MCP replies");
        let (shot_err, shot_text) = mcp_tool_result(&mcp_replies[1]);
        assert!(shot_err, "{at}: MCP screenshot isError: true");
        assert!(
            !mcp_replies[1].contains(r#""type":"image""#),
            "{at}: refused MCP shot carries no image block"
        );
        assert_eq!(shot_text, expected_refusal_json);
        assert_eq!(
            mcp_tool_result(&mcp_replies[2]),
            (false, direct_trigger_json.clone())
        );
        assert_eq!(
            mcp_tool_result(&mcp_replies[3]),
            (false, direct_overflow_json.clone())
        );

        // 3. Recorded-check replay (in-process Check::replay): replays refusal + WGPU caused byte-identically.
        #[cfg(unix)]
        {
            let rec_dir = std::env::temp_dir().join(format!("wg-r-{row}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&rec_dir);
            let mut recorded =
                boot_failing_session(OffscreenReadbackError::ShaderCompilation, incremental)
                    .expect("recorded session boots")
                    .recording_into(&rec_dir)
                    .expect("recording starts");
            let rec_shot_refusal = recorded
                .run(&screenshot())
                .expect_err("recorded screenshot refuses");
            assert_eq!(rec_shot_refusal, direct_shot_refusal);
            assert!(recorded.run(&click("vp-trigger")).is_ok());
            assert!(recorded.run(&click("vp-overflow")).is_ok());
            drop(recorded);

            let bytes = std::fs::read(rec_dir.join("check-1.json")).expect("check-1.json exists");
            let check = Check::from_bytes(&bytes).expect("check parses");
            let mut fresh =
                boot_failing_session(OffscreenReadbackError::ShaderCompilation, incremental)
                    .expect("replay session boots");
            let replay = check.replay(&mut fresh);
            assert!(replay.holds(), "{at}: replay holds: {replay:?}");
            let _ = std::fs::remove_dir_all(&rec_dir);
        }

        // 4. Unix socket host (with escher_telemetry::init + LogTracer active!) & CLI exit 1.
        #[cfg(unix)]
        {
            use escher_driver::{call, start, stop};
            use session_common::{Host, READY, clear, host_command};

            let children = ["wgpu_err_host_full", "wgpu_err_host_incremental"];
            let dir = short_socket_dir(SOCKET_DIRS[row]);
            clear(&dir);
            let started = start(&dir, host_command(children[row]), READY)
                .unwrap_or_else(|err| panic!("{at}: host failed to start: {err:?}"));
            let mut host = Host::new(started.child);

            let sock_shot = call(&dir, &screenshot()).expect("socket shot returns reply");
            assert!(!sock_shot.accepted, "{at}: socket shot refused");
            assert_eq!(sock_shot.json, expected_refusal_json);

            let sock_trigger = call(&dir, &click("vp-trigger")).expect("socket trigger succeeds");
            assert!(sock_trigger.accepted);
            assert_eq!(
                sock_trigger.json, direct_trigger_json,
                "{at}: socket trigger JSON matches in-process Session byte-identically"
            );

            // >16 WGPU errors + bridged LogTracer errors must stay byte-identical with in-process Session!
            let sock_overflow =
                call(&dir, &click("vp-overflow")).expect("socket overflow succeeds");
            assert!(sock_overflow.accepted);
            assert_eq!(
                sock_overflow.json, direct_overflow_json,
                "{at}: >16 WGPU overflow JSON matches in-process Session byte-identically with LogTracer active"
            );

            // CLI subprocess targeting the live socket returns exit 1, empty stderr, and refusal JSON on stdout.
            let cli_out = Command::new(std::env::current_exe().expect("test exe path"))
                .args([
                    "--ignored",
                    "--exact",
                    "child_cli_render_failed_screenshot",
                    "--nocapture",
                ])
                .env("ESCHER_TEST_SOCK_DIR", &dir)
                .env_remove("RUST_LOG")
                .output()
                .expect("cli child runs");
            assert!(
                cli_out.status.success(),
                "{at}: cli child assertion failed\nstdout:\n{}\nstderr:\n{}",
                String::from_utf8_lossy(&cli_out.stdout),
                String::from_utf8_lossy(&cli_out.stderr),
            );
            assert!(
                cli_out.stderr.is_empty(),
                "{at}: cli child stderr must be empty"
            );
            let cli_stdout = String::from_utf8_lossy(&cli_out.stdout);
            assert!(
                cli_stdout.contains(&expected_refusal_json),
                "{at}: cli stdout must carry render-failed refusal JSON:\n{cli_stdout}"
            );
            assert!(!cli_stdout.contains("vp-box"));
            assert!(!cli_stdout.contains(SECRET_TOKEN));

            assert_eq!(stop(&dir), Ok(()), "{at}: host stops cleanly");
            assert_eq!(
                host.exit_code(),
                Some(0),
                "{at}: host exits 0 after stop for profile flushing"
            );
            clear(&dir);
        }
    }
}

#[cfg(unix)]
fn serve_wgpu_err_host(row: usize, incremental: bool) {
    let _ = escher_telemetry::init(escher_telemetry::service_identity!());
    let dir = short_socket_dir(SOCKET_DIRS[row]);
    let session = boot_failing_session(OffscreenReadbackError::ShaderCompilation, incremental)
        .expect("host session boots");
    escher_driver::serve(&dir, session, std::time::Duration::from_secs(120))
        .expect("wgpu error host serves until stopped");
}

#[cfg(unix)]
#[test]
#[ignore = "spawned by wgpu_render_failed_and_caused_match_across_cli_unix_socket_mcp_and_replay"]
fn wgpu_err_host_full() {
    serve_wgpu_err_host(0, false);
}

#[cfg(unix)]
#[test]
#[ignore = "spawned by wgpu_render_failed_and_caused_match_across_cli_unix_socket_mcp_and_replay"]
fn wgpu_err_host_incremental() {
    serve_wgpu_err_host(1, true);
}

#[cfg(unix)]
#[test]
#[ignore = "spawned by wgpu_render_failed_and_caused_match_across_cli_unix_socket_mcp_and_replay"]
fn child_cli_render_failed_screenshot() {
    let dir = std::env::var("ESCHER_TEST_SOCK_DIR").expect("socket dir env set by parent test");
    let args = [
        std::ffi::OsString::from("screenshot"),
        std::ffi::OsString::from("--id"),
        std::ffi::OsString::from("vp-box"),
        std::ffi::OsString::from("--session"),
        std::ffi::OsString::from(&dir),
    ];
    let code =
        escher_driver::command_line(args, &["wgpu-err"], |_| Err(SessionError::InvalidLabel));
    assert_eq!(
        code,
        std::process::ExitCode::from(1),
        "render-failed CLI call must exit 1"
    );
}

#[test]
fn wgpu_chatter_suppression_truncation_overflow_and_standalone_errors() {
    let long_reason = format!(
        "Shader compilation failed at /home/alice/project/shader.rs:77:3 label: Some(\"secret-tag\") \
         Id(9, 1) 0xfeedface: {}",
        "detail ".repeat(300)
    );
    let mut session = Session::start("wgpu-chatter", || {
        stand::boot_alone(
            failing_viewport_page,
            || FailingViewportProps {
                error: OffscreenReadbackError::ShaderCompilation,
                rich_diagnostic: None,
            },
            stand::options(false),
        )
    })
    .expect("session starts")
    .with_time(move |_, ms| {
        if ms == 10 {
            // Flood 64 non-error WGPU/naga records alongside 1 real WGPU ERROR and 1 app warning.
            for idx in 0..16 {
                tracing::trace!(target: "wgpu", "trace chatter {idx}");
                tracing::debug!(target: "wgpu_core::device", "debug chatter {idx}");
                tracing::info!(target: "wgpu_hal::vulkan", "info chatter {idx}");
                tracing::warn!(target: "naga::front::wgsl", "warn chatter {idx}");
            }
            tracing::warn!(target: "stand_app", "app error survives chatter");
            tracing::error!(
                target: "wgpu_core::device",
                "{long_reason}"
            );
        } else {
            // Standalone WGPU error overflow past 16 items.
            for idx in 0..20 {
                tracing::error!(
                    target: "naga::valid",
                    "Standalone naga validation failure {idx} at /usr/lib/libvulkan.so.1"
                );
            }
        }
    });

    // Chatter flood produces 0 chatter items; real app warn and scrubbed truncated WGPU error survive.
    let first = session.run(&advance(10)).expect("advance 10 accepted");
    let Outcome::Advanced {
        caused,
        caused_past,
        ..
    } = first
    else {
        panic!("expected Advanced outcome");
    };
    assert_eq!(caused.len(), 2);
    assert!(caused_past.is_empty());
    assert_eq!(caused[0].target.as_deref(), Some("stand_app"));
    assert_eq!(caused[1].target.as_deref(), Some("wgpu_core::device"));
    assert_eq!(caused[1].source, Some(Source::Engine));
    assert_eq!(caused[1].level, CausedLevel::Error);
    assert_eq!(caused[1].file, None);
    assert_eq!(caused[1].line, None);
    assert_eq!(caused[1].message.text.len(), TEXT_CUT);
    assert!(caused[1].message.cut > 0);
    assert_scrubbed_diagnostic_text(&caused[1].message.text);

    // 20 standalone WGPU ERROR events cap at 16 with caused_past = 4.
    let second = session.run(&advance(20)).expect("advance 20 accepted");
    let Outcome::Advanced {
        caused: ov,
        caused_past: ov_past,
        ..
    } = second
    else {
        panic!("expected Advanced outcome");
    };
    assert_eq!(ov.len(), CAUSED_KEPT);
    assert_eq!(ov_past.len(), 1);
    assert_eq!(ov_past[0].kind, CausedKind::Log);
    assert_eq!(ov_past[0].source, Some(Source::Engine));
    assert_eq!(ov_past[0].count, 4);
    for item in &ov {
        assert_eq!(item.file, None);
        assert!(!item.message.text.contains("libvulkan.so"));
    }
}

#[test]
fn wgpu_zero_driver_logs_empty_default_stderr_and_dual_build_trace_scrub() {
    // 1. Subprocess with RUST_LOG=info verifies zero driver log events (spans only) and 0 WGPU sink bytes.
    let info_out = Command::new(std::env::current_exe().expect("test exe"))
        .args([
            "--ignored",
            "--exact",
            "child_verify_zero_driver_logs_and_wgpu_sink_drop",
            "--nocapture",
        ])
        .env("RUST_LOG", "info")
        .output()
        .expect("info child runs");
    assert!(
        info_out.status.success(),
        "info child failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&info_out.stdout),
        String::from_utf8_lossy(&info_out.stderr),
    );

    // 2. Display-free, RUST_LOG-unset subprocess exercises real live WGPU shader/pipeline/device-lost
    //    errors across every enumerated adapter class with 0 stderr bytes and 0 panics.
    let live_out = Command::new(std::env::current_exe().expect("test exe"))
        .args([
            "--ignored",
            "--exact",
            "child_live_wgpu_errors_display_free_zero_stderr",
            "--nocapture",
        ])
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("RUST_LOG")
        .output()
        .expect("live wgpu errors child runs");
    let live_stderr = String::from_utf8_lossy(&live_out.stderr);
    assert!(
        live_out.status.success(),
        "live WGPU error child failed\nstdout:\n{}\nstderr:\n{live_stderr}",
        String::from_utf8_lossy(&live_out.stdout),
    );
    assert!(
        live_out.stderr.is_empty(),
        "expected 0 bytes on stderr with RUST_LOG unset, got {} bytes:\n{live_stderr}",
        live_out.stderr.len()
    );
}

#[test]
#[ignore = "spawned by wgpu_zero_driver_logs_empty_default_stderr_and_dual_build_trace_scrub"]
fn child_verify_zero_driver_logs_and_wgpu_sink_drop() {
    let sink = SinkBuf::default();
    let writer = sink.clone();
    assert_eq!(
        escher_telemetry::init_with_writer(escher_telemetry::service_identity!(), move || {
            writer.clone()
        }),
        Ok(escher_telemetry::InitOutcome::Installed)
    );

    // Emit WGPU/naga events at every level: sink must emit 0 bytes for them.
    let before_wgpu = sink.0.lock().unwrap().len();
    tracing::error!(target: "wgpu", "secret-wgpu-sink-err {SECRET_TOKEN}");
    tracing::warn!(target: "wgpu_core", "secret-wgpu-sink-warn {SECRET_TOKEN}");
    tracing::info!(target: "wgpu_hal", "secret-wgpu-sink-info {SECRET_TOKEN}");
    tracing::debug!(target: "naga", "secret-wgpu-sink-debug {SECRET_TOKEN}");
    tracing::trace!(target: "naga::front", "secret-wgpu-sink-trace {SECRET_TOKEN}");
    let after_wgpu = sink.0.lock().unwrap().len();
    assert_eq!(
        before_wgpu, after_wgpu,
        "wgpu*/naga* events must produce 0 sink bytes at every level"
    );

    // Run failing screenshot and acting WGPU step: driver must emit ONLY `command` span lines (zero log events).
    let before_driver = sink.0.lock().unwrap().len();
    let mut session = boot_failing_session(OffscreenReadbackError::ShaderCompilation, false)
        .expect("session starts");
    assert_eq!(
        refused(&mut session, &screenshot()),
        Some(Cause::RenderFailed)
    );
    assert!(session.run(&click("vp-trigger")).is_ok());
    assert!(session.run(&snapshot()).is_ok());

    let written = String::from_utf8_lossy(&sink.0.lock().unwrap()[before_driver..]).into_owned();
    let driver_lines: Vec<&str> = written
        .lines()
        .filter(|line| line.split(' ').nth(2) == Some("escher_driver"))
        .collect();
    assert_eq!(driver_lines.len(), 3, "three driver span lines: {written}");
    for line in &driver_lines {
        assert!(
            line.contains(" span=\"command\" "),
            "driver must emit command spans only, never log events: {line}"
        );
    }
    assert!(
        driver_lines[0].contains(" cause=\"render-failed\" "),
        "screenshot refusal span records cause=render-failed: {}",
        driver_lines[0]
    );
    assert!(!written.contains(SECRET_TOKEN));
    assert!(!written.contains("wgpu_core"));
    assert!(!written.contains("naga"));
}

#[track_caller]
fn verify_live_wgpu_errors_for_policy(policy: AdapterPolicy) {
    // 1. Invalid WGSL shader compilation fails fast with ShaderCompilation, zero panic, scrubbed diagnostic.
    let ctx = HeadlessWgpuContext::select(HeadlessWgpuOptions {
        policy,
        ..Default::default()
    })
    .expect("enumerated adapter class must initialize");
    assert!(!ctx.is_device_lost());
    let target = OffscreenRenderTarget::new(&ctx, 16, 16, OffscreenTargetOptions::default())
        .expect("offscreen target creates cleanly");

    let (shader_res, shader_diags) = capture_wgpu_diagnostics(|| {
        target.render_and_readback(&ctx, |device, _queue, _encoder, _view| {
            let _module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("secret-invalid-shader-label"),
                source: wgpu::ShaderSource::Wgsl(INVALID_WGSL.into()),
            });
        })
    });
    assert_eq!(
        shader_res,
        Err(OffscreenReadbackError::ShaderCompilation),
        "policy={policy:?}: invalid WGSL must fail fast with ShaderCompilation"
    );
    assert!(
        !shader_diags.is_empty(),
        "policy={policy:?}: invalid WGSL must emit scrubbed diagnostic"
    );
    assert_eq!(
        shader_diags.items[0].kind,
        WgpuFailureKind::ShaderCompilation
    );
    assert!(
        !shader_diags.items[0]
            .message
            .contains("secret-invalid-shader-label")
    );
    assert!(!shader_diags.items[0].message.contains("broken_secret_var"));
    assert!(!shader_diags.items[0].message.contains("@vertex"));
    assert!(ctx.last_diagnostic().is_some());

    // 2. Pipeline validation failure (missing entry point) fails fast with PipelineValidation, zero panic.
    let (pipe_res, pipe_diags) = capture_wgpu_diagnostics(|| {
        target.render_and_readback(&ctx, |device, _queue, _encoder, _view| {
            let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("valid-shader"),
                source: wgpu::ShaderSource::Wgsl(VALID_VS_ONLY_WGSL.into()),
            });
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("secret-pipe-layout"),
                bind_group_layouts: &[],
                immediate_size: 0,
            });
            let _pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("secret-broken-pipeline"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("nonexistent_vs_entry"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_main"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: target.wgpu_format(),
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            });
        })
    });
    assert_eq!(
        pipe_res,
        Err(OffscreenReadbackError::PipelineValidation),
        "policy={policy:?}: missing entry point must fail fast with PipelineValidation"
    );
    assert!(!pipe_diags.is_empty());
    assert_eq!(
        pipe_diags.items[0].kind,
        WgpuFailureKind::PipelineValidation
    );
    assert!(
        !pipe_diags.items[0]
            .message
            .contains("secret-broken-pipeline")
    );

    // 3. Live WgpuViewportWidget + Harness::screenshot with failing shader refuses ScreenshotError::WgpuFailure.
    let live_ctx = Arc::new(
        HeadlessWgpuContext::select(HeadlessWgpuOptions {
            policy,
            ..Default::default()
        })
        .expect("live viewport context initializes"),
    );
    let mut live_session = Session::start("live-err", || {
        let mut h = stand::boot_alone(
            failing_viewport_page,
            || FailingViewportProps {
                error: OffscreenReadbackError::ShaderCompilation,
                rich_diagnostic: None,
            },
            stand::options(false),
        );
        let vp_node = h.node("#vp-box");
        let live_widget = WgpuViewportWidget::from_wgpu(
            Arc::clone(&live_ctx),
            WgpuViewportOptions::default(),
            |device, _queue, _encoder, _view, _w, _h, _scale| {
                let _bad = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("live-bad-wgsl"),
                    source: wgpu::ShaderSource::Wgsl(INVALID_WGSL.into()),
                });
            },
        );
        h.base_mut()
            .set_custom_widget(vp_node, Box::new(live_widget));
        h
    })
    .expect("live error session starts");
    assert_eq!(
        live_session.harness_mut().screenshot(),
        Err(ScreenshotError::WgpuFailure(
            WgpuFailureKind::ShaderCompilation
        )),
        "policy={policy:?}: live bad shader aborts Harness::screenshot without black frame"
    );
    assert_eq!(
        refused_unchanged(&mut live_session, &screenshot()),
        (Some(Cause::RenderFailed), true),
        "policy={policy:?}: live bad shader refuses driver screenshot with RenderFailed"
    );

    // 4. Device loss INSIDE record(...) deterministically returns DeviceLost (Advisory 1).
    let lost_inside_ctx = HeadlessWgpuContext::select(HeadlessWgpuOptions {
        policy,
        ..Default::default()
    })
    .expect("device-lost-inside context initializes");
    let lost_inside_target =
        OffscreenRenderTarget::new(&lost_inside_ctx, 8, 8, OffscreenTargetOptions::default())
            .expect("target creates");
    let (inside_res, inside_diags) = capture_wgpu_diagnostics(|| {
        lost_inside_target.render_and_readback(&lost_inside_ctx, |device, _queue, _enc, _view| {
            device.destroy();
        })
    });
    assert_eq!(
        inside_res,
        Err(OffscreenReadbackError::DeviceLost),
        "policy={policy:?}: device.destroy() inside record(...) must deterministically return DeviceLost"
    );
    assert!(lost_inside_ctx.is_device_lost());
    assert_eq!(
        lost_inside_ctx.device_lost_reason(),
        Some(WgpuDeviceLostReason::Destroyed)
    );
    assert!(
        inside_diags
            .items
            .iter()
            .any(|d| d.kind == WgpuFailureKind::DeviceLost),
        "policy={policy:?}: device loss inside record(...) emits DeviceLost diagnostic"
    );

    // 5. Subsequent calls on an already-lost context fail upfront with DeviceLost, zero panic.
    let (upfront_new_res, _) = capture_wgpu_diagnostics(|| {
        OffscreenRenderTarget::new(&lost_inside_ctx, 8, 8, OffscreenTargetOptions::default())
    });
    assert_eq!(
        upfront_new_res.err(),
        Some(OffscreenReadbackError::DeviceLost),
        "policy={policy:?}: OffscreenRenderTarget::new on lost device returns DeviceLost"
    );
    let (upfront_render_res, upfront_diags) =
        capture_wgpu_diagnostics(|| lost_inside_target.readback(&lost_inside_ctx));
    assert_eq!(
        upfront_render_res,
        Err(OffscreenReadbackError::DeviceLost),
        "policy={policy:?}: readback on lost device returns DeviceLost"
    );
    assert!(
        upfront_diags
            .items
            .iter()
            .any(|d| d.kind == WgpuFailureKind::DeviceLost)
    );
    assert!(format!("{lost_inside_ctx:?}").contains("device_lost: true"));
}

#[test]
#[ignore = "spawned by wgpu_zero_driver_logs_empty_default_stderr_and_dual_build_trace_scrub"]
fn child_live_wgpu_errors_display_free_zero_stderr() {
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
            .expect_err("zero-adapter host must return NoAdapter");
            assert_eq!(err, HeadlessWgpuError::NoAdapter);
        }
        return;
    }

    let has_hardware = adapters.iter().any(|summary| summary.class.is_hardware());
    let has_software = adapters.iter().any(|summary| summary.class.is_software());

    if has_hardware {
        verify_live_wgpu_errors_for_policy(AdapterPolicy::HardwareOnly);
        verify_live_wgpu_errors_for_policy(AdapterPolicy::PreferHardware);
    } else {
        assert_eq!(
            HeadlessWgpuContext::select(HeadlessWgpuOptions {
                policy: AdapterPolicy::HardwareOnly,
                ..Default::default()
            })
            .expect_err("HardwareOnly returns NoAdapter when absent"),
            HeadlessWgpuError::NoAdapter
        );
    }

    if has_software {
        verify_live_wgpu_errors_for_policy(AdapterPolicy::SoftwareOnly);
        verify_live_wgpu_errors_for_policy(AdapterPolicy::PreferSoftware);
    } else {
        assert_eq!(
            HeadlessWgpuContext::select(HeadlessWgpuOptions {
                policy: AdapterPolicy::SoftwareOnly,
                ..Default::default()
            })
            .expect_err("SoftwareOnly returns NoAdapter when absent"),
            HeadlessWgpuError::NoAdapter
        );
        if has_hardware {
            verify_live_wgpu_errors_for_policy(AdapterPolicy::PreferSoftware);
        }
    }
}
