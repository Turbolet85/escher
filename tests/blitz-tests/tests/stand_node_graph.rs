//! Node-graph stand app (`seven_guis::stand::boot_node_graph`) proving `matrix#v040-14` in both
//! layout modes (`incremental = false | true`): four keyed nodes with typed input/output ports and
//! curved cubic Bezier wires inside `#ng-canvas`, dragging a node, pulling a wire port-to-port,
//! panning the surface, and zooming (toolbar clicks and in-process `Harness::wheel_at`) each read
//! back in both `snapshot` and `Session::canvas` (`canvas --full`), complete `KEY_NAMES` keyboard
//! path with explicit focus order and focus agreement across engine/snapshot/accessibility tree,
//! F6 B virtual-node visual lint (`off-screen`, `clipped`, `zero-size`, skipping `overlap` and
//! `<select>///thumb`), zero unkeyed actionable elements, zero visual lint findings, and Unix
//! socket round-trip equality (`SOCKET_DIR = "st-ng"`). Failure messages name layout mode and
//! case only.

use accesskit::Role;
use blitz_dom::Document;
use dioxus::prelude::*;
use dioxus_native_dom::CustomWidgetAttr;
use escher_driver::{CanvasCommand, Defect, PathStep, Reason, Session};
use seven_guis::stand;

mod common;
mod session_common;
use common::NODE_GRAPH_TAB_ORDER;
use session_common::{
    act, canvas_full, click, drag_by, drag_to, focused, graph, graphed, lint, linted,
    mcp_result_text, press, snapshot,
};

const CANVAS: &str = "ng-canvas";

const NODE_IDS: [&str; 4] = [
    "ng-canvas///node-src",
    "ng-canvas///node-filter",
    "ng-canvas///node-merge",
    "ng-canvas///node-out",
];

const PORT_IDS: [&str; 7] = [
    "ng-canvas///port-src-out",
    "ng-canvas///port-filter-in",
    "ng-canvas///port-filter-out",
    "ng-canvas///port-merge-in-a",
    "ng-canvas///port-merge-in-b",
    "ng-canvas///port-merge-out",
    "ng-canvas///port-out-in",
];

fn hold_node_graph(incremental: bool) -> Session {
    Session::start("node-graph", move || {
        stand::boot_node_graph(stand::options(incremental))
    })
    .expect("node-graph is a label")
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

#[track_caller]
fn full_canvas_text(session: &mut Session, at: &str) -> String {
    let Ok(outcome) = session.run(&canvas_full(CANVAS)) else {
        panic!("{at}: canvas --full is accepted");
    };
    let json = outcome.to_json();
    mcp_result_text(&json)
}

#[track_caller]
fn wire_cubic_count(session: &mut Session, at: &str) -> usize {
    let reading = session
        .canvas(CANVAS)
        .unwrap_or_else(|_| panic!("{at}: canvas reading succeeds"));
    reading
        .commands
        .iter()
        .filter(|cmd| match cmd {
            CanvasCommand::Stroke { shape, .. } => {
                shape.len() == 2
                    && matches!(shape[0], PathStep::Move(..))
                    && matches!(shape[1], PathStep::Cubic(..))
            }
            _ => false,
        })
        .count()
}

#[test]
fn node_graph_boots_keyed_lint_clean_with_four_nodes_ports_and_bezier_wires() {
    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let mut session = hold_node_graph(incremental);

        assert!(
            session.harness().doc.unkeyed_actionable().is_empty(),
            "{mode}: every actionable element carries an author id"
        );
        let findings = linted(&mut session, &lint()).expect("lint succeeds");
        assert!(
            findings.is_empty(),
            "{mode}: node graph boots with zero lint findings"
        );

        let snap = session.harness().doc.snapshot();
        for id in NODE_IDS {
            assert!(snap.get(id).is_some(), "{mode}: snapshot lists node");
        }
        for id in PORT_IDS {
            assert!(snap.get(id).is_some(), "{mode}: snapshot lists port");
        }
        assert!(
            session.harness().text_content("#ng-status")
                == "nodes=4 wires=3 selected=node-src pan=(0,0) zoom=1.00",
            "{mode}: initial status readout matches boot state"
        );

        assert!(
            wire_cubic_count(&mut session, &mode) == 3,
            "{mode}: boot canvas paints 3 cubic Bezier wires"
        );
        let full = full_canvas_text(&mut session, &mode);
        let text_wire_cubics = full
            .lines()
            .filter(|line| {
                line.trim_start().starts_with("stroke ")
                    && line.contains("shape=M")
                    && line.contains('C')
                    && !line.contains("Z ")
            })
            .count();
        assert!(
            text_wire_cubics == 3,
            "{mode}: canvas --full serializes 3 cubic Bezier C wire strokes"
        );
        for title in ["Source", "Filter", "Merge", "Output"] {
            assert!(
                !full.contains(title),
                "{mode}: canvas --full leaks no glyph text"
            );
        }

        let ui_graph = graphed(&mut session, &graph()).expect("graph succeeds");
        let rev_state = ui_graph
            .states
            .iter()
            .find(|s| s.name == "revision")
            .expect("revision state registered");
        assert!(
            rev_state.declared.len() == 10,
            "{mode}: revision state registers all 10 declared writers"
        );
    }
}

#[test]
fn node_graph_drag_node_wire_pan_and_zoom_read_in_snapshot_and_canvas() {
    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let mut session = hold_node_graph(incremental);

        let src_before = snap_bounds(&session, NODE_IDS[0]);
        let filter_before = snap_bounds(&session, NODE_IDS[1]);
        let merge_before = snap_bounds(&session, NODE_IDS[2]);
        let out_before = snap_bounds(&session, NODE_IDS[3]);
        let port_before = snap_bounds(&session, PORT_IDS[0]);
        let full_boot = full_canvas_text(&mut session, &mode);

        // 1. Drag a node: node-src by (+24, +50).
        let moved = act(&mut session, &drag_by(NODE_IDS[0], 24, 50)).expect("node drag runs");
        assert!(moved.settled, "{mode}: node drag settles");
        let src_after = snap_bounds(&session, NODE_IDS[0]);
        let port_after = snap_bounds(&session, PORT_IDS[0]);
        assert!(
            close(src_after.0, src_before.0 + 24.0)
                && close(src_after.1, src_before.1 + 50.0)
                && close(port_after.0, port_before.0 + 24.0)
                && close(port_after.1, port_before.1 + 50.0),
            "{mode}: dragged node and its port shift by drag delta in snapshot"
        );
        assert!(
            close(snap_bounds(&session, NODE_IDS[1]).0, filter_before.0)
                && close(snap_bounds(&session, NODE_IDS[2]).0, merge_before.0)
                && close(snap_bounds(&session, NODE_IDS[3]).0, out_before.0),
            "{mode}: other nodes stay stationary during node drag"
        );
        let full_after_drag = full_canvas_text(&mut session, &mode);
        assert!(
            full_after_drag != full_boot && wire_cubic_count(&mut session, &mode) == 3,
            "{mode}: node drag updates canvas draw commands"
        );
        assert!(
            linted(&mut session, &lint()).is_some_and(|f| f.is_empty()),
            "{mode}: lint stays clean after node drag"
        );

        // 2. Pull a wire port-to-port: port-src-out -> port-merge-in-b.
        let wired = act(&mut session, &drag_to(PORT_IDS[0], PORT_IDS[4])).expect("wire drag runs");
        assert!(wired.settled, "{mode}: wire pull settles");
        assert!(
            session
                .harness()
                .text_content("#ng-status")
                .contains("wires=4"),
            "{mode}: status updates to wires=4 after wire pull"
        );
        let full_after_wire = full_canvas_text(&mut session, &mode);
        assert!(
            full_after_wire != full_after_drag && wire_cubic_count(&mut session, &mode) == 4,
            "{mode}: wire pull adds fourth cubic Bezier wire to canvas"
        );
        assert!(
            linted(&mut session, &lint()).is_some_and(|f| f.is_empty()),
            "{mode}: lint stays clean after wire pull"
        );

        // 3. Pan the surface via unobstructed canvas centre drag (+30, +20).
        let before_pan: Vec<(f64, f64, f64, f64)> = NODE_IDS
            .iter()
            .map(|id| snap_bounds(&session, id))
            .collect();
        let panned = act(&mut session, &drag_by(CANVAS, 30, 20)).expect("pan drag runs");
        assert!(panned.settled, "{mode}: surface pan settles");
        for (idx, id) in NODE_IDS.iter().enumerate() {
            let after = snap_bounds(&session, id);
            assert!(
                close(after.0, before_pan[idx].0 + 30.0)
                    && close(after.1, before_pan[idx].1 + 20.0),
                "{mode}: node {idx} shifts by pan delta"
            );
        }
        assert!(
            session
                .harness()
                .text_content("#ng-status")
                .contains("pan=(30,20)"),
            "{mode}: status shows pan=(30,20)"
        );
        let full_after_pan = full_canvas_text(&mut session, &mode);
        assert!(
            full_after_pan != full_after_wire,
            "{mode}: surface pan updates canvas draw commands"
        );
        assert!(
            linted(&mut session, &lint()).is_some_and(|f| f.is_empty()),
            "{mode}: lint stays clean after pan"
        );

        // 4. Zoom the surface: 1.25x, then 1.00x, then 0.80x via toolbar buttons.
        assert!(
            act(&mut session, &click("ng-zoom-in")).is_some_and(|a| a.settled),
            "{mode}: zoom in settles"
        );
        assert!(
            session
                .harness()
                .text_content("#ng-status")
                .contains("zoom=1.25"),
            "{mode}: status shows zoom=1.25"
        );
        for (idx, id) in NODE_IDS.iter().enumerate() {
            let (_, _, w, h) = snap_bounds(&session, id);
            assert!(
                close(w, 96.0 * 1.25) && close(h, 48.0 * 1.25),
                "{mode}: node {idx} scales to 1.25x in snapshot"
            );
        }
        let full_zoom_in = full_canvas_text(&mut session, &mode);
        assert!(
            full_zoom_in != full_after_pan,
            "{mode}: zoom in updates canvas draw commands"
        );
        assert!(
            linted(&mut session, &lint()).is_some_and(|f| f.is_empty()),
            "{mode}: lint stays clean at 1.25x zoom"
        );

        assert!(
            act(&mut session, &click("ng-zoom-out")).is_some_and(|a| a.settled),
            "{mode}: first zoom out settles"
        );
        assert!(
            act(&mut session, &click("ng-zoom-out")).is_some_and(|a| a.settled),
            "{mode}: second zoom out settles"
        );
        assert!(
            session
                .harness()
                .text_content("#ng-status")
                .contains("zoom=0.80"),
            "{mode}: status shows zoom=0.80"
        );
        for (idx, id) in NODE_IDS.iter().enumerate() {
            let (_, _, w, h) = snap_bounds(&session, id);
            assert!(
                close(w, 96.0 * 0.8) && close(h, 48.0 * 0.8),
                "{mode}: node {idx} scales to 0.80x in snapshot"
            );
        }
        let full_zoom_out = full_canvas_text(&mut session, &mode);
        assert!(
            full_zoom_out != full_zoom_in,
            "{mode}: zoom out updates canvas draw commands"
        );
        assert!(
            linted(&mut session, &lint()).is_some_and(|f| f.is_empty()),
            "{mode}: lint stays clean at 0.80x zoom"
        );

        // 5. In-process wheel zoom (`Harness::wheel_at` -> `onwheel`).
        let (cx, cy, cw, ch) = snap_bounds(&session, CANVAS);
        let mid_x = (cx + cw / 2.0) as f32;
        let mid_y = (cy + ch / 2.0) as f32;
        session.harness_mut().wheel_at(mid_x, mid_y, 0.0, -120.0);
        assert!(
            session.harness_mut().settle().is_ok(),
            "{mode}: wheel zoom in settles"
        );
        assert!(
            session
                .harness()
                .text_content("#ng-status")
                .contains("zoom=1.00"),
            "{mode}: wheel up zooms back to 1.00"
        );
        let (_, _, w_wheel_in, h_wheel_in) = snap_bounds(&session, NODE_IDS[0]);
        assert!(
            close(w_wheel_in, 96.0) && close(h_wheel_in, 48.0),
            "{mode}: wheel zoom in updates snapshot bounds"
        );
        let full_wheel_in = full_canvas_text(&mut session, &mode);
        assert!(
            full_wheel_in != full_zoom_out,
            "{mode}: wheel zoom in updates canvas draw commands"
        );

        session.harness_mut().wheel_at(mid_x, mid_y, 0.0, 120.0);
        assert!(
            session.harness_mut().settle().is_ok(),
            "{mode}: wheel zoom out settles"
        );
        assert!(
            session
                .harness()
                .text_content("#ng-status")
                .contains("zoom=0.80"),
            "{mode}: wheel down zooms back to 0.80"
        );
    }
}

#[test]
fn node_graph_keyboard_path_and_focus_agreement() {
    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let mut session = hold_node_graph(incremental);

        // Pin exact deterministic DOM focus order: #back-btn -> toolbar buttons -> #ng-canvas.
        for (step, expected_id) in NODE_GRAPH_TAB_ORDER.iter().enumerate() {
            assert!(
                act(&mut session, &press("tab", false)).is_some_and(|a| a.settled),
                "{mode}: tab step {step} settles"
            );
            let (in_snap, in_tree, engine) = focus_reads(&session);
            assert!(
                in_snap == [*expected_id]
                    && in_tree == [*expected_id]
                    && engine.as_deref() == Some(*expected_id),
                "{mode}: focus step {step} agrees across engine, snapshot, and tree"
            );
            assert!(
                in_tree.iter().all(|id| !id.contains("///")),
                "{mode}: focus step {step} never puts tree focus on a virtual node"
            );
        }

        // Move selected node (`node-src`) via ArrowRight + ArrowDown.
        let src0 = snap_bounds(&session, NODE_IDS[0]);
        let full0 = full_canvas_text(&mut session, &mode);
        assert!(
            act(&mut session, &press("arrow-right", false)).is_some_and(|a| a.settled),
            "{mode}: arrow-right settles"
        );
        assert!(
            act(&mut session, &press("arrow-down", false)).is_some_and(|a| a.settled),
            "{mode}: arrow-down settles"
        );
        let src1 = snap_bounds(&session, NODE_IDS[0]);
        assert!(
            close(src1.0, src0.0 + 20.0) && close(src1.1, src0.1 + 20.0),
            "{mode}: arrow keys move selected node in snapshot"
        );
        let full1 = full_canvas_text(&mut session, &mode);
        assert!(
            full1 != full0,
            "{mode}: arrow keys update canvas draw commands"
        );

        // Switch selected node with End / Home and verify snapshot `selected` flips.
        assert!(
            act(&mut session, &press("end", false)).is_some_and(|a| a.settled),
            "{mode}: end key settles"
        );
        {
            let snap = session.harness().doc.snapshot();
            assert!(
                snap.get(NODE_IDS[0]).and_then(|n| n.state.selected) == Some(false)
                    && snap.get(NODE_IDS[1]).and_then(|n| n.state.selected) == Some(true),
                "{mode}: end key selects next node"
            );
        }
        assert!(
            act(&mut session, &press("home", false)).is_some_and(|a| a.settled),
            "{mode}: home key settles"
        );
        {
            let snap = session.harness().doc.snapshot();
            assert!(
                snap.get(NODE_IDS[0]).and_then(|n| n.state.selected) == Some(true)
                    && snap.get(NODE_IDS[1]).and_then(|n| n.state.selected) == Some(false),
                "{mode}: home key selects previous node"
            );
        }

        // Pan surface with Shift+ArrowRight and Shift+ArrowDown.
        let before_pan = snap_bounds(&session, NODE_IDS[3]);
        assert!(
            act(&mut session, &press("arrow-right", true)).is_some_and(|a| a.settled),
            "{mode}: shift+arrow-right settles"
        );
        assert!(
            act(&mut session, &press("arrow-down", true)).is_some_and(|a| a.settled),
            "{mode}: shift+arrow-down settles"
        );
        let after_pan = snap_bounds(&session, NODE_IDS[3]);
        assert!(
            close(after_pan.0, before_pan.0 + 20.0) && close(after_pan.1, before_pan.1 + 20.0),
            "{mode}: shift+arrow pans nodes in snapshot"
        );
        assert!(
            session
                .harness()
                .text_content("#ng-status")
                .contains("pan=(20,20)"),
            "{mode}: status reflects keyboard pan"
        );
        let full2 = full_canvas_text(&mut session, &mode);
        assert!(
            full2 != full1,
            "{mode}: shift+arrow pan updates canvas draw commands"
        );

        // Enter toggles auxiliary wire; Delete and Backspace remove added wire.
        assert!(
            act(&mut session, &press("enter", false)).is_some_and(|a| a.settled),
            "{mode}: enter adds auxiliary wire"
        );
        assert!(
            session
                .harness()
                .text_content("#ng-status")
                .contains("wires=4")
                && wire_cubic_count(&mut session, &mode) == 4,
            "{mode}: enter wire reflected in status and canvas"
        );
        assert!(
            act(&mut session, &press("delete", false)).is_some_and(|a| a.settled),
            "{mode}: delete removes added wire"
        );
        assert!(
            session
                .harness()
                .text_content("#ng-status")
                .contains("wires=3")
                && wire_cubic_count(&mut session, &mode) == 3,
            "{mode}: delete reflected in status and canvas"
        );
        assert!(
            act(&mut session, &press("enter", false)).is_some_and(|a| a.settled),
            "{mode}: second enter re-adds auxiliary wire"
        );
        assert!(
            act(&mut session, &press("backspace", false)).is_some_and(|a| a.settled),
            "{mode}: backspace removes added wire"
        );
        assert!(
            session
                .harness()
                .text_content("#ng-status")
                .contains("wires=3")
                && wire_cubic_count(&mut session, &mode) == 3,
            "{mode}: backspace reflected in status and canvas"
        );

        // Tab passes through #ng-canvas without trapping -> wraps to #back-btn;
        // then Tab through toolbar to #ng-zoom-in, #ng-zoom-out, #ng-reset.
        assert!(
            act(&mut session, &press("tab", false)).is_some_and(|a| a.settled),
            "{mode}: tab exits canvas without trapping"
        );
        let (snap_after_exit, tree_after_exit, eng_after_exit) = focus_reads(&session);
        assert!(
            snap_after_exit == ["back-btn"]
                && tree_after_exit == ["back-btn"]
                && eng_after_exit.as_deref() == Some("back-btn"),
            "{mode}: tab from canvas moves focus to back-btn"
        );

        // Shift+Tab returns to #ng-canvas.
        assert!(
            act(&mut session, &press("tab", true)).is_some_and(|a| a.settled),
            "{mode}: shift+tab returns to canvas"
        );
        assert!(
            focus_reads(&session).2.as_deref() == Some(CANVAS),
            "{mode}: shift+tab restores canvas focus"
        );

        // Tab to #ng-zoom-in (4 tabs: back-btn, ng-select-next, ng-wire-toggle, ng-zoom-in).
        for _ in 0..4 {
            assert!(
                act(&mut session, &press("tab", false)).is_some_and(|a| a.settled),
                "{mode}: tab to zoom-in settles"
            );
        }
        assert!(
            focus_reads(&session).2.as_deref() == Some("ng-zoom-in"),
            "{mode}: focus sits on ng-zoom-in"
        );
        assert!(
            act(&mut session, &press("enter", false)).is_some_and(|a| a.settled),
            "{mode}: enter activates zoom-in"
        );
        assert!(
            session
                .harness()
                .text_content("#ng-status")
                .contains("zoom=1.25"),
            "{mode}: keyboard zoom-in updates zoom"
        );

        // Tab to #ng-zoom-out and press Enter.
        assert!(
            act(&mut session, &press("tab", false)).is_some_and(|a| a.settled),
            "{mode}: tab to zoom-out settles"
        );
        assert!(
            focus_reads(&session).2.as_deref() == Some("ng-zoom-out"),
            "{mode}: focus sits on ng-zoom-out"
        );
        assert!(
            act(&mut session, &press("enter", false)).is_some_and(|a| a.settled),
            "{mode}: enter activates zoom-out"
        );
        assert!(
            session
                .harness()
                .text_content("#ng-status")
                .contains("zoom=1.00"),
            "{mode}: keyboard zoom-out restores 1.00"
        );

        // Tab to #ng-reset and press Enter.
        assert!(
            act(&mut session, &press("tab", false)).is_some_and(|a| a.settled),
            "{mode}: tab to reset settles"
        );
        assert!(
            focus_reads(&session).2.as_deref() == Some("ng-reset"),
            "{mode}: focus sits on ng-reset"
        );
        assert!(
            act(&mut session, &press("enter", false)).is_some_and(|a| a.settled),
            "{mode}: enter activates reset"
        );
        assert!(
            session.harness().text_content("#ng-status")
                == "nodes=4 wires=3 selected=node-src pan=(0,0) zoom=1.00",
            "{mode}: keyboard reset restores initial state"
        );
        let src_reset = snap_bounds(&session, NODE_IDS[0]);
        assert!(
            close(src_reset.0, src0.0) && close(src_reset.1, src0.1),
            "{mode}: keyboard reset restores initial node bounds"
        );
    }
}

#[test]
fn node_graph_canvas_controls_and_virtual_nodes_carry_names_and_roles() {
    const BUTTON_IDS: [&str; 6] = [
        "back-btn",
        "ng-select-next",
        "ng-wire-toggle",
        "ng-zoom-in",
        "ng-zoom-out",
        "ng-reset",
    ];
    const VIRTUAL_NODES: [(&str, &str, Option<bool>); 11] = [
        ("ng-canvas///node-src", "Source node", Some(true)),
        ("ng-canvas///node-filter", "Filter node", Some(false)),
        ("ng-canvas///node-merge", "Merge node", Some(false)),
        ("ng-canvas///node-out", "Output node", Some(false)),
        ("ng-canvas///port-src-out", "Source output port", None),
        ("ng-canvas///port-filter-in", "Filter input port", None),
        ("ng-canvas///port-filter-out", "Filter output port", None),
        ("ng-canvas///port-merge-in-a", "Merge input A port", None),
        ("ng-canvas///port-merge-in-b", "Merge input B port", None),
        ("ng-canvas///port-merge-out", "Merge output port", None),
        ("ng-canvas///port-out-in", "Output input port", None),
    ];

    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let mut session = hold_node_graph(incremental);

        {
            let tree = session.harness().doc.accessibility_tree();
            let nodes = common::by_id(&tree);
            let snap = session.harness().doc.snapshot();

            let (_, canvas_tree) = common::tree_node(&tree, CANVAS);
            let canvas_snap = common::node(&snap, CANVAS);
            assert!(
                canvas_tree.role() == Role::Group
                    && common::name(&nodes, canvas_tree) == "Node graph canvas"
                    && canvas_snap.role == Role::Group
                    && canvas_snap.name == "Node graph canvas",
                "{mode}: canvas carries Role::Group and its name in tree and snapshot"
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

            let virtual_children: Vec<_> = canvas_tree
                .children()
                .iter()
                .filter_map(|child_id| nodes.get(child_id).copied())
                .filter(|n| n.author_id().is_some_and(|id| id.contains("///")))
                .collect();
            assert!(
                virtual_children.len() == VIRTUAL_NODES.len(),
                "{mode}: canvas declares all 11 virtual children in the accessibility tree"
            );
            for (row, (child, (expected_id, expected_name, expected_selected))) in
                virtual_children.iter().zip(VIRTUAL_NODES).enumerate()
            {
                assert!(
                    child.author_id() == Some(expected_id)
                        && child.role() == Role::Button
                        && child.label() == Some(expected_name)
                        && child.is_selected() == expected_selected,
                    "{mode}: virtual child {row} matches id, role, label and selected in tree"
                );
                let vsnap = common::node(&snap, expected_id);
                assert!(
                    vsnap.role == Role::Button
                        && vsnap.name == expected_name
                        && vsnap.state.selected == expected_selected,
                    "{mode}: virtual child {row} matches role, name and selected in snapshot"
                );
            }
        }

        // Advance selection by keyboard End and verify selected updates in tree and snapshot.
        for _ in 0..NODE_GRAPH_TAB_ORDER.len() {
            assert!(
                act(&mut session, &press("tab", false)).is_some_and(|a| a.settled),
                "{mode}: tab to canvas settles"
            );
        }
        assert!(
            act(&mut session, &press("end", false)).is_some_and(|a| a.settled),
            "{mode}: end key advances selection"
        );
        {
            let tree = session.harness().doc.accessibility_tree();
            let snap = session.harness().doc.snapshot();
            let (_, src_tree) = common::tree_node(&tree, NODE_IDS[0]);
            let (_, filter_tree) = common::tree_node(&tree, NODE_IDS[1]);
            assert!(
                src_tree.is_selected() == Some(false)
                    && filter_tree.is_selected() == Some(true)
                    && common::node(&snap, NODE_IDS[0]).state.selected == Some(false)
                    && common::node(&snap, NODE_IDS[1]).state.selected == Some(true),
                "{mode}: keyboard End updates selected in both tree and snapshot"
            );
        }
    }
}

struct LintProbeCanvas {
    nodes: Vec<(&'static str, &'static str, blitz_dom::BoundingRect)>,
}

impl blitz_dom::Widget for LintProbeCanvas {
    fn virtual_nodes(&self) -> Vec<blitz_dom::VirtualNodeDeclaration> {
        self.nodes
            .iter()
            .map(|(key, name, region)| blitz_dom::VirtualNodeDeclaration {
                key: (*key).to_string(),
                role: Role::Button,
                name: (*name).to_string(),
                region: *region,
                disabled: false,
                selected: None,
            })
            .collect()
    }
}

fn f6b_lint_probe_page() -> Element {
    let clipped_and_overlap = use_hook(|| {
        CustomWidgetAttr::new(LintProbeCanvas {
            nodes: vec![
                (
                    "ov1",
                    "Overlap one",
                    blitz_dom::BoundingRect {
                        x: 10.0,
                        y: 10.0,
                        width: 50.0,
                        height: 30.0,
                    },
                ),
                (
                    "ov2",
                    "Overlap two",
                    blitz_dom::BoundingRect {
                        x: 30.0,
                        y: 20.0,
                        width: 50.0,
                        height: 30.0,
                    },
                ),
                (
                    "clip",
                    "Clipped node",
                    blitz_dom::BoundingRect {
                        x: 10.0,
                        y: 65.0,
                        width: 40.0,
                        height: 30.0,
                    },
                ),
                (
                    "off",
                    "Off-screen node",
                    blitz_dom::BoundingRect {
                        x: 10.0,
                        y: 110.0,
                        width: 40.0,
                        height: 30.0,
                    },
                ),
            ],
        })
    });
    let zero_canvas = use_hook(|| {
        CustomWidgetAttr::new(LintProbeCanvas {
            nodes: vec![(
                "z",
                "Zero-size node",
                blitz_dom::BoundingRect {
                    x: 10.0,
                    y: 10.0,
                    width: 40.0,
                    height: 30.0,
                },
            )],
        })
    });
    rsx! {
        div { id: "f6b-root", style: "position: relative; width: 700px; height: 500px;",
            div {
                id: "f6b-holder",
                style: "position: absolute; left: 10px; top: 10px; width: 200px; height: 80px; overflow: hidden;",
                object {
                    id: "f6b-canvas",
                    style: "display: block; box-sizing: content-box; width: 180px; height: 160px;",
                    "data": clipped_and_overlap,
                }
            }
            div {
                id: "f6b-cover",
                style: "position: absolute; left: 20px; top: 15px; width: 30px; height: 20px; z-index: 5; background: #cccccc;",
            }
            div {
                id: "f6b-zero-holder",
                style: "position: absolute; left: 260px; top: 10px; width: 120px; height: 80px; transform: scale(0);",
                object {
                    id: "f6b-zero-canvas",
                    style: "display: block; box-sizing: content-box; width: 100px; height: 60px;",
                    "data": zero_canvas,
                }
            }
            select {
                id: "f6b-select",
                style: "position: absolute; left: 420px; top: 10px; width: 140px;",
                for i in 0..24 {
                    option { key: "{i}", value: "{i}", "Option {i}" }
                }
            }
        }
    }
}

#[test]
fn node_graph_virtual_node_lint_f6b_contract() {
    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let mut session = Session::start("f6b-probe", move || {
            blitz_test_harness::Harness::from_vdom(
                VirtualDom::new(f6b_lint_probe_page),
                stand::options(incremental),
            )
        })
        .expect("f6b-probe is a label");

        // Open the overflowing <select> so synthetic `f6b-select///thumb` is live in snapshot.
        assert!(
            act(&mut session, &click("f6b-select")).is_some_and(|a| a.settled),
            "{mode}: opening overflowing select settles"
        );
        assert!(
            session
                .harness()
                .doc
                .snapshot()
                .get("f6b-select///thumb")
                .is_some(),
            "{mode}: open select exposes synthetic thumb virtual node"
        );

        let findings = linted(&mut session, &lint()).expect("lint succeeds");
        assert!(
            findings.iter().any(|f| {
                f.id == "f6b-canvas///clip"
                    && f.defect == Defect::Clipped
                    && matches!(f.reason, Reason::Clipped { .. })
            }),
            "{mode}: clipped canvas virtual node reported with virtual id"
        );
        assert!(
            findings.iter().any(|f| {
                f.id == "f6b-canvas///off"
                    && f.defect == Defect::OffScreen
                    && f.reason == Reason::OffScreen
            }),
            "{mode}: off-screen canvas virtual node reported with virtual id"
        );
        assert!(
            findings.iter().any(|f| {
                f.id == "f6b-zero-canvas///z"
                    && f.defect == Defect::ZeroSize
                    && f.reason == Reason::ZeroSize
            }),
            "{mode}: zero-size canvas virtual node reported with virtual id"
        );
        assert!(
            findings.iter().all(|f| {
                if f.defect != Defect::Overlap {
                    return true;
                }
                let other_virtual = matches!(
                    &f.reason,
                    Reason::Overlap { other, .. } if other.contains("///")
                );
                !f.id.contains("///") && !other_virtual
            }),
            "{mode}: overlap skips virtual nodes on both sides"
        );
        assert!(
            findings.iter().all(|f| f.id != "f6b-select///thumb"),
            "{mode}: open select synthetic thumb stays excluded from lint"
        );
    }
}

#[cfg(unix)]
const SOCKET_DIR: &str = "st-ng";

#[cfg(unix)]
#[test]
#[ignore = "spawned as a socket host by node_graph_unix_socket_round_trip"]
fn node_graph_socket_host() {
    let session = hold_node_graph(true);
    escher_driver::serve(
        &session_common::state_dir(SOCKET_DIR),
        session,
        std::time::Duration::from_secs(60),
    )
    .expect("node-graph socket host serves until stopped");
}

#[cfg(unix)]
#[test]
fn node_graph_unix_socket_round_trip() {
    let dir = session_common::state_dir(SOCKET_DIR);
    session_common::clear(&dir);
    let started = escher_driver::start(
        &dir,
        session_common::host_command("node_graph_socket_host"),
        session_common::READY,
    )
    .expect("node-graph socket host starts");
    let mut host = session_common::Host::new(started.child);

    let mut direct = hold_node_graph(true);
    let calls = [
        snapshot(),
        drag_by(NODE_IDS[0], 24, 50),
        drag_to(PORT_IDS[0], PORT_IDS[4]),
        drag_by(CANVAS, 30, 20),
        click("ng-zoom-in"),
        canvas_full(CANVAS),
        lint(),
    ];

    for (idx, call) in calls.iter().enumerate() {
        let expected = direct.run(call).expect("direct call accepted").to_json();
        let got = escher_driver::call(&dir, call).expect("socket call transport");
        assert!(
            got.accepted && got.json == expected,
            "incremental=true: socket call {idx} matches in-process session exactly"
        );
    }

    assert!(
        escher_driver::stop(&dir).is_ok(),
        "node-graph socket host stops"
    );
    assert_eq!(
        host.exit_code(),
        Some(0),
        "node-graph socket host exits 0 after stop"
    );
}
