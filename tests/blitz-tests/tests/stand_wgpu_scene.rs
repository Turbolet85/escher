//! Interactive DOM-plus-WGPU stand app (`seven_guis::stand::boot_wgpu_scene`) end-to-end suite in
//! both layout modes (`incremental = false | true`): keyed controls, zero boot visual-lint
//! findings, three clamped virtual nodes (`item-beacon`, `item-prism`, `item-gate`), all ten UI
//! graph `revision` writers, pointer click/drag/pan/zoom/wheel/palette updates, complete keyboard
//! controls and engine/snapshot/accessibility-tree focus agreement against `WGPU_SCENE_TAB_ORDER`,
//! live offscreen WGSL rendering metadata and deterministic pixel changes/reset (or honest
//! `Cause::RenderFailed` refusal on adapter-less hosts), Unix socket round-trip equality
//! (`SOCKET_DIR = "st-wgpu"`), and portable check recording + `handler_coverage` replay.

use accesskit::Role;
use blitz_dom::Document;
use blitz_test_harness::{
    BackendMask, DEFAULT_DEVICE_TIMEOUT, Key, Modifiers, OffscreenFormat,
    enumerate_headless_adapters, key_event,
};
use blitz_traits::events::{KeyState, UiEvent};
use escher_driver::{Cause, Outcome, Session};
#[cfg(unix)]
use escher_driver::{Check, handler_coverage};
use seven_guis::stand;

mod common;
mod session_common;
use common::WGPU_SCENE_TAB_ORDER;
use session_common::{
    act, canvas, click, drag_by, focused, graph, graphed, lint, linted, press, refused_unchanged,
    screenshot, screenshot_of, shot,
};
#[cfg(unix)]
use session_common::{actions, snapshot};

const VIEWPORT: &str = "ws-viewport";

const ITEM_IDS: [&str; 3] = [
    "ws-viewport///item-beacon",
    "ws-viewport///item-prism",
    "ws-viewport///item-gate",
];

const EXPECTED_VIRTUAL: [(&str, &str, Option<bool>); 3] = [
    ("ws-viewport///item-beacon", "Beacon shape", Some(true)),
    ("ws-viewport///item-prism", "Prism shape", Some(false)),
    ("ws-viewport///item-gate", "Gate shape", Some(false)),
];

const EXPECTED_WRITERS: [(&str, &str); 10] = [
    ("ws-select-next", "click"),
    ("ws-toggle-mode", "click"),
    ("ws-zoom-in", "click"),
    ("ws-zoom-out", "click"),
    ("ws-reset", "click"),
    ("ws-viewport", "pointerdown"),
    ("ws-viewport", "pointermove"),
    ("ws-viewport", "pointerup"),
    ("ws-viewport", "wheel"),
    ("ws-viewport", "keydown"),
];

const BOOT_STATUS: &str = "items=3 selected=item-beacon mode=day pan=(0,0) zoom=1.00";

fn hold_wgpu_scene(incremental: bool) -> Session {
    Session::start("wgpu-scene", move || {
        stand::boot_wgpu_scene(stand::options(incremental))
    })
    .expect("wgpu-scene is a label")
}

fn snap_bounds(session: &Session, id: &str) -> (f64, f64, f64, f64) {
    let snap = session.harness().doc.snapshot();
    let node = snap.get(id).expect("expected node in snapshot");
    (
        node.bounds.x,
        node.bounds.y,
        node.bounds.width,
        node.bounds.height,
    )
}

fn close(actual: f64, expected: f64) -> bool {
    (actual - expected).abs() < 0.75
}

fn focus_reads(session: &Session) -> (Vec<String>, Vec<String>, Option<String>) {
    let (in_snapshot, in_tree) = focused(session);
    let harness = session.harness();
    let engine = harness
        .focused()
        .and_then(|node| harness.doc.element_id(node));
    (in_snapshot, in_tree, engine)
}

fn send_char_key(session: &mut Session, ch: &str) {
    let h = session.harness_mut();
    let down = UiEvent::untimed(blitz_traits::events::UiEventData::KeyDown(key_event(
        Key::Character(ch.to_string()),
        KeyState::Pressed,
        Modifiers::empty(),
    )));
    h.doc.handle_ui_event(down);
    h.pump();
    let up = UiEvent::untimed(blitz_traits::events::UiEventData::KeyUp(key_event(
        Key::Character(ch.to_string()),
        KeyState::Released,
        Modifiers::empty(),
    )));
    h.doc.handle_ui_event(up);
    assert!(h.settle().is_ok(), "character key press settles");
}

#[test]
fn wgpu_scene_boots_keyed_lint_clean_with_three_virtual_nodes_and_graph_writers() {
    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let opts = stand::options(incremental);
        assert!(
            opts.width == 800
                && opts.height == 600
                && opts.scale == 1.0
                && opts.net_provider.is_none()
                && opts.font_ctx.is_some(),
            "{mode}: pinned offline 800x600 Light viewport with bundled font"
        );

        let mut session = hold_wgpu_scene(incremental);
        assert!(
            session.harness().doc.unkeyed_actionable().is_empty(),
            "{mode}: zero unkeyed actionable elements"
        );
        let findings = linted(&mut session, &lint()).expect("lint succeeds");
        assert!(
            findings.is_empty(),
            "{mode}: zero boot visual-lint findings (got {})",
            findings.len()
        );
        assert_eq!(
            session.harness().text_content("#ws-status"),
            BOOT_STATUS,
            "{mode}: initial #ws-status matches deterministic boot text"
        );

        let tree = session.harness().doc.accessibility_tree();
        let tree_nodes = common::by_id(&tree);
        let snap = session.harness().doc.snapshot();
        let (_, vp_tree) = common::tree_node(&tree, VIEWPORT);
        let vp_snap = common::node(&snap, VIEWPORT);
        assert!(
            vp_tree.role() == Role::Group
                && common::name(&tree_nodes, vp_tree) == "WGPU scene viewport"
                && vp_snap.role == Role::Group
                && vp_snap.name == "WGPU scene viewport",
            "{mode}: #ws-viewport carries Role::Group and accessible name"
        );

        let virtual_children: Vec<_> = vp_tree
            .children()
            .iter()
            .filter_map(|child_id| tree_nodes.get(child_id).copied())
            .filter(|n| n.author_id().is_some_and(|id| id.contains("///")))
            .collect();
        assert_eq!(
            virtual_children.len(),
            EXPECTED_VIRTUAL.len(),
            "{mode}: viewport declares all 3 virtual children"
        );
        for (row, (child, (expected_id, expected_name, expected_selected))) in
            virtual_children.iter().zip(EXPECTED_VIRTUAL).enumerate()
        {
            assert!(
                child.author_id() == Some(expected_id)
                    && child.role() == Role::Button
                    && child.label() == Some(expected_name)
                    && child.is_selected() == expected_selected,
                "{mode}: virtual child {row} matches tree contract"
            );
            let vsnap = common::node(&snap, expected_id);
            assert!(
                vsnap.role == Role::Button
                    && vsnap.name == expected_name
                    && vsnap.state.selected == expected_selected,
                "{mode}: virtual child {row} matches snapshot contract"
            );
        }

        let ui_graph = graphed(&mut session, &graph()).expect("graph succeeds");
        let rev_state = ui_graph
            .states
            .iter()
            .find(|s| s.name == "revision")
            .expect("revision state registered");
        assert_eq!(
            rev_state.declared.len(),
            EXPECTED_WRITERS.len(),
            "{mode}: revision registers all 10 declared writers"
        );
        for (writer_id, writer_event) in EXPECTED_WRITERS {
            assert!(
                rev_state
                    .declared
                    .iter()
                    .any(|w| w.id == writer_id && w.event == writer_event),
                "{mode}: missing declared writer {writer_id}/{writer_event}"
            );
        }
    }
}

#[test]
fn wgpu_scene_pointer_click_drag_pan_zoom_wheel_and_palette_update_state() {
    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let mut session = hold_wgpu_scene(incremental);

        let beacon0 = snap_bounds(&session, ITEM_IDS[0]);
        let prism0 = snap_bounds(&session, ITEM_IDS[1]);
        let gate0 = snap_bounds(&session, ITEM_IDS[2]);

        // 1. Click virtual nodes to switch selection.
        assert!(
            act(&mut session, &click(ITEM_IDS[1])).is_some_and(|a| a.settled),
            "{mode}: click item-prism settles"
        );
        assert!(
            session
                .harness()
                .text_content("#ws-status")
                .contains("selected=item-prism"),
            "{mode}: clicking item-prism selects it"
        );
        assert!(
            act(&mut session, &click(ITEM_IDS[2])).is_some_and(|a| a.settled),
            "{mode}: click item-gate settles"
        );
        assert!(
            session
                .harness()
                .text_content("#ws-status")
                .contains("selected=item-gate"),
            "{mode}: clicking item-gate selects it"
        );

        // 2. Drag virtual node item-beacon by (+24, +36).
        let moved = act(&mut session, &drag_by(ITEM_IDS[0], 24, 36)).expect("item drag runs");
        assert!(moved.settled, "{mode}: item drag settles");
        let beacon1 = snap_bounds(&session, ITEM_IDS[0]);
        assert!(
            close(beacon1.0, beacon0.0 + 24.0) && close(beacon1.1, beacon0.1 + 36.0),
            "{mode}: dragged item-beacon shifts by drag delta"
        );
        assert!(
            close(snap_bounds(&session, ITEM_IDS[1]).0, prism0.0)
                && close(snap_bounds(&session, ITEM_IDS[2]).0, gate0.0),
            "{mode}: other shapes remain stationary during item drag"
        );

        // 3. Drag unobstructed viewport background to pan all 3 virtual nodes by (+30, +20).
        let before_pan: Vec<_> = ITEM_IDS
            .iter()
            .map(|id| snap_bounds(&session, id))
            .collect();
        let panned = act(&mut session, &drag_by(VIEWPORT, 30, 20)).expect("pan drag runs");
        assert!(panned.settled, "{mode}: background pan settles");
        for (idx, id) in ITEM_IDS.iter().enumerate() {
            let after = snap_bounds(&session, id);
            assert!(
                close(after.0, before_pan[idx].0 + 30.0)
                    && close(after.1, before_pan[idx].1 + 20.0),
                "{mode}: item {idx} shifts by pan delta"
            );
        }
        assert!(
            session
                .harness()
                .text_content("#ws-status")
                .contains("pan=(30,20)"),
            "{mode}: status reflects pan=(30,20)"
        );

        // 4. Toolbar zoom-in, zoom-out, palette toggle, and reset.
        assert!(
            act(&mut session, &click("ws-zoom-in")).is_some_and(|a| a.settled),
            "{mode}: zoom-in settles"
        );
        assert!(
            session
                .harness()
                .text_content("#ws-status")
                .contains("zoom=1.25"),
            "{mode}: status reflects zoom=1.25"
        );
        for (idx, id) in ITEM_IDS.iter().enumerate() {
            let (_, _, w, h) = snap_bounds(&session, id);
            assert!(
                close(w, 100.0 * 1.25) && close(h, 56.0 * 1.25),
                "{mode}: item {idx} scales to 1.25x"
            );
        }
        assert!(
            act(&mut session, &click("ws-zoom-out")).is_some_and(|a| a.settled),
            "{mode}: zoom-out settles"
        );
        assert!(
            session
                .harness()
                .text_content("#ws-status")
                .contains("zoom=1.00"),
            "{mode}: status returns to zoom=1.00"
        );
        assert!(
            act(&mut session, &click("ws-toggle-mode")).is_some_and(|a| a.settled),
            "{mode}: toggle-mode settles"
        );
        assert!(
            session
                .harness()
                .text_content("#ws-status")
                .contains("mode=dusk"),
            "{mode}: status reflects mode=dusk"
        );
        assert!(
            act(&mut session, &click("ws-reset")).is_some_and(|a| a.settled),
            "{mode}: reset settles"
        );
        assert_eq!(
            session.harness().text_content("#ws-status"),
            BOOT_STATUS,
            "{mode}: reset restores boot status"
        );
        let beacon_reset = snap_bounds(&session, ITEM_IDS[0]);
        assert!(
            close(beacon_reset.0, beacon0.0) && close(beacon_reset.1, beacon0.1),
            "{mode}: reset restores boot item bounds"
        );

        // 5. In-process wheel zoom around viewport centre (`Harness::wheel_at`).
        let (vx, vy, vw, vh) = snap_bounds(&session, VIEWPORT);
        let mid_x = (vx + vw / 2.0) as f32;
        let mid_y = (vy + vh / 2.0) as f32;
        session.harness_mut().wheel_at(mid_x, mid_y, 0.0, -120.0);
        assert!(
            session.harness_mut().settle().is_ok(),
            "{mode}: wheel zoom in settles"
        );
        assert!(
            session
                .harness()
                .text_content("#ws-status")
                .contains("zoom=1.25"),
            "{mode}: wheel up zooms to 1.25"
        );
        let (_, _, w_zoomed, h_zoomed) = snap_bounds(&session, ITEM_IDS[0]);
        assert!(
            close(w_zoomed, 100.0 * 1.25) && close(h_zoomed, 56.0 * 1.25),
            "{mode}: wheel zoom updates virtual-node bounds"
        );
        session.harness_mut().wheel_at(mid_x, mid_y, 0.0, 120.0);
        assert!(
            session.harness_mut().settle().is_ok(),
            "{mode}: wheel zoom out settles"
        );
        assert!(
            session
                .harness()
                .text_content("#ws-status")
                .contains("zoom=1.00"),
            "{mode}: wheel down restores zoom=1.00"
        );
        assert!(
            linted(&mut session, &lint()).is_some_and(|f| f.is_empty()),
            "{mode}: lint stays clean after interactions"
        );
    }
}

#[test]
fn wgpu_scene_keyboard_controls_and_tab_focus_agreement() {
    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let mut session = hold_wgpu_scene(incremental);

        // Forward Tab walk over WGPU_SCENE_TAB_ORDER.
        for (step, expected_id) in WGPU_SCENE_TAB_ORDER.iter().enumerate() {
            assert!(
                act(&mut session, &press("tab", false)).is_some_and(|a| a.settled),
                "{mode}: forward tab step {step} settles"
            );
            let (in_snap, in_tree, engine) = focus_reads(&session);
            assert!(
                in_snap == [*expected_id]
                    && in_tree == [*expected_id]
                    && engine.as_deref() == Some(*expected_id),
                "{mode}: forward focus step {step} agrees across engine, snapshot, and tree"
            );
            assert!(
                in_tree.iter().all(|id| !id.contains("///")),
                "{mode}: forward step {step} never puts tree focus on a virtual node"
            );
        }

        // Tab passes through #ws-viewport to #back-btn without trapping; reverse Shift+Tab walk.
        assert!(
            act(&mut session, &press("tab", false)).is_some_and(|a| a.settled),
            "{mode}: tab exits #ws-viewport"
        );
        assert_eq!(
            focus_reads(&session).2.as_deref(),
            Some("back-btn"),
            "{mode}: tab wraps to back-btn"
        );
        for (step, expected_id) in WGPU_SCENE_TAB_ORDER.iter().rev().enumerate() {
            assert!(
                act(&mut session, &press("tab", true)).is_some_and(|a| a.settled),
                "{mode}: reverse shift+tab step {step} settles"
            );
            let (in_snap, in_tree, engine) = focus_reads(&session);
            assert!(
                in_snap == [*expected_id]
                    && in_tree == [*expected_id]
                    && engine.as_deref() == Some(*expected_id),
                "{mode}: reverse focus step {step} agrees across engine, snapshot, and tree"
            );
        }

        // Return focus to #ws-viewport via Shift+Tab.
        assert!(
            act(&mut session, &press("tab", true)).is_some_and(|a| a.settled),
            "{mode}: shift+tab lands on #ws-viewport"
        );
        assert_eq!(
            focus_reads(&session).2.as_deref(),
            Some(VIEWPORT),
            "{mode}: #ws-viewport holds focus"
        );

        // Arrow keys nudge selected item; Shift+Arrow pans camera.
        let beacon0 = snap_bounds(&session, ITEM_IDS[0]);
        assert!(
            act(&mut session, &press("arrow-right", false)).is_some_and(|a| a.settled)
                && act(&mut session, &press("arrow-down", false)).is_some_and(|a| a.settled),
            "{mode}: arrow nudge settles"
        );
        let beacon1 = snap_bounds(&session, ITEM_IDS[0]);
        assert!(
            close(beacon1.0, beacon0.0 + 20.0) && close(beacon1.1, beacon0.1 + 20.0),
            "{mode}: arrows nudge selected item by (+20, +20)"
        );
        assert!(
            act(&mut session, &press("arrow-right", true)).is_some_and(|a| a.settled)
                && act(&mut session, &press("arrow-down", true)).is_some_and(|a| a.settled),
            "{mode}: shift+arrow pan settles"
        );
        assert!(
            session
                .harness()
                .text_content("#ws-status")
                .contains("pan=(20,20)"),
            "{mode}: shift+arrow pans camera to (20,20)"
        );

        // End/Home cycle selection; Enter/Space toggle palette.
        assert!(
            act(&mut session, &press("end", false)).is_some_and(|a| a.settled),
            "{mode}: end cycles selection forward"
        );
        assert!(
            session
                .harness()
                .text_content("#ws-status")
                .contains("selected=item-prism"),
            "{mode}: end selects item-prism"
        );
        assert!(
            act(&mut session, &press("home", false)).is_some_and(|a| a.settled),
            "{mode}: home cycles selection backward"
        );
        assert!(
            session
                .harness()
                .text_content("#ws-status")
                .contains("selected=item-beacon"),
            "{mode}: home selects item-beacon"
        );
        assert!(
            act(&mut session, &press("enter", false)).is_some_and(|a| a.settled),
            "{mode}: enter toggles palette to dusk"
        );
        assert!(
            session
                .harness()
                .text_content("#ws-status")
                .contains("mode=dusk"),
            "{mode}: enter activates dusk palette"
        );
        assert!(
            act(&mut session, &press("space", false)).is_some_and(|a| a.settled),
            "{mode}: space toggles palette back to day"
        );
        assert!(
            session
                .harness()
                .text_content("#ws-status")
                .contains("mode=day"),
            "{mode}: space restores day palette"
        );

        // Character keys `=`, `-`, `0` zoom in, zoom out, and reset view.
        send_char_key(&mut session, "=");
        assert!(
            session
                .harness()
                .text_content("#ws-status")
                .contains("zoom=1.25"),
            "{mode}: '=' zooms in to 1.25"
        );
        send_char_key(&mut session, "-");
        assert!(
            session
                .harness()
                .text_content("#ws-status")
                .contains("zoom=1.00"),
            "{mode}: '-' zooms out to 1.00"
        );
        send_char_key(&mut session, "0");
        assert_eq!(
            session.harness().text_content("#ws-status"),
            BOOT_STATUS,
            "{mode}: '0' resets view and state"
        );
        assert!(
            act(&mut session, &press("escape", false)).is_some_and(|a| a.settled),
            "{mode}: escape settles cleanly"
        );
    }
}

#[test]
fn wgpu_scene_controls_and_virtual_nodes_carry_names_and_roles() {
    const BUTTON_IDS: [&str; 6] = [
        "back-btn",
        "ws-select-next",
        "ws-toggle-mode",
        "ws-zoom-in",
        "ws-zoom-out",
        "ws-reset",
    ];

    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let mut session = hold_wgpu_scene(incremental);

        {
            let tree = session.harness().doc.accessibility_tree();
            let dyn_doc: &dyn Document = &session.harness().doc;
            let dyn_tree = dyn_doc.accessibility_tree();
            let nodes = common::by_id(&tree);
            let dyn_nodes = common::by_id(&dyn_tree);
            assert!(
                dyn_tree.focus == tree.focus
                    && dyn_tree.tree == tree.tree
                    && dyn_tree.nodes.len() == tree.nodes.len()
                    && dyn_nodes == nodes,
                "{mode}: &dyn Document::accessibility_tree matches concrete tree node-for-node"
            );

            let root_id = tree.tree.as_ref().map(|t| t.root);
            for (node_id, tree_node) in &tree.nodes {
                if matches!(
                    tree_node.role(),
                    Role::TextRun | Role::Document | Role::Window
                ) || Some(*node_id) == root_id
                {
                    assert!(
                        tree_node.author_id().is_none(),
                        "{mode}: non-element or root node carries no author_id"
                    );
                }
            }

            let snap = session.harness().doc.snapshot();
            let (_, vp_tree) = common::tree_node(&tree, VIEWPORT);
            let vp_snap = common::node(&snap, VIEWPORT);
            assert!(
                vp_tree.role() == Role::Group
                    && common::name(&nodes, vp_tree) == "WGPU scene viewport"
                    && vp_tree.active_descendant().is_none()
                    && vp_snap.role == Role::Group
                    && vp_snap.name == "WGPU scene viewport",
                "{mode}: viewport carries Role::Group, name, and no active_descendant in tree and snapshot"
            );

            for (row, id) in BUTTON_IDS.into_iter().enumerate() {
                let (_, btn_tree) = common::tree_node(&tree, id);
                let tree_name = common::name(&nodes, btn_tree);
                let btn_snap = common::node(&snap, id);
                assert!(
                    btn_tree.role() == Role::Button
                        && btn_snap.role == Role::Button
                        && !tree_name.is_empty()
                        && tree_name == btn_snap.name,
                    "{mode}: button {row} carries Role::Button and matching non-empty name"
                );
            }

            let virtual_children: Vec<_> = vp_tree
                .children()
                .iter()
                .filter_map(|child_id| nodes.get(child_id).copied())
                .filter(|n| n.author_id().is_some_and(|id| id.contains("///")))
                .collect();
            assert_eq!(
                virtual_children.len(),
                EXPECTED_VIRTUAL.len(),
                "{mode}: viewport declares all 3 virtual children in the accessibility tree"
            );
            for (row, (child, (expected_id, expected_name, expected_selected))) in
                virtual_children.iter().zip(EXPECTED_VIRTUAL).enumerate()
            {
                assert!(
                    child.author_id() == Some(expected_id)
                        && child.role() == Role::Button
                        && child.label() == Some(expected_name)
                        && child.is_selected() == expected_selected,
                    "{mode}: virtual child {row} matches id, role, label, and selected in tree"
                );
                let vsnap = common::node(&snap, expected_id);
                assert!(
                    vsnap.role == Role::Button
                        && vsnap.name == expected_name
                        && vsnap.state.selected == expected_selected,
                    "{mode}: virtual child {row} matches role, name, and selected in snapshot"
                );
            }
        }

        for _ in 0..WGPU_SCENE_TAB_ORDER.len() {
            assert!(
                act(&mut session, &press("tab", false)).is_some_and(|a| a.settled),
                "{mode}: tab to viewport settles"
            );
        }

        assert!(
            act(&mut session, &press("end", false)).is_some_and(|a| a.settled),
            "{mode}: end key advances selection"
        );
        {
            let tree = session.harness().doc.accessibility_tree();
            let snap = session.harness().doc.snapshot();
            let (_, vp_tree) = common::tree_node(&tree, VIEWPORT);
            let (_, beacon_tree) = common::tree_node(&tree, ITEM_IDS[0]);
            let (_, prism_tree) = common::tree_node(&tree, ITEM_IDS[1]);
            let (in_snap, in_tree, engine) = focus_reads(&session);
            assert!(
                beacon_tree.is_selected() == Some(false)
                    && prism_tree.is_selected() == Some(true)
                    && common::node(&snap, ITEM_IDS[0]).state.selected == Some(false)
                    && common::node(&snap, ITEM_IDS[1]).state.selected == Some(true),
                "{mode}: keyboard End updates selected in both tree and snapshot"
            );
            assert!(
                in_snap == [VIEWPORT]
                    && in_tree == [VIEWPORT]
                    && engine.as_deref() == Some(VIEWPORT)
                    && vp_tree.active_descendant().is_none(),
                "{mode}: keyboard End keeps 3-way focus on viewport with no active_descendant"
            );
        }

        assert!(
            act(&mut session, &press("home", false)).is_some_and(|a| a.settled),
            "{mode}: home key moves selection back"
        );
        {
            let tree = session.harness().doc.accessibility_tree();
            let snap = session.harness().doc.snapshot();
            let (_, vp_tree) = common::tree_node(&tree, VIEWPORT);
            let (_, beacon_tree) = common::tree_node(&tree, ITEM_IDS[0]);
            let (_, prism_tree) = common::tree_node(&tree, ITEM_IDS[1]);
            let (in_snap, in_tree, engine) = focus_reads(&session);
            assert!(
                beacon_tree.is_selected() == Some(true)
                    && prism_tree.is_selected() == Some(false)
                    && common::node(&snap, ITEM_IDS[0]).state.selected == Some(true)
                    && common::node(&snap, ITEM_IDS[1]).state.selected == Some(false),
                "{mode}: keyboard Home restores selected in both tree and snapshot"
            );
            assert!(
                in_snap == [VIEWPORT]
                    && in_tree == [VIEWPORT]
                    && engine.as_deref() == Some(VIEWPORT)
                    && vp_tree.active_descendant().is_none(),
                "{mode}: keyboard Home keeps 3-way focus on viewport with no active_descendant"
            );
        }
    }
}

#[test]
fn wgpu_scene_live_wgpu_render_metadata_pixels_or_honest_no_adapter_refusal() {
    let adapters = enumerate_headless_adapters(BackendMask::PRIMARY, DEFAULT_DEVICE_TIMEOUT)
        .expect("adapter enumeration succeeds");

    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let mut session = hold_wgpu_scene(incremental);

        if adapters.is_empty() {
            for (label, call) in [
                ("canvas", canvas(VIEWPORT)),
                ("screenshot", screenshot()),
                ("screenshot_of", screenshot_of(VIEWPORT)),
            ] {
                let (cause, unchanged) = refused_unchanged(&mut session, &call);
                assert_eq!(
                    cause,
                    Some(Cause::RenderFailed),
                    "{mode}: adapter-less {label} refuses honestly as RenderFailed"
                );
                assert!(
                    unchanged,
                    "{mode}: adapter-less {label} leaves snapshot and focus unchanged"
                );
            }
            continue;
        }

        // Live adapter branch: read-only canvas inspection + real WGSL pixels.
        let snap_before = session.harness().doc.snapshot();
        let focus_before = focused(&session);
        let reading0 = session.canvas(VIEWPORT).expect("live canvas read succeeds");
        let meta0 = reading0
            .wgpu
            .expect("live canvas carries WgpuViewportMetadata");
        assert_eq!(meta0.format, OffscreenFormat::Rgba8Unorm, "{mode}: format");
        assert_eq!(meta0.width, 696, "{mode}: content width == 696");
        assert_eq!(meta0.height, 396, "{mode}: content height == 396");
        assert_eq!(meta0.frames, 0, "{mode}: frames == 0 before screenshot");
        assert_eq!(meta0.passes, 1, "{mode}: 1 tracked render pass");
        assert_eq!(meta0.draws, 6, "{mode}: 6 tracked draw calls");
        assert!(meta0.non_blank, "{mode}: rendered WGSL frame is non-blank");

        let reading1 = session
            .canvas(VIEWPORT)
            .expect("second canvas read succeeds");
        assert_eq!(
            reading1.wgpu,
            Some(meta0),
            "{mode}: repeated canvas read is strictly read-only"
        );
        assert!(
            session.harness().doc.snapshot() == snap_before && focused(&session) == focus_before,
            "{mode}: canvas read mutates neither snapshot nor focus"
        );

        let full_shot = shot(&mut session, &screenshot()).expect("full screenshot succeeds");
        assert_eq!(
            (full_shot.width, full_shot.height),
            (800, 600),
            "{mode}: full viewport screenshot is 800x600"
        );
        let after_full = session
            .canvas(VIEWPORT)
            .expect("canvas after full shot")
            .wgpu
            .expect("wgpu meta");
        assert_eq!(after_full.frames, 1, "{mode}: full shot increments frames");

        let vp_boot =
            shot(&mut session, &screenshot_of(VIEWPORT)).expect("viewport screenshot succeeds");
        assert_eq!(
            (vp_boot.width, vp_boot.height),
            (700, 400),
            "{mode}: viewport element screenshot matches 700x400 border box"
        );
        let after_vp = session
            .canvas(VIEWPORT)
            .expect("canvas after viewport shot")
            .wgpu
            .expect("wgpu meta");
        assert_eq!(
            after_vp.frames, 2,
            "{mode}: viewport shot increments frames to 2"
        );

        // Mutate scene state (select + drag + zoom + palette) and prove real WGSL pixels change.
        assert!(
            act(&mut session, &click("ws-select-next")).is_some_and(|a| a.settled)
                && act(&mut session, &drag_by(ITEM_IDS[0], 32, 24)).is_some_and(|a| a.settled)
                && act(&mut session, &click("ws-zoom-in")).is_some_and(|a| a.settled)
                && act(&mut session, &click("ws-toggle-mode")).is_some_and(|a| a.settled),
            "{mode}: interactive mutations settle"
        );
        let vp_mutated =
            shot(&mut session, &screenshot_of(VIEWPORT)).expect("mutated screenshot succeeds");
        assert_ne!(
            vp_mutated.png, vp_boot.png,
            "{mode}: interactive mutations change real WGSL viewport pixels"
        );

        // Reset restores deterministic boot pixels.
        assert!(
            act(&mut session, &click("ws-reset")).is_some_and(|a| a.settled),
            "{mode}: reset settles"
        );
        let vp_reset =
            shot(&mut session, &screenshot_of(VIEWPORT)).expect("reset screenshot succeeds");
        assert_eq!(
            vp_reset.png, vp_boot.png,
            "{mode}: reset restores deterministic boot WGSL pixels"
        );
        let Outcome::CanvasSummary {
            wgpu: Some(meta_final),
            ..
        } = session
            .run(&canvas(VIEWPORT))
            .expect("final canvas summary")
        else {
            panic!("{mode}: final canvas summary carries wgpu metadata");
        };
        assert!(
            meta_final.passes == 1 && meta_final.draws == 6 && meta_final.non_blank,
            "{mode}: final tracked WGSL stats stay consistent"
        );
    }
}

#[cfg(unix)]
const SOCKET_DIR: &str = "st-wgpu";

#[cfg(unix)]
#[test]
#[ignore = "spawned as a socket host by wgpu_scene_unix_socket_round_trip"]
fn wgpu_scene_socket_host() {
    let session = hold_wgpu_scene(true);
    escher_driver::serve(
        &session_common::state_dir(SOCKET_DIR),
        session,
        std::time::Duration::from_secs(60),
    )
    .expect("wgpu-scene socket host serves until stopped");
}

#[cfg(unix)]
#[test]
fn wgpu_scene_unix_socket_round_trip() {
    let dir = session_common::state_dir(SOCKET_DIR);
    session_common::clear(&dir);
    let started = escher_driver::start(
        &dir,
        session_common::host_command("wgpu_scene_socket_host"),
        session_common::READY,
    )
    .expect("wgpu-scene socket host starts");
    let mut host = session_common::Host::new(started.child);

    let mut direct = hold_wgpu_scene(true);
    let calls = [
        snapshot(),
        lint(),
        actions(),
        click(ITEM_IDS[1]),
        drag_by(ITEM_IDS[0], 24, 36),
        drag_by(VIEWPORT, 30, 20),
        click("ws-zoom-in"),
        click("ws-toggle-mode"),
        press("tab", false),
        snapshot(),
    ];

    for (idx, call) in calls.iter().enumerate() {
        let expected = direct.run(call).expect("direct call accepted").to_json();
        let got = escher_driver::call(&dir, call).expect("socket call transport");
        assert!(
            got.accepted && got.json == expected,
            "incremental=true: socket call {idx} matches in-process session"
        );
    }

    assert!(
        escher_driver::stop(&dir).is_ok(),
        "wgpu-scene socket host stops"
    );
    assert_eq!(
        host.exit_code(),
        Some(0),
        "wgpu-scene socket host exits 0 after stop"
    );
    assert!(!dir.exists(), "stop removes socket state directory");
}

#[cfg(unix)]
#[test]
fn wgpu_scene_recording_and_handler_coverage_replay() {
    let kept = session_common::state_dir("st-wgpu-rec");
    let _ = std::fs::remove_dir_all(&kept);

    {
        let mut session = hold_wgpu_scene(true)
            .recording_into(&kept)
            .expect("recording session starts");
        let calls = [
            snapshot(),
            click(ITEM_IDS[1]),
            drag_by(ITEM_IDS[0], 20, 16),
            drag_by(VIEWPORT, 16, 12),
            click("ws-select-next"),
            click("ws-toggle-mode"),
            click("ws-zoom-in"),
            click("ws-zoom-out"),
            click("ws-reset"),
            press("tab", false),
            press("end", false),
            press("enter", false),
            snapshot(),
        ];
        for (idx, call) in calls.iter().enumerate() {
            assert!(session.run(call).is_ok(), "recorded call {idx} accepted");
        }
    }

    let check_path = kept.join("check-1.json");
    assert_eq!(
        session_common::mode(&kept),
        0o700,
        "recording dir has 0700 permissions"
    );
    assert_eq!(
        session_common::mode(&check_path),
        0o600,
        "recorded check has 0600 permissions"
    );

    let bytes = std::fs::read(&check_path).expect("read recorded check");
    let check = Check::from_bytes(&bytes).expect("recorded check parses");
    let mut replay_session = hold_wgpu_scene(true);
    let replay = check.replay(&mut replay_session);
    assert!(replay.holds(), "portable wgpu-scene check replay holds");

    let coverage = handler_coverage(&[check], || {
        Session::start("wgpu-scene", || {
            stand::boot_wgpu_scene(stand::options(true))
        })
    })
    .expect("handler coverage succeeds");
    assert_eq!(coverage.checks, 1, "one check evaluated");
    assert_eq!(coverage.held, 1, "check held during handler coverage");
    for exercised in [
        ("ws-select-next", "click"),
        ("ws-toggle-mode", "click"),
        ("ws-zoom-in", "click"),
        ("ws-zoom-out", "click"),
        ("ws-reset", "click"),
        ("ws-viewport", "pointerdown"),
        ("ws-viewport", "pointermove"),
        ("ws-viewport", "pointerup"),
        ("ws-viewport", "keydown"),
    ] {
        assert!(
            coverage
                .unexercised
                .iter()
                .all(|h| !(h.id == exercised.0 && h.event == exercised.1)),
            "exercised handler {}/{} was reached",
            exercised.0,
            exercised.1
        );
    }

    let _ = std::fs::remove_dir_all(&kept);
}
