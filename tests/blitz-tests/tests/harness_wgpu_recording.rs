//! End-to-end WGPU session recording, deterministic replay, cross-OS portable check discipline,
//! carrier JSON/stderr silence, and dual-build trace scrubbing parity tests.
//!
//! Verifies owner-only (`0700` dir / `0600` `check-{n}.json`), bounded (`<= 400` records,
//! `<= 1,048,576` bytes), pixel-free, host-sterile kept checks for WGPU-backed sessions across
//! in-process `Session::recording_into`, Unix socket (`serve`/`call`/`stop` with clean exit 0),
//! CLI (`serve`, client verbs, `coverage`, refused `start --record`), and MCP stdio (`mcp --record`),
//! alongside cross-OS portable check replay (excluding non-portable `screenshot`, `wgpu.adapter`,
//! `wgpu.backend`, and GPU-rasterized image digests), cross-OS MCP stdio, off-Unix
//! (`#[cfg(not(unix))]`) unsupported-recording refusals, empty default stderr (`RUST_LOG` unset)
//! even under live software WGPU adapters, and allowlist-scrubbed `RUST_LOG=trace` stderr with
//! zero WGPU/naga, adapter, pixel, content, or recording needles across both default and
//! `--features blitz-dom/tracing` builds.

use std::process::Command;
#[cfg(unix)]
use std::process::Stdio;
use std::sync::{Arc, Mutex};

use accesskit::Role;
use blitz_dom::{BoundingRect, VirtualNodeDeclaration};
use blitz_test_harness::{
    AdapterClass, AdapterPolicy, AdapterSummary, BackendKind, BackendMask, DEFAULT_DEVICE_TIMEOUT,
    HeadlessWgpuContext, HeadlessWgpuOptions, OffscreenFormat, OffscreenReadbackError,
    OffscreenRenderTarget, OffscreenTargetOptions, RasterViewportSource, RenderPassStats,
    ViewportInteractionCallbacks, WgpuDiagnostic, WgpuViewportOptions, WgpuViewportWidget,
    capture_wgpu_diagnostics, enumerate_headless_adapters, record_wgpu_diagnostic, wgpu,
};
use dioxus::prelude::*;
use dioxus_native_dom::CustomWidgetAttr;
#[cfg(unix)]
use escher_driver::Cause;
use escher_driver::{
    CAUSES, Call, Check, MASKED_STAND_IN, Outcome, Session, SessionError, VERBS, describe,
    handler_coverage,
};
use escher_telemetry::{ENGINE_TARGET_PREFIXES, ESCHER_TARGET_PREFIXES, SAFE_FIELDS};
use seven_guis::stand;

mod session_common;
use session_common::{
    actions, advance, canvas, click, drag_by_steps, graph, layout, lint, mcp_tool_result, press,
    screenshot, serve_lines, snapshot, tool_call, type_into,
};
#[cfg(unix)]
use session_common::{canvas_full, screenshot_of, shot_prefix};
mod wgpu_common;
use wgpu_common::{
    FORBIDDEN_RECORDING_HOST_TOKENS as FORBIDDEN_HOST_TOKENS, INVALID_WGSL, MAX_ANSWER_BYTES,
    SinkBuf, assert_host_sterile_no_adapter, build_triangle_pipeline, decl, lock_unpoison,
    point_in_rect, record_clear_triangle_pass, rpc, solid_raster,
};

const LABEL: &str = "wgpu-rec";
const MAX_CHECK_STEPS: usize = 400;
const PASSWORD_SENTINEL: &str = "Wgpu-Secret-Pw-8kQx";
const TYPED_SENTINEL: &str = "Wgpu-Note-Text-3zLm";
const ENGINE_SENTINEL: &str = "Wgpu-Engine-Msg-5pVr";

/// Canonical cross-OS portable WGPU check: exercises virtual-node `click`, `drag`, `press`,
/// masked `type`, `advance`, `snapshot`, `actions`, `graph`, `layout`, `lint`, and closed
/// `not-found` refusal while deliberately excluding non-portable `screenshot`, `canvas` /
/// `wgpu.adapter` / `wgpu.backend`, and GPU-rasterized image digests.
const PORTABLE_WGPU_CHECK: &str = r#"[
{"tool":"start","arguments":{"app":"wgpu-rec"},"format":1},
{"tool":"snapshot","arguments":{},"accepted":true,"digest":"8f51c6769ceae763","answer":{"text":"Unknown \"\" id=\"/html:0\" @0,0 800x8\n  Unknown \"\" id=\"/html:0/body:0\" @8,8 784x0\n    GenericContainer \"\" id=\"main\" @8,8 784x0\n      GenericContainer \"\" id=\"wgpu-root\" @0,0 800x600\n        Group \"WGPU recording viewport\" id=\"wgpu-vp\" clickable @20,20 200x120\n          Button \"Node Alpha\" id=\"wgpu-vp///node-alpha\" enabled unselected @30,30 70x32\n          Button \"Node Beta\" id=\"wgpu-vp///node-beta\" enabled unselected @120,30 70x32\n        Button \"Run\" id=\"wgpu-btn\" enabled clickable @20,160 140x40\n        PasswordInput \"Secret token\" id=\"wgpu-secret\" enabled value=\"\" @20,220 220x36\n        TextInput \"Note\" id=\"wgpu-note\" enabled value=\"\" @20,276 220x36\n        Paragraph \"c=0 b=0\" id=\"wgpu-status\" @20,332 260x40\n"}},
{"tool":"actions","arguments":{},"accepted":true,"digest":"8e524c948737d524","answer":{"nodes":[{"id":"wgpu-vp","keyed":true,"verbs":[{"verb":"click"},{"verb":"type"},{"verb":"scroll"},{"verb":"screenshot"},{"verb":"layout"},{"verb":"canvas"},{"verb":"drag"}]},{"id":"wgpu-vp///node-alpha","owner":"wgpu-vp","keyed":false,"verbs":[{"verb":"click"},{"verb":"type","cause":"not-found"},{"verb":"scroll","cause":"not-found"},{"verb":"screenshot","cause":"not-found"},{"verb":"layout"},{"verb":"canvas","cause":"not-found"},{"verb":"drag"}]},{"id":"wgpu-vp///node-beta","owner":"wgpu-vp","keyed":false,"verbs":[{"verb":"click"},{"verb":"type","cause":"not-found"},{"verb":"scroll","cause":"not-found"},{"verb":"screenshot","cause":"not-found"},{"verb":"layout"},{"verb":"canvas","cause":"not-found"},{"verb":"drag"}]},{"id":"wgpu-btn","keyed":true,"verbs":[{"verb":"click"},{"verb":"type"},{"verb":"scroll"},{"verb":"screenshot"},{"verb":"layout"},{"verb":"canvas"},{"verb":"drag"}]},{"id":"wgpu-secret","keyed":true,"verbs":[{"verb":"click"},{"verb":"type"},{"verb":"scroll"},{"verb":"screenshot"},{"verb":"layout"},{"verb":"canvas"},{"verb":"drag"}]},{"id":"wgpu-note","keyed":true,"verbs":[{"verb":"click"},{"verb":"type"},{"verb":"scroll"},{"verb":"screenshot"},{"verb":"layout"},{"verb":"canvas"},{"verb":"drag"}]}]}},
{"tool":"graph","arguments":{},"accepted":true,"digest":"f15dcb7fa0c66d61","answer":{"nodes":[{"id":"/html:0","handlers":[],"reads":[]},{"id":"/html:0/body:0","handlers":[],"reads":[]},{"id":"main","handlers":[],"reads":[]},{"id":"wgpu-root","component":"wgpu_recording_page","handlers":[],"reads":[]},{"id":"wgpu-vp","component":"wgpu_recording_page","handlers":[{"event":"click","writes":[]}],"reads":[]},{"id":"wgpu-vp///node-alpha","owner":"wgpu-vp","component":"wgpu_recording_page","handlers":[],"reads":[]},{"id":"wgpu-vp///node-beta","owner":"wgpu-vp","component":"wgpu_recording_page","handlers":[],"reads":[]},{"id":"wgpu-btn","component":"wgpu_recording_page","handlers":[{"event":"click","writes":[]}],"reads":[]},{"id":"wgpu-secret","component":"wgpu_recording_page","handlers":[{"event":"input","writes":[]}],"reads":[]},{"id":"wgpu-note","component":"wgpu_recording_page","handlers":[{"event":"input","writes":[]}],"reads":[]},{"id":"wgpu-status","component":"wgpu_recording_page","handlers":[],"reads":[]}],"states":[]}},
{"tool":"layout","arguments":{"id":"wgpu-vp///node-alpha"},"accepted":true,"digest":"40d1ae5d0f95785e","answer":{"id":"wgpu-vp///node-alpha","bounds":{"x":30,"y":30,"width":70,"height":32},"laid_out":{"x":30,"y":30,"width":70,"height":32},"placed":{"by":"app","container":"wgpu-vp","canvas":"wgpu-vp","at":{"x":10,"y":10}},"shifts":[],"width":{"px":70,"by":"layout","size":"auto","min":"auto","max":"none"},"height":{"px":32,"by":"layout","size":"auto","min":"auto","max":"none"}}},
{"tool":"lint","arguments":{},"accepted":true,"digest":"621ffb913d48ff5b","answer":{"findings":[{"id":"/html:0/body:0","defect":"zero-size","bounds":[8,8,784,0]},{"id":"main","defect":"zero-size","bounds":[8,8,784,0]}]}},
{"tool":"click","arguments":{"id":"wgpu-vp///node-alpha"},"accepted":true,"digest":"87884c74bebaae59","answer":{"settled":true,"added":[],"removed":[],"changed":[{"id":"wgpu-vp","parent":"wgpu-root","role":"Group","name":"WGPU recording viewport","invalid":false,"focused":true,"clickable":true,"bounds":[20,20,200,120],"differs":["focused"]},{"id":"wgpu-vp///node-alpha","parent":"wgpu-vp","role":"Button","name":"Node Alpha Active","enabled":true,"selected":true,"invalid":false,"focused":false,"clickable":false,"bounds":[30,30,70,32],"differs":["name","selected"]},{"id":"wgpu-status","parent":"wgpu-root","role":"Paragraph","name":"c=1 b=0","invalid":false,"focused":false,"clickable":false,"bounds":[20,332,260,40],"differs":["name"]}]}},
{"tool":"drag","arguments":{"id":"wgpu-vp","dx":18,"dy":-12,"steps":3},"accepted":true,"digest":"2c6bc8c2e5bfe7b4","answer":{"settled":true,"added":[],"removed":[],"changed":[{"id":"wgpu-vp///node-beta","parent":"wgpu-vp","role":"Button","name":"Node Beta Panned","enabled":true,"selected":false,"invalid":false,"focused":false,"clickable":false,"bounds":[120,30,70,32],"differs":["name"]},{"id":"wgpu-status","parent":"wgpu-root","role":"Paragraph","name":"c=2 b=0","invalid":false,"focused":false,"clickable":false,"bounds":[20,332,260,40],"differs":["name"]}]}},
{"tool":"press","arguments":{"key":"tab"},"accepted":true,"digest":"ae7930540bd9467f","answer":{"settled":true,"added":[],"removed":[],"changed":[{"id":"wgpu-vp","parent":"wgpu-root","role":"Group","name":"WGPU recording viewport","invalid":false,"focused":false,"clickable":true,"bounds":[20,20,200,120],"differs":["focused"]},{"id":"wgpu-btn","parent":"wgpu-root","role":"Button","name":"Run","enabled":true,"invalid":false,"focused":true,"clickable":true,"bounds":[20,160,140,40],"differs":["focused"]}]}},
{"tool":"type","arguments":{"id":"wgpu-secret","text":"masked"},"masked":true,"accepted":true,"digest":"0ed0d33da92801e0","answer":{"settled":true,"added":[],"removed":[],"changed":[{"id":"wgpu-btn","parent":"wgpu-root","role":"Button","name":"Run","enabled":true,"invalid":false,"focused":false,"clickable":true,"bounds":[20,160,140,40],"differs":["focused"]},{"id":"wgpu-secret","parent":"wgpu-root","role":"PasswordInput","name":"Secret token","enabled":true,"value":"••••••••","invalid":false,"focused":true,"clickable":false,"bounds":[20,220,220,36],"differs":["value","focused"]}]}},
{"tool":"advance","arguments":{"ms":250},"accepted":true,"digest":"4a89b6253c38641a","answer":{"settled":true,"added":[],"removed":[],"changed":[],"advanced_ms":250}},
{"tool":"click","arguments":{"id":"missing-wgpu-target"},"accepted":false,"digest":"9a1c4898c5f0cb90","answer":{"refused":{"cause":"not-found","meaning":"no element on the screen reads the id, or the id names a node a canvas declares, which only `click`, `drag` and `layout` take","remedy":"take a snapshot and use an id it lists"}}}
]
"#;

#[track_caller]
fn assert_single_line_sterile_json(line: &str, at: &str) {
    wgpu_common::assert_single_line_sterile_json(line, FORBIDDEN_HOST_TOKENS, at);
}

#[track_caller]
fn assert_sterile_kept_check_bytes(bytes: &[u8], at: &str) -> Check {
    assert!(
        bytes.len() <= MAX_ANSWER_BYTES,
        "{at}: check exceeds 1 MiB ({})",
        bytes.len()
    );
    let check = Check::from_bytes(bytes).unwrap_or_else(|_| panic!("{at}: check parses"));
    assert!(
        check.steps().len() + 1 <= MAX_CHECK_STEPS,
        "{at}: check exceeds 400 records ({})",
        check.steps().len() + 1
    );
    let text = std::str::from_utf8(bytes).expect("kept check is utf8");
    for forbidden in [r#""png""#, "iVBORw0KGgo", "31, 147, 219", "1f93db"] {
        assert!(
            !text.contains(forbidden),
            "{at}: kept check leaked pixel marker {forbidden:?}"
        );
    }
    for forbidden in FORBIDDEN_HOST_TOKENS {
        assert!(
            !text.contains(forbidden),
            "{at}: kept check leaked host token {forbidden:?}"
        );
    }
    assert!(
        !text.contains(PASSWORD_SENTINEL),
        "{at}: kept check leaked password sentinel"
    );
    check
}

#[derive(Clone)]
enum WgpuSourceKind {
    Deterministic,
    Live(Arc<HeadlessWgpuContext>),
}

#[derive(Default)]
struct WgpuSceneState {
    alpha_selected: bool,
    alpha_diverged: bool,
    dragging: bool,
    drag_start: (f64, f64),
    pan_dx: i32,
    pan_dy: i32,
}

fn build_scene_nodes(state: &WgpuSceneState) -> Vec<VirtualNodeDeclaration> {
    let alpha_name = if state.alpha_diverged {
        "Node Alpha Diverged"
    } else if state.alpha_selected {
        "Node Alpha Active"
    } else {
        "Node Alpha"
    };
    let beta_name = if state.pan_dx != 0 || state.pan_dy != 0 {
        "Node Beta Panned"
    } else {
        "Node Beta"
    };
    vec![
        decl(
            "node-alpha",
            Role::Button,
            alpha_name,
            (10.0, 10.0, 70.0, 32.0),
            false,
            Some(state.alpha_selected),
        ),
        decl(
            "node-beta",
            Role::Button,
            beta_name,
            (100.0, 10.0, 70.0, 32.0),
            false,
            Some(false),
        ),
    ]
}

#[derive(Props, Clone)]
struct WgpuRecordingProps {
    source_kind: WgpuSourceKind,
    variant_diverge: bool,
    include_fatal: bool,
    emit_wgpu_diagnostic: bool,
}

impl PartialEq for WgpuRecordingProps {
    fn eq(&self, other: &Self) -> bool {
        let same_source = match (&self.source_kind, &other.source_kind) {
            (WgpuSourceKind::Deterministic, WgpuSourceKind::Deterministic) => true,
            (WgpuSourceKind::Live(a), WgpuSourceKind::Live(b)) => Arc::ptr_eq(a, b),
            _ => false,
        };
        same_source
            && self.variant_diverge == other.variant_diverge
            && self.include_fatal == other.include_fatal
            && self.emit_wgpu_diagnostic == other.emit_wgpu_diagnostic
    }
}

fn build_live_widget(
    ctx: Arc<HeadlessWgpuContext>,
    interaction: ViewportInteractionCallbacks,
) -> CustomWidgetAttr {
    let pipeline =
        build_triangle_pipeline(ctx.device(), OffscreenFormat::Rgba8Unorm.to_wgpu_format());

    CustomWidgetAttr::new(
        WgpuViewportWidget::from_wgpu_tracked(
            ctx,
            WgpuViewportOptions::default(),
            move |_device, _queue, encoder, view, _w, _h, _scale| {
                record_clear_triangle_pass(encoder, view, Some(&pipeline));
            },
        )
        .with_interaction(interaction),
    )
}

fn wgpu_recording_page(props: WgpuRecordingProps) -> Element {
    let source_kind = props.source_kind.clone();
    let variant_diverge = props.variant_diverge;
    let emit_wgpu_diagnostic = props.emit_wgpu_diagnostic;
    let mut clicks = use_signal(|| 0u32);
    let mut btn_count = use_signal(|| 0u32);
    let mut secret_val = use_signal(String::new);
    let mut note_val = use_signal(String::new);

    let vp_attr = use_hook(move || {
        let state = Arc::new(Mutex::new(WgpuSceneState::default()));
        let vn_state = Arc::clone(&state);
        let ev_state = Arc::clone(&state);
        let interaction = ViewportInteractionCallbacks::new()
            .on_virtual_nodes(move || build_scene_nodes(&lock_unpoison(&vn_state)))
            .on_event(move |event| {
                let mut st = lock_unpoison(&ev_state);
                match &event.data {
                    blitz_traits::events::UiEventData::PointerDown(ptr) => {
                        let px = f64::from(ptr.page_x());
                        let py = f64::from(ptr.page_y());
                        let alpha_rect = BoundingRect {
                            x: 10.0,
                            y: 10.0,
                            width: 70.0,
                            height: 32.0,
                        };
                        if point_in_rect(px, py, alpha_rect) {
                            st.alpha_selected = true;
                            st.alpha_diverged = variant_diverge;
                        } else {
                            st.dragging = true;
                            st.drag_start = (px, py);
                        }
                    }
                    blitz_traits::events::UiEventData::PointerMove(ptr) if st.dragging => {
                        let px = f64::from(ptr.page_x());
                        let py = f64::from(ptr.page_y());
                        st.pan_dx = (px - st.drag_start.0).round() as i32;
                        st.pan_dy = (py - st.drag_start.1).round() as i32;
                    }
                    blitz_traits::events::UiEventData::PointerUp(_) => {
                        st.dragging = false;
                    }
                    _ => {}
                }
            });

        match source_kind {
            WgpuSourceKind::Deterministic => {
                let source = RasterViewportSource::new(|w, h, _, _| {
                    Ok(solid_raster(w, h, [31, 147, 219, 255]))
                })
                .with_adapter_summary(AdapterSummary {
                    class: AdapterClass::Software,
                    backend: BackendKind::Vulkan,
                })
                .with_pass_stats(RenderPassStats::new(1, 3));
                CustomWidgetAttr::new(
                    WgpuViewportWidget::new(source, WgpuViewportOptions::default())
                        .with_interaction(interaction),
                )
            }
            WgpuSourceKind::Live(ctx) => build_live_widget(ctx, interaction),
        }
    });

    let fatal_attr = use_hook(|| {
        CustomWidgetAttr::new(WgpuViewportWidget::from_raster_fn(
            WgpuViewportOptions::default(),
            |_, _, _, _| Err(OffscreenReadbackError::ShaderCompilation),
        ))
    });

    rsx! {
        div {
            id: "wgpu-root",
            style: "position: fixed; left: 0; top: 0; width: 800px; height: 600px; background-color: #ffffff; color: #000000; box-sizing: border-box; margin: 0; padding: 0;",
            object {
                id: "wgpu-vp",
                tabindex: "0",
                role: "group",
                aria_label: "WGPU recording viewport",
                style: "position: absolute; left: 20px; top: 20px; display: block; width: 200px; height: 120px; box-sizing: border-box; margin: 0; padding: 0; border: 0;",
                "data": vp_attr,
                onclick: move |_| {
                    let delta = if variant_diverge { 2 } else { 1 };
                    clicks += delta;
                },
            }
            button {
                id: "wgpu-btn",
                style: "position: absolute; left: 20px; top: 160px; width: 140px; height: 40px; background-color: #ffffff; color: #000000; border: 1px solid #000000; box-sizing: border-box; margin: 0; padding: 0; font-size: 14px;",
                onclick: move |_| {
                    btn_count += 1;
                    if emit_wgpu_diagnostic {
                        record_wgpu_diagnostic(WgpuDiagnostic::from_validation_text(
                            "In Device::create_shader_module with label 'secret-shader-lbl' at \
                             /home/alice/dev/app.rs:42:9 using /usr/lib/libvulkan_mesa.so.1 \
                             Id(7, 2) VkShaderModule(0xdeadbeef)\n\
                             ┌─ wgsl:3:1\n\
                             3 │ @fragment fn fs_secret() { let leaked_wgsl = 1; }\n\
                             Reason: WGSL type mismatch",
                        ));
                    }
                },
                "Run"
            }
            input {
                id: "wgpu-secret",
                r#type: "password",
                aria_label: "Secret token",
                value: "{secret_val}",
                oninput: move |ev| secret_val.set(ev.value()),
                style: "position: absolute; left: 20px; top: 220px; width: 220px; height: 36px; background-color: #ffffff; color: #000000; border: 1px solid #000000; box-sizing: border-box; margin: 0; padding: 0; font-size: 14px;",
            }
            input {
                id: "wgpu-note",
                r#type: "text",
                aria_label: "Note",
                value: "{note_val}",
                oninput: move |ev| note_val.set(ev.value()),
                style: "position: absolute; left: 20px; top: 276px; width: 220px; height: 36px; background-color: #ffffff; color: #000000; border: 1px solid #000000; box-sizing: border-box; margin: 0; padding: 0; font-size: 14px;",
            }
            p {
                id: "wgpu-status",
                style: "position: absolute; left: 20px; top: 332px; width: 260px; height: 40px; background-color: #ffffff; color: #000000; box-sizing: border-box; margin: 0; padding: 0; font-size: 14px;",
                "c={clicks} b={btn_count}"
            }
            if props.include_fatal && btn_count() > 0 {
                object {
                    id: "wgpu-fatal",
                    role: "group",
                    aria_label: "Fatal WGPU viewport",
                    style: "position: absolute; left: 260px; top: 20px; display: block; width: 80px; height: 60px; box-sizing: border-box; margin: 0; padding: 0; border: 0;",
                    "data": fatal_attr,
                }
            }
        }
    }
}

fn boot_session(
    label: &str,
    source_kind: WgpuSourceKind,
    incremental: bool,
    variant_diverge: bool,
    include_fatal: bool,
    emit_wgpu_diagnostic: bool,
) -> Session {
    Session::start(label, move || {
        let kind = source_kind.clone();
        stand::boot_alone(
            wgpu_recording_page,
            move || WgpuRecordingProps {
                source_kind: kind.clone(),
                variant_diverge,
                include_fatal,
                emit_wgpu_diagnostic,
            },
            stand::options(incremental),
        )
    })
    .expect("wgpu recording session starts")
}

fn boot_deterministic(incremental: bool, variant_diverge: bool, include_fatal: bool) -> Session {
    boot_session(
        LABEL,
        WgpuSourceKind::Deterministic,
        incremental,
        variant_diverge,
        include_fatal,
        false,
    )
}

fn portable_calls() -> Vec<Call> {
    vec![
        snapshot(),
        actions(),
        graph(),
        layout("wgpu-vp///node-alpha"),
        lint(),
        click("wgpu-vp///node-alpha"),
        drag_by_steps("wgpu-vp", 18, -12, 3),
        press("tab", false),
        type_into("wgpu-secret", PASSWORD_SENTINEL),
        advance(250),
        click("missing-wgpu-target"),
    ]
}

// ===========================================================================
// 1. Unix: Owner-only, bounded, pixel-free, sterile WGPU recording & replay
// ===========================================================================

#[cfg(unix)]
#[test]
fn wgpu_recorded_session_keeps_owner_only_bounded_sterile_checks_and_replays() {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    use session_common::{mode, state_dir};

    for incremental in [false, true] {
        let mode_label = if incremental { "incremental" } else { "full" };
        let dir = state_dir(if incremental {
            "hw-rec-inc"
        } else {
            "hw-rec-full"
        });
        let _ = fs::remove_dir_all(&dir);

        let calls = vec![
            snapshot(),
            canvas("wgpu-vp"),
            canvas_full("wgpu-vp"),
            screenshot(),
            screenshot_of("wgpu-vp"),
            click("wgpu-vp///node-alpha"),
            drag_by_steps("wgpu-vp", 18, -12, 3),
            press("tab", false),
            type_into("wgpu-secret", PASSWORD_SENTINEL),
            type_into("wgpu-note", TYPED_SENTINEL),
            advance(250),
            actions(),
            graph(),
            layout("wgpu-vp///node-alpha"),
            lint(),
            click("wgpu-btn"),
            click("missing-wgpu-target"),
            canvas("wgpu-fatal"),
        ];

        {
            let mut session = boot_deterministic(incremental, false, true)
                .recording_into(&dir)
                .expect("recording starts");
            for (idx, call) in calls.iter().enumerate() {
                let res = session.run(call);
                match idx {
                    16 => assert_eq!(
                        res.expect_err("missing target refused").cause(),
                        Cause::NotFound,
                        "{mode_label}: step 16 refused not-found"
                    ),
                    17 => assert_eq!(
                        res.expect_err("fatal viewport refused").cause(),
                        Cause::RenderFailed,
                        "{mode_label}: step 17 refused render-failed"
                    ),
                    _ => assert!(res.is_ok(), "{mode_label}: step {idx} accepted"),
                }
                assert!(
                    !session.recording_failed(),
                    "{mode_label}: recording stands at step {idx}"
                );
            }
        }

        let check_file = dir.join("check-1.json");
        assert_eq!(mode(&dir), 0o700, "{mode_label}: dir mode 0700");
        assert_eq!(mode(&check_file), 0o600, "{mode_label}: file mode 0600");

        let bytes = fs::read(&check_file).expect("check-1.json reads");
        let check = assert_sterile_kept_check_bytes(&bytes, mode_label);
        assert_eq!(check.app(), LABEL, "{mode_label}: app label");
        assert_eq!(check.steps().len(), calls.len(), "{mode_label}: step count");

        let text = std::str::from_utf8(&bytes).expect("utf8");
        let mut shot_ref = boot_deterministic(incremental, false, true);
        let prefix = shot_prefix(&mut shot_ref);
        assert!(
            !text.contains(&prefix),
            "{mode_label}: check omits screenshot base64 prefix"
        );
        assert!(
            check.steps()[8].masked(),
            "{mode_label}: password type step is masked"
        );
        assert!(
            check.steps()[8]
                .call()
                .args
                .iter()
                .any(|(k, v)| k == "text"
                    && *v == escher_driver::ArgValue::Text(MASKED_STAND_IN.into())),
            "{mode_label}: password type uses MASKED_STAND_IN"
        );
        assert!(
            !check.steps()[9].masked(),
            "{mode_label}: plain note type is not masked"
        );

        // Length-invariant password masking: 3x-length password writes byte-identical check file.
        let dir_3x = state_dir(if incremental {
            "hw-rec-3x-inc"
        } else {
            "hw-rec-3x-full"
        });
        let _ = fs::remove_dir_all(&dir_3x);
        {
            let mut session_3x = boot_deterministic(incremental, false, true)
                .recording_into(&dir_3x)
                .expect("3x recording starts");
            for (idx, call) in calls.iter().enumerate() {
                if idx == 8 {
                    let _ = session_3x.run(&type_into("wgpu-secret", &PASSWORD_SENTINEL.repeat(3)));
                } else {
                    let _ = session_3x.run(call);
                }
            }
        }
        assert_eq!(
            fs::read(dir_3x.join("check-1.json")).expect("3x check reads"),
            bytes,
            "{mode_label}: 3x password leaves byte-identical check"
        );
        let _ = fs::remove_dir_all(&dir_3x);

        // Non-replacement: a second recording in the same dir creates check-2.json without replacing check-1.json.
        {
            let mut second = boot_deterministic(incremental, false, true)
                .recording_into(&dir)
                .expect("second recording starts");
            assert!(second.run(&snapshot()).is_ok());
        }
        assert!(
            dir.join("check-2.json").exists(),
            "{mode_label}: check-2.json created"
        );
        assert_eq!(
            mode(&dir.join("check-2.json")),
            0o600,
            "{mode_label}: check-2.json mode 0600"
        );
        assert_eq!(
            fs::read(&check_file).expect("check-1 intact"),
            bytes,
            "{mode_label}: check-1.json untouched"
        );

        // Replay holds on fresh session.
        let replay = check.replay(&mut boot_deterministic(incremental, false, true));
        assert!(
            replay.holds() && !replay.another_app() && replay.change().is_none(),
            "{mode_label}: replay holds"
        );
        assert_eq!(replay.ran(), calls.len(), "{mode_label}: all steps ran");

        // Handler coverage holds and marks WGPU virtual-node click exercised.
        let cov = handler_coverage(&[check.clone()], || {
            Ok(boot_deterministic(incremental, false, true))
        })
        .expect("handler_coverage succeeds");
        assert_eq!(cov.held, 1, "{mode_label}: coverage held == 1");
        assert!(
            cov.unexercised
                .iter()
                .all(|h| h.id != "wgpu-vp" && h.id != "wgpu-vp///node-alpha"),
            "{mode_label}: wgpu-vp and virtual node click exercised"
        );

        // Divergence 1: mutated app (`variant_diverge = true`) stops at click step naming `"changed"`.
        let div_app = check.replay(&mut boot_deterministic(incremental, true, true));
        assert!(!div_app.holds() && !div_app.another_app());
        let ch = div_app.change().expect("variant_diverge stops replay");
        assert_eq!(ch.step(), 5, "{mode_label}: stops at virtual-node click");
        assert!(
            ch.keys().contains(&"changed"),
            "{mode_label}: change names changed"
        );

        // Divergence 2: mutated `wgpu` metadata stops at canvas step naming `["wgpu"]`.
        let mut_wgpu_text = text.replacen(r#""non_blank":true"#, r#""non_blank":false"#, 1);
        assert_ne!(mut_wgpu_text, text, "{mode_label}: mutated wgpu text");
        let mut_wgpu_check = Check::from_bytes(mut_wgpu_text.as_bytes()).expect("mut wgpu parses");
        let div_wgpu = mut_wgpu_check.replay(&mut boot_deterministic(incremental, false, true));
        let ch_wgpu = div_wgpu.change().expect("mutated wgpu stops replay");
        assert_eq!(ch_wgpu.step(), 1);
        assert_eq!(ch_wgpu.keys(), ["wgpu"], "{mode_label}: keys == [wgpu]");

        // Divergence 3: mutated `canvas` digest stops at canvas step naming `["digest"]`.
        let lines: Vec<String> = text.lines().map(str::to_string).collect();
        let mut mut_digest_lines = lines.clone();
        // Line 0 is `[`, line 1 is opening start, line 2 is step 0 (snapshot), line 3 is step 1 (canvas).
        let canvas_line = &mut_digest_lines[3];
        let (_, after_answer) = canvas_line
            .split_once(r#""answer":{"#)
            .expect("canvas answer");
        let (_, after_digest) = after_answer
            .split_once(r#""digest":""#)
            .expect("canvas digest");
        let old_hex = &after_digest[..16];
        let flipped_hex = if old_hex.starts_with('0') {
            format!("f{}", &old_hex[1..])
        } else {
            format!("0{}", &old_hex[1..])
        };
        mut_digest_lines[3] = canvas_line.replacen(
            &format!(r#""digest":"{old_hex}""#),
            &format!(r#""digest":"{flipped_hex}""#),
            2,
        );
        // Keep the record's own digest as original or flipped; only answer.digest matters for replay.
        let mut_digest_text = format!("{}\n", mut_digest_lines.join("\n"));
        let mut_digest_check =
            Check::from_bytes(mut_digest_text.as_bytes()).expect("mut digest parses");
        let div_digest = mut_digest_check.replay(&mut boot_deterministic(incremental, false, true));
        let ch_digest = div_digest.change().expect("mutated digest stops replay");
        assert_eq!(ch_digest.step(), 1);
        assert_eq!(
            ch_digest.keys(),
            ["digest"],
            "{mode_label}: keys == [digest]"
        );

        // Divergence 4: mutated screenshot width stops naming `["width"]`.
        let mut_shot_text = text.replacen(
            r#""answer":{"width":800,"height":600}"#,
            r#""answer":{"width":801,"height":600}"#,
            1,
        );
        assert_ne!(mut_shot_text, text, "{mode_label}: mutated shot width");
        let mut_shot_check = Check::from_bytes(mut_shot_text.as_bytes()).expect("mut shot parses");
        let div_shot = mut_shot_check.replay(&mut boot_deterministic(incremental, false, true));
        let ch_shot = div_shot.change().expect("mutated shot stops replay");
        assert_eq!(ch_shot.step(), 3);
        assert_eq!(ch_shot.keys(), ["width"], "{mode_label}: keys == [width]");

        // Divergence 5: wrong app label runs 0 steps and leaves snapshot unchanged.
        let mut wrong_app = boot_session(
            "other-app",
            WgpuSourceKind::Deterministic,
            incremental,
            false,
            true,
            false,
        );
        let snap_before = wrong_app.harness().doc.snapshot();
        let div_other = check.replay(&mut wrong_app);
        assert!(
            !div_other.holds() && div_other.another_app() && div_other.ran() == 0,
            "{mode_label}: wrong app runs nothing"
        );
        assert_eq!(wrong_app.harness().doc.snapshot(), snap_before);

        // 0750 group-open dir refused as RecordDirNotPrivate with 0 files written.
        let open_dir = state_dir(if incremental {
            "hw-open-inc"
        } else {
            "hw-open-full"
        });
        let _ = fs::remove_dir_all(&open_dir);
        fs::create_dir(&open_dir).expect("open dir created");
        fs::set_permissions(&open_dir, fs::Permissions::from_mode(0o750)).expect("chmod 0750");
        assert!(matches!(
            boot_deterministic(incremental, false, true).recording_into(&open_dir),
            Err(SessionError::RecordDirNotPrivate)
        ));
        assert_eq!(
            fs::read_dir(&open_dir).expect("list open dir").count(),
            0,
            "{mode_label}: open dir stays empty"
        );
        let _ = fs::remove_dir_all(&open_dir);

        // Write failure (pre-existing `.check-1.json.tmp`): ends recording, removes `check-1.json`,
        // preserves foreign `.check-1.json.tmp`, and `recording_failed()` reads true once then false.
        let blocked_dir = state_dir(if incremental {
            "hw-blk-inc"
        } else {
            "hw-blk-full"
        });
        let _ = fs::remove_dir_all(&blocked_dir);
        {
            let mut blocked = boot_deterministic(incremental, false, true)
                .recording_into(&blocked_dir)
                .expect("blocked recording starts");
            fs::write(blocked_dir.join(".check-1.json.tmp"), "foreign-temp")
                .expect("foreign tmp written");
            assert!(blocked.run(&snapshot()).is_ok());
            assert!(
                blocked.recording_failed(),
                "{mode_label}: recording_failed reads true once"
            );
            assert!(
                !blocked.recording_failed(),
                "{mode_label}: recording_failed clears to false"
            );
        }
        assert!(
            !blocked_dir.join("check-1.json").exists(),
            "{mode_label}: partial check-1.json removed"
        );
        assert_eq!(
            fs::read_to_string(blocked_dir.join(".check-1.json.tmp"))
                .ok()
                .as_deref(),
            Some("foreign-temp"),
            "{mode_label}: foreign temp preserved"
        );

        let _ = fs::remove_dir_all(&blocked_dir);
        let _ = fs::remove_dir_all(&dir);
    }
}

// ===========================================================================
// 2. Unix: Socket host, CLI client, CLI coverage, MCP --record parity & exit 0
// ===========================================================================

#[cfg(unix)]
const SOCKET_DIR_HOST: &str = "hw-rs0";
#[cfg(unix)]
const SOCKET_DIR_CLI: &str = "hw-rs1";
#[cfg(unix)]
const SOCKET_DIR_OPEN: &str = "hw-rc0";

#[cfg(unix)]
fn parity_script() -> Vec<Call> {
    vec![
        snapshot(),
        canvas("wgpu-vp"),
        click("wgpu-vp///node-alpha"),
        drag_by_steps("wgpu-vp", 18, -12, 3),
        type_into("wgpu-secret", PASSWORD_SENTINEL),
        advance(250),
        click("missing-wgpu-target"),
    ]
}

#[cfg(unix)]
#[test]
fn wgpu_unix_socket_cli_and_mcp_recording_parity_and_clean_exit() {
    use std::fs;
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;

    use escher_driver::{call as sock_call, start, stop};
    use session_common::{Host, READY, clear, host_command, mode, state_dir};

    assert!(SOCKET_DIR_HOST.len() <= 8);
    assert!(SOCKET_DIR_CLI.len() <= 8);
    assert!(SOCKET_DIR_OPEN.len() <= 8);

    // 2a. Socket host (`command_line serve --record`) driven by `escher_driver::call`.
    let sock_dir = state_dir(SOCKET_DIR_HOST);
    let host_rec_dir = state_dir("hw-rec-host");
    clear(&sock_dir);
    let _ = fs::remove_dir_all(&host_rec_dir);

    let mut host_cmd = host_command("child_wgpu_rec_host");
    host_cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env_remove("RUST_LOG");
    let started = start(&sock_dir, host_cmd, READY).expect("wgpu rec host starts");
    let mut host = Host::new(started.child);

    let mut reference = boot_deterministic(false, false, false);
    for (idx, c) in parity_script().iter().enumerate() {
        let expected = reference.run(c);
        let expected_json = match &expected {
            Ok(o) => o.to_json(),
            Err(r) => r.to_json(),
        };
        let ans = sock_call(&sock_dir, c).expect("socket call succeeds");
        assert_eq!(
            ans.accepted,
            expected.is_ok(),
            "socket step {idx} acceptance"
        );
        assert_single_line_sterile_json(&ans.json, &format!("socket step {idx}"));
        assert_eq!(ans.json, expected_json, "socket step {idx} byte parity");
    }

    stop(&sock_dir).expect("socket host stops");
    assert_eq!(host.exit_code(), Some(0), "socket host exits 0");
    let (_host_stdout, host_stderr) = host.output();
    assert!(
        host_stderr.is_empty(),
        "socket host stderr must be empty, got {} bytes",
        host_stderr.len()
    );
    assert!(!sock_dir.exists(), "socket state dir removed on clean stop");

    let host_check_path = host_rec_dir.join("check-1.json");
    assert_eq!(mode(&host_rec_dir), 0o700);
    assert_eq!(mode(&host_check_path), 0o600);
    let host_check_bytes = fs::read(&host_check_path).expect("host check reads");
    let host_check = assert_sterile_kept_check_bytes(&host_check_bytes, "socket host check");
    assert!(
        host_check
            .replay(&mut boot_deterministic(false, false, false))
            .holds(),
        "socket host check replays green"
    );

    // 2b. CLI client verbs against live host (`hw-rs1`) match single-line JSON with 0 stderr.
    let cli_sock_dir = state_dir(SOCKET_DIR_CLI);
    let cli_rec_dir = state_dir("hw-rec-cli");
    clear(&cli_sock_dir);
    let _ = fs::remove_dir_all(&cli_rec_dir);

    let mut cli_host_cmd = host_command("child_wgpu_rec_host_cli");
    cli_host_cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env_remove("RUST_LOG");
    let cli_started = start(&cli_sock_dir, cli_host_cmd, READY).expect("cli host starts");
    let mut cli_host = Host::new(cli_started.child);

    let expected_canvas_json = boot_deterministic(false, false, false)
        .run(&canvas("wgpu-vp"))
        .expect("ref canvas")
        .to_json();
    let cli_client_out = Command::new(std::env::current_exe().expect("test exe"))
        .args([
            "--ignored",
            "--exact",
            "child_wgpu_rec_cli_canvas",
            "--nocapture",
        ])
        .env_remove("RUST_LOG")
        .output()
        .expect("cli canvas child runs");
    assert!(
        cli_client_out.status.success(),
        "cli canvas child ok: {}",
        String::from_utf8_lossy(&cli_client_out.stderr)
    );
    assert!(
        cli_client_out.stderr.is_empty(),
        "cli client stderr must be empty"
    );
    let cli_stdout = String::from_utf8(cli_client_out.stdout).expect("utf8");
    let json_lines: Vec<&str> = cli_stdout.lines().filter(|l| l.starts_with('{')).collect();
    assert_eq!(json_lines.len(), 1, "cli client emits single JSON line");
    assert_single_line_sterile_json(json_lines[0], "cli client canvas");
    assert_eq!(json_lines[0], expected_canvas_json);

    stop(&cli_sock_dir).expect("cli host stops");
    assert_eq!(cli_host.exit_code(), Some(0), "cli host exits 0");
    let (_, cli_host_stderr) = cli_host.output();
    assert!(cli_host_stderr.is_empty(), "cli host stderr empty");
    assert!(!cli_sock_dir.exists());

    // 2c. MCP stdio (`command_line mcp --record`) over exact same call sequence produces byte-identical check.
    let mcp_rec_dir = state_dir("hw-rec-mcp");
    let _ = fs::remove_dir_all(&mcp_rec_dir);

    let mcp_requests = vec![
        rpc(
            1,
            "initialize",
            r#"{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"t","version":"1"}}"#,
        ),
        tool_call(2, "start", &format!(r#"{{"app":"{LABEL}"}}"#)),
        tool_call(3, "snapshot", "{}"),
        tool_call(4, "canvas", r#"{"id":"wgpu-vp"}"#),
        tool_call(5, "click", r#"{"id":"wgpu-vp///node-alpha"}"#),
        tool_call(6, "drag", r#"{"id":"wgpu-vp","dx":18,"dy":-12,"steps":3}"#),
        tool_call(
            7,
            "type",
            &format!(r#"{{"id":"wgpu-secret","text":"{PASSWORD_SENTINEL}"}}"#),
        ),
        tool_call(8, "advance", r#"{"ms":250}"#),
        tool_call(9, "click", r#"{"id":"missing-wgpu-target"}"#),
        tool_call(10, "stop", "{}"),
    ];
    let mut mcp_child = Command::new(std::env::current_exe().expect("test exe"))
        .args(["--ignored", "--exact", "child_wgpu_rec_mcp", "--nocapture"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env_remove("RUST_LOG")
        .spawn()
        .expect("mcp child spawns");
    {
        let mut stdin = mcp_child.stdin.take().expect("mcp stdin");
        for req in &mcp_requests {
            writeln!(stdin, "{req}").expect("write mcp req");
        }
    }
    let mcp_out = mcp_child.wait_with_output().expect("mcp child finishes");
    assert!(
        mcp_out.status.success(),
        "mcp child failed: {}",
        String::from_utf8_lossy(&mcp_out.stderr)
    );
    assert!(
        mcp_out.stderr.is_empty(),
        "mcp child stderr must be empty, got {} bytes",
        mcp_out.stderr.len()
    );
    let mcp_stdout = String::from_utf8(mcp_out.stdout).expect("mcp stdout utf8");
    assert!(!mcp_stdout.contains('\u{1b}'), "mcp stdout zero ESC");
    let mcp_json_lines: Vec<&str> = mcp_stdout.lines().filter(|l| l.starts_with('{')).collect();
    assert_eq!(
        mcp_json_lines.len(),
        mcp_requests.len(),
        "mcp emits one JSON-RPC reply per request"
    );
    for (idx, line) in mcp_json_lines.iter().enumerate() {
        assert!(
            line.starts_with(r#"{"jsonrpc":"2.0","#),
            "mcp line {idx} is JSON-RPC 2.0"
        );
        assert!(!line.contains('\u{1b}'), "mcp line {idx} zero ESC");
    }

    let mcp_check_path = mcp_rec_dir.join("check-1.json");
    assert_eq!(mode(&mcp_rec_dir), 0o700);
    assert_eq!(mode(&mcp_check_path), 0o600);
    let mcp_check_bytes = fs::read(&mcp_check_path).expect("mcp check reads");
    assert_eq!(
        mcp_check_bytes, host_check_bytes,
        "MCP check-1.json is byte-identical to CLI/socket host check-1.json"
    );

    // 2d. CLI `coverage` role: exit 0 (`"held":1`), refuses malformed/wrong-app with exit 1 without echoing path.
    let cov_out = Command::new(std::env::current_exe().expect("test exe"))
        .args([
            "--ignored",
            "--exact",
            "child_wgpu_rec_cli_coverage",
            "--nocapture",
        ])
        .env_remove("RUST_LOG")
        .output()
        .expect("coverage child runs");
    assert!(cov_out.status.success(), "coverage child ok");
    assert!(cov_out.stderr.is_empty(), "coverage child stderr empty");
    let cov_stdout = String::from_utf8(cov_out.stdout).expect("utf8");
    let cov_json_lines: Vec<&str> = cov_stdout.lines().filter(|l| l.starts_with('{')).collect();
    assert_eq!(cov_json_lines.len(), 2, "coverage ok + coverage malformed");
    assert_single_line_sterile_json(cov_json_lines[0], "cli coverage ok");
    assert!(
        cov_json_lines[0].contains(r#""held":1"#),
        "coverage reports held:1"
    );
    assert_single_line_sterile_json(cov_json_lines[1], "cli coverage malformed");
    assert!(
        cov_json_lines[1].contains(r#""cause":"malformed""#),
        "malformed check refused"
    );
    assert!(
        !cov_json_lines[1].contains("hw-rec-bad"),
        "malformed refusal does not echo path"
    );

    // 2e. CLI `start --record` refuses 0750 open dir with exit 3 (`record-dir-not-private`) before spawning any host.
    let open_rec_dir = state_dir("hw-rec-open");
    let open_sock_dir = state_dir(SOCKET_DIR_OPEN);
    let _ = fs::remove_dir_all(&open_rec_dir);
    clear(&open_sock_dir);
    fs::create_dir(&open_rec_dir).expect("open rec dir");
    fs::set_permissions(&open_rec_dir, fs::Permissions::from_mode(0o750)).expect("chmod 0750");

    let start_refused_out = Command::new(std::env::current_exe().expect("test exe"))
        .args([
            "--ignored",
            "--exact",
            "child_wgpu_rec_start_open_dir",
            "--nocapture",
        ])
        .env_remove("RUST_LOG")
        .output()
        .expect("start open-dir child runs");
    assert!(
        start_refused_out.status.success(),
        "start open-dir child assertions pass"
    );
    let refused_stdout = String::from_utf8(start_refused_out.stdout).expect("utf8");
    let refused_json = refused_stdout
        .lines()
        .find(|l| l.starts_with('{'))
        .expect("session error JSON line");
    assert_single_line_sterile_json(refused_json, "start open dir refusal");
    assert!(
        refused_json.contains(r#""kind":"record-dir-not-private""#),
        "refused as record-dir-not-private"
    );
    assert!(
        !open_sock_dir.exists(),
        "no host spawned or state dir created on open record dir"
    );

    for d in [host_rec_dir, cli_rec_dir, mcp_rec_dir, open_rec_dir] {
        let _ = fs::remove_dir_all(&d);
    }
    clear(&open_sock_dir);
}

#[cfg(unix)]
fn run_cli_serve_host(sock_name: &str, rec_name: &str) {
    use std::ffi::OsString;
    use std::process::ExitCode;

    use session_common::state_dir;

    let _ = escher_telemetry::init(escher_telemetry::service_identity!());
    let sock_dir = state_dir(sock_name);
    let rec_dir = state_dir(rec_name);
    let args = [
        "serve",
        LABEL,
        "--session",
        sock_dir.to_str().expect("utf8 sock"),
        "--record",
        rec_dir.to_str().expect("utf8 rec"),
    ]
    .into_iter()
    .map(OsString::from);
    let code = escher_driver::command_line(args, &[LABEL], |_| {
        Ok(boot_deterministic(false, false, false))
    });
    assert_eq!(code, ExitCode::SUCCESS);
}

#[cfg(unix)]
#[test]
#[ignore = "spawned by wgpu_unix_socket_cli_and_mcp_recording_parity_and_clean_exit"]
fn child_wgpu_rec_host() {
    run_cli_serve_host(SOCKET_DIR_HOST, "hw-rec-host");
}

#[cfg(unix)]
#[test]
#[ignore = "spawned by wgpu_unix_socket_cli_and_mcp_recording_parity_and_clean_exit"]
fn child_wgpu_rec_host_cli() {
    run_cli_serve_host(SOCKET_DIR_CLI, "hw-rec-cli");
}

#[cfg(unix)]
#[test]
#[ignore = "spawned by wgpu_unix_socket_cli_and_mcp_recording_parity_and_clean_exit"]
fn child_wgpu_rec_cli_canvas() {
    use std::ffi::OsString;
    use std::process::ExitCode;

    use session_common::state_dir;

    let _ = escher_telemetry::init(escher_telemetry::service_identity!());
    let sock_dir = state_dir(SOCKET_DIR_CLI);
    let args = [
        "canvas",
        "--id",
        "wgpu-vp",
        "--session",
        sock_dir.to_str().expect("utf8 sock"),
    ]
    .into_iter()
    .map(OsString::from);
    let code = escher_driver::command_line(args, &[LABEL], |_| Err(SessionError::InvalidLabel));
    assert_eq!(code, ExitCode::SUCCESS);
}

#[cfg(unix)]
#[test]
#[ignore = "spawned by wgpu_unix_socket_cli_and_mcp_recording_parity_and_clean_exit"]
fn child_wgpu_rec_mcp() {
    use std::ffi::OsString;
    use std::process::ExitCode;

    use session_common::state_dir;

    let _ = escher_telemetry::init(escher_telemetry::service_identity!());
    let rec_dir = state_dir("hw-rec-mcp");
    let args = ["mcp", "--record", rec_dir.to_str().expect("utf8 rec")]
        .into_iter()
        .map(OsString::from);
    let code = escher_driver::command_line(args, &[LABEL], |_| {
        Ok(boot_deterministic(false, false, false))
    });
    assert_eq!(code, ExitCode::SUCCESS);
}

#[cfg(unix)]
#[test]
#[ignore = "spawned by wgpu_unix_socket_cli_and_mcp_recording_parity_and_clean_exit"]
fn child_wgpu_rec_cli_coverage() {
    use std::ffi::OsString;
    use std::process::ExitCode;

    use session_common::state_dir;

    let _ = escher_telemetry::init(escher_telemetry::service_identity!());
    let good_check = state_dir("hw-rec-host").join("check-1.json");
    let ok_code = escher_driver::command_line(
        ["coverage", LABEL, good_check.to_str().expect("utf8")]
            .into_iter()
            .map(OsString::from),
        &[LABEL],
        |_| Ok(boot_deterministic(false, false, false)),
    );
    assert_eq!(ok_code, ExitCode::SUCCESS);

    let missing_bad = state_dir("hw-rec-bad").join("nope.json");
    let bad_code = escher_driver::command_line(
        ["coverage", LABEL, missing_bad.to_str().expect("utf8")]
            .into_iter()
            .map(OsString::from),
        &[LABEL],
        |_| Ok(boot_deterministic(false, false, false)),
    );
    assert_eq!(bad_code, ExitCode::from(1));
}

#[cfg(unix)]
#[test]
#[ignore = "spawned by wgpu_unix_socket_cli_and_mcp_recording_parity_and_clean_exit"]
fn child_wgpu_rec_start_open_dir() {
    use std::ffi::OsString;
    use std::process::ExitCode;

    use session_common::state_dir;

    let _ = escher_telemetry::init(escher_telemetry::service_identity!());
    let sock_dir = state_dir(SOCKET_DIR_OPEN);
    let open_rec = state_dir("hw-rec-open");
    let code = escher_driver::command_line(
        [
            "start",
            LABEL,
            "--session",
            sock_dir.to_str().expect("utf8"),
            "--record",
            open_rec.to_str().expect("utf8"),
        ]
        .into_iter()
        .map(OsString::from),
        &[LABEL],
        |_| Err(SessionError::InvalidLabel),
    );
    assert_eq!(code, ExitCode::from(3));
}

// ===========================================================================
// 3. Cross-OS portable check discipline + cross-OS MCP stdio
// ===========================================================================

#[test]
fn wgpu_cross_os_portable_check_excludes_non_portable_fields_and_replays() {
    // Verify canonical portable check excludes non-portable fields/steps.
    for excluded in [
        r#""tool":"screenshot""#,
        r#""tool":"canvas""#,
        r#""png""#,
        "iVBORw0KGgo",
        r#""wgpu""#,
        r#""adapter""#,
        r#""backend""#,
        PASSWORD_SENTINEL,
    ] {
        assert!(
            !PORTABLE_WGPU_CHECK.contains(excluded),
            "portable check must exclude {excluded:?}"
        );
    }
    let check = assert_sterile_kept_check_bytes(PORTABLE_WGPU_CHECK.as_bytes(), "portable check");
    assert_eq!(check.app(), LABEL);
    assert_eq!(check.steps().len(), portable_calls().len());

    for incremental in [false, true] {
        let mode = if incremental { "incremental" } else { "full" };
        let replay = check.replay(&mut boot_deterministic(incremental, false, false));
        assert!(
            replay.holds() && !replay.another_app() && replay.change().is_none(),
            "{mode}: portable check holds, change={:?}",
            replay.change()
        );
        assert_eq!(replay.ran(), check.steps().len());

        let cov = handler_coverage(&[check.clone()], || {
            Ok(boot_deterministic(incremental, false, false))
        })
        .expect("portable handler_coverage runs");
        assert_eq!(cov.held, 1, "{mode}: portable handler coverage held == 1");
        assert!(
            cov.unexercised
                .iter()
                .all(|h| h.id != "wgpu-vp" && h.id != "wgpu-vp///node-alpha"),
            "{mode}: portable check exercises virtual-node click"
        );

        let div = check.replay(&mut boot_deterministic(incremental, true, false));
        assert!(!div.holds() && !div.another_app());
        let ch = div.change().expect("divergent app stops portable replay");
        assert_eq!(ch.step(), 5, "{mode}: stops at virtual-node click step 5");
        assert!(ch.keys().contains(&"changed"));
    }

    // Cross-OS MCP stdio (in-memory streams): 17 tools with help last, help == describe(),
    // screenshot returns 2 blocks (image + pixel-free text JSON), strictly JSON-RPC 2.0.
    let requests = vec![
        rpc(
            1,
            "initialize",
            r#"{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"t","version":"1"}}"#,
        ),
        rpc(2, "tools/list", "{}"),
        tool_call(3, "help", "{}"),
        tool_call(4, "start", &format!(r#"{{"app":"{LABEL}"}}"#)),
        tool_call(5, "snapshot", "{}"),
        tool_call(6, "canvas", r#"{"id":"wgpu-vp"}"#),
        tool_call(7, "screenshot", "{}"),
        tool_call(8, "click", r#"{"id":"wgpu-vp///node-alpha"}"#),
        tool_call(9, "drag", r#"{"id":"wgpu-vp","dx":18,"dy":-12,"steps":3}"#),
        tool_call(
            10,
            "type",
            &format!(r#"{{"id":"wgpu-secret","text":"{PASSWORD_SENTINEL}"}}"#),
        ),
        tool_call(11, "advance", r#"{"ms":250}"#),
        tool_call(12, "stop", "{}"),
    ];
    let replies = serve_lines(&requests, &[LABEL], |_| {
        Ok(boot_deterministic(false, false, false))
    });
    assert_eq!(replies.len(), requests.len());
    for (idx, line) in replies.iter().enumerate() {
        assert!(line.starts_with(r#"{"jsonrpc":"2.0","#), "reply {idx}");
        assert!(!line.contains('\u{1b}'), "reply {idx} zero ESC");
    }

    assert_eq!(VERBS.len(), 18);
    assert_eq!(CAUSES.len(), 9);
    assert_eq!(replies[1].matches(r#""inputSchema":{"#).count(), 18);
    let help_pos = replies[1].rfind(r#"{"name":"help","#).expect("help tool");
    let stop_pos = replies[1].rfind(r#"{"name":"stop","#).expect("stop tool");
    assert!(help_pos > stop_pos, "help is the last MCP tool");

    let (help_err, help_text) = mcp_tool_result(&replies[2]);
    assert!(!help_err && help_text == describe());

    let (canvas_err, canvas_text) = mcp_tool_result(&replies[5]);
    assert!(!canvas_err);
    assert_single_line_sterile_json(&canvas_text, "cross-os mcp canvas");
    assert!(canvas_text.contains(r#""wgpu":{"#));

    // Screenshot MCP reply holds two blocks: `image` + pixel-free text JSON `{"width":...,"height":...}`.
    let shot_reply = &replies[6];
    assert!(shot_reply.contains(r#"{"type":"image","data":""#));
    assert!(shot_reply.contains(r#""mimeType":"image/png""#));
    assert!(shot_reply.contains(r#"{"type":"text","text":"{\"width\":800,\"height\":600}"}"#));

    // Isolated RUST_LOG-unset child process driving MCP stdio writes 0 stderr bytes.
    let probe = Command::new(std::env::current_exe().expect("test exe"))
        .args([
            "--ignored",
            "--exact",
            "child_cross_os_mcp_stdio",
            "--nocapture",
        ])
        .env_remove("RUST_LOG")
        .output()
        .expect("cross-os mcp child runs");
    assert!(
        probe.status.success(),
        "cross-os mcp child failed: {}",
        String::from_utf8_lossy(&probe.stderr)
    );
    assert!(
        probe.stderr.is_empty(),
        "cross-os mcp child stderr must be empty, got {} bytes",
        probe.stderr.len()
    );
}

#[test]
#[ignore = "spawned by wgpu_cross_os_portable_check_excludes_non_portable_fields_and_replays"]
fn child_cross_os_mcp_stdio() {
    let _ = escher_telemetry::init(escher_telemetry::service_identity!());
    let requests = vec![
        rpc(
            1,
            "initialize",
            r#"{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"t","version":"1"}}"#,
        ),
        tool_call(2, "start", &format!(r#"{{"app":"{LABEL}"}}"#)),
        tool_call(3, "snapshot", "{}"),
        tool_call(4, "canvas", r#"{"id":"wgpu-vp"}"#),
        tool_call(5, "click", r#"{"id":"wgpu-vp///node-alpha"}"#),
        tool_call(6, "stop", "{}"),
    ];
    let replies = serve_lines(&requests, &[LABEL], |_| {
        Ok(boot_deterministic(false, false, false))
    });
    assert_eq!(replies.len(), requests.len());
    for line in &replies {
        assert!(line.starts_with(r#"{"jsonrpc":"2.0","#));
        assert!(!line.contains('\u{1b}'));
    }
}

// ===========================================================================
// 4. Off-Unix: recording & socket host refused as SessionError::Unsupported
// ===========================================================================

#[cfg(not(unix))]
#[test]
fn off_unix_wgpu_recording_is_refused_as_unsupported() {
    use std::ffi::OsString;
    use std::process::ExitCode;
    use std::time::Duration;

    let rec_dir = session_common::state_dir("hw-off-rec");
    let sock_dir = session_common::state_dir("hw-off-sock");
    let _ = std::fs::remove_dir_all(&rec_dir);
    let _ = std::fs::remove_dir_all(&sock_dir);

    let rec_arg = rec_dir.to_str().expect("utf8 record path").to_string();
    let sock_arg = sock_dir.to_str().expect("utf8 state path").to_string();

    let session = boot_deterministic(false, false, false);
    assert!(matches!(
        session.recording_into(&rec_dir),
        Err(SessionError::Unsupported)
    ));

    let session_for_serve = boot_deterministic(false, false, false);
    assert!(matches!(
        escher_driver::serve(&sock_dir, session_for_serve, Duration::from_secs(60)),
        Err(SessionError::Unsupported)
    ));

    let apps = [LABEL];
    let start_code = escher_driver::command_line(
        [
            "start",
            LABEL,
            "--session",
            sock_arg.as_str(),
            "--record",
            rec_arg.as_str(),
        ]
        .into_iter()
        .map(OsString::from),
        &apps,
        |_| Err(SessionError::Unsupported),
    );
    assert_eq!(start_code, ExitCode::from(3));

    let mcp_code = escher_driver::command_line(
        ["mcp", "--record", rec_arg.as_str()]
            .into_iter()
            .map(OsString::from),
        &apps,
        |_| Err(SessionError::Unsupported),
    );
    assert_eq!(mcp_code, ExitCode::from(3));

    let mut serve_booted = false;
    let serve_code = escher_driver::command_line(
        [
            "serve",
            LABEL,
            "--session",
            sock_arg.as_str(),
            "--record",
            rec_arg.as_str(),
        ]
        .into_iter()
        .map(OsString::from),
        &apps,
        |_| {
            serve_booted = true;
            Ok(boot_deterministic(false, false, false))
        },
    );
    assert!(serve_booted);
    assert_eq!(serve_code, ExitCode::from(3));

    assert!(!rec_dir.exists(), "off-unix recording dir never created");
    assert!(!sock_dir.exists(), "off-unix state dir never created");
}

// ===========================================================================
// 5. Dual-build RUST_LOG=trace stderr scrubbing + RUST_LOG-unset silence
// ===========================================================================

fn strip_timestamp_and_timing(line: &str) -> String {
    let rest = line.split_once(' ').map_or(line, |(_, r)| r);
    rest.split_whitespace()
        .filter(|tok| !tok.starts_with("time.busy=") && !tok.starts_with("time.idle="))
        .collect::<Vec<_>>()
        .join(" ")
}

#[track_caller]
fn assert_trace_lines_scrubbed(output: &str, extra_forbidden: &[&str], at: &str) {
    assert!(!output.is_empty(), "{at}: expected trace output lines");
    for (idx, raw_line) in output.lines().enumerate() {
        let mut tokens = raw_line.split_whitespace();
        let _ts = tokens.next().expect("timestamp");
        let _level = tokens.next().expect("level");
        let target = tokens.next().expect("target");
        let is_escher = ESCHER_TARGET_PREFIXES.iter().any(|p| target.starts_with(p));
        let is_engine = ENGINE_TARGET_PREFIXES.iter().any(|p| target.starts_with(p));
        assert!(
            is_escher || is_engine,
            "{at} line {idx}: unallowlisted target {target:?}"
        );
        assert!(
            raw_line.contains(" service.name=") && raw_line.contains(" service.version="),
            "{at} line {idx}: missing service identity"
        );
        if target.starts_with("escher_driver") {
            assert!(
                raw_line.contains(r#" span="command""#)
                    || raw_line.contains(r#" span="tool_call""#),
                "{at} line {idx}: unexpected escher_driver non-span event"
            );
        }
        if is_engine {
            let (_, after_ver) = raw_line
                .split_once(" service.version=")
                .expect("service.version");
            let fields_str = after_ver.split_once(' ').map_or("", |(_, f)| f);
            for tok in fields_str.split_whitespace() {
                if let Some((key, val)) = tok.split_once('=') {
                    if !SAFE_FIELDS.contains(&key) {
                        assert_eq!(
                            val, "[redacted]",
                            "{at} line {idx}: engine field {key:?} not redacted"
                        );
                    }
                }
            }
            if raw_line.contains(" message=") {
                assert!(
                    raw_line.contains(" message=[redacted]"),
                    "{at} line {idx}: engine message must be redacted"
                );
            }
        }

        let cleaned = strip_timestamp_and_timing(raw_line);
        for forbidden in [
            "wgpu",
            "wgpu_core",
            "wgpu_hal",
            "naga",
            "NVIDIA",
            "AMD",
            "Intel",
            "llvmpipe",
            "Mesa",
            "WARP",
            "VkDevice",
            "VkShaderModule",
            "@fragment",
            "fs_secret",
            "broken_secret_var",
            "/home/alice",
            "/usr/lib",
            "libvulkan_mesa",
            "Id(7",
            "0xdeadbeef",
            "iVBORw0KGgo",
            "31, 147, 219",
            "1f93db",
            "///",
            "node-alpha",
            "node-beta",
            "Node Alpha",
            "Node Beta",
            "wgpu-vp",
            "wgpu-secret",
            "wgpu-note",
            "wgpu-btn",
            "wgpu-status",
            "wgpu-fatal",
            PASSWORD_SENTINEL,
            TYPED_SENTINEL,
            MASKED_STAND_IN,
            ENGINE_SENTINEL,
            "hw-trace-rec",
        ] {
            assert!(
                !cleaned.contains(forbidden),
                "{at} line {idx}: leaked forbidden token {forbidden:?}"
            );
        }
        for forbidden in extra_forbidden {
            assert!(
                !cleaned.contains(forbidden),
                "{at} line {idx}: leaked extra forbidden token {forbidden:?}"
            );
        }
    }
}

#[test]
fn wgpu_dual_build_trace_stderr_scrub_and_zero_wgpu_needles() {
    let trace_probe = Command::new(std::env::current_exe().expect("test exe"))
        .args([
            "--ignored",
            "--exact",
            "child_wgpu_rec_trace_scrub",
            "--nocapture",
        ])
        .env("RUST_LOG", "trace")
        .output()
        .expect("trace scrub child runs");
    assert!(
        trace_probe.status.success(),
        "trace scrub child failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&trace_probe.stdout),
        String::from_utf8_lossy(&trace_probe.stderr),
    );
    assert!(
        trace_probe.stderr.is_empty(),
        "init_with_writer child leaves real stderr empty"
    );

    let quiet_probe = Command::new(std::env::current_exe().expect("test exe"))
        .args([
            "--ignored",
            "--exact",
            "child_wgpu_rec_default_stderr_quiet",
            "--nocapture",
        ])
        .env_remove("RUST_LOG")
        .output()
        .expect("default quiet child runs");
    assert!(
        quiet_probe.status.success(),
        "default quiet child failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&quiet_probe.stdout),
        String::from_utf8_lossy(&quiet_probe.stderr),
    );
    assert!(
        quiet_probe.stderr.is_empty(),
        "default RUST_LOG-unset child must emit 0 stderr bytes, got {}",
        quiet_probe.stderr.len()
    );
}

#[test]
#[ignore = "spawned by wgpu_dual_build_trace_stderr_scrub_and_zero_wgpu_needles"]
fn child_wgpu_rec_trace_scrub() {
    let sink = SinkBuf::default();
    let writer = sink.clone();
    assert_eq!(
        escher_telemetry::init_with_writer(escher_telemetry::service_identity!(), move || {
            writer.clone()
        }),
        Ok(escher_telemetry::InitOutcome::Installed)
    );

    let trace_calls = [
        snapshot(),
        canvas("wgpu-vp"),
        screenshot(),
        click("wgpu-vp///node-alpha"),
        drag_by_steps("wgpu-vp", 18, -12, 3),
        type_into("wgpu-secret", PASSWORD_SENTINEL),
        type_into("wgpu-note", TYPED_SENTINEL),
        click("wgpu-btn"),
        advance(250),
    ];

    let mcp_reqs = vec![
        rpc(
            1,
            "initialize",
            r#"{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"t","version":"1"}}"#,
        ),
        tool_call(2, "start", &format!(r#"{{"app":"{LABEL}"}}"#)),
        tool_call(3, "snapshot", "{}"),
        tool_call(4, "canvas", r#"{"id":"wgpu-vp"}"#),
        tool_call(5, "click", r#"{"id":"wgpu-vp///node-alpha"}"#),
        tool_call(6, "stop", "{}"),
    ];

    let count_spans = |text: &str| -> (usize, usize) {
        let cmd = text
            .lines()
            .filter(|l| l.contains(r#" span="command""#))
            .count();
        let tool = text
            .lines()
            .filter(|l| l.contains(r#" span="tool_call""#))
            .count();
        (cmd, tool)
    };

    // Pass A: without recording (in-process + MCP).
    let mut shot_b64_prefix = String::new();
    let start_a = lock_unpoison(&sink.0).len();
    {
        let mut session = boot_session(
            LABEL,
            WgpuSourceKind::Deterministic,
            false,
            false,
            false,
            true,
        );
        for c in &trace_calls {
            let outcome = session.run(c).expect("trace call ok");
            if let Outcome::Shot { .. } = &outcome {
                let json = outcome.to_json();
                if let Some((_, png)) = json.split_once(r#""png":""#) {
                    shot_b64_prefix = png.chars().take(48).collect();
                }
            }
        }
    }
    let _ = serve_lines(&mcp_reqs, &[LABEL], |_| {
        Ok(boot_deterministic(false, false, false))
    });
    let end_a = lock_unpoison(&sink.0).len();
    let pass_a = String::from_utf8(lock_unpoison(&sink.0)[start_a..end_a].to_vec()).expect("utf8");
    let spans_without_recording = count_spans(&pass_a);
    assert_eq!(spans_without_recording.0, trace_calls.len() + 3);
    assert_eq!(spans_without_recording.1, 5);

    // Pass B (Unix): exact same flow WITH recording_into + MCP recording; span counts must match.
    let check_digests: Vec<String> = {
        #[cfg(unix)]
        {
            use session_common::state_dir;

            let rec_dir = state_dir("hw-trace-rec");
            let mcp_dir = state_dir("hw-trace-rec-mcp");
            let _ = std::fs::remove_dir_all(&rec_dir);
            let _ = std::fs::remove_dir_all(&mcp_dir);

            let start_b = lock_unpoison(&sink.0).len();
            {
                let mut session = boot_session(
                    LABEL,
                    WgpuSourceKind::Deterministic,
                    false,
                    false,
                    false,
                    true,
                )
                .recording_into(&rec_dir)
                .expect("trace recording starts");
                for c in &trace_calls {
                    assert!(session.run(c).is_ok());
                }
            }
            let _ = serve_lines(&mcp_reqs, &[LABEL], |_| {
                boot_deterministic(false, false, false).recording_into(&mcp_dir)
            });
            let end_b = lock_unpoison(&sink.0).len();
            let pass_b =
                String::from_utf8(lock_unpoison(&sink.0)[start_b..end_b].to_vec()).expect("utf8");
            let spans_with_recording = count_spans(&pass_b);
            assert_eq!(
                spans_with_recording, spans_without_recording,
                "recording adds zero command or tool_call spans"
            );

            let bytes = std::fs::read(rec_dir.join("check-1.json")).expect("trace check reads");
            let parsed = Check::from_bytes(&bytes).expect("trace check parses");
            let digests: Vec<String> = parsed
                .steps()
                .iter()
                .map(|step| format!("{:016x}", step.digest()))
                .collect();
            let _ = std::fs::remove_dir_all(&rec_dir);
            let _ = std::fs::remove_dir_all(&mcp_dir);
            digests
        }
        #[cfg(not(unix))]
        {
            Vec::new()
        }
    };

    // Also run handler_coverage over portable check + emit WGPU/naga native & bridged logs/spans
    // + emit an engine blitz_dom::mutator event carrying ENGINE_SENTINEL.
    let portable = Check::from_bytes(PORTABLE_WGPU_CHECK.as_bytes()).expect("portable parses");
    let _ = handler_coverage(&[portable], || Ok(boot_deterministic(false, false, false)))
        .expect("trace handler_coverage ok");

    for target in ["wgpu", "wgpu_core", "wgpu_hal", "naga"] {
        let sp = tracing::error_span!(
            target: "wgpu_core::device",
            "shader_compile",
            adapter = "NVIDIA GeForce",
            source = "@fragment fn fs_secret() {}"
        );
        let _g = sp.enter();
        tracing::error!(target: "wgpu", "wgpu err /home/alice/a.rs {PASSWORD_SENTINEL}");
        tracing::warn!(target: "naga::front::wgsl", "naga warn broken_secret_var");
        tracing_log::log::error!(target: target, "bridged wgpu log VkDevice(0xdeadbeef)");
    }
    tracing::warn!(
        target: "blitz_dom::mutator",
        node_id = 17,
        "engine text {ENGINE_SENTINEL}"
    );

    let full_output = String::from_utf8(lock_unpoison(&sink.0).clone()).expect("trace utf8");
    assert!(
        full_output.contains(" WARN blitz_dom::mutator ")
            && full_output.contains(" node_id=17")
            && full_output.contains(" message=[redacted]"),
        "engine allowlist event present and redacted"
    );

    let mut extra: Vec<&str> = Vec::new();
    if !shot_b64_prefix.is_empty() {
        extra.push(shot_b64_prefix.as_str());
    }
    for d in &check_digests {
        extra.push(d.as_str());
    }
    assert_trace_lines_scrubbed(&full_output, &extra, "dual-build trace scrub");
}

#[test]
#[ignore = "spawned by wgpu_dual_build_trace_stderr_scrub_and_zero_wgpu_needles"]
fn child_wgpu_rec_default_stderr_quiet() {
    assert_eq!(
        escher_telemetry::init(escher_telemetry::service_identity!()),
        Ok(escher_telemetry::InitOutcome::Installed)
    );
    let mut session = boot_session(
        LABEL,
        WgpuSourceKind::Deterministic,
        false,
        false,
        false,
        true,
    );
    for c in [
        snapshot(),
        canvas("wgpu-vp"),
        screenshot(),
        click("wgpu-vp///node-alpha"),
        click("wgpu-btn"),
    ] {
        assert!(session.run(&c).is_ok());
    }
    let portable = Check::from_bytes(PORTABLE_WGPU_CHECK.as_bytes()).expect("portable parses");
    assert!(
        portable
            .replay(&mut boot_deterministic(false, false, false))
            .holds()
    );
}

// ===========================================================================
// 6. Live WGPU (software & hardware): replay, MCP, recording, 0-byte stderr
// ===========================================================================

fn exercise_live_policy(policy: AdapterPolicy, trace_mode: bool) {
    let ctx = Arc::new(
        HeadlessWgpuContext::select(HeadlessWgpuOptions {
            policy,
            ..Default::default()
        })
        .expect("enumerated adapter policy initializes"),
    );

    // 1. In default quiet mode, replay PORTABLE_WGPU_CHECK across both layout modes (unchanged
    //    green, divergent red). Under RUST_LOG=trace, run the full live WGPU call sequence directly
    //    (since trace-level `log` capture adds non-empty `caused` items relative to quiet checks).
    if !trace_mode {
        let portable = Check::from_bytes(PORTABLE_WGPU_CHECK.as_bytes()).expect("portable parses");
        for incremental in [false, true] {
            let at = format!("live policy={policy:?} incremental={incremental}");
            let mut live_session = boot_session(
                LABEL,
                WgpuSourceKind::Live(Arc::clone(&ctx)),
                incremental,
                false,
                false,
                false,
            );
            let replay = portable.replay(&mut live_session);
            assert!(
                replay.holds() && !replay.another_app() && replay.ran() == portable.steps().len(),
                "{at}: portable check holds on live WGPU, change={:?}",
                replay.change()
            );

            let mut live_div = boot_session(
                LABEL,
                WgpuSourceKind::Live(Arc::clone(&ctx)),
                incremental,
                true,
                false,
                false,
            );
            let div = portable.replay(&mut live_div);
            assert!(!div.holds());
            let ch = div.change().expect("divergent live app stops replay");
            assert_eq!(ch.step(), 5, "{at}: divergent live stops at step 5");
            assert!(ch.keys().contains(&"changed"));
        }
    } else {
        let mut live_session = boot_session(
            LABEL,
            WgpuSourceKind::Live(Arc::clone(&ctx)),
            false,
            false,
            false,
            false,
        );
        for c in portable_calls() {
            let _ = live_session.run(&c);
        }
    }

    // 2. Drive live MCP stdio (`serve_mcp`): JSON-only stdout, truthful `non_blank: true` metadata.
    let mcp_reqs = vec![
        rpc(
            1,
            "initialize",
            r#"{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"t","version":"1"}}"#,
        ),
        tool_call(2, "start", &format!(r#"{{"app":"{LABEL}"}}"#)),
        tool_call(3, "canvas", r#"{"id":"wgpu-vp"}"#),
        tool_call(4, "screenshot", "{}"),
        tool_call(5, "click", r#"{"id":"wgpu-vp///node-alpha"}"#),
        tool_call(6, "stop", "{}"),
    ];
    let ctx_mcp = Arc::clone(&ctx);
    let replies = serve_lines(&mcp_reqs, &[LABEL], move |_| {
        Ok(boot_session(
            LABEL,
            WgpuSourceKind::Live(Arc::clone(&ctx_mcp)),
            false,
            false,
            false,
            false,
        ))
    });
    assert_eq!(replies.len(), mcp_reqs.len());
    for line in &replies {
        assert!(line.starts_with(r#"{"jsonrpc":"2.0","#));
        assert!(!line.contains('\u{1b}'));
    }
    let (canvas_err, canvas_text) = mcp_tool_result(&replies[2]);
    assert!(!canvas_err);
    assert_single_line_sterile_json(&canvas_text, "live mcp canvas");
    assert!(
        canvas_text.contains(r#""non_blank":true"#),
        "live WGPU triangle must report non_blank:true"
    );
    assert!(
        replies[3].contains(r#"{"type":"text","text":"{\"width\":800,\"height\":600}"}"#),
        "live MCP screenshot keeps pixel-free text JSON"
    );

    // 3. Unix: record live WGPU session, verify 0700/0600, sterile, green replay & ["wgpu"] divergence.
    #[cfg(unix)]
    {
        use session_common::{mode, state_dir};

        let dir_name = match policy {
            AdapterPolicy::SoftwareOnly => "hw-live-sw",
            AdapterPolicy::PreferSoftware => "hw-live-psw",
            AdapterPolicy::HardwareOnly => "hw-live-hw",
            AdapterPolicy::PreferHardware => "hw-live-phw",
        };
        let dir = state_dir(dir_name);
        let _ = std::fs::remove_dir_all(&dir);
        let live_calls = [
            snapshot(),
            canvas("wgpu-vp"),
            screenshot(),
            click("wgpu-vp///node-alpha"),
            drag_by_steps("wgpu-vp", 18, -12, 3),
            type_into("wgpu-secret", PASSWORD_SENTINEL),
        ];
        {
            let mut session = boot_session(
                LABEL,
                WgpuSourceKind::Live(Arc::clone(&ctx)),
                false,
                false,
                false,
                false,
            )
            .recording_into(&dir)
            .expect("live recording starts");
            for c in &live_calls {
                assert!(session.run(c).is_ok());
                assert!(!session.recording_failed());
            }
        }
        let check_file = dir.join("check-1.json");
        assert_eq!(mode(&dir), 0o700);
        assert_eq!(mode(&check_file), 0o600);
        let bytes = std::fs::read(&check_file).expect("live check reads");
        let check = if !trace_mode {
            assert_sterile_kept_check_bytes(&bytes, dir_name)
        } else {
            let parsed = Check::from_bytes(&bytes).expect("live trace check parses");
            let text = std::str::from_utf8(&bytes).expect("utf8");
            for forbidden in [
                r#""png""#,
                "iVBORw0KGgo",
                "NVIDIA",
                "AMD",
                "Intel",
                "llvmpipe",
                "Mesa",
                "WARP",
                "VkDevice",
                "VkShaderModule",
                PASSWORD_SENTINEL,
            ] {
                assert!(
                    !text.contains(forbidden),
                    "{dir_name}: live trace check leaked {forbidden:?}"
                );
            }
            parsed
        };
        let text = std::str::from_utf8(&bytes).expect("utf8");
        assert!(text.contains(MASKED_STAND_IN));

        if !trace_mode {
            let mut fresh_live = boot_session(
                LABEL,
                WgpuSourceKind::Live(Arc::clone(&ctx)),
                false,
                false,
                false,
                false,
            );
            let replay = check.replay(&mut fresh_live);
            assert!(
                replay.holds() && replay.ran() == live_calls.len(),
                "{dir_name}: live recorded check replays green, change={:?}",
                replay.change()
            );

            let flipped = text.replacen(r#""non_blank":true"#, r#""non_blank":false"#, 1);
            assert_ne!(flipped, text);
            let flipped_check = Check::from_bytes(flipped.as_bytes()).expect("flipped live parses");
            let mut fresh_live2 = boot_session(
                LABEL,
                WgpuSourceKind::Live(Arc::clone(&ctx)),
                false,
                false,
                false,
                false,
            );
            let div = flipped_check.replay(&mut fresh_live2);
            let ch = div.change().expect("flipped wgpu stops live replay");
            assert_eq!(ch.step(), 1);
            assert_eq!(ch.keys(), ["wgpu"]);
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    // 4. Optional real invalid-WGSL compile error under RUST_LOG=trace to verify 0 WGPU/naga stderr needles.
    if trace_mode {
        let target = OffscreenRenderTarget::new(&ctx, 16, 16, OffscreenTargetOptions::default())
            .expect("live offscreen target creates");
        let (res, diags) = capture_wgpu_diagnostics(|| {
            target.render_and_readback(&ctx, |device, _queue, _encoder, _view| {
                let _bad = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("secret-invalid-shader-label"),
                    source: wgpu::ShaderSource::Wgsl(INVALID_WGSL.into()),
                });
            })
        });
        assert_eq!(res, Err(OffscreenReadbackError::ShaderCompilation));
        assert!(!diags.is_empty());
    }
}

fn run_live_probe(trace_mode: bool) {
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

    if has_software {
        exercise_live_policy(AdapterPolicy::SoftwareOnly, trace_mode);
        exercise_live_policy(AdapterPolicy::PreferSoftware, trace_mode);
    } else {
        assert_host_sterile_no_adapter(AdapterPolicy::SoftwareOnly);
        if has_hardware {
            exercise_live_policy(AdapterPolicy::PreferSoftware, trace_mode);
        }
    }

    if has_hardware {
        exercise_live_policy(AdapterPolicy::HardwareOnly, trace_mode);
        exercise_live_policy(AdapterPolicy::PreferHardware, trace_mode);
    } else {
        assert_host_sterile_no_adapter(AdapterPolicy::HardwareOnly);
    }
}

#[test]
fn live_wgpu_software_and_hardware_recording_replay_and_zero_stderr() {
    let quiet = Command::new(std::env::current_exe().expect("test exe"))
        .args([
            "--ignored",
            "--exact",
            "child_live_wgpu_rec_quiet",
            "--nocapture",
        ])
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("RUST_LOG")
        .output()
        .expect("live quiet probe runs");
    assert!(
        quiet.status.success(),
        "live quiet probe failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&quiet.stdout),
        String::from_utf8_lossy(&quiet.stderr),
    );
    assert!(
        quiet.stderr.is_empty(),
        "live WGPU probe with RUST_LOG unset must emit 0 stderr bytes, got {}:\n{}",
        quiet.stderr.len(),
        String::from_utf8_lossy(&quiet.stderr)
    );

    let trace = Command::new(std::env::current_exe().expect("test exe"))
        .args([
            "--ignored",
            "--exact",
            "child_live_wgpu_rec_trace",
            "--nocapture",
        ])
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env("RUST_LOG", "trace")
        .output()
        .expect("live trace probe runs");
    assert!(
        trace.status.success(),
        "live trace probe failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&trace.stdout),
        String::from_utf8_lossy(&trace.stderr),
    );
    let trace_stderr = String::from_utf8(trace.stderr).expect("live trace stderr utf8");
    if !trace_stderr.is_empty() {
        assert_trace_lines_scrubbed(
            &trace_stderr,
            &["secret-invalid-shader-label", "hw-live-sw", "hw-live-hw"],
            "live WGPU RUST_LOG=trace stderr",
        );
    }
}

#[test]
#[ignore = "spawned by live_wgpu_software_and_hardware_recording_replay_and_zero_stderr"]
fn child_live_wgpu_rec_quiet() {
    assert_eq!(
        escher_telemetry::init(escher_telemetry::service_identity!()),
        Ok(escher_telemetry::InitOutcome::Installed)
    );
    run_live_probe(false);
}

#[test]
#[ignore = "spawned by live_wgpu_software_and_hardware_recording_replay_and_zero_stderr"]
fn child_live_wgpu_rec_trace() {
    assert_eq!(
        escher_telemetry::init(escher_telemetry::service_identity!()),
        Ok(escher_telemetry::InitOutcome::Installed)
    );
    run_live_probe(true);
}
