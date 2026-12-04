//! The driver's `drag` verb: presses on `id`, moves in interpolated pointer steps to `to` or by a
//! CSS-pixel offset (`dx`, `dy`), releases with no button held, and settles — across DOM elements,
//! canvas-declared virtual nodes (`{owner}///{key}`), scrolled viewports, zero-distance drags,
//! pre-flight refusals, handler panic capture, `actions` parity, recording/replay, and socket/MCP
//! carriers, in both layout modes (`incremental` false/true). A failure message carries the layout
//! mode, step or count only — never an id, coordinate or screen text.

use std::sync::{Arc, Mutex};

use anyrender::Scene;
use blitz_dom::node::ComputedStyles;
use blitz_dom::{BoundingRect, VirtualNodeDeclaration, Widget};
use dioxus::prelude::*;
use dioxus_native_dom::CustomWidgetAttr;
use escher_driver::{ArgValue, Call, Cause, CausedKind, Outcome, Session, SessionError};

mod fixtures;
mod session_common;
use session_common::{
    act, actions, centre, click, drag_by, drag_by_steps, drag_to, drag_to_steps, mcp_tool_result,
    refused, refused_unchanged, scroll, serve_lines, snapshot, tool_call,
};

const TOLERANCE: f64 = 1.0;

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() <= TOLERANCE
}

/// One pointer event observed by a fixture handler: kind, page/client coordinates, and whether any
/// pointer button is held.
#[derive(Debug, Clone, PartialEq)]
struct RecordedPointer {
    kind: &'static str,
    page: (f64, f64),
    client: (f64, f64),
    held: bool,
}

type Log = Arc<Mutex<Vec<RecordedPointer>>>;

fn push_event(log: &Log, kind: &'static str, event: &PointerEvent) {
    let page = event.page_coordinates();
    let client = event.client_coordinates();
    let held = !event.held_buttons().is_empty();
    log.lock().unwrap().push(RecordedPointer {
        kind,
        page: (page.x, page.y),
        client: (client.x, client.y),
        held,
    });
}

/// Interactive drag stage with source, destination, disabled, off-screen, covered, and removable
/// boxes plus pointer event capture on the stage container.
fn drag_stage(log: Log, panic_on_move: bool) -> Element {
    let mut dropped = use_signal(|| false);
    let mut moves = use_signal(|| 0u32);
    let down_log = log.clone();
    let move_log = log.clone();
    let up_log = log;
    rsx! {
        div {
            id: "stage",
            style: "position: relative; width: 700px; height: 500px;",
            onpointerdown: move |event| push_event(&down_log, "down", &event),
            onpointermove: move |event| {
                if panic_on_move {
                    panic!("synthetic-drag-move-panic");
                }
                push_event(&move_log, "move", &event);
                moves += 1;
            },
            onpointerup: move |event| push_event(&up_log, "up", &event),
            div {
                id: "src",
                style: "position: absolute; left: 40px; top: 40px; width: 80px; height: 40px;",
                "Source"
            }
            div {
                id: "dst",
                style: "position: absolute; left: 240px; top: 140px; width: 80px; height: 40px;",
                "Dest"
            }
            button {
                id: "disabled-box",
                disabled: true,
                style: "position: absolute; left: 40px; top: 220px; width: 80px; height: 40px;",
                "Disabled"
            }
            div {
                id: "under-box",
                style: "position: absolute; left: 160px; top: 220px; width: 80px; height: 40px;",
                "Under"
            }
            div {
                id: "cover-box",
                style: "position: absolute; left: 150px; top: 210px; width: 100px; height: 60px; z-index: 5; background: #cccccc;",
            }
            div {
                id: "offscreen-box",
                style: "position: absolute; left: 1200px; top: 40px; width: 80px; height: 40px;",
                "Off"
            }
            if !dropped() {
                div {
                    id: "vanishing-box",
                    style: "position: absolute; left: 400px; top: 40px; width: 80px; height: 40px;",
                    "Gone"
                }
            }
            button {
                id: "drop-btn",
                style: "position: absolute; left: 400px; top: 220px; width: 80px; height: 40px;",
                onclick: move |_| dropped.set(true),
                "Drop"
            }
            p { id: "move-count", "{moves}" }
        }
    }
}

fn hold_stage(log: Log, panic_on_move: bool, incremental: bool) -> Session {
    let options = seven_guis::stand::options(incremental);
    Session::start("drag-stage", move || {
        let log = log.clone();
        let vdom = VirtualDom::new_with_props(
            move |(log, panic_on_move): (Log, bool)| drag_stage(log, panic_on_move),
            (log, panic_on_move),
        );
        blitz_test_harness::Harness::from_vdom(vdom, options)
    })
    .expect("drag-stage is a label")
}

/// Tall scrolled stage with a pointer-recording region below a 900px spacer.
fn scrolled_stage(log: Log) -> Element {
    let down_log = log.clone();
    let move_log = log.clone();
    let up_log = log;
    rsx! {
        div { id: "scroll-root", style: "width: 700px;",
            div { id: "spacer", style: "height: 900px;" }
            div {
                id: "far-stage",
                style: "position: relative; width: 600px; height: 300px;",
                onpointerdown: move |event| push_event(&down_log, "down", &event),
                onpointermove: move |event| push_event(&move_log, "move", &event),
                onpointerup: move |event| push_event(&up_log, "up", &event),
                div {
                    id: "far-src",
                    style: "position: absolute; left: 40px; top: 40px; width: 80px; height: 40px;",
                    "FarSrc"
                }
                div {
                    id: "far-dst",
                    style: "position: absolute; left: 240px; top: 120px; width: 80px; height: 40px;",
                    "FarDst"
                }
            }
            div { id: "tail", style: "height: 600px;" }
        }
    }
}

fn hold_scrolled(log: Log, incremental: bool) -> Session {
    let options = seven_guis::stand::options(incremental);
    Session::start("drag-scroll", move || {
        let log = log.clone();
        let vdom = VirtualDom::new_with_props(scrolled_stage, log);
        blitz_test_harness::Harness::from_vdom(vdom, options)
    })
    .expect("drag-scroll is a label")
}

/// Canvas widget declaring virtual nodes covering normal, disabled, off-screen, and later-covered
/// cases so virtual-node drags and refusals are verified directly.
struct DragCanvas {
    dropped: bool,
}

impl Widget for DragCanvas {
    fn attribute_changed(&mut self, name: &str, _old_value: Option<&str>, new_value: Option<&str>) {
        if name == "data-drop" {
            self.dropped = new_value == Some("yes");
        }
    }

    fn paint(
        &mut self,
        _ctx: &mut dyn anyrender::RenderContext,
        _styles: &ComputedStyles,
        _width: u32,
        _height: u32,
        _scale: f64,
    ) -> Scene {
        Scene::new()
    }

    fn virtual_nodes(&self) -> Vec<VirtualNodeDeclaration> {
        use accesskit::Role;
        let decl =
            |key: &str, name: &str, (x, y, width, height), disabled| VirtualNodeDeclaration {
                key: key.to_string(),
                role: Role::Button,
                name: name.to_string(),
                region: BoundingRect {
                    x,
                    y,
                    width,
                    height,
                },
                disabled,
                selected: None,
            };
        let mut nodes = vec![
            decl("a", "Node A", (10.0, 10.0, 40.0, 20.0), false),
            decl("disabled", "Disabled", (10.0, 40.0, 40.0, 20.0), true),
            decl("off", "Off", (10.0, 260.0, 40.0, 20.0), false),
            decl("covered", "Covered", (80.0, 40.0, 40.0, 20.0), false),
            decl("coverer", "Coverer", (70.0, 30.0, 60.0, 40.0), false),
        ];
        if !self.dropped {
            nodes.insert(1, decl("b", "Node B", (100.0, 10.0, 40.0, 20.0), false));
        }
        nodes
    }
}

fn virtual_drag_stage(log: Log) -> Element {
    let canvas = use_hook(|| CustomWidgetAttr::new(DragCanvas { dropped: false }));
    let mut drop_flag = use_signal(|| "no");
    let down_log = log.clone();
    let move_log = log.clone();
    let up_log = log;
    rsx! {
        div {
            id: "vstage",
            style: "position: relative; width: 600px; height: 400px;",
            onpointerdown: move |event| push_event(&down_log, "down", &event),
            onpointermove: move |event| push_event(&move_log, "move", &event),
            onpointerup: move |event| push_event(&up_log, "up", &event),
            div {
                id: "vholder",
                style: "position: absolute; left: 20px; top: 20px; width: 200px; height: 120px; overflow: hidden;",
                object {
                    id: "vcanvas",
                    style: "display: block; width: 200px; height: 300px;",
                    "data-drop": drop_flag(),
                    "data": canvas,
                }
            }
            div {
                id: "dom-target",
                style: "position: absolute; left: 300px; top: 40px; width: 60px; height: 40px;",
                "DOM"
            }
            button {
                id: "vdrop",
                style: "position: absolute; left: 300px; top: 120px; width: 80px; height: 30px;",
                onclick: move |_| drop_flag.set("yes"),
                "DropB"
            }
        }
    }
}

fn hold_virtual(log: Log, incremental: bool) -> Session {
    let options = seven_guis::stand::options(incremental);
    Session::start("drag-virtual", move || {
        let log = log.clone();
        let vdom = VirtualDom::new_with_props(virtual_drag_stage, log);
        blitz_test_harness::Harness::from_vdom(vdom, options)
    })
    .expect("drag-virtual is a label")
}

#[track_caller]
fn assert_drag_sequence(
    events: &[RecordedPointer],
    from: (f64, f64),
    to: (f64, f64),
    steps: usize,
    scroll_offset: (f64, f64),
    at: &str,
) {
    assert_eq!(
        events.len(),
        steps + 2,
        "{at}: expected down + {steps} moves + up, got {}",
        events.len()
    );
    let check = |ev: &RecordedPointer, kind: &str, expected_page: (f64, f64), held: bool, idx| {
        assert_eq!(ev.kind, kind, "{at}: event {idx} kind");
        assert_eq!(ev.held, held, "{at}: event {idx} held buttons");
        assert!(
            near(ev.page.0, expected_page.0) && near(ev.page.1, expected_page.1),
            "{at}: event {idx} page coordinates"
        );
        let expected_client = (
            expected_page.0 - scroll_offset.0,
            expected_page.1 - scroll_offset.1,
        );
        assert!(
            near(ev.client.0, expected_client.0) && near(ev.client.1, expected_client.1),
            "{at}: event {idx} client coordinates"
        );
    };
    check(&events[0], "down", from, true, 0);
    for i in 1..=steps {
        let t = i as f64 / steps as f64;
        let expected = (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
        check(&events[i], "move", expected, true, i);
    }
    check(&events[steps + 1], "up", to, false, steps + 1);
}

#[test]
fn drag_to_and_by_offset_interpolates_pointer_events_and_buttons() {
    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let log = Log::default();
        let mut session = hold_stage(log.clone(), false, incremental);
        let src_c = centre(&session, "src");
        let dst_c = centre(&session, "dst");

        // 1. Element-to-element with default steps (10).
        let Some(acted) = act(&mut session, &drag_to("src", "dst")) else {
            panic!("{mode}: default drag to runs");
        };
        assert!(acted.settled && acted.busy.is_none(), "{mode}: settled");
        assert!(
            acted.changed().contains(&"move-count"),
            "{mode}: move counter updated in diff"
        );
        let events = std::mem::take(&mut *log.lock().unwrap());
        assert_drag_sequence(
            &events,
            src_c,
            dst_c,
            10,
            (0.0, 0.0),
            &format!("{mode}: to"),
        );

        // 2. Positive and negative pixel offset with custom steps (4).
        assert!(
            act(&mut session, &drag_by_steps("dst", -60, 40, 4)).is_some_and(|a| a.settled),
            "{mode}: offset drag runs"
        );
        let events = std::mem::take(&mut *log.lock().unwrap());
        assert_drag_sequence(
            &events,
            dst_c,
            (dst_c.0 - 60.0, dst_c.1 + 40.0),
            4,
            (0.0, 0.0),
            &format!("{mode}: offset"),
        );

        // 3. Zero-distance drags (`to == id` and `dx = 0, dy = 0`) with steps = 1.
        assert!(
            act(&mut session, &drag_to_steps("src", "src", 1)).is_some_and(|a| a.settled),
            "{mode}: self-target drag runs"
        );
        let events = std::mem::take(&mut *log.lock().unwrap());
        assert_drag_sequence(
            &events,
            src_c,
            src_c,
            1,
            (0.0, 0.0),
            &format!("{mode}: self-to"),
        );

        assert!(
            act(&mut session, &drag_by("src", 0, 0)).is_some_and(|a| a.settled),
            "{mode}: zero offset drag runs"
        );
        let events = std::mem::take(&mut *log.lock().unwrap());
        assert_drag_sequence(
            &events,
            src_c,
            src_c,
            10,
            (0.0, 0.0),
            &format!("{mode}: zero-offset"),
        );
    }
}

#[test]
fn drag_on_scrolled_viewport_sends_scroll_adjusted_client_coordinates() {
    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let log = Log::default();
        let mut session = hold_scrolled(log.clone(), incremental);

        assert!(
            act(&mut session, &scroll("far-dst"))
                .is_some_and(|s| s.settled && s.in_view == Some(true)),
            "{mode}: far target scrolls into view"
        );
        let scroll_pt = session.harness().base().viewport_scroll();
        assert!(scroll_pt.y > 0.0, "{mode}: viewport scrolled vertically");
        let scroll_offset = (scroll_pt.x, scroll_pt.y);

        let src_v = centre(&session, "far-src");
        let dst_v = centre(&session, "far-dst");
        let src_page = (src_v.0 + scroll_pt.x, src_v.1 + scroll_pt.y);
        let dst_page = (dst_v.0 + scroll_pt.x, dst_v.1 + scroll_pt.y);

        assert!(
            act(&mut session, &drag_to_steps("far-src", "far-dst", 3)).is_some_and(|a| a.settled),
            "{mode}: scrolled element-to-element drag runs"
        );
        let events = std::mem::take(&mut *log.lock().unwrap());
        assert_drag_sequence(
            &events,
            src_page,
            dst_page,
            3,
            scroll_offset,
            &format!("{mode}: scrolled-to"),
        );

        assert!(
            act(&mut session, &drag_by_steps("far-src", 50, -20, 2)).is_some_and(|a| a.settled),
            "{mode}: scrolled offset drag runs"
        );
        let events = std::mem::take(&mut *log.lock().unwrap());
        assert_drag_sequence(
            &events,
            src_page,
            (src_page.0 + 50.0, src_page.1 - 20.0),
            2,
            scroll_offset,
            &format!("{mode}: scrolled-offset"),
        );
    }
}

#[test]
fn drag_on_canvas_virtual_nodes_resolves_source_destination_and_offset() {
    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let log = Log::default();
        let mut session = hold_virtual(log.clone(), incremental);
        assert!(session.run(&snapshot()).is_ok(), "{mode}: snapshot runs");

        let a_c = centre(&session, "vcanvas///a");
        let b_c = centre(&session, "vcanvas///b");
        let dom_c = centre(&session, "dom-target");

        // Virtual -> Virtual
        assert!(
            act(
                &mut session,
                &drag_to_steps("vcanvas///a", "vcanvas///b", 3)
            )
            .is_some_and(|a| a.settled),
            "{mode}: virtual to virtual drag runs"
        );
        let events = std::mem::take(&mut *log.lock().unwrap());
        assert_drag_sequence(&events, a_c, b_c, 3, (0.0, 0.0), &format!("{mode}: v->v"));

        // Virtual -> DOM
        assert!(
            act(&mut session, &drag_to_steps("vcanvas///a", "dom-target", 2))
                .is_some_and(|a| a.settled),
            "{mode}: virtual to DOM drag runs"
        );
        let events = std::mem::take(&mut *log.lock().unwrap());
        assert_drag_sequence(&events, a_c, dom_c, 2, (0.0, 0.0), &format!("{mode}: v->d"));

        // DOM -> Virtual
        assert!(
            act(&mut session, &drag_to_steps("dom-target", "vcanvas///b", 2))
                .is_some_and(|a| a.settled),
            "{mode}: DOM to virtual drag runs"
        );
        let events = std::mem::take(&mut *log.lock().unwrap());
        assert_drag_sequence(&events, dom_c, b_c, 2, (0.0, 0.0), &format!("{mode}: d->v"));

        // Virtual + offset
        assert!(
            act(&mut session, &drag_by_steps("vcanvas///a", 45, 25, 2)).is_some_and(|a| a.settled),
            "{mode}: virtual offset drag runs"
        );
        let events = std::mem::take(&mut *log.lock().unwrap());
        assert_drag_sequence(
            &events,
            a_c,
            (a_c.0 + 45.0, a_c.1 + 25.0),
            2,
            (0.0, 0.0),
            &format!("{mode}: v+off"),
        );

        // Virtual refusals (source and destination) dispatch zero pointer events.
        let refusal_cases = [
            (drag_to("vcanvas///missing", "vcanvas///a"), Cause::NotFound),
            (drag_to("vcanvas///a", "vcanvas///missing"), Cause::NotFound),
            (
                drag_to("vcanvas///disabled", "vcanvas///a"),
                Cause::Disabled,
            ),
            (
                drag_to("vcanvas///a", "vcanvas///disabled"),
                Cause::Disabled,
            ),
            (drag_to("vcanvas///off", "vcanvas///a"), Cause::OffScreen),
            (drag_to("vcanvas///a", "vcanvas///off"), Cause::OffScreen),
            (drag_to("vcanvas///covered", "vcanvas///a"), Cause::Covered),
            (drag_to("vcanvas///a", "vcanvas///covered"), Cause::Covered),
        ];
        for (idx, (call, expected)) in refusal_cases.into_iter().enumerate() {
            let (cause, unchanged) = refused_unchanged(&mut session, &call);
            assert!(
                cause == Some(expected) && unchanged,
                "{mode}: virtual refusal {idx}"
            );
            assert!(
                log.lock().unwrap().is_empty(),
                "{mode}: virtual refusal {idx} dispatched no pointer events"
            );
        }

        // Drop `vcanvas///b` -> becomes Stale as both source and destination.
        assert!(
            act(&mut session, &click("vdrop")).is_some(),
            "{mode}: drop button runs"
        );
        log.lock().unwrap().clear();
        for (idx, call) in [
            drag_to("vcanvas///b", "vcanvas///a"),
            drag_to("vcanvas///a", "vcanvas///b"),
        ]
        .into_iter()
        .enumerate()
        {
            let (cause, unchanged) = refused_unchanged(&mut session, &call);
            assert!(
                cause == Some(Cause::Stale) && unchanged,
                "{mode}: stale virtual refusal {idx}"
            );
            assert!(
                log.lock().unwrap().is_empty(),
                "{mode}: stale virtual refusal {idx} dispatched no pointer events"
            );
        }
    }
}

#[test]
fn preflight_refusals_dispatch_zero_events_and_leave_screen_unchanged() {
    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let log = Log::default();
        let mut session = hold_stage(log.clone(), false, incremental);
        assert!(session.run(&snapshot()).is_ok(), "{mode}: snapshot runs");

        // Drop vanishing-box so its id is recorded then stale.
        assert!(
            act(&mut session, &click("drop-btn")).is_some(),
            "{mode}: drop runs"
        );
        log.lock().unwrap().clear();

        let malformed_call = |args: &[(&str, ArgValue)]| Call {
            verb: "drag".to_string(),
            args: args
                .iter()
                .map(|(k, v)| (k.to_string(), v.clone()))
                .collect(),
        };
        let text = |s: &str| ArgValue::Text(s.to_string());

        let cases = [
            // Source refusals
            (drag_to("no-such-src", "dst"), Cause::NotFound),
            (drag_to("vanishing-box", "dst"), Cause::Stale),
            (drag_to("disabled-box", "dst"), Cause::Disabled),
            (drag_to("offscreen-box", "dst"), Cause::OffScreen),
            (drag_to("under-box", "dst"), Cause::Covered),
            // Destination `to` refusals
            (drag_to("src", "no-such-dst"), Cause::NotFound),
            (drag_to("src", "vanishing-box"), Cause::Stale),
            (drag_to("src", "disabled-box"), Cause::Disabled),
            (drag_to("src", "offscreen-box"), Cause::OffScreen),
            (drag_to("src", "under-box"), Cause::Covered),
            // Destination `(dx, dy)` out-of-viewport -> OffScreen
            (drag_by("src", -500, 0), Cause::OffScreen),
            (drag_by("src", 0, -500), Cause::OffScreen),
            (drag_by("src", 900, 0), Cause::OffScreen),
            (drag_by("src", 0, 700), Cause::OffScreen),
            // Malformed combinations and bounds
            (malformed_call(&[("id", text("src"))]), Cause::Malformed),
            (
                malformed_call(&[("id", text("src")), ("dx", ArgValue::Number(10))]),
                Cause::Malformed,
            ),
            (
                malformed_call(&[("id", text("src")), ("dy", ArgValue::Number(10))]),
                Cause::Malformed,
            ),
            (
                malformed_call(&[
                    ("id", text("src")),
                    ("to", text("dst")),
                    ("dx", ArgValue::Number(10)),
                ]),
                Cause::Malformed,
            ),
            (drag_to_steps("src", "dst", 0), Cause::Malformed),
            (drag_to_steps("src", "dst", 101), Cause::Malformed),
            (drag_by("src", 10_001, 0), Cause::Malformed),
            (drag_by("src", 0, -10_001), Cause::Malformed),
        ];
        for (idx, (call, expected)) in cases.into_iter().enumerate() {
            let (cause, unchanged) = refused_unchanged(&mut session, &call);
            assert!(
                cause == Some(expected) && unchanged,
                "{mode}: refusal case {idx}"
            );
            assert!(
                log.lock().unwrap().is_empty(),
                "{mode}: refusal case {idx} dispatched no pointer events"
            );
        }
    }
}

#[test]
fn drag_captures_handler_panics_and_agrees_with_actions() {
    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");

        // Panic in pointermove handler is caught in `caused`, session stays usable.
        let mut panicking = hold_stage(Log::default(), true, incremental);
        let Ok(Outcome::Acted {
            settled, caused, ..
        }) = panicking.run(&drag_by_steps("src", 10, 10, 2))
        else {
            panic!("{mode}: panicking drag returns Outcome::Acted");
        };
        assert!(settled, "{mode}: session settled after caught panic");
        assert!(
            caused.iter().any(|item| item.kind == CausedKind::Panic),
            "{mode}: panic recorded in caused"
        );
        assert!(
            panicking.run(&snapshot()).is_ok(),
            "{mode}: session survives handler panic"
        );

        // `actions` lists `drag` for every actionable node and agrees with running `drag_to(id, id)`.
        let mut session = hold_stage(Log::default(), false, incremental);
        let Ok(Outcome::Actions { nodes }) = session.run(&actions()) else {
            panic!("{mode}: actions answers");
        };
        assert!(!nodes.is_empty(), "{mode}: actionable nodes listed");
        for (idx, node) in nodes.iter().enumerate() {
            let drag_reading = node
                .verbs
                .iter()
                .find(|v| v.verb == "drag")
                .unwrap_or_else(|| panic!("{mode}: node {idx} lists drag"));
            let mut fresh = hold_stage(Log::default(), false, incremental);
            let actual = refused(&mut fresh, &drag_to(&node.id, &node.id));
            assert_eq!(
                actual, drag_reading.cause,
                "{mode}: node {idx} actions drag cause matches run"
            );
        }
    }
}

#[test]
fn drag_round_trips_over_mcp_and_replays_from_recording() {
    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");

        // MCP carrier matches direct run.
        let requests = [
            tool_call(1, "start", r#"{"app":"stage"}"#),
            tool_call(2, "drag", r#"{"id":"src","to":"dst","steps":3}"#),
            tool_call(3, "drag", r#"{"id":"src","dx":20,"dy":-10,"steps":2}"#),
            tool_call(4, "drag", r#"{"id":"src"}"#),
            tool_call(5, "stop", "{}"),
        ];
        let replies = serve_lines(&requests, &["stage"], move |app: &str| {
            let options = seven_guis::stand::options(incremental);
            Session::start(app, move || {
                let vdom = VirtualDom::new_with_props(
                    move |(log, panic_on_move): (Log, bool)| drag_stage(log, panic_on_move),
                    (Log::default(), false),
                );
                blitz_test_harness::Harness::from_vdom(vdom, options)
            })
            .map_err(|_| SessionError::InvalidLabel)
        });
        assert_eq!(replies.len(), 5, "{mode}: one reply per call");

        let mut direct = hold_stage(Log::default(), false, incremental);
        let direct_to = direct
            .run(&drag_to_steps("src", "dst", 3))
            .expect("direct drag to runs")
            .to_json();
        let direct_off = direct
            .run(&drag_by_steps("src", 20, -10, 2))
            .expect("direct drag offset runs")
            .to_json();
        assert_eq!(
            mcp_tool_result(&replies[1]),
            (false, direct_to),
            "{mode}: MCP drag to matches direct run"
        );
        assert_eq!(
            mcp_tool_result(&replies[2]),
            (false, direct_off),
            "{mode}: MCP drag offset matches direct run"
        );
        let (is_err, refused_text) = mcp_tool_result(&replies[3]);
        assert!(
            is_err && refused_text.contains(r#""cause":"malformed""#),
            "{mode}: MCP malformed drag refused"
        );

        // Recording and replay (`format: 1`).
        #[cfg(unix)]
        {
            let dir = session_common::state_dir(&format!("drag-rec-{incremental}"));
            let calls = [
                snapshot(),
                drag_to_steps("src", "dst", 3),
                drag_by_steps("src", 20, -10, 2),
            ];
            let bytes = session_common::record_check(
                &dir,
                || hold_stage(Log::default(), false, incremental),
                &calls,
                &mode,
            );
            let check =
                escher_driver::Check::from_bytes(&bytes).expect("recorded drag check parses");
            let mut fresh = hold_stage(Log::default(), false, incremental);
            let replay = check.replay(&mut fresh);
            assert!(
                replay.holds() && replay.ran() == calls.len(),
                "{mode}: recorded drag check replays cleanly"
            );
        }
    }
}

#[cfg(unix)]
const SOCKET_DIR: &str = "stand-act-drag-sock";

#[cfg(unix)]
#[test]
#[ignore = "spawned as a socket host by drag_crosses_the_unix_socket"]
fn drag_socket_host() {
    let session = hold_stage(Log::default(), false, true);
    escher_driver::serve(
        &session_common::state_dir(SOCKET_DIR),
        session,
        std::time::Duration::from_secs(60),
    )
    .expect("drag socket host serves until stopped");
}

#[cfg(unix)]
#[test]
fn drag_crosses_the_unix_socket() {
    let dir = session_common::state_dir(SOCKET_DIR);
    session_common::clear(&dir);
    let started = escher_driver::start(
        &dir,
        session_common::host_command("drag_socket_host"),
        session_common::READY,
    )
    .expect("drag socket host starts");
    let mut host = session_common::Host::new(started.child);

    let mut direct = hold_stage(Log::default(), false, true);
    let accepted_call = drag_to_steps("src", "dst", 3);
    let expected = direct
        .run(&accepted_call)
        .expect("direct drag runs")
        .to_json();
    let answer = escher_driver::call(&dir, &accepted_call).expect("socket drag answers");
    assert!(
        answer.accepted && answer.json == expected,
        "socket drag matches direct run"
    );

    let bad_call = drag_by("src", -900, 0);
    let refused_ans = escher_driver::call(&dir, &bad_call).expect("socket refused drag answers");
    assert!(
        !refused_ans.accepted && refused_ans.json.contains(r#""cause":"off-screen""#),
        "socket off-screen drag refused"
    );

    assert!(escher_driver::stop(&dir).is_ok(), "drag socket host stops");
    assert_eq!(
        host.exit_code(),
        Some(0),
        "drag socket host exits 0 after stop"
    );
}
