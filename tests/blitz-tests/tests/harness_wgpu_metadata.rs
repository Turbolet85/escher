//! End-to-end headless WGPU viewport metadata inspection tests via `canvas`.
//!
//! Verifies host-sterile closed-enum adapter/backend/format classification, logical CSS px vs
//! physical surface dimensions across 1x and 2x DPR, frame/render-pass/draw-call counters,
//! truthful blank vs non-blank detection, soft bounds vs fatal `Cause::RenderFailed` refusals,
//! strict read-only invariance (DOM, focus, snapshot, diff, accessibility tree, `VirtualClock`,
//! pending `TimerTicks`, and `ViewportPaintState`), 2D CPU canvas zero-regression, kept-check
//! replay (`Check::replay`), byte-identical single-line JSON across in-process `Session`, CLI
//! (`command_line`), Unix socket (`serve`/`call`/`stop`), and MCP (`serve_mcp`, 17 tools with
//! `help` last), exact `tool_call` + `command` tracing spans with zero driver log events and empty
//! default stderr, and display-free live WGPU tracked render-pass inspection.

use std::process::{Command, ExitCode};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyrender::{AntiAliasing, PaintScene as _};
use blitz_dom::{Clock as _, Document as _, Widget};
use blitz_test_harness::{
    AdapterClass, AdapterPolicy, AdapterSummary, BackendKind, BackendMask, DEFAULT_DEVICE_TIMEOUT,
    HeadlessWgpuContext, HeadlessWgpuOptions, OffscreenFormat, OffscreenReadbackError,
    OffscreenTargetOptions, RasterViewportSource, RenderPassStats, ViewportStateHandle,
    WgpuViewportMetadata, WgpuViewportOptions, WgpuViewportWidget, enumerate_headless_adapters,
};
use blitz_traits::shell::{ColorScheme, Viewport};
use dioxus::prelude::*;
use dioxus_native_dom::CustomWidgetAttr;
use escher_driver::{Cause, Outcome, Session, SessionError, VERBS, describe};
use seven_guis::stand;
use seven_guis::tasks::timer::{Timer, TimerTicks};

mod session_common;
use session_common::{
    canvas, click, lint, mcp_tool_result, refused_unchanged, screenshot, serve_lines, tool_call,
};
mod wgpu_common;
use wgpu_common::{
    FORBIDDEN_HOST_TOKENS_STRICT, MAX_ANSWER_BYTES, SeenSpan, SinkBuf, SpanRecorder,
    assert_host_sterile_no_adapter, build_triangle_pipeline, record_clear_triangle_pass, rpc,
    solid_raster,
};

const LABEL: &str = "wgpu-meta";

type StateSlot = Arc<Mutex<Option<ViewportStateHandle>>>;

/// Simple 2D CPU custom widget to prove zero regression (no `wgpu` metadata key).
struct Plain2dCanvas;

impl Widget for Plain2dCanvas {
    fn paint(
        &mut self,
        _render_ctx: &mut dyn anyrender::RenderContext,
        _styles: &blitz_dom::node::ComputedStyles,
        width: u32,
        height: u32,
        _scale: f64,
    ) -> anyrender::Scene {
        let mut scene = anyrender::Scene::new();
        let rect = peniko::kurbo::Rect::new(0.0, 0.0, f64::from(width), f64::from(height));
        scene.fill(
            peniko::Fill::NonZero,
            peniko::kurbo::Affine::IDENTITY,
            peniko::Color::from_rgba8(20, 120, 220, 255),
            None,
            &rect,
            AntiAliasing::Enabled,
        );
        scene
    }
}

#[derive(Props, Clone)]
struct MetaFixtureProps {
    slot: StateSlot,
    include_fatal: bool,
}

impl PartialEq for MetaFixtureProps {
    fn eq(&self, other: &Self) -> bool {
        self.include_fatal == other.include_fatal && Arc::ptr_eq(&self.slot, &other.slot)
    }
}

fn meta_fixture_page(props: MetaFixtureProps) -> Element {
    let slot = props.slot.clone();
    let main_vp = use_hook(move || {
        let summary = AdapterSummary {
            class: AdapterClass::DiscreteGpu,
            backend: BackendKind::Vulkan,
        };
        let source =
            RasterViewportSource::new(|w, h, _, _| Ok(solid_raster(w, h, [20, 180, 90, 255])))
                .with_adapter_summary(summary)
                .with_pass_stats(RenderPassStats::new(2, 5));
        let options = WgpuViewportOptions {
            target: OffscreenTargetOptions {
                format: OffscreenFormat::Rgba8UnormSrgb,
                ..Default::default()
            },
            ..Default::default()
        };
        let widget = WgpuViewportWidget::new(source, options);
        *slot.lock().expect("state slot") = Some(widget.state_handle());
        CustomWidgetAttr::new(widget)
    });

    let blank_vp = use_hook(|| {
        let source = RasterViewportSource::new(|w, h, _, _| Ok(solid_raster(w, h, [0, 0, 0, 0])))
            .with_adapter_summary(AdapterSummary {
                class: AdapterClass::Software,
                backend: BackendKind::Vulkan,
            })
            .with_pass_stats(RenderPassStats::new(1, 0));
        CustomWidgetAttr::new(WgpuViewportWidget::new(
            source,
            WgpuViewportOptions::default(),
        ))
    });

    let one_px_vp = use_hook(|| {
        let source = RasterViewportSource::new(|w, h, _, _| {
            let mut r = solid_raster(w, h, [0, 0, 0, 0]);
            if let Some(last) = r.rgba.last_mut() {
                *last = 1;
            }
            Ok(r)
        })
        .with_adapter_summary(AdapterSummary {
            class: AdapterClass::IntegratedGpu,
            backend: BackendKind::Metal,
        })
        .with_pass_stats(RenderPassStats::new(1, 1));
        CustomWidgetAttr::new(WgpuViewportWidget::new(
            source,
            WgpuViewportOptions::default(),
        ))
    });

    let soft_vp = use_hook(|| {
        let source = RasterViewportSource::new(|w, h, _, _| Ok(solid_raster(w, h, [1, 2, 3, 255])))
            .with_adapter_summary(AdapterSummary {
                class: AdapterClass::VirtualGpu,
                backend: BackendKind::Dx12,
            })
            .with_pass_stats(RenderPassStats::new(3, 9));
        let tight = WgpuViewportOptions {
            target: OffscreenTargetOptions {
                format: OffscreenFormat::Rgba8Unorm,
                max_dimension: 32,
                max_readback_bytes: 16 * 1024,
            },
            ..Default::default()
        };
        CustomWidgetAttr::new(WgpuViewportWidget::new(source, tight))
    });

    let fatal_vp = use_hook(|| {
        CustomWidgetAttr::new(WgpuViewportWidget::from_raster_fn(
            WgpuViewportOptions::default(),
            |_, _, _, _| Err(OffscreenReadbackError::ShaderCompilation),
        ))
    });

    let plain_2d = use_hook(|| CustomWidgetAttr::new(Plain2dCanvas));

    rsx! {
        div { id: "meta-root", style: "position: fixed; left: 0; top: 0; width: 800px; height: 600px;",
            button {
                id: "focus-btn",
                style: "position: absolute; left: 10px; top: 10px; width: 100px; height: 30px;",
                "Focus"
            }
            object {
                id: "wgpu-vp",
                style: "position: absolute; left: 10px; top: 50px; display: block; width: 120px; height: 70px;",
                "data": main_vp,
            }
            object {
                id: "wgpu-blank",
                style: "position: absolute; left: 150px; top: 50px; display: block; width: 40px; height: 30px;",
                "data": blank_vp,
            }
            object {
                id: "wgpu-one-px",
                style: "position: absolute; left: 210px; top: 50px; display: block; width: 40px; height: 30px;",
                "data": one_px_vp,
            }
            object {
                id: "wgpu-soft",
                style: "position: absolute; left: 270px; top: 50px; display: block; width: 64px; height: 48px;",
                "data": soft_vp,
            }
            object {
                id: "plain-2d",
                style: "position: absolute; left: 360px; top: 50px; display: block; width: 50px; height: 40px;",
                "data": plain_2d,
            }
            if props.include_fatal {
                object {
                    id: "wgpu-fatal",
                    style: "position: absolute; left: 430px; top: 50px; display: block; width: 40px; height: 30px;",
                    "data": fatal_vp,
                }
            }
        }
    }
}

fn boot_meta_session(incremental: bool, include_fatal: bool) -> (Session, StateSlot) {
    let slot: StateSlot = Arc::new(Mutex::new(None));
    let slot_boot = Arc::clone(&slot);
    let session = Session::start(LABEL, move || {
        stand::boot_alone(
            meta_fixture_page,
            move || MetaFixtureProps {
                slot: Arc::clone(&slot_boot),
                include_fatal,
            },
            stand::options(incremental),
        )
    })
    .expect("wgpu-meta session starts");
    (session, slot)
}

#[derive(Props, Clone)]
struct TimerViewportProps {
    ticks: TimerTicks,
    slot: StateSlot,
}

impl PartialEq for TimerViewportProps {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.slot, &other.slot)
    }
}

fn timer_with_viewport_page(props: TimerViewportProps) -> Element {
    let ticks = props.ticks.clone();
    use_hook(move || provide_context(ticks));
    let slot = Arc::clone(&props.slot);
    let vp = use_hook(move || {
        let source =
            RasterViewportSource::new(|w, h, _, _| Ok(solid_raster(w, h, [10, 20, 30, 255])))
                .with_adapter_summary(AdapterSummary {
                    class: AdapterClass::Software,
                    backend: BackendKind::Vulkan,
                })
                .with_pass_stats(RenderPassStats::new(1, 1));
        let widget = WgpuViewportWidget::new(source, WgpuViewportOptions::default());
        *slot.lock().expect("timer slot") = Some(widget.state_handle());
        CustomWidgetAttr::new(widget)
    });
    rsx! {
        div { id: "timer-vp-root",
            Timer {}
            object {
                id: "timer-vp",
                style: "display: block; width: 40px; height: 30px;",
                "data": vp,
            }
        }
    }
}

#[track_caller]
fn assert_pending_timer_ticks_preserved_across_canvas(incremental: bool) {
    let at = format!("timer-ticks incremental={incremental}");
    let ticks = TimerTicks::default();
    let slot: StateSlot = Arc::new(Mutex::new(None));
    let ticks_boot = ticks.clone();
    let slot_boot = Arc::clone(&slot);
    let mut session = Session::start("wgpu-timer", move || {
        stand::boot_alone(
            timer_with_viewport_page,
            move || TimerViewportProps {
                ticks: ticks_boot.clone(),
                slot: Arc::clone(&slot_boot),
            },
            stand::options(incremental),
        )
    })
    .expect("timer viewport session starts");
    let handle = slot.lock().expect("slot").clone().expect("handle");

    // Queue 3 pending ticks without pumping.
    ticks.deliver(3);
    let before = session.harness().doc.snapshot().to_text();
    assert!(before.contains("0.0s"), "{at}: starts at 0.0s");

    // Repeated canvas and lint inspections must not pump or consume pending TimerTicks.
    for _ in 0..2 {
        let json = session
            .run(&canvas("timer-vp"))
            .expect("timer-vp canvas")
            .to_json();
        assert_single_line_sterile_json(&json, &at);
        assert!(json.contains(r#""frames":0,"passes":1,"draws":1,"non_blank":true"#));
    }
    assert!(session.run(&lint()).is_ok());
    assert_eq!(
        session.harness().doc.snapshot().to_text(),
        before,
        "{at}: canvas/lint did not consume pending TimerTicks"
    );
    assert_eq!(handle.get().painted_frames, 0, "{at}: frames stayed 0");

    // Explicit pump consumes the 3 queued ticks (0.3s), proving they were genuinely pending.
    session.harness_mut().pump();
    let after = session.harness().doc.snapshot().to_text();
    assert!(
        after.contains("0.3s"),
        "{at}: queued ticks still pending until explicit pump: {after}"
    );
}

#[track_caller]
fn assert_single_line_sterile_json(line: &str, at: &str) {
    wgpu_common::assert_single_line_sterile_json(line, FORBIDDEN_HOST_TOKENS_STRICT, at);
}

#[track_caller]
fn assert_read_only_invariance(session: &mut Session, handle: &ViewportStateHandle, at: &str) {
    let before_snap = session.harness().doc.snapshot();
    let before_text = before_snap.to_text();
    let before_dom_focus = session.harness().base().get_focussed_node_id();
    let before_a11y = session.harness().doc.accessibility_tree();
    let before_a11y_focus = before_a11y.focus;
    let before_has_changes = session.harness().base().has_changes();
    let before_clock = session.harness().clock().now();
    let before_state = handle.get();

    let first_json = session
        .run(&canvas("wgpu-vp"))
        .expect("first canvas succeeds")
        .to_json();
    let second_json = session
        .run(&canvas("wgpu-vp"))
        .expect("second canvas succeeds")
        .to_json();
    assert_eq!(
        first_json, second_json,
        "{at}: repeated canvas is byte-identical"
    );
    assert!(session.run(&lint()).is_ok(), "{at}: lint succeeds");

    let after_snap = session.harness().doc.snapshot();
    assert_eq!(
        after_snap.to_text(),
        before_text,
        "{at}: snapshot text unchanged"
    );
    assert!(
        before_snap.diff(&after_snap).is_empty(),
        "{at}: snapshot diff is empty"
    );
    assert_eq!(
        session.harness().base().get_focussed_node_id(),
        before_dom_focus,
        "{at}: DOM focus unchanged"
    );
    let after_a11y = session.harness().doc.accessibility_tree();
    assert_eq!(
        after_a11y.focus, before_a11y_focus,
        "{at}: a11y focus unchanged"
    );
    assert_eq!(
        after_a11y.nodes.len(),
        before_a11y.nodes.len(),
        "{at}: a11y node count unchanged"
    );
    assert_eq!(
        session.harness().base().has_changes(),
        before_has_changes,
        "{at}: has_changes unchanged"
    );
    assert_eq!(
        session.harness().clock().now(),
        before_clock,
        "{at}: VirtualClock unchanged"
    );
    assert_eq!(
        handle.get(),
        before_state,
        "{at}: ViewportPaintState unchanged"
    );
}

#[test]
fn wgpu_viewport_metadata_read_only_across_carriers_and_modes() {
    let mut mode_jsons: Vec<String> = Vec::new();
    let mut dpr2_jsons: Vec<String> = Vec::new();

    for incremental in [false, true] {
        let at = format!("incremental={incremental}");
        let (mut session, slot) = boot_meta_session(incremental, false);
        let handle = slot
            .lock()
            .expect("slot")
            .clone()
            .expect("viewport handle installed");

        // Focus button so DOM + a11y focus are non-root before invariance checks.
        assert!(
            session.run(&click("focus-btn")).is_ok(),
            "{at}: focus click ok"
        );
        assert!(
            session.harness().base().get_focussed_node_id().is_some(),
            "{at}: focus-btn holds DOM focus"
        );
        assert_eq!(handle.get().painted_frames, 0, "{at}: no paint yet");

        // 1. Primary WGPU viewport at 1x DPR before any screenshot: frames == 0.
        let outcome = session.run(&canvas("wgpu-vp")).expect("wgpu-vp canvas ok");
        let json = outcome.to_json();
        assert_single_line_sterile_json(&json, &at);
        let Outcome::CanvasSummary {
            canvas: is_canvas,
            width,
            height,
            wgpu: Some(meta),
            ..
        } = outcome
        else {
            panic!("{at}: expected CanvasSummary with wgpu metadata");
        };
        assert!(is_canvas);
        assert_eq!((width, height), (120.0, 70.0), "{at}: logical CSS px");
        assert_eq!(
            meta,
            WgpuViewportMetadata::from_frame(
                AdapterSummary {
                    class: AdapterClass::DiscreteGpu,
                    backend: BackendKind::Vulkan,
                },
                OffscreenFormat::Rgba8UnormSrgb,
                120,
                70,
                0,
                RenderPassStats::new(2, 5),
                true,
            ),
            "{at}: 1x metadata exact"
        );
        assert!(
            json.contains(
                r#""wgpu":{"adapter":"discrete-gpu","backend":"vulkan","format":"rgba8-unorm-srgb","width":120,"height":70,"frames":0,"passes":2,"draws":5,"non_blank":true}"#
            ),
            "{at}: exact json key order: {json}"
        );
        mode_jsons.push(json);

        // 2. Strict read-only invariance across repeated canvas and lint calls (including pending TimerTicks).
        assert_read_only_invariance(&mut session, &handle, &format!("{at} pre-shot"));
        assert_pending_timer_ticks_preserved_across_canvas(incremental);

        // 3. Explicit screenshot increments frames to 1; subsequent canvas reports frames == 1 without mutating.
        assert!(
            session.run(&screenshot()).is_ok(),
            "{at}: screenshot succeeds"
        );
        assert_eq!(
            handle.get().painted_frames,
            1,
            "{at}: screenshot painted 1 frame"
        );
        let after_shot = session
            .run(&canvas("wgpu-vp"))
            .expect("post-shot canvas")
            .to_json();
        assert!(
            after_shot.contains(r#""frames":1,"passes":2,"draws":5,"non_blank":true}"#),
            "{at}: post-shot frames == 1: {after_shot}"
        );
        assert_read_only_invariance(&mut session, &handle, &format!("{at} post-shot"));

        // 4. Truthful blank vs single-non-zero-pixel detection.
        let blank_json = session
            .run(&canvas("wgpu-blank"))
            .expect("blank canvas")
            .to_json();
        assert!(
            blank_json.contains(
                r#""width":40,"height":30,"frames":1,"passes":1,"draws":0,"non_blank":false}"#
            ),
            "{at}: blank frame reads non_blank=false: {blank_json}"
        );
        let one_px_json = session
            .run(&canvas("wgpu-one-px"))
            .expect("one-px canvas")
            .to_json();
        assert!(
            one_px_json.contains(r#""adapter":"integrated-gpu","backend":"metal","format":"rgba8-unorm","width":40,"height":30,"frames":1,"passes":1,"draws":1,"non_blank":true}"#),
            "{at}: single non-zero pixel reads non_blank=true: {one_px_json}"
        );

        // 5. Soft bounds error produces zeroed physical dims/stats and non_blank: false without panicking.
        let soft_json = session
            .run(&canvas("wgpu-soft"))
            .expect("soft bounds canvas")
            .to_json();
        assert!(
            soft_json.contains(r#""wgpu":{"adapter":"virtual-gpu","backend":"dx12","format":"rgba8-unorm","width":0,"height":0,"frames":0,"passes":0,"draws":0,"non_blank":false}"#),
            "{at}: soft bounds metadata exact: {soft_json}"
        );

        // 6. 2D CPU canvas and non-canvas omit `"wgpu"` completely (zero regression).
        let plain_json = session
            .run(&canvas("plain-2d"))
            .expect("plain 2d canvas")
            .to_json();
        assert!(plain_json.starts_with(r#"{"canvas":true,"#));
        assert!(
            !plain_json.contains(r#""wgpu""#),
            "{at}: 2D canvas omits wgpu: {plain_json}"
        );

        let btn_json = session
            .run(&canvas("focus-btn"))
            .expect("non-canvas")
            .to_json();
        assert!(btn_json.starts_with(r#"{"canvas":false,"#));
        assert!(
            !btn_json.contains(r#""wgpu""#),
            "{at}: non-canvas omits wgpu: {btn_json}"
        );

        // 7. DPR 2.0 scaling: logical CSS px stay 120x70 while physical wgpu dims scale to 240x140.
        session.harness_mut().base_mut().set_viewport(Viewport::new(
            stand::VIEWPORT_WIDTH,
            stand::VIEWPORT_HEIGHT,
            2.0,
            ColorScheme::Light,
        ));
        session.harness_mut().pump();
        let dpr2_json = session
            .run(&canvas("wgpu-vp"))
            .expect("dpr2 canvas")
            .to_json();
        assert_single_line_sterile_json(&dpr2_json, &format!("{at} dpr2"));
        assert!(
            dpr2_json.starts_with(r#"{"canvas":true,"width":120,"height":70,"#),
            "{at}: logical CSS px stay 120x70 at 2x DPR: {dpr2_json}"
        );
        assert!(
            dpr2_json.contains(r#""wgpu":{"adapter":"discrete-gpu","backend":"vulkan","format":"rgba8-unorm-srgb","width":240,"height":140,"frames":1,"passes":2,"draws":5,"non_blank":true}"#),
            "{at}: physical wgpu dims scale to 240x140 at 2x DPR: {dpr2_json}"
        );
        dpr2_jsons.push(dpr2_json);

        // 8. Fatal GPU error refuses with Cause::RenderFailed without mutating session.
        let (mut fatal_session, _) = boot_meta_session(incremental, true);
        assert_eq!(
            refused_unchanged(&mut fatal_session, &canvas("wgpu-fatal")),
            (Some(Cause::RenderFailed), true),
            "{at}: fatal viewport refuses RenderFailed"
        );
    }

    assert_eq!(mode_jsons[0], mode_jsons[1], "full vs incremental 1x match");
    assert_eq!(dpr2_jsons[0], dpr2_jsons[1], "full vs incremental 2x match");
}

#[cfg(unix)]
#[test]
fn kept_check_replays_wgpu_metadata_and_detects_wgpu_mutation() {
    use escher_driver::Check;
    use session_common::{record_check, state_dir};

    let calls = [canvas("wgpu-vp"), canvas("plain-2d"), canvas("focus-btn")];
    let dir = state_dir("hw-chk");
    let bytes = record_check(
        &dir,
        || boot_meta_session(false, false).0,
        &calls,
        "wgpu-meta check",
    );
    let check = Check::from_bytes(&bytes).expect("recorded check parses");

    for incremental in [false, true] {
        let mut session = boot_meta_session(incremental, false).0;
        let replay = check.replay(&mut session);
        assert!(
            replay.holds(),
            "incremental={incremental}: check replay holds: {replay:?}"
        );
    }

    let text = String::from_utf8(bytes).expect("check utf8");
    let mutated = text.replacen(r#""draws":5"#, r#""draws":99"#, 1);
    assert_ne!(text, mutated, "mutated check differs");
    let mutated_check = Check::from_bytes(mutated.as_bytes()).expect("mutated check parses");

    for incremental in [false, true] {
        let mut session = boot_meta_session(incremental, false).0;
        let replay = mutated_check.replay(&mut session);
        assert!(!replay.holds());
        let change = replay.change().expect("mutation detected");
        assert_eq!(change.step(), 0);
        assert_eq!(change.keys(), &["wgpu"]);
    }
}

#[cfg(unix)]
const SOCKET_DIRS: [&str; 2] = ["hw-mf", "hw-mi"];

#[cfg(unix)]
#[test]
fn unix_socket_carrier_matches_in_process_and_exits_zero() {
    use escher_driver::{call, start, stop};
    use session_common::{Host, READY, clear, host_command, state_dir};

    let children = ["wgpu_meta_host_full", "wgpu_meta_host_incremental"];
    for (row, incremental) in [false, true].into_iter().enumerate() {
        let dir = state_dir(SOCKET_DIRS[row]);
        clear(&dir);
        let started = start(&dir, host_command(children[row]), READY).expect("socket host starts");
        let mut host = Host::new(started.child);

        let mut reference = boot_meta_session(incremental, false).0;
        for id in ["wgpu-vp", "wgpu-blank", "plain-2d", "focus-btn"] {
            let expected = reference.run(&canvas(id)).expect("in-process ok").to_json();
            let answer = call(&dir, &canvas(id)).expect("socket call ok");
            assert!(answer.accepted, "socket accepted {id}");
            assert_single_line_sterile_json(&answer.json, id);
            assert_eq!(answer.json, expected, "socket matches in-process for {id}");
        }

        assert!(stop(&dir).is_ok(), "host stops cleanly");
        assert_eq!(host.exit_code(), Some(0), "host exits 0 after stop");
        assert!(!dir.exists(), "state directory removed on clean stop");
        clear(&dir);
    }
}

#[cfg(unix)]
fn run_socket_host(dir_name: &str, incremental: bool) {
    use session_common::state_dir;
    escher_driver::serve(
        &state_dir(dir_name),
        boot_meta_session(incremental, false).0,
        Duration::from_secs(120),
    )
    .expect("host serves until stop");
}

#[cfg(unix)]
#[test]
#[ignore = "spawned by unix_socket_carrier_matches_in_process_and_exits_zero"]
fn wgpu_meta_host_full() {
    run_socket_host(SOCKET_DIRS[0], false);
}

#[cfg(unix)]
#[test]
#[ignore = "spawned by unix_socket_carrier_matches_in_process_and_exits_zero"]
fn wgpu_meta_host_incremental() {
    run_socket_host(SOCKET_DIRS[1], true);
}

#[cfg(unix)]
const CLI_DIR: &str = "hw-cli";

#[cfg(unix)]
#[test]
fn cli_carrier_returns_byte_identical_json_with_empty_stderr() {
    use escher_driver::{start, stop};
    use session_common::{Host, READY, clear, host_command, state_dir};

    let dir = state_dir(CLI_DIR);
    clear(&dir);
    let started = start(&dir, host_command("wgpu_meta_host_cli"), READY).expect("cli host starts");
    let mut host = Host::new(started.child);

    let expected_canvas = boot_meta_session(false, false)
        .0
        .run(&canvas("wgpu-vp"))
        .expect("in-process canvas")
        .to_json();
    let expected_help = describe();

    for (child_name, expected, check_host_sterile) in [
        ("cli_child_canvas_wgpu", expected_canvas.as_str(), true),
        ("cli_child_help_doc", expected_help.as_str(), false),
    ] {
        let out = Command::new(std::env::current_exe().expect("test exe"))
            .args(["--ignored", "--exact", child_name, "--nocapture"])
            .env_remove("RUST_LOG")
            .output()
            .expect("cli child runs");
        assert!(
            out.status.success(),
            "{child_name} failed\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr),
        );
        assert!(
            out.stderr.is_empty(),
            "{child_name}: expected 0 stderr bytes, got {}",
            out.stderr.len()
        );
        let stdout = String::from_utf8(out.stdout).expect("stdout utf8");
        let json_lines: Vec<&str> = stdout
            .lines()
            .filter(|line| line.starts_with('{'))
            .collect();
        assert_eq!(json_lines.len(), 1, "{child_name}: exactly one JSON line");
        let line = json_lines[0];
        if check_host_sterile {
            assert_single_line_sterile_json(line, child_name);
        } else {
            assert!(!line.is_empty() && !line.contains('\n') && !line.contains('\u{1b}'));
            assert!(line.len() <= MAX_ANSWER_BYTES);
        }
        assert_eq!(line, expected, "{child_name}: CLI matches expected JSON");
    }

    assert!(stop(&dir).is_ok(), "cli host stops cleanly");
    assert_eq!(host.exit_code(), Some(0), "cli host exits 0");
    assert!(!dir.exists(), "cli state dir removed");
    clear(&dir);
}

#[cfg(unix)]
#[test]
#[ignore = "spawned by cli_carrier_returns_byte_identical_json_with_empty_stderr"]
fn wgpu_meta_host_cli() {
    run_socket_host(CLI_DIR, false);
}

#[cfg(unix)]
#[test]
#[ignore = "spawned by cli_carrier_returns_byte_identical_json_with_empty_stderr"]
fn cli_child_canvas_wgpu() {
    use session_common::state_dir;
    let dir = state_dir(CLI_DIR);
    let args = [
        "canvas",
        "--id",
        "wgpu-vp",
        "--session",
        dir.to_str().expect("utf8 path"),
    ]
    .into_iter()
    .map(std::ffi::OsString::from);
    let code = escher_driver::command_line(args, &[LABEL], |_| Err(SessionError::InvalidLabel));
    assert_eq!(code, ExitCode::SUCCESS);
}

#[cfg(unix)]
#[test]
#[ignore = "spawned by cli_carrier_returns_byte_identical_json_with_empty_stderr"]
fn cli_child_help_doc() {
    let args = ["help"].into_iter().map(std::ffi::OsString::from);
    let code = escher_driver::command_line(args, &[LABEL], |_| Err(SessionError::InvalidLabel));
    assert_eq!(code, ExitCode::SUCCESS);
}

// ---------------------------------------------------------------------------
// MCP carrier + exact tracing spans + zero driver log events + default stderr
// ---------------------------------------------------------------------------

fn verify_mcp_carrier_and_spans() {
    for incremental in [false, true] {
        let at = format!("mcp incremental={incremental}");
        let requests = vec![
            rpc(
                1,
                "initialize",
                r#"{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"t","version":"1"}}"#,
            ),
            rpc(2, "tools/list", "{}"),
            tool_call(3, "help", "{}"),
            tool_call(4, "start", &format!(r#"{{"app":"{LABEL}"}}"#)),
            tool_call(5, "canvas", r#"{"id":"wgpu-vp"}"#),
            tool_call(6, "canvas", r#"{"id":"plain-2d"}"#),
            tool_call(7, "canvas", r#"{"id":"focus-btn"}"#),
            tool_call(8, "stop", "{}"),
        ];

        let recorder = SpanRecorder::default();
        let replies = tracing::subscriber::with_default(recorder.clone(), || {
            tracing::callsite::rebuild_interest_cache();
            serve_lines(&requests, &[LABEL], |_| {
                Ok(boot_meta_session(incremental, false).0)
            })
        });
        assert_eq!(replies.len(), requests.len(), "{at}: one reply per request");

        // Verify tools/list carries 18 tools with help last and canvas describes wgpu (wgpu-viewport).
        let tools_reply = &replies[1];
        assert_eq!(VERBS.len(), 18);
        assert_eq!(
            tools_reply.matches(r#""inputSchema":{"#).count(),
            18,
            "{at}: 18 MCP tools"
        );
        let help_pos = tools_reply
            .rfind(r#"{"name":"help","#)
            .expect("help tool listed");
        let stop_pos = tools_reply
            .rfind(r#"{"name":"stop","#)
            .expect("stop tool listed");
        assert!(help_pos > stop_pos, "{at}: help is the last MCP tool");
        assert!(
            tools_reply.contains("wgpu (wgpu-viewport): "),
            "{at}: canvas tool lists wgpu (wgpu-viewport)"
        );

        // Verify help matches describe().
        let (help_err, help_text) = mcp_tool_result(&replies[2]);
        assert!(
            !help_err && help_text == describe(),
            "{at}: help matches describe()"
        );

        // Verify canvas answers match in-process Session::run byte-for-byte.
        let mut reference = boot_meta_session(incremental, false).0;
        for (reply_idx, id) in [(4usize, "wgpu-vp"), (5, "plain-2d"), (6, "focus-btn")] {
            let expected = reference.run(&canvas(id)).expect("ref ok").to_json();
            let (is_err, text) = mcp_tool_result(&replies[reply_idx]);
            assert!(!is_err, "{at} {id}: accepted");
            assert_single_line_sterile_json(&text, &format!("{at} {id}"));
            assert_eq!(text, expected, "{at} {id}: MCP matches in-process");
        }

        // Verify exact span tree: 1 tool_call parent + 1 command child per canvas call, 0 sub-spans, 0 driver events.
        let log = recorder.0.lock().unwrap();
        assert_eq!(log.driver_events, 0, "{at}: zero driver log events");
        let canvas_tool_indices: Vec<usize> = log
            .spans
            .iter()
            .enumerate()
            .filter(|(_, s)| {
                s.target == "escher_driver"
                    && s.name == "tool_call"
                    && s.fields.iter().any(|(k, v)| *k == "tool" && v == "canvas")
            })
            .map(|(i, _)| i)
            .collect();
        assert_eq!(
            canvas_tool_indices.len(),
            3,
            "{at}: three canvas tool_call spans"
        );

        for tool_idx in canvas_tool_indices {
            let parent = &log.spans[tool_idx];
            assert_eq!(parent.parent, None, "{at}: tool_call is a root span");
            assert_eq!(
                parent.fields,
                vec![
                    ("tool", "canvas".to_string()),
                    ("ending", "accepted".to_string())
                ],
                "{at}: tool_call has exact closed fields"
            );
            let children: Vec<(usize, &SeenSpan)> = log
                .spans
                .iter()
                .enumerate()
                .filter(|(_, s)| s.parent == Some(tool_idx))
                .collect();
            assert_eq!(children.len(), 1, "{at}: exactly one command child span");
            let (cmd_idx, cmd) = children[0];
            assert_eq!(cmd.target, "escher_driver");
            assert_eq!(cmd.name, "command");
            assert_eq!(
                cmd.fields,
                vec![("verb", "canvas".to_string())],
                "{at}: command span has verb=canvas only"
            );
            let grand_children = log
                .spans
                .iter()
                .filter(|s| s.parent == Some(cmd_idx))
                .count();
            assert_eq!(grand_children, 0, "{at}: zero sub-spans under command");
        }
    }
}

#[test]
fn mcp_carrier_and_tracing_spans_hold_with_zero_driver_logs() {
    // Run span verification and default-stderr telemetry checks in isolated single-threaded child
    // processes so no concurrent test thread can perturb tracing-core's global callsite cache or
    // global subscriber initialization.
    for child in [
        "child_mcp_spans_probe",
        "child_telemetry_zero_chatter_probe",
    ] {
        let probe = Command::new(std::env::current_exe().expect("test exe"))
            .args(["--ignored", "--exact", child, "--nocapture"])
            .env_remove("RUST_LOG")
            .output()
            .expect("mcp/telemetry child runs");
        assert!(
            probe.status.success(),
            "{child} failed\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&probe.stdout),
            String::from_utf8_lossy(&probe.stderr),
        );
        assert!(
            probe.stderr.is_empty(),
            "{child}: expected 0 bytes on default stderr, got {}",
            probe.stderr.len()
        );
    }
}

#[test]
#[ignore = "spawned by mcp_carrier_and_tracing_spans_hold_with_zero_driver_logs"]
fn child_mcp_spans_probe() {
    verify_mcp_carrier_and_spans();
}

#[test]
#[ignore = "spawned by mcp_carrier_and_tracing_spans_hold_with_zero_driver_logs"]
fn child_telemetry_zero_chatter_probe() {
    let sink = SinkBuf::default();
    let writer = sink.clone();
    assert_eq!(
        escher_telemetry::init_with_writer(escher_telemetry::service_identity!(), move || {
            writer.clone()
        }),
        Ok(escher_telemetry::InitOutcome::Installed)
    );
    let mut session = boot_meta_session(false, false).0;
    let json = session
        .run(&canvas("wgpu-vp"))
        .expect("canvas ok")
        .to_json();
    assert_single_line_sterile_json(&json, "telemetry probe");
    assert!(
        sink.0.lock().unwrap().is_empty(),
        "default RUST_LOG-unset sink emits 0 bytes on canvas inspection"
    );
}

// ---------------------------------------------------------------------------
// Display-free live WGPU tracked render-pass probe
// ---------------------------------------------------------------------------

#[test]
fn live_wgpu_tracked_metadata_probe_display_free_zero_stderr() {
    let out = Command::new(std::env::current_exe().expect("test exe"))
        .args([
            "--ignored",
            "--exact",
            "child_live_wgpu_tracked_metadata_probe",
            "--nocapture",
        ])
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("RUST_LOG")
        .output()
        .expect("live wgpu probe runs");
    assert!(
        out.status.success(),
        "live wgpu probe failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    assert!(
        out.stderr.is_empty(),
        "expected 0 bytes on stderr, got {}:\n{}",
        out.stderr.len(),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[derive(Props, Clone)]
struct LiveTrackedProps {
    ctx: Arc<HeadlessWgpuContext>,
    draw_triangle: bool,
    slot: StateSlot,
}

impl PartialEq for LiveTrackedProps {
    fn eq(&self, other: &Self) -> bool {
        self.draw_triangle == other.draw_triangle
            && Arc::ptr_eq(&self.ctx, &other.ctx)
            && Arc::ptr_eq(&self.slot, &other.slot)
    }
}

fn live_tracked_page(props: LiveTrackedProps) -> Element {
    let ctx = Arc::clone(&props.ctx);
    let draw_triangle = props.draw_triangle;
    let slot = Arc::clone(&props.slot);
    let attr = use_hook(move || {
        let pipeline = draw_triangle.then(|| {
            build_triangle_pipeline(ctx.device(), OffscreenFormat::Rgba8Unorm.to_wgpu_format())
        });

        let widget = WgpuViewportWidget::from_wgpu_tracked(
            Arc::clone(&ctx),
            WgpuViewportOptions::default(),
            move |_device, _queue, encoder, view, _w, _h, _scale| {
                record_clear_triangle_pass(encoder, view, pipeline.as_ref());
            },
        );
        *slot.lock().expect("live slot") = Some(widget.state_handle());
        CustomWidgetAttr::new(widget)
    });

    rsx! {
        div { id: "live-root", style: "position: fixed; left: 0; top: 0; width: 400px; height: 300px;",
            object {
                id: "live-vp",
                style: "position: absolute; left: 10px; top: 10px; display: block; width: 64px; height: 48px;",
                "data": attr,
            }
        }
    }
}

#[track_caller]
fn verify_live_tracked_policy(policy: AdapterPolicy) {
    let ctx = Arc::new(
        HeadlessWgpuContext::select(HeadlessWgpuOptions {
            policy,
            ..Default::default()
        })
        .expect("enumerated adapter class initializes"),
    );
    let summary = ctx.summary();

    for incremental in [false, true] {
        for (draw_triangle, expected_draws, expected_non_blank) in
            [(true, 1u64, true), (false, 0u64, false)]
        {
            let at = format!("policy={policy:?} incremental={incremental} draw={draw_triangle}");
            let slot: StateSlot = Arc::new(Mutex::new(None));
            let slot_boot = Arc::clone(&slot);
            let ctx_boot = Arc::clone(&ctx);
            let mut session = Session::start("live-meta", move || {
                stand::boot_alone(
                    live_tracked_page,
                    move || LiveTrackedProps {
                        ctx: Arc::clone(&ctx_boot),
                        draw_triangle,
                        slot: Arc::clone(&slot_boot),
                    },
                    stand::options(incremental),
                )
            })
            .expect("live session starts");
            let handle = slot.lock().expect("slot").clone().expect("handle");

            let before = session.run(&canvas("live-vp")).expect("live canvas ok");
            assert_single_line_sterile_json(&before.to_json(), &at);
            assert_eq!(handle.get().painted_frames, 0, "{at}: canvas is read-only");
            let Outcome::CanvasSummary {
                wgpu: Some(meta0), ..
            } = before
            else {
                panic!("{at}: expected wgpu metadata");
            };
            assert_eq!(
                meta0,
                WgpuViewportMetadata::from_frame(
                    summary,
                    OffscreenFormat::Rgba8Unorm,
                    64,
                    48,
                    0,
                    RenderPassStats::new(1, expected_draws),
                    expected_non_blank,
                ),
                "{at}: pre-shot live metadata exact"
            );

            assert!(session.run(&screenshot()).is_ok(), "{at}: live shot ok");
            assert_eq!(
                handle.get().painted_frames,
                1,
                "{at}: shot increments frames"
            );

            let after = session
                .run(&canvas("live-vp"))
                .expect("post-shot canvas ok");
            assert_eq!(
                handle.get().painted_frames,
                1,
                "{at}: post-shot canvas read-only"
            );
            let Outcome::CanvasSummary {
                wgpu: Some(meta1), ..
            } = after
            else {
                panic!("{at}: expected post-shot wgpu metadata");
            };
            assert_eq!(meta1.frames, 1, "{at}: frames == 1");
            assert_eq!(meta1.passes, 1, "{at}: passes == 1");
            assert_eq!(meta1.draws, expected_draws, "{at}: draws match");
            assert_eq!(
                meta1.non_blank, expected_non_blank,
                "{at}: non_blank matches"
            );
        }
    }
}

#[test]
#[ignore = "spawned by live_wgpu_tracked_metadata_probe_display_free_zero_stderr"]
fn child_live_wgpu_tracked_metadata_probe() {
    let adapters = enumerate_headless_adapters(BackendMask::PRIMARY, DEFAULT_DEVICE_TIMEOUT)
        .expect("headless adapter enumeration succeeds");

    if adapters.is_empty() {
        for policy in [
            AdapterPolicy::PreferHardware,
            AdapterPolicy::PreferSoftware,
            AdapterPolicy::HardwareOnly,
            AdapterPolicy::SoftwareOnly,
        ] {
            assert_host_sterile_no_adapter(policy);
        }
        return;
    }

    let has_hardware = adapters.iter().any(|s| s.class.is_hardware());
    let has_software = adapters.iter().any(|s| s.class.is_software());

    if has_hardware {
        verify_live_tracked_policy(AdapterPolicy::HardwareOnly);
        verify_live_tracked_policy(AdapterPolicy::PreferHardware);
    } else {
        assert_host_sterile_no_adapter(AdapterPolicy::HardwareOnly);
    }

    if has_software {
        verify_live_tracked_policy(AdapterPolicy::SoftwareOnly);
        verify_live_tracked_policy(AdapterPolicy::PreferSoftware);
    } else {
        assert_host_sterile_no_adapter(AdapterPolicy::SoftwareOnly);
        if has_hardware {
            verify_live_tracked_policy(AdapterPolicy::PreferSoftware);
        }
    }
}
