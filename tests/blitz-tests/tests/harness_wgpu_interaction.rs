//! End-to-end virtual-node declaration, accessibility, focus, inspection, and input interaction
//! parity tests for `WgpuViewportWidget`.
//!
//! Verifies valid `{owner}///{key}` declarations and all five `VirtualNodeRefusal` reasons,
//! hidden and `inert` ancestor exclusion, AccessKit tree children with even-high-half `NodeId`s,
//! 3-way focus agreement on `<object>` with selection via `selected` alone and zero
//! `active_descendant`, `snapshot`/`diff`/`graph`/`actions`/`layout`/`lint`/`canvas`/`explore`/
//! `handler_coverage`, pointer `click`/`dblclick`/`drag` and canonical refusal order, CSS
//! transforms (including singular `scale(0)`) and internal `ViewportCamera2d` pan/zoom/`wheel_at`,
//! keyboard `Tab`/`Shift+Tab` pass-through and activation, cross-carrier (in-process, Unix socket,
//! MCP) byte-identical JSON with exact tracing spans and `RUST_LOG=trace` zero-leak scrubbing,
//! `requires_redraw` driving `Settled::animating`, and display-free live tracked WGPU smoke.

use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
#[cfg(unix)]
use std::time::Duration;

use accesskit::Role;
use blitz_dom::{BoundingRect, Document as _, VirtualNodeDeclaration};
use blitz_test_harness::{
    AdapterClass, AdapterPolicy, AdapterSummary, BackendKind, BackendMask, DEFAULT_DEVICE_TIMEOUT,
    HeadlessWgpuContext, HeadlessWgpuOptions, Key, Modifiers, NamedKey, OffscreenFormat,
    OffscreenReadbackError, OffscreenTargetOptions, Raster, RasterViewportSource, RenderPassStats,
    ViewportCamera2d, ViewportFrameSource, ViewportInteractionCallbacks, ViewportStateHandle,
    WgpuViewportMetadata, WgpuViewportOptions, WgpuViewportWidget, enumerate_headless_adapters,
};
use blitz_traits::events::{
    BlitzPointerEvent, BlitzPointerId, BlitzWheelDelta, DomEvent, DomEventData,
    EventDispatchSource, MouseEventButton, MouseEventButtons, Point, PointerCoords, PointerDetails,
    UiEvent, UiEventData,
};
use dioxus::prelude::*;
use dioxus_native_dom::{
    CustomWidgetAttr, MASKED_VALUE, Reading, RefusedDeclaration, ShiftBy, SizeCause,
    VirtualNodeRefusal,
};
use escher_driver::{
    ArgValue, CAUSES, Call, Cause, Defect, Outcome, PathEnding, Placer, Reason, Session,
    StepBudget, VERBS, describe, explore,
};
use seven_guis::stand;

mod session_common;
use session_common::{
    act, actioned, actions, advance, canvas, click, drag_by_steps, drag_to, explained, focused,
    graph, graphed, layout, lint, linted, mcp_tool_result, press, press_ctrl, refused_unchanged,
    screenshot, screenshot_of, scroll, serve_lines, snapshot, tool_call, type_into,
};
mod wgpu_common;
use wgpu_common::{
    FORBIDDEN_HOST_TOKENS, SeenSpan, SinkBuf, SpanRecorder, assert_host_sterile_no_adapter,
    build_triangle_pipeline, decl, lock_unpoison, point_in_rect, record_clear_triangle_pass, rpc,
    solid_raster,
};

const TOLERANCE: f64 = 0.75;

fn near(actual: f64, expected: f64) -> bool {
    (actual - expected).abs() <= TOLERANCE
}

#[track_caller]
fn assert_three_way_focus(session: &Session, expected_id: &str, at: &str) {
    let doc = &session.harness().doc;
    let dom_focus = session.harness().base().get_focussed_node_id();
    let expected_node = doc
        .inner
        .borrow()
        .get_element_by_id(expected_id)
        .expect("expected focused element exists");
    assert_eq!(dom_focus, Some(expected_node), "{at}: DOM focus matches");

    let (snap_focused, tree_focused) = focused(session);
    assert_eq!(
        snap_focused,
        vec![expected_id.to_string()],
        "{at}: snapshot focus matches"
    );
    assert_eq!(
        tree_focused,
        vec![expected_id.to_string()],
        "{at}: AccessKit focus matches"
    );

    let tree = doc.accessibility_tree();
    for (_, node) in &tree.nodes {
        let is_owner_or_virtual = node
            .author_id()
            .is_some_and(|id| id == expected_id || id.starts_with(&format!("{expected_id}///")));
        if is_owner_or_virtual {
            assert!(
                node.active_descendant().is_none(),
                "{at}: zero active_descendant on WGPU viewport or virtual nodes"
            );
        }
    }
}

#[track_caller]
fn assert_single_line_sterile_json(line: &str, at: &str) {
    wgpu_common::assert_single_line_sterile_json(line, FORBIDDEN_HOST_TOKENS, at);
}

// ===========================================================================
// 1. Virtual nodes, validation, hidden/inert, a11y, focus, snapshot/diff,
//    graph, actions, layout, lint, canvas, explore, handler_coverage
// ===========================================================================

const MAIN_CANVAS: &str = "wgpu-main";
const MAIN_IDS: [&str; 5] = [
    "wgpu-main///a",
    "wgpu-main///e",
    "wgpu-main///b",
    "wgpu-main///d",
    "wgpu-main///c",
];
const MAIN_NAMES: [&str; 6] = [
    "Viewport alpha",
    "Viewport echo",
    "Viewport bravo",
    "Viewport delta",
    "Viewport charlie",
    "Viewport alpha clicked",
];

#[derive(Clone)]
struct MainSceneState {
    a_clicked: bool,
    a_selected: bool,
    a_shifted: bool,
    include_extra: bool,
    drop_rest: bool,
}

impl Default for MainSceneState {
    fn default() -> Self {
        Self {
            a_clicked: false,
            a_selected: false,
            a_shifted: false,
            include_extra: false,
            drop_rest: false,
        }
    }
}

fn build_main_declarations(state: &MainSceneState) -> Vec<VirtualNodeDeclaration> {
    let a_x = if state.a_shifted { 12.0 } else { 0.0 };
    let a_name = if state.a_clicked {
        MAIN_NAMES[5]
    } else {
        MAIN_NAMES[0]
    };
    let mut nodes = vec![decl(
        "a",
        Role::Button,
        a_name,
        (a_x, 0.0, 60.0, 30.0),
        false,
        Some(state.a_selected),
    )];
    if !state.drop_rest {
        nodes.push(decl(
            "e",
            Role::Button,
            MAIN_NAMES[1],
            (40.0, 20.0, 40.0, 30.0),
            false,
            Some(true),
        ));
        nodes.push(decl(
            "b",
            Role::CheckBox,
            MAIN_NAMES[2],
            (100.0, 0.0, 40.0, 30.0),
            true,
            None,
        ));
        nodes.push(decl(
            "d",
            Role::Button,
            MAIN_NAMES[3],
            (0.0, 60.0, 40.0, 30.0),
            false,
            None,
        ));
        nodes.push(decl(
            "c",
            Role::Button,
            MAIN_NAMES[4],
            (150.0, 90.0, 40.0, 30.0),
            false,
            None,
        ));
    }
    if state.include_extra {
        nodes.push(decl(
            "extra",
            Role::Image,
            "Viewport extra",
            (95.0, 40.0, 36.0, 24.0),
            false,
            Some(false),
        ));
    }
    nodes
}

type StateSlot = Arc<Mutex<Option<ViewportStateHandle>>>;

#[derive(Props, Clone)]
struct MainParityProps {
    slot: StateSlot,
    include_validation_and_hidden: bool,
}

impl PartialEq for MainParityProps {
    fn eq(&self, other: &Self) -> bool {
        self.include_validation_and_hidden == other.include_validation_and_hidden
            && Arc::ptr_eq(&self.slot, &other.slot)
    }
}

fn main_parity_page(props: MainParityProps) -> Element {
    let slot = Arc::clone(&props.slot);
    let mut mode_attr = use_signal(|| "initial".to_string());
    let mut canvas_clicks = use_signal(|| 0u32);

    let main_attr = use_hook(move || {
        let state = Arc::new(Mutex::new(MainSceneState::default()));
        let vn_state = Arc::clone(&state);
        let ev_state = Arc::clone(&state);
        let attr_state = Arc::clone(&state);

        let source =
            RasterViewportSource::new(|w, h, _, _| Ok(solid_raster(w, h, [20, 140, 200, 255])))
                .with_adapter_summary(AdapterSummary {
                    class: AdapterClass::DiscreteGpu,
                    backend: BackendKind::Vulkan,
                })
                .with_pass_stats(RenderPassStats::new(2, 4));
        let options = WgpuViewportOptions {
            target: OffscreenTargetOptions {
                format: OffscreenFormat::Rgba8UnormSrgb,
                ..Default::default()
            },
            ..Default::default()
        };
        let interaction = ViewportInteractionCallbacks::new()
            .on_virtual_nodes(move || build_main_declarations(&lock_unpoison(&vn_state)))
            .on_event(move |event| {
                if let UiEventData::PointerDown(ptr) = &event.data {
                    let mut st = lock_unpoison(&ev_state);
                    let a_x = if st.a_shifted { 12.0 } else { 0.0 };
                    let a_rect = BoundingRect {
                        x: a_x,
                        y: 0.0,
                        width: 60.0,
                        height: 30.0,
                    };
                    if point_in_rect(f64::from(ptr.page_x()), f64::from(ptr.page_y()), a_rect) {
                        st.a_clicked = true;
                        st.a_selected = true;
                    }
                }
            })
            .on_attribute_changed(move |name, _, new_value| {
                if name == "data-scene" {
                    let mut st = lock_unpoison(&attr_state);
                    match new_value {
                        Some("shift-and-add") => {
                            st.a_shifted = true;
                            st.include_extra = true;
                        }
                        Some("drop-rest") => {
                            st.drop_rest = true;
                            st.include_extra = false;
                        }
                        _ => {}
                    }
                }
            });

        let widget = WgpuViewportWidget::new(source, options).with_interaction(interaction);
        *lock_unpoison(&slot) = Some(widget.state_handle());
        CustomWidgetAttr::new(widget)
    });

    let val_attr = use_hook(|| {
        let widget =
            WgpuViewportWidget::from_raster_fn(WgpuViewportOptions::default(), |w, h, _, _| {
                Ok(solid_raster(w, h, [80, 90, 100, 255]))
            })
            .with_interaction(ViewportInteractionCallbacks::new().on_virtual_nodes(
                || {
                    vec![
                        decl(
                            "a",
                            Role::Button,
                            "Valid alpha",
                            (0.0, 0.0, 40.0, 20.0),
                            false,
                            None,
                        ),
                        decl(
                            "b",
                            Role::CheckBox,
                            "Valid beta",
                            (60.0, 40.0, 40.0, 20.0),
                            false,
                            None,
                        ),
                        decl(
                            "out",
                            Role::Button,
                            "Outside box",
                            (0.0, 0.0, 120.0, 80.0),
                            false,
                            None,
                        ),
                        decl(
                            "a",
                            Role::Button,
                            "Dup key",
                            (0.0, 0.0, 10.0, 10.0),
                            false,
                            None,
                        ),
                        decl(
                            "empty-name",
                            Role::Button,
                            "",
                            (0.0, 0.0, 10.0, 10.0),
                            false,
                            None,
                        ),
                        decl(
                            "",
                            Role::Button,
                            "Empty key",
                            (0.0, 0.0, 10.0, 10.0),
                            false,
                            None,
                        ),
                        decl(
                            "bad/key",
                            Role::Button,
                            "Slash key",
                            (0.0, 0.0, 10.0, 10.0),
                            false,
                            None,
                        ),
                    ]
                },
            ));
        CustomWidgetAttr::new(widget)
    });

    let hidden_disp_attr = use_hook(|| {
        CustomWidgetAttr::new(
            WgpuViewportWidget::from_raster_fn(WgpuViewportOptions::default(), |w, h, _, _| {
                Ok(solid_raster(w, h, [1, 2, 3, 255]))
            })
            .with_interaction(ViewportInteractionCallbacks::new().on_virtual_nodes(
                || {
                    vec![decl(
                        "h1",
                        Role::Button,
                        "Hidden display",
                        (0.0, 0.0, 20.0, 20.0),
                        false,
                        None,
                    )]
                },
            )),
        )
    });
    let hidden_vis_attr = use_hook(|| {
        CustomWidgetAttr::new(
            WgpuViewportWidget::from_raster_fn(WgpuViewportOptions::default(), |w, h, _, _| {
                Ok(solid_raster(w, h, [1, 2, 3, 255]))
            })
            .with_interaction(ViewportInteractionCallbacks::new().on_virtual_nodes(
                || {
                    vec![decl(
                        "h2",
                        Role::Button,
                        "Hidden visibility",
                        (0.0, 0.0, 20.0, 20.0),
                        false,
                        None,
                    )]
                },
            )),
        )
    });
    let inert_attr = use_hook(|| {
        CustomWidgetAttr::new(
            WgpuViewportWidget::from_raster_fn(WgpuViewportOptions::default(), |w, h, _, _| {
                Ok(solid_raster(w, h, [1, 2, 3, 255]))
            })
            .with_interaction(ViewportInteractionCallbacks::new().on_virtual_nodes(
                || {
                    vec![decl(
                        "h3",
                        Role::Button,
                        "Inert child",
                        (0.0, 0.0, 20.0, 20.0),
                        false,
                        None,
                    )]
                },
            )),
        )
    });

    rsx! {
        div { id: "parity-root", style: "position: relative; width: 700px; height: 500px;",
            div {
                id: "wgpu-holder",
                style: "position: absolute; left: 40px; top: 30px; width: 220px; height: 104px; overflow: hidden;",
                object {
                    id: MAIN_CANVAS,
                    tabindex: "0",
                    role: "group",
                    aria_label: "Main WGPU viewport",
                    style: "display: block; box-sizing: content-box; width: 200px; height: 130px; padding: 5px; border: 2px solid black;",
                    "data-scene": mode_attr(),
                    "data": main_attr,
                    onclick: move |_| canvas_clicks += 1,
                }
                div {
                    id: "wgpu-cover",
                    style: "position: absolute; left: 7px; top: 67px; width: 40px; height: 30px; background: #ccc;",
                }
            }
            button {
                id: "btn-shift-add",
                style: "position: absolute; left: 40px; top: 160px; width: 110px; height: 28px;",
                onclick: move |_| mode_attr.set("shift-and-add".to_string()),
                "Shift and add"
            }
            button {
                id: "btn-drop",
                style: "position: absolute; left: 160px; top: 160px; width: 100px; height: 28px;",
                onclick: move |_| mode_attr.set("drop-rest".to_string()),
                "Drop rest"
            }
            p { id: "canvas-clicks", style: "position: absolute; left: 40px; top: 200px;", "clicks={canvas_clicks}" }

            if props.include_validation_and_hidden {
                object {
                    id: "wgpu-val",
                    role: "group",
                    aria_label: "Validation viewport",
                    style: "position: absolute; left: 320px; top: 30px; display: block; box-sizing: content-box; width: 100px; height: 60px; padding: 12px; border: 3px solid black;",
                    "data": val_attr,
                }
                object {
                    id: "wgpu-disp-none",
                    style: "display: none; width: 60px; height: 40px;",
                    "data": hidden_disp_attr,
                }
                object {
                    id: "wgpu-vis-hidden",
                    style: "visibility: hidden; width: 60px; height: 40px;",
                    "data": hidden_vis_attr,
                }
                div { id: "inert-wrap", "inert": "",
                    object {
                        id: "wgpu-inert",
                        style: "display: block; width: 60px; height: 40px;",
                        "data": inert_attr,
                    }
                }
            }
        }
    }
}

fn boot_main_parity(
    incremental: bool,
    include_validation_and_hidden: bool,
) -> (Session, StateSlot) {
    let slot: StateSlot = Arc::new(Mutex::new(None));
    let slot_boot = Arc::clone(&slot);
    let session = Session::start("wgpu-parity", move || {
        stand::boot_alone(
            main_parity_page,
            move || MainParityProps {
                slot: Arc::clone(&slot_boot),
                include_validation_and_hidden,
            },
            stand::options(incremental),
        )
    })
    .expect("wgpu-parity session starts");
    (session, slot)
}

fn offscreen_wgpu_lint_page() -> Element {
    let attr = use_hook(|| {
        CustomWidgetAttr::new(
            WgpuViewportWidget::from_raster_fn(WgpuViewportOptions::default(), |w, h, _, _| {
                Ok(solid_raster(w, h, [40, 50, 60, 255]))
            })
            .with_interaction(ViewportInteractionCallbacks::new().on_virtual_nodes(
                || {
                    vec![decl(
                        "out",
                        Role::Button,
                        "Off-screen WGPU node",
                        (10.0, 80.0, 40.0, 30.0),
                        false,
                        None,
                    )]
                },
            )),
        )
    });
    rsx! {
        div { id: "lint-off-root", style: "position: relative; width: 400px; height: 300px;",
            div {
                id: "lint-off-holder",
                style: "position: absolute; left: 0; top: 0; width: 200px; height: 60px; overflow: hidden;",
                object {
                    id: "lint-off-vp",
                    style: "display: block; box-sizing: content-box; width: 180px; height: 140px;",
                    "data": attr,
                }
            }
        }
    }
}

fn zero_size_wgpu_lint_page() -> Element {
    let attr = use_hook(|| {
        CustomWidgetAttr::new(
            WgpuViewportWidget::from_raster_fn(WgpuViewportOptions::default(), |w, h, _, _| {
                Ok(solid_raster(w, h, [40, 50, 60, 255]))
            })
            .with_interaction(ViewportInteractionCallbacks::new().on_virtual_nodes(
                || {
                    vec![decl(
                        "zero",
                        Role::Button,
                        "Zero-size WGPU node",
                        (10.0, 10.0, 40.0, 30.0),
                        false,
                        None,
                    )]
                },
            )),
        )
    });
    rsx! {
        div { id: "lint-zero-root", style: "position: relative; width: 400px; height: 300px;",
            div {
                id: "lint-zero-holder",
                style: "position: absolute; left: 20px; top: 20px; width: 200px; height: 140px; transform: scale(0);",
                object {
                    id: "lint-zero-vp",
                    style: "display: block; box-sizing: content-box; width: 180px; height: 120px;",
                    "data": attr,
                }
            }
        }
    }
}

fn id_of_call(call: &Call) -> Option<&str> {
    call.args.iter().find_map(|(name, value)| match value {
        ArgValue::Text(text) if name == "id" => Some(text.as_str()),
        _ => None,
    })
}

#[test]
fn wgpu_virtual_nodes_a11y_focus_snapshot_diff_across_modes() {
    for incremental in [false, true] {
        let at = format!("incremental={incremental}");
        let (mut session, slot) = boot_main_parity(incremental, true);
        let handle = lock_unpoison(&slot).clone().expect("state handle");

        assert!(
            session.harness().doc.unkeyed_actionable().is_empty(),
            "{at}: every actionable element carries an author key"
        );

        // 1. Validation & all 5 VirtualNodeRefusal reasons on padded bordered WGPU <object>.
        let val_node = session.harness().node("#wgpu-val");
        let val_read = session
            .harness()
            .doc
            .virtual_nodes(val_node)
            .expect("wgpu-val reads declarations");
        let val_ids: Vec<&str> = val_read.nodes.iter().map(|n| n.id.as_str()).collect();
        assert_eq!(val_ids, ["wgpu-val///a", "wgpu-val///b"], "{at}: valid ids");
        let expected_refusals = [
            (2, VirtualNodeRefusal::RegionOutside),
            (3, VirtualNodeRefusal::DuplicateKey),
            (4, VirtualNodeRefusal::EmptyName),
            (5, VirtualNodeRefusal::EmptyKey),
            (6, VirtualNodeRefusal::KeyHoldsSlash),
        ]
        .map(|(index, refusal)| RefusedDeclaration { index, refusal });
        assert_eq!(
            val_read.refused, expected_refusals,
            "{at}: all 5 VirtualNodeRefusal reasons surfaced"
        );

        // 2. Hidden (display: none, visibility: hidden) and inert ancestor exclusion.
        let tree = session.harness().doc.accessibility_tree();
        let snap = session.harness().doc.snapshot();
        for excluded in [
            "wgpu-disp-none",
            "wgpu-disp-none///h1",
            "wgpu-vis-hidden",
            "wgpu-vis-hidden///h2",
            "wgpu-inert",
            "wgpu-inert///h3",
        ] {
            assert!(
                tree.nodes
                    .iter()
                    .all(|(_, n)| n.author_id() != Some(excluded)),
                "{at}: excluded from AccessKit tree"
            );
            assert!(snap.get(excluded).is_none(), "{at}: excluded from snapshot");
        }

        // 3. AccessKit tree children under wgpu-main: even high half, distinct from DOM NodeIds.
        let (_, owner_ak) = tree
            .nodes
            .iter()
            .find(|(_, n)| n.author_id() == Some(MAIN_CANVAS))
            .expect("wgpu-main in AccessKit tree");
        let ak_children = owner_ak.children();
        assert_eq!(
            ak_children.len(),
            5,
            "{at}: 5 virtual children under wgpu-main"
        );
        let dom_ids: Vec<u64> = session
            .harness()
            .doc
            .inner
            .borrow()
            .tree()
            .iter()
            .map(|(id, _)| id.as_u64())
            .collect();
        let expected_roles = [
            Role::Button,
            Role::Button,
            Role::CheckBox,
            Role::Button,
            Role::Button,
        ];
        let expected_selected = [Some(false), Some(true), None, None, None];
        for (row, child_id) in ak_children.iter().enumerate() {
            let (_, ak_node) = tree
                .nodes
                .iter()
                .find(|(id, _)| id == child_id)
                .expect("child node in tree");
            assert_eq!((child_id.0 >> 32) % 2, 0, "{at}: row {row} even high half");
            assert!(
                !dom_ids.contains(&child_id.0),
                "{at}: row {row} distinct from DOM ids"
            );
            assert_eq!(
                ak_node.author_id(),
                Some(MAIN_IDS[row]),
                "{at}: row {row} id"
            );
            assert_eq!(ak_node.role(), expected_roles[row], "{at}: row {row} role");
            assert_eq!(
                ak_node.label(),
                Some(MAIN_NAMES[row]),
                "{at}: row {row} name"
            );
            assert_eq!(ak_node.is_disabled(), row == 2, "{at}: row {row} disabled");
            assert_eq!(
                ak_node.is_selected(),
                expected_selected[row],
                "{at}: row {row} selected"
            );
            assert!(
                ak_node.active_descendant().is_none(),
                "{at}: row {row} no active_descendant"
            );
        }

        // 4. Graph parity: 1:1 with snapshot, owner == wgpu-main, ids present, names absent.
        let graph_read = graphed(&mut session, &graph()).expect("graph accepted");
        let snap_ids: Vec<&str> = snap.nodes().map(|n| n.id.as_str()).collect();
        let graph_ids: Vec<&str> = graph_read.nodes.iter().map(|n| n.id.as_str()).collect();
        assert_eq!(
            graph_ids, snap_ids,
            "{at}: graph matches snapshot pre-order"
        );
        let owner_graph = graph_read
            .nodes
            .iter()
            .find(|n| n.id == MAIN_CANVAS)
            .expect("owner in graph");
        for (row, id) in MAIN_IDS.iter().enumerate() {
            let vn = graph_read
                .nodes
                .iter()
                .find(|n| n.id == *id)
                .expect("virtual node in graph");
            assert_eq!(
                vn.owner.as_deref(),
                Some(MAIN_CANVAS),
                "{at}: row {row} owner"
            );
            assert_eq!(
                vn.component, owner_graph.component,
                "{at}: row {row} component"
            );
            assert!(
                vn.handlers.is_empty() && vn.reads.is_empty(),
                "{at}: row {row} empty"
            );
        }
        let graph_json = session.run(&graph()).expect("graph json").to_json();
        assert_single_line_sterile_json(&graph_json, &at);
        for name in MAIN_NAMES {
            assert!(
                !graph_json.contains(name),
                "{at}: graph leaks no declared name"
            );
        }
        assert!(
            !graph_json.contains(MASKED_VALUE),
            "{at}: graph holds no mask"
        );

        // 5. Actions 7-verb refusal parity matching live calls.
        let action_nodes = actioned(&mut session, &actions()).expect("actions accepted");
        const N: Option<Cause> = Some(Cause::NotFound);
        let expected_causes: [[Option<Cause>; 7]; 5] = [
            [None, N, N, N, None, N, None],
            [None, N, N, N, None, N, None],
            [
                Some(Cause::Disabled),
                N,
                N,
                N,
                None,
                N,
                Some(Cause::Disabled),
            ],
            [Some(Cause::Covered), N, N, N, None, N, Some(Cause::Covered)],
            [
                Some(Cause::OffScreen),
                N,
                N,
                N,
                None,
                N,
                Some(Cause::OffScreen),
            ],
        ];
        for (row, id) in MAIN_IDS.iter().enumerate() {
            let an = action_nodes
                .iter()
                .find(|n| n.id == *id)
                .expect("virtual node in actions");
            assert_eq!(an.owner.as_deref(), Some(MAIN_CANVAS));
            assert!(!an.keyed);
            let verbs: Vec<&str> = an.verbs.iter().map(|v| v.verb).collect();
            assert_eq!(
                verbs,
                [
                    "click",
                    "type",
                    "scroll",
                    "screenshot",
                    "layout",
                    "canvas",
                    "drag"
                ],
                "{at}: row {row} 7 target verbs"
            );
            let listed: Vec<Option<Cause>> = an.verbs.iter().map(|v| v.cause).collect();
            assert_eq!(listed, expected_causes[row], "{at}: row {row} causes");
            let calls = [
                click(id),
                type_into(id, ""),
                scroll(id),
                screenshot_of(id),
                layout(id),
                canvas(id),
                drag_to(id, id),
            ];
            for (col, call) in calls.iter().enumerate() {
                let (mut fresh, _) = boot_main_parity(incremental, false);
                let live_cause = fresh.run(call).err().map(|r| r.cause());
                assert_eq!(live_cause, listed[col], "{at}: row {row} verb {col} parity");
            }
        }

        // 6. Layout Placer::App { canvas } + read-only invariance.
        let lay = explained(&mut session, &layout(MAIN_IDS[0])).expect("layout accepted");
        assert!(
            matches!(&lay.placed.placer, Placer::App { canvas } if canvas == MAIN_CANVAS),
            "{at}: Placer::App names wgpu-main"
        );
        assert_eq!(lay.placed.container.as_deref(), Some(MAIN_CANVAS));
        assert!(near(lay.placed.at.0, 7.0) && near(lay.placed.at.1, 7.0));
        assert_eq!(lay.width.by, SizeCause::Layout);
        assert_eq!(lay.height.by, SizeCause::Layout);
        let a_snap = snap.get(MAIN_IDS[0]).expect("a in snapshot");
        assert!(
            near(lay.bounds.x, a_snap.bounds.x)
                && near(lay.bounds.y, a_snap.bounds.y)
                && near(lay.bounds.width, 60.0)
                && near(lay.bounds.height, 30.0),
            "{at}: layout bounds match snapshot"
        );

        // 7. Canvas WGPU metadata + read-only invariance.
        let before_state = handle.get();
        let before_snap = session.harness().doc.snapshot();
        let canvas_out = session.run(&canvas(MAIN_CANVAS)).expect("canvas accepted");
        let canvas_json = canvas_out.to_json();
        assert_single_line_sterile_json(&canvas_json, &at);
        let Outcome::CanvasSummary {
            canvas: true,
            wgpu: Some(meta),
            ..
        } = canvas_out
        else {
            panic!("{at}: expected CanvasSummary with wgpu metadata");
        };
        assert_eq!(
            meta,
            WgpuViewportMetadata::from_frame(
                AdapterSummary {
                    class: AdapterClass::DiscreteGpu,
                    backend: BackendKind::Vulkan,
                },
                OffscreenFormat::Rgba8UnormSrgb,
                200,
                130,
                0,
                RenderPassStats::new(2, 4),
                true,
            )
        );
        assert_eq!(handle.get(), before_state, "{at}: canvas read-only state");
        assert!(
            before_snap
                .diff(&session.harness().doc.snapshot())
                .is_empty(),
            "{at}: canvas read-only snapshot"
        );

        // 8. Lint: Clipped/OffScreen/ZeroSize only; never Overlap/Truncated/Contrast.
        let findings = linted(&mut session, &lint()).expect("lint accepted");
        assert!(
            findings
                .iter()
                .any(|f| f.id == MAIN_IDS[4] && f.defect == Defect::Clipped),
            "{at}: clipped virtual node reported"
        );
        assert!(
            findings.iter().all(|f| {
                let virtual_side = f.id.contains("///")
                    || matches!(&f.reason, Reason::Overlap { other, .. } if other.contains("///"));
                !virtual_side
                    || !matches!(
                        f.defect,
                        Defect::Overlap | Defect::Truncated | Defect::Contrast
                    )
            }),
            "{at}: no Overlap/Truncated/Contrast on virtual nodes"
        );
        let mut off_sess = Session::start("wgpu-lint-off", move || {
            stand::boot_alone(offscreen_wgpu_lint_page, || (), stand::options(incremental))
        })
        .expect("off-screen lint session");
        let off_findings = linted(&mut off_sess, &lint()).expect("off lint");
        assert!(
            off_findings
                .iter()
                .any(|f| f.id == "lint-off-vp///out" && f.defect == Defect::OffScreen),
            "{at}: OffScreen lint reported"
        );
        let mut zero_sess = Session::start("wgpu-lint-zero", move || {
            stand::boot_alone(zero_size_wgpu_lint_page, || (), stand::options(incremental))
        })
        .expect("zero-size lint session");
        let zero_findings = linted(&mut zero_sess, &lint()).expect("zero lint");
        assert!(
            zero_findings
                .iter()
                .any(|f| f.id == "lint-zero-vp///zero" && f.defect == Defect::ZeroSize),
            "{at}: ZeroSize lint reported"
        );

        // 9. Click a -> 3-way focus on wgpu-main, Reading::Name + Reading::Selected in diff.
        let acted_click = act(&mut session, &click(MAIN_IDS[0])).expect("click a accepted");
        assert!(acted_click.settled, "{at}: click a settles");
        let ch_a = acted_click
            .diff
            .changed
            .iter()
            .find(|c| c.id == MAIN_IDS[0])
            .expect("a in diff");
        assert!(ch_a.differs.contains(&Reading::Name) && ch_a.name == MAIN_NAMES[5]);
        assert!(ch_a.differs.contains(&Reading::Selected) && ch_a.state.selected == Some(true));
        assert_three_way_focus(&session, MAIN_CANVAS, &format!("{at} post-click"));

        // 10. Shift bounds + add node -> Reading::Bounds + added in diff.
        let acted_add = act(&mut session, &click("btn-shift-add")).expect("shift-add accepted");
        assert!(acted_add.settled);
        let ch_bounds = acted_add
            .diff
            .changed
            .iter()
            .find(|c| c.id == MAIN_IDS[0])
            .expect("a bounds changed");
        assert!(ch_bounds.differs.contains(&Reading::Bounds));
        assert!(
            acted_add.added().contains(&"wgpu-main///extra"),
            "{at}: added virtual node reported in diff"
        );

        // 11. Drop rest -> removed nodes in diff.
        let acted_drop = act(&mut session, &click("btn-drop")).expect("drop accepted");
        assert!(acted_drop.settled);
        for dropped in [
            "wgpu-main///e",
            "wgpu-main///b",
            "wgpu-main///d",
            "wgpu-main///c",
            "wgpu-main///extra",
        ] {
            assert!(
                acted_drop.removed().contains(&dropped),
                "{at}: dropped virtual node reported in diff"
            );
        }

        // 12. Explore verifies virtual-node paths match live endings.
        let budget = StepBudget::new(256).expect("budget valid");
        let exploration = explore(|| Ok(boot_main_parity(incremental, false).0), budget, None)
            .expect("explore runs");
        for (verb, id, expected_ending) in [
            ("click", MAIN_IDS[0], PathEnding::Accepted { settled: true }),
            ("type", MAIN_IDS[0], PathEnding::Refused(Cause::NotFound)),
            ("scroll", MAIN_IDS[0], PathEnding::Refused(Cause::NotFound)),
            ("click", MAIN_IDS[2], PathEnding::Refused(Cause::Disabled)),
            ("click", MAIN_IDS[3], PathEnding::Refused(Cause::Covered)),
            ("click", MAIN_IDS[4], PathEnding::Refused(Cause::OffScreen)),
        ] {
            let path = exploration
                .paths
                .iter()
                .find(|p| {
                    p.calls.len() == 1
                        && p.calls[0].verb == verb
                        && id_of_call(&p.calls[0]) == Some(id)
                })
                .expect("explored path present");
            assert_eq!(
                path.ending, expected_ending,
                "{at}: explore ending for {verb}"
            );
        }

        // 13. Handler coverage over recorded check (Unix).
        #[cfg(unix)]
        {
            use escher_driver::{Check, handler_coverage};
            use session_common::{record_check, state_dir};

            let dir = state_dir(if incremental { "hw-c1" } else { "hw-c0" });
            let bytes = record_check(
                &dir,
                || boot_main_parity(incremental, false).0,
                &[snapshot(), click(MAIN_IDS[0])],
                &at,
            );
            let check = Check::from_bytes(&bytes).expect("check parses");
            let cov = handler_coverage(&[check], || Ok(boot_main_parity(incremental, false).0))
                .expect("handler_coverage runs");
            assert_eq!(cov.held, 1, "{at}: recorded check holds");
            assert!(
                cov.unexercised
                    .iter()
                    .all(|h| h.id != MAIN_CANVAS && !h.id.contains("///")),
                "{at}: clicked virtual node exercises canvas owner onclick with zero virtual-node expansion"
            );
            let dir_unclicked = state_dir(if incremental { "hw-u1" } else { "hw-u0" });
            let bytes_unclicked = record_check(
                &dir_unclicked,
                || boot_main_parity(incremental, false).0,
                &[snapshot()],
                &at,
            );
            let unclicked_check = Check::from_bytes(&bytes_unclicked).expect("check parses");
            let unclicked_cov = handler_coverage(&[unclicked_check], || {
                Ok(boot_main_parity(incremental, false).0)
            })
            .expect("handler_coverage runs");
            let owner_entry = unclicked_cov
                .unexercised
                .iter()
                .find(|h| h.id == MAIN_CANVAS && h.event == "click")
                .expect("unclicked canvas owner listed once");
            assert_eq!(owner_entry.owner, None);
            assert!(
                unclicked_cov
                    .unexercised
                    .iter()
                    .all(|h| !h.id.contains("///")),
                "{at}: unclicked check omits virtual-node entries"
            );
        }
    }
}

// ===========================================================================
// 2. Click, dblclick synthesis, drag_by_steps, drag_to, canonical refusals
// ===========================================================================

#[derive(Clone)]
struct DragRefusalState {
    hits: u32,
    drag_pos: (f64, f64),
    dragging: bool,
    drag_offset: (f64, f64),
    drop_hits: u32,
    dropped_stale: bool,
    pointer_log: Vec<&'static str>,
}

impl Default for DragRefusalState {
    fn default() -> Self {
        Self {
            hits: 0,
            drag_pos: (10.0, 10.0),
            dragging: false,
            drag_offset: (0.0, 0.0),
            drop_hits: 0,
            dropped_stale: false,
            pointer_log: Vec::new(),
        }
    }
}

fn drag_refusal_nodes(st: &DragRefusalState) -> Vec<VirtualNodeDeclaration> {
    let mut out = vec![
        decl(
            "drag",
            Role::Button,
            &format!(
                "Draggable hits={} pos={},{}",
                st.hits,
                st.drag_pos.0.round() as i32,
                st.drag_pos.1.round() as i32
            ),
            (st.drag_pos.0, st.drag_pos.1, 44.0, 28.0),
            false,
            None,
        ),
        decl(
            "target",
            Role::Button,
            &format!("Drop zone drops={}", st.drop_hits),
            (110.0, 10.0, 44.0, 28.0),
            false,
            None,
        ),
        // Disabled + off-screen + covered -> Disabled wins.
        decl(
            "prio-dis",
            Role::Button,
            "Priority disabled",
            (10.0, 130.0, 40.0, 24.0),
            true,
            None,
        ),
        // Enabled + off-screen + covered -> OffScreen wins.
        decl(
            "prio-off",
            Role::Button,
            "Priority offscreen",
            (70.0, 130.0, 40.0, 24.0),
            false,
            None,
        ),
        // Covered by DOM overlay -> Covered.
        decl(
            "dom-cov",
            Role::Button,
            "Covered by DOM",
            (10.0, 62.0, 40.0, 24.0),
            false,
            None,
        ),
        // Covered by later overlapping virtual node `virt-top` -> Covered.
        decl(
            "virt-under",
            Role::Button,
            "Covered by virtual",
            (70.0, 62.0, 40.0, 24.0),
            false,
            None,
        ),
        decl(
            "virt-top",
            Role::Button,
            "Top virtual overlay",
            (70.0, 62.0, 40.0, 24.0),
            false,
            None,
        ),
    ];
    if !st.dropped_stale {
        out.push(decl(
            "vanish",
            Role::Button,
            "Vanishing node",
            (130.0, 62.0, 36.0, 24.0),
            false,
            None,
        ));
    }
    out
}

fn handle_drag_refusal_event(st: &mut DragRefusalState, event: &UiEvent) {
    let drag_rect = BoundingRect {
        x: st.drag_pos.0,
        y: st.drag_pos.1,
        width: 44.0,
        height: 28.0,
    };
    let target_rect = BoundingRect {
        x: 110.0,
        y: 10.0,
        width: 44.0,
        height: 28.0,
    };
    match &event.data {
        UiEventData::PointerDown(ptr) => {
            st.pointer_log.push("down");
            let (px, py) = (f64::from(ptr.page_x()), f64::from(ptr.page_y()));
            if point_in_rect(px, py, drag_rect) {
                st.hits += 1;
                st.dragging = true;
                st.drag_offset = (px - st.drag_pos.0, py - st.drag_pos.1);
            }
        }
        UiEventData::PointerMove(ptr) if st.dragging => {
            let (px, py) = (f64::from(ptr.page_x()), f64::from(ptr.page_y()));
            st.drag_pos = (
                (px - st.drag_offset.0).clamp(0.0, 140.0),
                (py - st.drag_offset.1).clamp(0.0, 60.0),
            );
        }
        UiEventData::PointerUp(ptr) => {
            st.pointer_log.push("up");
            if st.dragging {
                st.dragging = false;
                let (px, py) = (f64::from(ptr.page_x()), f64::from(ptr.page_y()));
                if point_in_rect(px, py, target_rect) {
                    st.drop_hits += 1;
                }
            }
        }
        _ => {}
    }
}

struct CustomInteractiveSource {
    state: Arc<Mutex<DragRefusalState>>,
}

impl ViewportFrameSource for CustomInteractiveSource {
    fn render_frame(
        &mut self,
        width: u32,
        height: u32,
        _scale: f64,
        _options: &WgpuViewportOptions,
    ) -> Result<Raster, OffscreenReadbackError> {
        Ok(solid_raster(width, height, [40, 160, 120, 255]))
    }

    fn virtual_nodes(&self) -> Vec<VirtualNodeDeclaration> {
        drag_refusal_nodes(&lock_unpoison(&self.state))
    }

    fn handle_event(&mut self, event: &UiEvent) {
        handle_drag_refusal_event(&mut lock_unpoison(&self.state), event);
    }

    fn attribute_changed(&mut self, name: &str, _old_value: Option<&str>, new_value: Option<&str>) {
        if name == "data-vanish" && new_value == Some("1") {
            lock_unpoison(&self.state).dropped_stale = true;
        }
    }
}

#[derive(Props, Clone)]
struct DragRefusalProps {
    use_custom_source: bool,
    state: Arc<Mutex<DragRefusalState>>,
}

impl PartialEq for DragRefusalProps {
    fn eq(&self, other: &Self) -> bool {
        self.use_custom_source == other.use_custom_source && Arc::ptr_eq(&self.state, &other.state)
    }
}

fn drag_refusal_page(props: DragRefusalProps) -> Element {
    let mut clicks = use_signal(|| 0u32);
    let mut dblclicks = use_signal(|| 0u32);
    let mut vanish = use_signal(|| "0");
    let use_custom = props.use_custom_source;
    let st = Arc::clone(&props.state);

    let attr = use_hook(move || {
        if use_custom {
            CustomWidgetAttr::new(WgpuViewportWidget::new(
                CustomInteractiveSource { state: st },
                WgpuViewportOptions::default(),
            ))
        } else {
            let vn_st = Arc::clone(&st);
            let ev_st = Arc::clone(&st);
            let at_st = Arc::clone(&st);
            let widget =
                WgpuViewportWidget::from_raster_fn(WgpuViewportOptions::default(), |w, h, _, _| {
                    Ok(solid_raster(w, h, [120, 80, 200, 255]))
                })
                .with_interaction(
                    ViewportInteractionCallbacks::new()
                        .on_virtual_nodes(move || drag_refusal_nodes(&lock_unpoison(&vn_st)))
                        .on_event(move |ev| {
                            handle_drag_refusal_event(&mut lock_unpoison(&ev_st), ev)
                        })
                        .on_attribute_changed(move |name, _, new_val| {
                            if name == "data-vanish" && new_val == Some("1") {
                                lock_unpoison(&at_st).dropped_stale = true;
                            }
                        }),
                );
            CustomWidgetAttr::new(widget)
        }
    });

    rsx! {
        div { id: "dr-root", style: "position: relative; width: 500px; height: 300px;",
            div {
                id: "dr-clip",
                style: "position: absolute; left: 20px; top: 20px; width: 220px; height: 100px; overflow: hidden;",
                object {
                    id: "dr-vp",
                    tabindex: "0",
                    role: "group",
                    aria_label: "Interactive viewport",
                    style: "display: block; box-sizing: content-box; width: 200px; height: 180px;",
                    "data-vanish": vanish(),
                    "data": attr,
                    onclick: move |_| clicks += 1,
                    ondoubleclick: move |_| dblclicks += 1,
                }
                div {
                    id: "dr-dom-cover",
                    style: "position: absolute; left: 10px; top: 62px; width: 40px; height: 24px; background: #999;",
                }
                div {
                    id: "dr-off-cover",
                    style: "position: absolute; left: 0px; top: 120px; width: 150px; height: 40px; background: #777;",
                }
            }
            button {
                id: "dr-vanish-btn",
                style: "position: absolute; left: 20px; top: 140px; width: 100px; height: 28px;",
                onclick: move |_| vanish.set("1"),
                "Vanish"
            }
            p { id: "dr-counts", style: "position: absolute; left: 20px; top: 180px;", "clicks={clicks} dbl={dblclicks}" }
        }
    }
}

#[test]
fn wgpu_click_dblclick_drag_and_refusals_across_modes() {
    for incremental in [false, true] {
        for use_custom_source in [false, true] {
            let at = format!("incremental={incremental} custom_source={use_custom_source}");
            let state = Arc::new(Mutex::new(DragRefusalState::default()));
            let st_boot = Arc::clone(&state);
            let mut session = Session::start("wgpu-drag", move || {
                stand::boot_alone(
                    drag_refusal_page,
                    move || DragRefusalProps {
                        use_custom_source,
                        state: Arc::clone(&st_boot),
                    },
                    stand::options(incremental),
                )
            })
            .expect("wgpu-drag session starts");

            assert!(session.run(&snapshot()).is_ok(), "{at}: initial snapshot");

            // 1. Canonical refusal order: Disabled -> OffScreen -> Covered (DOM + later virtual) -> NotFound -> Stale.
            for (id, expected) in [
                ("dr-vp///prio-dis", Cause::Disabled),
                ("dr-vp///prio-off", Cause::OffScreen),
                ("dr-vp///dom-cov", Cause::Covered),
                ("dr-vp///virt-under", Cause::Covered),
                ("dr-vp///missing", Cause::NotFound),
            ] {
                let (cause, unchanged) = refused_unchanged(&mut session, &click(id));
                assert_eq!(cause, Some(expected), "{at}: click refusal order for {id}");
                assert!(unchanged, "{at}: refused click left state unchanged");
            }

            assert!(act(&mut session, &click("dr-vanish-btn")).is_some_and(|a| a.settled));
            let (stale_cause, stale_unchanged) =
                refused_unchanged(&mut session, &click("dr-vp///vanish"));
            assert_eq!(
                stale_cause,
                Some(Cause::Stale),
                "{at}: dropped virtual node reads Stale"
            );
            assert!(stale_unchanged, "{at}: stale refusal left state unchanged");

            // 2. Click + double-click synthesis on virtual node.
            assert!(act(&mut session, &click("dr-vp///drag")).is_some_and(|a| a.settled));
            assert_eq!(
                session.harness().text_content("#dr-counts"),
                "clicks=1 dbl=0",
                "{at}"
            );
            assert!(act(&mut session, &click("dr-vp///drag")).is_some_and(|a| a.settled));
            assert_eq!(
                session.harness().text_content("#dr-counts"),
                "clicks=2 dbl=1",
                "{at}: rapid double-click synthesizes ondoubleclick"
            );
            assert!(act(&mut session, &advance(600)).is_some_and(|a| a.settled));
            assert!(act(&mut session, &click("dr-vp///drag")).is_some_and(|a| a.settled));
            assert_eq!(
                session.harness().text_content("#dr-counts"),
                "clicks=3 dbl=1",
                "{at}: post-window click is single"
            );
            assert_eq!(
                lock_unpoison(&state).pointer_log,
                vec!["down", "up", "down", "up", "down", "up"],
                "{at}: widget heard every pointer pair"
            );

            // 3. drag_by_steps moves the draggable virtual node and emits Reading::Bounds.
            let dragged = act(&mut session, &drag_by_steps("dr-vp///drag", 20, 12, 4))
                .expect("drag_by_steps accepted");
            assert!(dragged.settled, "{at}: drag_by_steps settles");
            let changed_drag = dragged
                .diff
                .changed
                .iter()
                .find(|c| c.id == "dr-vp///drag")
                .expect("drag node changed");
            assert!(
                changed_drag.differs.contains(&Reading::Bounds),
                "{at}: drag_by_steps updates bounds"
            );
            let pos = lock_unpoison(&state).drag_pos;
            assert!(
                near(pos.0, 30.0) && near(pos.1, 22.0),
                "{at}: dragged pos={pos:?}"
            );

            // 4. drag_to drops onto dr-vp///target and increments drop_hits.
            let dropped =
                act(&mut session, &drag_to("dr-vp///drag", "dr-vp///target")).expect("drag_to ok");
            assert!(dropped.settled, "{at}: drag_to settles");
            assert_eq!(
                lock_unpoison(&state).drop_hits,
                1,
                "{at}: drag_to landed on target"
            );
            let target_changed = dropped
                .diff
                .changed
                .iter()
                .find(|c| c.id == "dr-vp///target")
                .expect("target changed name");
            assert!(target_changed.differs.contains(&Reading::Name));
        }
    }
}

// ===========================================================================
// 3. CSS transforms (including singular scale(0)) & ViewportCamera2d pan/zoom/wheel
// ===========================================================================

#[derive(Clone)]
struct TransformSceneState {
    clicks: u32,
    last_local: (i32, i32),
    drag_end: (i32, i32),
    dragging: bool,
    camera: ViewportCamera2d,
    pan_last: Option<(f64, f64)>,
    cam_clicks: u32,
}

impl Default for TransformSceneState {
    fn default() -> Self {
        Self {
            clicks: 0,
            last_local: (0, 0),
            drag_end: (0, 0),
            dragging: false,
            camera: ViewportCamera2d::new(),
            pan_last: None,
            cam_clicks: 0,
        }
    }
}

#[derive(Props, Clone)]
struct TransformPageProps {
    state: Arc<Mutex<TransformSceneState>>,
}

impl PartialEq for TransformPageProps {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.state, &other.state)
    }
}

fn transform_and_camera_page(props: TransformPageProps) -> Element {
    let mut css_mode = use_signal(|| "none");
    let mut cam_cmd = use_signal(|| "0");
    let st_css = Arc::clone(&props.state);
    let st_cam = Arc::clone(&props.state);

    let css_attr = use_hook(move || {
        let vn_st = Arc::clone(&st_css);
        let ev_st = Arc::clone(&st_css);
        let widget =
            WgpuViewportWidget::from_raster_fn(WgpuViewportOptions::default(), |w, h, _, _| {
                Ok(solid_raster(w, h, [30, 120, 210, 255]))
            })
            .with_interaction(
                ViewportInteractionCallbacks::new()
                    .on_virtual_nodes(move || {
                        let st = lock_unpoison(&vn_st);
                        vec![decl(
                            "v0",
                            Role::Button,
                            &format!(
                                "CSS v0 clicks={} local={},{} drag={},{}",
                                st.clicks,
                                st.last_local.0,
                                st.last_local.1,
                                st.drag_end.0,
                                st.drag_end.1
                            ),
                            (10.0, 8.0, 60.0, 32.0),
                            false,
                            None,
                        )]
                    })
                    .on_event(move |ev| {
                        let mut st = lock_unpoison(&ev_st);
                        match &ev.data {
                            UiEventData::PointerDown(ptr) => {
                                st.clicks += 1;
                                st.last_local =
                                    (ptr.page_x().round() as i32, ptr.page_y().round() as i32);
                                st.dragging = true;
                            }
                            UiEventData::PointerUp(ptr) if st.dragging => {
                                st.dragging = false;
                                st.drag_end =
                                    (ptr.page_x().round() as i32, ptr.page_y().round() as i32);
                            }
                            _ => {}
                        }
                    }),
            );
        CustomWidgetAttr::new(widget)
    });

    let cam_attr = use_hook(move || {
        let vn_st = Arc::clone(&st_cam);
        let ev_st = Arc::clone(&st_cam);
        let at_st = Arc::clone(&st_cam);
        let world_node = BoundingRect {
            x: 20.0,
            y: 20.0,
            width: 40.0,
            height: 24.0,
        };
        let widget =
            WgpuViewportWidget::from_raster_fn(WgpuViewportOptions::default(), |w, h, _, _| {
                Ok(solid_raster(w, h, [90, 170, 80, 255]))
            })
            .with_interaction(
                ViewportInteractionCallbacks::new()
                    .on_virtual_nodes(move || {
                        let st = lock_unpoison(&vn_st);
                        let Some(rect) = st.camera.world_rect_to_viewport(world_node) else {
                            return Vec::new();
                        };
                        vec![decl(
                            "item",
                            Role::Button,
                            &format!(
                                "Camera item hits={} zoom={:.2}",
                                st.cam_clicks,
                                st.camera.zoom()
                            ),
                            (rect.x, rect.y, rect.width, rect.height),
                            false,
                            None,
                        )]
                    })
                    .on_event(move |ev| {
                        let mut st = lock_unpoison(&ev_st);
                        match &ev.data {
                            UiEventData::PointerDown(ptr) => {
                                let (px, py) = (f64::from(ptr.page_x()), f64::from(ptr.page_y()));
                                if let Some(rect) = st.camera.world_rect_to_viewport(world_node)
                                    && point_in_rect(px, py, rect)
                                {
                                    st.cam_clicks += 1;
                                } else {
                                    st.pan_last = Some((px, py));
                                }
                            }
                            UiEventData::PointerMove(ptr) => {
                                if let Some((lx, ly)) = st.pan_last {
                                    let (px, py) =
                                        (f64::from(ptr.page_x()), f64::from(ptr.page_y()));
                                    st.camera.pan_by(px - lx, py - ly);
                                    st.pan_last = Some((px, py));
                                }
                            }
                            UiEventData::PointerUp(_) => {
                                st.pan_last = None;
                            }
                            UiEventData::Wheel(wheel) => {
                                let dy = match wheel.delta {
                                    BlitzWheelDelta::Pixels(_, y) => y,
                                    BlitzWheelDelta::Lines(_, y) => y * 40.0,
                                };
                                st.camera.zoom_by_wheel(
                                    f64::from(wheel.page_x()),
                                    f64::from(wheel.page_y()),
                                    dy,
                                );
                            }
                            _ => {}
                        }
                    })
                    .on_attribute_changed(move |name, _, new_val| {
                        if name == "data-cam-cmd" {
                            let mut st = lock_unpoison(&at_st);
                            match new_val {
                                Some("zoom-in") => st.camera.zoom_at(120.0, 80.0, 2.0),
                                Some("zoom-out") => st.camera.zoom_at(120.0, 80.0, 0.5),
                                Some("reset") => st.camera.reset(),
                                _ => {}
                            }
                        }
                    }),
            );
        CustomWidgetAttr::new(widget)
    });

    let transform_css = match css_mode() {
        "translate" => "translate(40px, 20px)",
        "scale2" => "scale(2)",
        "scale05" => "scale(0.5)",
        "rotate90" => "rotate(90deg)",
        _ => "none",
    };

    rsx! {
        div { id: "tf-root", style: "position: relative; width: 760px; height: 520px;",
            div {
                id: "tf-wrap",
                style: "position: absolute; left: 80px; top: 60px; width: 160px; height: 100px; transform-origin: 0 0; transform: {transform_css};",
                object {
                    id: "tf-vp",
                    style: "display: block; box-sizing: content-box; width: 140px; height: 80px; padding: 6px;",
                    "data": css_attr,
                }
            }
            object {
                id: "cam-vp",
                style: "position: absolute; left: 420px; top: 60px; display: block; box-sizing: content-box; width: 260px; height: 220px;",
                "data-cam-cmd": cam_cmd(),
                "data": cam_attr,
            }
            button { id: "tf-tr", style: "position: absolute; left: 10px; top: 340px; width: 70px; height: 26px;", onclick: move |_| css_mode.set("translate"), "Tr" }
            button { id: "tf-s2", style: "position: absolute; left: 90px; top: 340px; width: 70px; height: 26px;", onclick: move |_| css_mode.set("scale2"), "S2" }
            button { id: "tf-s05", style: "position: absolute; left: 170px; top: 340px; width: 70px; height: 26px;", onclick: move |_| css_mode.set("scale05"), "S05" }
            button { id: "tf-r90", style: "position: absolute; left: 250px; top: 340px; width: 70px; height: 26px;", onclick: move |_| css_mode.set("rotate90"), "R90" }
            button { id: "cam-zin", style: "position: absolute; left: 420px; top: 340px; width: 70px; height: 26px;", onclick: move |_| cam_cmd.set("zoom-in"), "ZIn" }
            button { id: "cam-zout", style: "position: absolute; left: 500px; top: 340px; width: 70px; height: 26px;", onclick: move |_| cam_cmd.set("zoom-out"), "ZOut" }
            button { id: "cam-rst", style: "position: absolute; left: 580px; top: 340px; width: 70px; height: 26px;", onclick: move |_| cam_cmd.set("reset"), "Rst" }
        }
    }
}

#[derive(Props, Clone)]
struct SingularWgpuProps {
    heard_events: Arc<AtomicUsize>,
    dom_clicks: Arc<AtomicUsize>,
}

impl PartialEq for SingularWgpuProps {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.heard_events, &other.heard_events)
            && Arc::ptr_eq(&self.dom_clicks, &other.dom_clicks)
    }
}

fn singular_wgpu_page(props: SingularWgpuProps) -> Element {
    let heard = Arc::clone(&props.heard_events);
    let clicks = Arc::clone(&props.dom_clicks);
    let attr = use_hook(move || {
        CustomWidgetAttr::new(
            WgpuViewportWidget::from_raster_fn(WgpuViewportOptions::default(), |w, h, _, _| {
                Ok(solid_raster(w, h, [200, 100, 50, 255]))
            })
            .with_interaction(
                ViewportInteractionCallbacks::new()
                    .on_virtual_nodes(|| {
                        vec![decl(
                            "v0",
                            Role::Button,
                            "Collapsed WGPU node",
                            (10.0, 10.0, 40.0, 24.0),
                            false,
                            None,
                        )]
                    })
                    .on_event(move |_| {
                        heard.fetch_add(1, Ordering::SeqCst);
                    }),
            ),
        )
    });
    rsx! {
        div {
            id: "s0-wrap",
            style: "position: absolute; left: 40px; top: 40px; width: 180px; height: 100px; transform-origin: 0 0; transform: scale(0);",
            object {
                id: "s0-vp",
                tabindex: "0",
                role: "group",
                aria_label: "Singular WGPU viewport",
                style: "display: block; width: 140px; height: 80px;",
                "data": attr,
                onclick: move |_| {
                    clicks.fetch_add(1, Ordering::SeqCst);
                },
            }
        }
    }
}

#[test]
fn wgpu_pan_zoom_css_transforms_and_camera_wheel_across_modes() {
    for incremental in [false, true] {
        let at = format!("incremental={incremental}");
        let state = Arc::new(Mutex::new(TransformSceneState::default()));
        let st_boot = Arc::clone(&state);
        let mut session = Session::start("wgpu-tf", move || {
            stand::boot_alone(
                transform_and_camera_page,
                move || TransformPageProps {
                    state: Arc::clone(&st_boot),
                },
                stand::options(incremental),
            )
        })
        .expect("wgpu-tf session starts");

        let b0 = session
            .harness()
            .doc
            .snapshot()
            .get("tf-vp///v0")
            .expect("v0")
            .bounds;
        assert!(
            near(b0.width, 60.0) && near(b0.height, 32.0),
            "{at}: initial v0 size"
        );

        // 1. CSS translate(40px, 20px).
        assert!(act(&mut session, &click("tf-tr")).is_some_and(|a| a.settled));
        let bt = session
            .harness()
            .doc
            .snapshot()
            .get("tf-vp///v0")
            .expect("v0")
            .bounds;
        assert!(
            near(bt.x, b0.x + 40.0) && near(bt.y, b0.y + 20.0),
            "{at}: translate shift"
        );
        assert!(act(&mut session, &click("tf-vp///v0")).is_some_and(|a| a.settled));
        assert_eq!(
            lock_unpoison(&state).last_local,
            (40, 24),
            "{at}: translate inverse click"
        );
        let lt = explained(&mut session, &layout("tf-vp///v0")).expect("translate layout");
        assert!(
            lt.shifts.iter().any(|s| s.by == ShiftBy::Transform),
            "{at}: ShiftBy::Transform"
        );

        // 2. CSS scale(2): bounds double, click & drag inverse-map.
        assert!(act(&mut session, &click("tf-s2")).is_some_and(|a| a.settled));
        let bs2 = session
            .harness()
            .doc
            .snapshot()
            .get("tf-vp///v0")
            .expect("v0")
            .bounds;
        assert!(
            near(bs2.width, 120.0) && near(bs2.height, 64.0),
            "{at}: scale(2) size"
        );
        assert!(act(&mut session, &click("tf-vp///v0")).is_some_and(|a| a.settled));
        assert_eq!(
            lock_unpoison(&state).last_local,
            (40, 24),
            "{at}: scale(2) inverse click"
        );
        assert!(
            act(&mut session, &drag_by_steps("tf-vp///v0", 20, 10, 4)).is_some_and(|a| a.settled)
        );
        assert_eq!(
            lock_unpoison(&state).drag_end,
            (50, 29),
            "{at}: scale(2) inverse drag"
        );
        let ls2 = explained(&mut session, &layout("tf-vp///v0")).expect("scale(2) layout");
        assert!(
            near(ls2.bounds.width, 120.0)
                && near(ls2.laid_out.width, 60.0)
                && ls2.shifts.iter().any(|s| s.by == ShiftBy::Transform),
            "{at}: scale(2) separates transformed bounds from laid_out"
        );

        // 3. CSS scale(0.5).
        assert!(act(&mut session, &click("tf-s05")).is_some_and(|a| a.settled));
        let bs05 = session
            .harness()
            .doc
            .snapshot()
            .get("tf-vp///v0")
            .expect("v0")
            .bounds;
        assert!(
            near(bs05.width, 30.0) && near(bs05.height, 16.0),
            "{at}: scale(0.5) size"
        );
        assert!(act(&mut session, &click("tf-vp///v0")).is_some_and(|a| a.settled));
        assert_eq!(
            lock_unpoison(&state).last_local,
            (40, 24),
            "{at}: scale(0.5) inverse click"
        );

        // 4. CSS rotate(90deg): swaps width & height.
        assert!(act(&mut session, &click("tf-r90")).is_some_and(|a| a.settled));
        let br = session
            .harness()
            .doc
            .snapshot()
            .get("tf-vp///v0")
            .expect("v0")
            .bounds;
        assert!(
            near(br.width, 32.0) && near(br.height, 60.0),
            "{at}: rotate(90deg) size"
        );
        assert!(act(&mut session, &click("tf-vp///v0")).is_some_and(|a| a.settled));
        assert_eq!(
            lock_unpoison(&state).last_local,
            (40, 24),
            "{at}: rotate(90deg) inverse click"
        );

        // 5. Internal ViewportCamera2d: pan-drag, Harness::wheel_at zoom, and toolbar buttons.
        let cam0 = session
            .harness()
            .doc
            .snapshot()
            .get("cam-vp///item")
            .expect("cam item")
            .bounds;
        let pan_acted = act(&mut session, &drag_by_steps("cam-vp", 30, 15, 4)).expect("cam pan");
        assert!(pan_acted.settled);
        let cam_pan = session
            .harness()
            .doc
            .snapshot()
            .get("cam-vp///item")
            .expect("cam item")
            .bounds;
        assert!(
            near(cam_pan.x, cam0.x + 30.0) && near(cam_pan.y, cam0.y + 15.0),
            "{at}: ViewportCamera2d pan drag moves virtual node bounds"
        );
        assert!(
            pan_acted
                .diff
                .changed
                .iter()
                .any(|c| c.id == "cam-vp///item" && c.differs.contains(&Reading::Bounds)),
            "{at}: camera pan emits Reading::Bounds diff"
        );
        assert!(act(&mut session, &click("cam-vp///item")).is_some_and(|a| a.settled));
        assert_eq!(
            lock_unpoison(&state).cam_clicks,
            1,
            "{at}: panned camera item clicks"
        );

        // Wheel zoom at upper-left of cam-vp (negative delta_y zooms in 2x).
        let vp_bounds = session
            .harness()
            .doc
            .snapshot()
            .get("cam-vp")
            .expect("cam-vp")
            .bounds;
        session.harness_mut().wheel_at(
            (vp_bounds.x + 20.0) as f32,
            (vp_bounds.y + 20.0) as f32,
            0.0,
            -120.0,
        );
        assert!(
            session.harness_mut().settle().is_ok(),
            "{at}: wheel zoom settles"
        );
        let cam_w = session
            .harness()
            .doc
            .snapshot()
            .get("cam-vp///item")
            .expect("cam item")
            .bounds;
        assert!(
            near(cam_w.width, 80.0) && near(cam_w.height, 48.0),
            "{at}: Harness::wheel_at zooms ViewportCamera2d to 2x"
        );
        assert!(act(&mut session, &click("cam-vp///item")).is_some_and(|a| a.settled));
        assert_eq!(
            lock_unpoison(&state).cam_clicks,
            2,
            "{at}: wheel-zoomed camera item clicks"
        );

        // Toolbar zoom-out & reset buttons.
        assert!(act(&mut session, &click("cam-zout")).is_some_and(|a| a.settled));
        let cam_zo = session
            .harness()
            .doc
            .snapshot()
            .get("cam-vp///item")
            .expect("cam item")
            .bounds;
        assert!(
            near(cam_zo.width, 40.0) && near(cam_zo.height, 24.0),
            "{at}: toolbar zoom-out"
        );
        assert!(act(&mut session, &click("cam-rst")).is_some_and(|a| a.settled));
        let cam_rst = session
            .harness()
            .doc
            .snapshot()
            .get("cam-vp///item")
            .expect("cam item")
            .bounds;
        assert!(
            near(cam_rst.x, cam0.x) && near(cam_rst.y, cam0.y),
            "{at}: toolbar reset"
        );

        // 6. Singular CSS scale(0): panic/NaN-free, 0 forwarded events, 0 focus change, 0 phantom clicks.
        let heard_events = Arc::new(AtomicUsize::new(0));
        let dom_clicks = Arc::new(AtomicUsize::new(0));
        let h_boot = Arc::clone(&heard_events);
        let c_boot = Arc::clone(&dom_clicks);
        let mut s0 = Session::start("wgpu-s0", move || {
            stand::boot_alone(
                singular_wgpu_page,
                move || SingularWgpuProps {
                    heard_events: Arc::clone(&h_boot),
                    dom_clicks: Arc::clone(&c_boot),
                },
                stand::options(incremental),
            )
        })
        .expect("s0 session starts");
        for node in s0.harness().doc.snapshot().nodes() {
            assert!(
                node.bounds.x.is_finite()
                    && node.bounds.y.is_finite()
                    && node.bounds.width.is_finite()
                    && node.bounds.height.is_finite(),
                "{at}: finite snapshot bounds under scale(0)"
            );
        }
        let focus_before = s0.harness().base().get_focussed_node_id();
        let _ = s0.harness().base().hit(40.0, 40.0);
        let _ = s0.run(&click("s0-vp///v0"));
        let _ = s0.run(&drag_by_steps("s0-vp///v0", 10, 10, 2));
        let vp_node = s0.harness().node("#s0-vp");
        let make_ptr = |buttons: MouseEventButtons| BlitzPointerEvent {
            id: BlitzPointerId::mouse(),
            is_primary: true,
            coords: PointerCoords {
                page_x: 40.0,
                page_y: 40.0,
                client_x: 40.0,
                client_y: 40.0,
                screen_x: 40.0,
                screen_y: 40.0,
            },
            button: MouseEventButton::Main,
            buttons,
            mods: Modifiers::empty(),
            details: PointerDetails::default(),
            element: Point::default(),
            active_pointers: Default::default(),
        };
        let mut down_evt = DomEvent::new(
            vp_node,
            DomEventData::PointerDown(make_ptr(MouseEventButtons::Primary)),
            EventDispatchSource::Input,
            blitz_traits::time::Timestamp::ZERO,
        );
        s0.harness_mut()
            .base_mut()
            .handle_dom_event(&mut down_evt, false);
        let mut up_evt = DomEvent::new(
            vp_node,
            DomEventData::PointerUp(make_ptr(MouseEventButtons::None)),
            EventDispatchSource::Input,
            blitz_traits::time::Timestamp::ZERO,
        );
        s0.harness_mut()
            .base_mut()
            .handle_dom_event(&mut up_evt, false);
        s0.harness_mut().pump();

        assert_eq!(
            heard_events.load(Ordering::SeqCst),
            0,
            "{at}: zero forwarded events on scale(0)"
        );
        assert_eq!(
            dom_clicks.load(Ordering::SeqCst),
            0,
            "{at}: zero phantom clicks on scale(0)"
        );
        assert_eq!(
            s0.harness().base().get_focussed_node_id(),
            focus_before,
            "{at}: zero focus change on scale(0)"
        );
    }
}

// ===========================================================================
// 4. Keyboard Tab/Shift+Tab pass-through & virtual-node navigation/activation
// ===========================================================================

#[derive(Default)]
struct KeyboardState {
    selected_idx: usize,
    activations: [u32; 2],
    last_mod_action: String,
    heard_tabs: Vec<bool>,
}

#[derive(Props, Clone)]
struct KeyboardPageProps {
    state: Arc<Mutex<KeyboardState>>,
}

impl PartialEq for KeyboardPageProps {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.state, &other.state)
    }
}

fn keyboard_wgpu_page(props: KeyboardPageProps) -> Element {
    let st = Arc::clone(&props.state);
    let attr = use_hook(move || {
        let vn_st = Arc::clone(&st);
        let ev_st = Arc::clone(&st);
        let widget =
            WgpuViewportWidget::from_raster_fn(WgpuViewportOptions::default(), |w, h, _, _| {
                Ok(solid_raster(w, h, [50, 70, 140, 255]))
            })
            .with_interaction(
                ViewportInteractionCallbacks::new()
                    .on_virtual_nodes(move || {
                        let st = lock_unpoison(&vn_st);
                        vec![
                            decl(
                                "n0",
                                Role::Button,
                                &format!(
                                    "Node 0 act={} mod={}",
                                    st.activations[0], st.last_mod_action
                                ),
                                (10.0, 10.0, 60.0, 30.0),
                                false,
                                Some(st.selected_idx == 0),
                            ),
                            decl(
                                "n1",
                                Role::Button,
                                &format!(
                                    "Node 1 act={} mod={}",
                                    st.activations[1], st.last_mod_action
                                ),
                                (80.0, 10.0, 60.0, 30.0),
                                false,
                                Some(st.selected_idx == 1),
                            ),
                        ]
                    })
                    .on_event(move |ev| {
                        let UiEventData::KeyDown(key) = &ev.data else {
                            return;
                        };
                        let mut st = lock_unpoison(&ev_st);
                        match &key.key {
                            Key::Named(NamedKey::Tab) => {
                                st.heard_tabs.push(key.modifiers.contains(Modifiers::SHIFT));
                            }
                            Key::Named(NamedKey::ArrowRight) => {
                                st.selected_idx = 1;
                                if key.modifiers.contains(Modifiers::SHIFT) {
                                    st.last_mod_action = "shift-right".to_string();
                                }
                            }
                            Key::Named(NamedKey::ArrowLeft) => {
                                st.selected_idx = 0;
                            }
                            Key::Named(NamedKey::Enter) => {
                                let idx = st.selected_idx;
                                st.activations[idx] += 1;
                                st.last_mod_action = "enter".to_string();
                            }
                            Key::Character(ch) if ch == " " => {
                                let idx = st.selected_idx;
                                st.activations[idx] += 1;
                                st.last_mod_action = "space".to_string();
                            }
                            Key::Named(NamedKey::Escape) => {
                                st.selected_idx = 0;
                                st.last_mod_action = "escape".to_string();
                            }
                            Key::Named(NamedKey::ArrowDown)
                                if key.modifiers.contains(Modifiers::CONTROL)
                                    || key.modifiers.contains(Modifiers::META) =>
                            {
                                st.last_mod_action = "ctrl-down".to_string();
                            }
                            _ => {}
                        }
                    }),
            );
        CustomWidgetAttr::new(widget)
    });

    rsx! {
        div { id: "kb-root",
            button { id: "kb-before", "Before" }
            object {
                id: "wgpu-kb",
                tabindex: "0",
                role: "group",
                aria_label: "Keyboard WGPU viewport",
                style: "display: block; width: 200px; height: 80px;",
                "data": attr,
            }
            button { id: "kb-after", "After" }
        }
    }
}

#[test]
fn wgpu_keyboard_tab_passthrough_and_activation_across_modes() {
    for incremental in [false, true] {
        let at = format!("incremental={incremental}");
        let state = Arc::new(Mutex::new(KeyboardState::default()));
        let st_boot = Arc::clone(&state);
        let mut session = Session::start("wgpu-kb", move || {
            stand::boot_alone(
                keyboard_wgpu_page,
                move || KeyboardPageProps {
                    state: Arc::clone(&st_boot),
                },
                stand::options(incremental),
            )
        })
        .expect("wgpu-kb session starts");

        // Tab reaches wgpu-kb, leaves to kb-after while widget hears Tab; Shift+Tab returns and leaves.
        let tab_steps: [(bool, &str, &[bool]); 5] = [
            (false, "kb-before", &[]),
            (false, "wgpu-kb", &[]),
            (false, "kb-after", &[false]),
            (true, "wgpu-kb", &[false]),
            (true, "kb-before", &[false, true]),
        ];
        for (idx, (shift, expected_focus, expected_tabs)) in tab_steps.into_iter().enumerate() {
            assert!(
                act(&mut session, &press("tab", shift)).is_some_and(|a| a.settled),
                "{at}: step {idx} tab accepted"
            );
            assert_eq!(
                focused(&session).0,
                vec![expected_focus.to_string()],
                "{at}: step {idx}"
            );
            assert_eq!(
                lock_unpoison(&state).heard_tabs,
                expected_tabs,
                "{at}: step {idx} widget heard tabs"
            );
        }

        // Move focus back onto wgpu-kb and exercise ArrowRight, Enter, Space, Shift+ArrowRight, Ctrl+K, Escape.
        assert!(act(&mut session, &press("tab", false)).is_some_and(|a| a.settled));
        assert_three_way_focus(&session, "wgpu-kb", &format!("{at} focused on wgpu-kb"));

        let arrow_r = act(&mut session, &press("arrow-right", false)).expect("ArrowRight");
        assert!(arrow_r.settled);
        assert!(
            arrow_r
                .diff
                .changed
                .iter()
                .any(|c| c.id == "wgpu-kb///n1" && c.differs.contains(&Reading::Selected)),
            "{at}: ArrowRight selects n1"
        );
        assert_three_way_focus(&session, "wgpu-kb", &format!("{at} after ArrowRight"));

        let enter = act(&mut session, &press("enter", false)).expect("Enter");
        assert!(enter.settled);
        assert!(
            enter
                .diff
                .changed
                .iter()
                .any(|c| c.id == "wgpu-kb///n1" && c.differs.contains(&Reading::Name)),
            "{at}: Enter activates n1"
        );

        let space = act(&mut session, &press("space", false)).expect("Space");
        assert!(space.settled);
        assert_eq!(
            lock_unpoison(&state).activations[1],
            2,
            "{at}: Space activates n1"
        );

        let shift_r = act(&mut session, &press("arrow-right", true)).expect("Shift+ArrowRight");
        assert!(shift_r.settled);
        assert_eq!(lock_unpoison(&state).last_mod_action, "shift-right", "{at}");

        let ctrl_down = act(&mut session, &press_ctrl("arrow-down")).expect("Ctrl+ArrowDown");
        assert!(ctrl_down.settled);
        assert_eq!(lock_unpoison(&state).last_mod_action, "ctrl-down", "{at}");

        let esc = act(&mut session, &press("escape", false)).expect("Escape");
        assert!(esc.settled);
        assert_eq!(
            lock_unpoison(&state).selected_idx,
            0,
            "{at}: Escape resets selection"
        );
        assert_eq!(lock_unpoison(&state).last_mod_action, "escape", "{at}");
        assert_three_way_focus(&session, "wgpu-kb", &format!("{at} after Escape"));
    }
}

// ===========================================================================
// 5. Cross-carrier (in-process, Unix socket, MCP), spans, trace scrub, redraw
// ===========================================================================

const CARRIER_LABEL: &str = "wgpu-int";
const SENTINEL_KEY: &str = "sentinel-k9";
const SENTINEL_NAME: &str = "Private WGPU Sentinel Alpha";

#[derive(Props, Clone)]
struct CarrierProps {
    redraw: Arc<AtomicBool>,
}

impl PartialEq for CarrierProps {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.redraw, &other.redraw)
    }
}

fn carrier_page(props: CarrierProps) -> Element {
    let redraw = Arc::clone(&props.redraw);
    let attr = use_hook(move || {
        let clicked = Arc::new(AtomicBool::new(false));
        let vn_clicked = Arc::clone(&clicked);
        let ev_clicked = Arc::clone(&clicked);
        let source =
            RasterViewportSource::new(|w, h, _, _| Ok(solid_raster(w, h, [25, 190, 110, 255])))
                .with_adapter_summary(AdapterSummary {
                    class: AdapterClass::Software,
                    backend: BackendKind::Vulkan,
                })
                .with_pass_stats(RenderPassStats::new(1, 2));
        let widget = WgpuViewportWidget::new(source, WgpuViewportOptions::default())
            .with_interaction(
                ViewportInteractionCallbacks::new()
                    .on_virtual_nodes(move || {
                        let name = if vn_clicked.load(Ordering::SeqCst) {
                            "Private WGPU Sentinel Clicked"
                        } else {
                            SENTINEL_NAME
                        };
                        vec![decl(
                            SENTINEL_KEY,
                            Role::Button,
                            name,
                            (10.0, 10.0, 60.0, 30.0),
                            false,
                            Some(vn_clicked.load(Ordering::SeqCst)),
                        )]
                    })
                    .on_event(move |ev| {
                        if matches!(&ev.data, UiEventData::PointerDown(_)) {
                            ev_clicked.store(true, Ordering::SeqCst);
                        }
                    })
                    .on_requires_redraw(move || redraw.load(Ordering::SeqCst)),
            );
        CustomWidgetAttr::new(widget)
    });

    rsx! {
        div { id: "car-root", style: "position: relative; width: 400px; height: 240px;",
            object {
                id: "car-vp",
                tabindex: "0",
                role: "group",
                aria_label: "Carrier WGPU viewport",
                style: "position: absolute; left: 16px; top: 16px; display: block; width: 160px; height: 100px;",
                "data": attr,
            }
        }
    }
}

fn boot_carrier(incremental: bool, redraw: Arc<AtomicBool>) -> Session {
    Session::start(CARRIER_LABEL, move || {
        stand::boot_alone(
            carrier_page,
            move || CarrierProps {
                redraw: Arc::clone(&redraw),
            },
            stand::options(incremental),
        )
    })
    .expect("carrier session starts")
}

#[cfg(unix)]
const SOCKET_DIRS: [&str; 2] = ["hw-if", "hw-ii"];

#[cfg(unix)]
fn run_socket_host(dir_name: &str, incremental: bool) {
    use session_common::state_dir;
    escher_driver::serve(
        &state_dir(dir_name),
        boot_carrier(incremental, Arc::new(AtomicBool::new(false))),
        Duration::from_secs(120),
    )
    .expect("socket host serves until stop");
}

#[cfg(unix)]
#[test]
#[ignore = "spawned by wgpu_interaction_cross_carrier_unix_socket_mcp_and_trace_scrub"]
fn wgpu_int_host_full() {
    run_socket_host(SOCKET_DIRS[0], false);
}

#[cfg(unix)]
#[test]
#[ignore = "spawned by wgpu_interaction_cross_carrier_unix_socket_mcp_and_trace_scrub"]
fn wgpu_int_host_incremental() {
    run_socket_host(SOCKET_DIRS[1], true);
}

#[test]
#[ignore = "spawned by wgpu_interaction_cross_carrier_unix_socket_mcp_and_trace_scrub"]
fn child_wgpu_int_mcp_and_spans() {
    let vid = format!("car-vp///{SENTINEL_KEY}");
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
            tool_call(4, "start", &format!(r#"{{"app":"{CARRIER_LABEL}"}}"#)),
            tool_call(5, "snapshot", "{}"),
            tool_call(6, "graph", "{}"),
            tool_call(7, "actions", "{}"),
            tool_call(8, "layout", &format!(r#"{{"id":"{vid}"}}"#)),
            tool_call(9, "canvas", r#"{"id":"car-vp"}"#),
            tool_call(10, "click", &format!(r#"{{"id":"{vid}"}}"#)),
            tool_call(11, "stop", "{}"),
        ];

        let recorder = SpanRecorder::default();
        let replies = tracing::subscriber::with_default(recorder.clone(), || {
            tracing::callsite::rebuild_interest_cache();
            serve_lines(&requests, &[CARRIER_LABEL], |_| {
                Ok(boot_carrier(incremental, Arc::new(AtomicBool::new(false))))
            })
        });
        assert_eq!(replies.len(), requests.len(), "{at}: one reply per request");

        // Closed surfaces: 18 tools with help last, 9 causes, 15 session_errors.
        let tools_reply = &replies[1];
        assert_eq!(VERBS.len(), 18);
        assert_eq!(CAUSES.len(), 9);
        assert_eq!(
            tools_reply.matches(r#""inputSchema":{"#).count(),
            18,
            "{at}: 18 MCP tools"
        );
        let help_pos = tools_reply
            .rfind(r#"{"name":"help","#)
            .expect("help listed");
        let stop_pos = tools_reply
            .rfind(r#"{"name":"stop","#)
            .expect("stop listed");
        assert!(help_pos > stop_pos, "{at}: help is last MCP tool");

        let (help_err, help_text) = mcp_tool_result(&replies[2]);
        assert!(
            !help_err && help_text == describe(),
            "{at}: help matches describe()"
        );
        let (_, sess_err_section) = help_text
            .split_once(r#""session_errors":["#)
            .expect("session_errors present");
        assert_eq!(
            sess_err_section.matches(r#"{"kind":"#).count(),
            15,
            "{at}: exactly 15 SESSION_ERRORS"
        );

        // Byte-identical text/JSON between in-process Session and MCP for every verb.
        let mut reference = boot_carrier(incremental, Arc::new(AtomicBool::new(false)));
        let calls = [
            snapshot(),
            graph(),
            actions(),
            layout(&vid),
            canvas("car-vp"),
            click(&vid),
        ];
        for (idx, call) in calls.iter().enumerate() {
            let outcome = reference.run(call).expect("in-process ok");
            let (is_err, text) = mcp_tool_result(&replies[4 + idx]);
            assert!(!is_err, "{at}: mcp call {idx} accepted");
            match outcome {
                Outcome::Screen { text: expected } => {
                    assert_eq!(text, expected, "{at}: mcp snapshot matches in-process");
                }
                other => {
                    let expected = other.to_json();
                    assert_single_line_sterile_json(&text, &format!("{at} mcp {idx}"));
                    assert_eq!(text, expected, "{at}: mcp call {idx} matches in-process");
                }
            }
        }

        // Exact span tree: tool_call parent -> single command child, zero grandchildren, zero driver log events.
        let log = lock_unpoison(&recorder.0);
        assert_eq!(log.driver_events, 0, "{at}: zero escher_driver log events");
        for verb in ["snapshot", "graph", "actions", "layout", "canvas", "click"] {
            let tool_idx = log
                .spans
                .iter()
                .position(|s| {
                    s.target == "escher_driver"
                        && s.name == "tool_call"
                        && s.fields.iter().any(|(k, v)| *k == "tool" && v == verb)
                })
                .expect("tool_call span present");
            assert_eq!(
                log.spans[tool_idx].parent, None,
                "{at}: {verb} root tool_call"
            );
            let children: Vec<(usize, &SeenSpan)> = log
                .spans
                .iter()
                .enumerate()
                .filter(|(_, s)| s.parent == Some(tool_idx))
                .collect();
            assert_eq!(children.len(), 1, "{at}: {verb} has single command child");
            let (cmd_idx, cmd) = children[0];
            assert_eq!(cmd.target, "escher_driver");
            assert_eq!(cmd.name, "command");
            assert!(cmd.fields.iter().any(|(k, v)| *k == "verb" && v == verb));
            assert_eq!(
                log.spans
                    .iter()
                    .filter(|s| s.parent == Some(cmd_idx))
                    .count(),
                0,
                "{at}: {verb} zero sub-spans under command"
            );
        }
    }
}

#[test]
#[ignore = "spawned by wgpu_interaction_cross_carrier_unix_socket_mcp_and_trace_scrub"]
fn child_wgpu_int_trace_scrub() {
    let sink = SinkBuf::default();
    let writer = sink.clone();
    assert_eq!(
        escher_telemetry::init_with_writer(escher_telemetry::service_identity!(), move || {
            writer.clone()
        }),
        Ok(escher_telemetry::InitOutcome::Installed)
    );
    let vid = format!("car-vp///{SENTINEL_KEY}");
    for incremental in [false, true] {
        let mut session = boot_carrier(incremental, Arc::new(AtomicBool::new(false)));
        for call in [
            snapshot(),
            graph(),
            actions(),
            layout(&vid),
            canvas("car-vp"),
            click(&vid),
        ] {
            let line = session.run(&call).expect("trace run ok").to_json();
            assert!(
                !line.is_empty() && !line.contains('\n'),
                "trace run single-line"
            );
        }
    }
    let captured = String::from_utf8_lossy(&lock_unpoison(&sink.0)).into_owned();
    for forbidden in [
        "///",
        SENTINEL_KEY,
        SENTINEL_NAME,
        "Private WGPU Sentinel Clicked",
    ] {
        assert!(
            !captured.contains(forbidden),
            "trace sink leaked {forbidden:?}"
        );
    }
}

#[test]
#[ignore = "spawned by wgpu_interaction_cross_carrier_unix_socket_mcp_and_trace_scrub"]
fn child_wgpu_int_default_stderr_quiet() {
    let sink = SinkBuf::default();
    let writer = sink.clone();
    assert_eq!(
        escher_telemetry::init_with_writer(escher_telemetry::service_identity!(), move || {
            writer.clone()
        }),
        Ok(escher_telemetry::InitOutcome::Installed)
    );
    let vid = format!("car-vp///{SENTINEL_KEY}");
    let mut session = boot_carrier(false, Arc::new(AtomicBool::new(false)));
    for call in [snapshot(), canvas("car-vp"), click(&vid)] {
        let _ = session.run(&call).expect("quiet run ok");
    }
    assert!(
        lock_unpoison(&sink.0).is_empty(),
        "default unset RUST_LOG emits 0 bytes"
    );
}

#[test]
fn wgpu_interaction_cross_carrier_unix_socket_mcp_and_trace_scrub() {
    // 1. requires_redraw() drives Settled::animating across both layout modes.
    for incremental in [false, true] {
        let at = format!("redraw incremental={incremental}");
        let redraw = Arc::new(AtomicBool::new(true));
        let mut session = boot_carrier(incremental, Arc::clone(&redraw));
        let settled_anim = session.harness_mut().settle().expect("animating settles");
        assert!(
            settled_anim.animating,
            "{at}: requires_redraw=true -> Settled::animating"
        );
        redraw.store(false, Ordering::SeqCst);
        let settled_quiet = session.harness_mut().settle().expect("quiet settles");
        assert!(
            !settled_quiet.animating,
            "{at}: requires_redraw=false -> quiet"
        );
    }

    // 2. Unix socket carrier parity (SOCKET_DIR <= 8B, clean stop, exit_code == Some(0)).
    #[cfg(unix)]
    {
        use escher_driver::{call, start, stop};
        use session_common::{Host, READY, clear, host_command, state_dir};

        let vid = format!("car-vp///{SENTINEL_KEY}");
        let children = ["wgpu_int_host_full", "wgpu_int_host_incremental"];
        for (row, incremental) in [false, true].into_iter().enumerate() {
            assert!(SOCKET_DIRS[row].len() <= 8);
            let dir = state_dir(SOCKET_DIRS[row]);
            clear(&dir);
            let started = start(&dir, host_command(children[row]), READY).expect("host starts");
            let mut host = Host::new(started.child);

            let mut reference = boot_carrier(incremental, Arc::new(AtomicBool::new(false)));
            for step in [
                snapshot(),
                graph(),
                actions(),
                layout(&vid),
                canvas("car-vp"),
                click(&vid),
            ] {
                let expected = reference.run(&step).expect("ref ok").to_json();
                let answer = call(&dir, &step).expect("socket call ok");
                assert!(answer.accepted, "socket accepted {}", step.verb);
                assert_single_line_sterile_json(&answer.json, &step.verb);
                assert_eq!(
                    answer.json, expected,
                    "socket matches in-process for {}",
                    step.verb
                );
            }

            assert!(stop(&dir).is_ok(), "host stops cleanly");
            assert_eq!(host.exit_code(), Some(0), "host exits 0 after stop");
            assert!(!dir.exists(), "state dir removed on clean stop");
            clear(&dir);
        }
    }

    // 3. Isolated child probes: MCP + spans + default stderr silence, and RUST_LOG=trace scrubbing.
    for (child, rust_log) in [
        ("child_wgpu_int_mcp_and_spans", None),
        ("child_wgpu_int_default_stderr_quiet", None),
        ("child_wgpu_int_trace_scrub", Some("trace")),
    ] {
        let mut cmd = Command::new(std::env::current_exe().expect("test exe"));
        cmd.args(["--ignored", "--exact", child, "--nocapture"]);
        match rust_log {
            Some(level) => {
                cmd.env("RUST_LOG", level);
            }
            None => {
                cmd.env_remove("RUST_LOG");
            }
        }
        let out = cmd.output().expect("child runs");
        assert!(
            out.status.success(),
            "{child} failed\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr),
        );
        if rust_log.is_none() {
            assert!(
                out.stderr.is_empty(),
                "{child}: expected 0 stderr bytes, got {}",
                out.stderr.len()
            );
        } else {
            let stderr_text = String::from_utf8_lossy(&out.stderr);
            for forbidden in ["///", SENTINEL_KEY, SENTINEL_NAME] {
                assert!(
                    !stderr_text.contains(forbidden),
                    "{child}: stderr leaked {forbidden:?}"
                );
            }
        }
    }
}

// ===========================================================================
// 6. Display-free live HeadlessWgpuContext + TrackedOffscreenWgpuSource smoke
// ===========================================================================

#[derive(Default)]
struct LiveInteractionState {
    clicks: u32,
    key_activations: u32,
    node_pos: (f64, f64),
    dragging: bool,
}

#[derive(Props, Clone)]
struct LiveInteractionProps {
    ctx: Arc<HeadlessWgpuContext>,
    slot: StateSlot,
    state: Arc<Mutex<LiveInteractionState>>,
}

impl PartialEq for LiveInteractionProps {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.ctx, &other.ctx)
            && Arc::ptr_eq(&self.slot, &other.slot)
            && Arc::ptr_eq(&self.state, &other.state)
    }
}

fn live_wgpu_interaction_page(props: LiveInteractionProps) -> Element {
    let ctx = Arc::clone(&props.ctx);
    let slot = Arc::clone(&props.slot);
    let st = Arc::clone(&props.state);

    let attr = use_hook(move || {
        let pipeline =
            build_triangle_pipeline(ctx.device(), OffscreenFormat::Rgba8Unorm.to_wgpu_format());

        let vn_st = Arc::clone(&st);
        let ev_st = Arc::clone(&st);
        let widget = WgpuViewportWidget::from_wgpu_tracked(
            Arc::clone(&ctx),
            WgpuViewportOptions::default(),
            move |_device, _queue, encoder, view, _w, _h, _scale| {
                record_clear_triangle_pass(encoder, view, Some(&pipeline));
            },
        )
        .with_interaction(
            ViewportInteractionCallbacks::new()
                .on_virtual_nodes(move || {
                    let st = lock_unpoison(&vn_st);
                    vec![decl(
                        "handle",
                        Role::Button,
                        &format!(
                            "Live handle clicks={} keys={}",
                            st.clicks, st.key_activations
                        ),
                        (st.node_pos.0, st.node_pos.1, 24.0, 20.0),
                        false,
                        Some(st.clicks > 0),
                    )]
                })
                .on_event(move |ev| {
                    let mut st = lock_unpoison(&ev_st);
                    match &ev.data {
                        UiEventData::PointerDown(_) => {
                            st.clicks += 1;
                            st.dragging = true;
                        }
                        UiEventData::PointerMove(ptr) if st.dragging => {
                            st.node_pos = (
                                f64::from(ptr.page_x()).clamp(0.0, 40.0),
                                f64::from(ptr.page_y()).clamp(0.0, 28.0),
                            );
                        }
                        UiEventData::PointerUp(_) => {
                            st.dragging = false;
                        }
                        UiEventData::KeyDown(k) if k.key == Key::Named(NamedKey::Enter) => {
                            st.key_activations += 1;
                        }
                        _ => {}
                    }
                }),
        );
        *lock_unpoison(&slot) = Some(widget.state_handle());
        CustomWidgetAttr::new(widget)
    });

    rsx! {
        div { id: "live-int-root", style: "position: fixed; left: 0; top: 0; width: 320px; height: 240px;",
            object {
                id: "live-vp",
                tabindex: "0",
                role: "group",
                aria_label: "Live tracked WGPU viewport",
                style: "position: absolute; left: 10px; top: 10px; display: block; width: 80px; height: 60px;",
                "data": attr,
            }
        }
    }
}

#[test]
#[ignore = "spawned by wgpu_interaction_live_headless_wgpu_tracked_smoke"]
fn child_live_wgpu_interaction_smoke() {
    let adapters = enumerate_headless_adapters(BackendMask::PRIMARY, DEFAULT_DEVICE_TIMEOUT)
        .expect("adapter enumeration succeeds");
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

    let ctx = Arc::new(
        HeadlessWgpuContext::select(HeadlessWgpuOptions::default())
            .expect("available adapter initializes"),
    );
    let summary = ctx.summary();

    for incremental in [false, true] {
        let at = format!("live incremental={incremental}");
        let slot: StateSlot = Arc::new(Mutex::new(None));
        let state = Arc::new(Mutex::new(LiveInteractionState {
            node_pos: (8.0, 8.0),
            ..Default::default()
        }));
        let ctx_b = Arc::clone(&ctx);
        let slot_b = Arc::clone(&slot);
        let st_b = Arc::clone(&state);

        let mut session = Session::start("live-int", move || {
            stand::boot_alone(
                live_wgpu_interaction_page,
                move || LiveInteractionProps {
                    ctx: Arc::clone(&ctx_b),
                    slot: Arc::clone(&slot_b),
                    state: Arc::clone(&st_b),
                },
                stand::options(incremental),
            )
        })
        .expect("live session starts");
        let handle = lock_unpoison(&slot).clone().expect("handle");

        // Pre-shot read-only canvas metadata.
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
                80,
                60,
                0,
                RenderPassStats::new(1, 1),
                true,
            ),
            "{at}: live pre-shot metadata exact"
        );

        // Virtual-node click, drag, and keyboard activation on live tracked WGPU widget.
        let clicked = act(&mut session, &click("live-vp///handle")).expect("live click");
        assert!(clicked.settled);
        assert_three_way_focus(&session, "live-vp", &format!("{at} post-click"));
        assert_eq!(lock_unpoison(&state).clicks, 1);

        let dragged =
            act(&mut session, &drag_by_steps("live-vp///handle", 14, 10, 3)).expect("live drag");
        assert!(dragged.settled);
        assert!(
            dragged
                .diff
                .changed
                .iter()
                .any(|c| c.id == "live-vp///handle" && c.differs.contains(&Reading::Bounds)),
            "{at}: live drag updates virtual node bounds"
        );

        let keyed = act(&mut session, &press("enter", false)).expect("live enter");
        assert!(keyed.settled);
        assert_eq!(lock_unpoison(&state).key_activations, 1);

        // Real offscreen WGPU screenshot increments frames to 1; post-shot canvas stays read-only.
        assert!(
            session.run(&screenshot()).is_ok(),
            "{at}: live screenshot ok"
        );
        assert_eq!(handle.get().painted_frames, 1);
        let after = session
            .run(&canvas("live-vp"))
            .expect("post-shot canvas ok");
        let Outcome::CanvasSummary {
            wgpu: Some(meta1), ..
        } = after
        else {
            panic!("{at}: expected post-shot wgpu metadata");
        };
        assert_eq!(
            (meta1.frames, meta1.passes, meta1.draws, meta1.non_blank),
            (1, 1, 1, true),
            "{at}: live post-shot metadata exact"
        );
        assert_eq!(
            handle.get().painted_frames,
            1,
            "{at}: post-shot canvas read-only"
        );
    }
}

#[test]
fn wgpu_interaction_live_headless_wgpu_tracked_smoke() {
    let out = Command::new(std::env::current_exe().expect("test exe"))
        .args([
            "--ignored",
            "--exact",
            "child_live_wgpu_interaction_smoke",
            "--nocapture",
        ])
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("RUST_LOG")
        .output()
        .expect("live wgpu interaction smoke runs");
    assert!(
        out.status.success(),
        "live smoke failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    assert!(
        out.stderr.is_empty(),
        "expected 0 stderr bytes, got {}",
        out.stderr.len()
    );
}
