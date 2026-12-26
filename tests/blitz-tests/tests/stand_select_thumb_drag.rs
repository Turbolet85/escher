//! End-to-end verification of dragging an overflowing open drop-down `<select>` list's scroll
//! thumb (`{select_id}///thumb`), across both layout modes (`incremental` false/true):
//! virtual-node exposure (`Role::ScrollBar`, `"Scroll thumb"`), absence on closed and
//! non-overflowing selects (including Flight Booker `#flight-type`), `snapshot`/`diff`/`graph`/
//! `actions`/`layout`/`lint` parity, offset/target/step-invariant/clamped/drifted drags (including
//! over an `<iframe>` and custom widget), 0px drag and `click` preservation, mid-drag close/
//! removal/cancel safety, scrolled viewports, `overflow: hidden` clipping ancestors, refusals
//! (`not-found`, `stale`, `off-screen`), `handler_coverage` non-canvas guard, recording/replay
//! (`format: 1`), MCP stdio, and Unix socket (`v3`).

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use ::keyboard_types::Modifiers;
use accesskit::Role;
use anyrender::Scene;
use blitz_dom::node::ComputedStyles;
use blitz_dom::{Document, Widget};
use blitz_traits::events::{
    BlitzPointerEvent, BlitzPointerId, MouseEventButton, MouseEventButtons, Point, PointerCoords,
    PointerDetails, UiEvent,
};
use dioxus::prelude::*;
use dioxus_native_dom::{CustomWidgetAttr, PlacedBy, Reading, SizeCause, SnapshotDiff};
use escher_driver::{Call, Cause, Check, Outcome, Placer, Session, SessionError, handler_coverage};
use seven_guis::stand::{self, LeanTask};

mod session_common;
use session_common::{
    act as raw_act, actions, canvas, click, drag_by, drag_by_steps, drag_to, graph, hold, layout,
    lint, mcp_tool_result, press, refused, refused_unchanged, screenshot_of, scroll, serve_lines,
    snapshot, tool_call, type_into,
};

/// Custom widget that counts pointer events it receives so we can verify horizontal drift over a
/// widget during an active select-list thumb drag is never hijacked by the widget.
struct CountingWidget {
    events: Arc<AtomicUsize>,
}

impl Widget for CountingWidget {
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

    fn handle_event(&mut self, event: &UiEvent) {
        if matches!(
            &event.data,
            blitz_traits::events::UiEventData::PointerMove(_)
                | blitz_traits::events::UiEventData::PointerUp(_)
                | blitz_traits::events::UiEventData::PointerCancel(_)
        ) {
            self.events.fetch_add(1, Ordering::SeqCst);
        }
    }
}

fn select_stage(widget_events: Arc<AtomicUsize>) -> Element {
    let widget = use_hook(|| {
        CustomWidgetAttr::new(CountingWidget {
            events: widget_events,
        })
    });
    let mut show_long = use_signal(|| true);
    let mut clicks = use_signal(|| 0u32);
    rsx! {
        div { id: "stage", style: "position: relative; width: 760px; height: 560px;",
            if show_long() {
                select {
                    id: "fx-long",
                    style: "position: absolute; left: 20px; top: 20px; width: 180px;",
                    onclick: move |_| clicks += 1,
                    for row in 0..40 {
                        option { key: "{row}", id: "fx-row-{row}", value: "{row}", "Row {row}" }
                    }
                }
            }
            select {
                id: "fx-short",
                style: "position: absolute; left: 240px; top: 20px; width: 120px;",
                option { id: "fx-s0", value: "0", "One" }
                option { id: "fx-s1", value: "1", "Two" }
                option { id: "fx-s2", value: "2", "Three" }
            }
            div {
                id: "fx-target",
                style: "position: absolute; left: 240px; top: 320px; width: 100px; height: 30px;",
                "DropTarget"
            }
            object {
                id: "fx-widget",
                style: "position: absolute; left: 420px; top: 80px; width: 140px; height: 200px;",
                "data": widget,
            }
            iframe {
                id: "fx-frame",
                style: "position: absolute; left: 580px; top: 80px; width: 140px; height: 200px;",
                srcdoc: "<html><body><p>Inside</p></body></html>",
            }
            button {
                id: "fx-remove",
                style: "position: absolute; left: 240px; top: 480px;",
                onclick: move |_| show_long.set(false),
                "Remove"
            }
            p { id: "fx-clicks", style: "position: absolute; left: 240px; top: 520px;", "{clicks}" }
        }
    }
}

fn hold_stage(widget_events: Arc<AtomicUsize>, incremental: bool) -> Session {
    let options = stand::options(incremental);
    Session::start("select-thumb-stage", move || {
        let events = widget_events.clone();
        let vdom = VirtualDom::new_with_props(select_stage, events);
        blitz_test_harness::Harness::from_vdom(vdom, options)
    })
    .expect("select-thumb-stage is a label")
}

fn scrolled_and_clipped_stage() -> Element {
    rsx! {
        div { id: "root", style: "width: 700px;",
            div {
                id: "clip-box",
                style: "overflow: hidden; width: 220px; height: 36px; margin: 20px;",
                select { id: "fx-clipped", style: "width: 180px;",
                    for row in 0..40 {
                        option { key: "{row}", id: "fx-c-{row}", value: "{row}", "Clip {row}" }
                    }
                }
            }
            div { id: "spacer", style: "height: 900px;" }
            select { id: "fx-far", style: "width: 180px;",
                for row in 0..40 {
                    option { key: "{row}", id: "fx-f-{row}", value: "{row}", "Far {row}" }
                }
            }
            div { id: "tail", style: "height: 600px;" }
        }
    }
}

fn hold_scrolled_and_clipped(incremental: bool) -> Session {
    let options = stand::options(incremental);
    Session::start("select-thumb-extra", move || {
        blitz_test_harness::Harness::from_vdom(VirtualDom::new(scrolled_and_clipped_stage), options)
    })
    .expect("select-thumb-extra is a label")
}

#[track_caller]
fn act(session: &mut Session, call: &Call, mode: &str) -> SnapshotDiff {
    raw_act(session, call)
        .unwrap_or_else(|| panic!("{mode}: expected acting outcome"))
        .diff
}

fn thumb_y(session: &Session) -> Option<f64> {
    session
        .harness()
        .base()
        .select_list_view()
        .and_then(|view| view.thumb)
        .map(|thumb| thumb.y)
}

fn first_visible_row(session: &Session) -> Option<String> {
    let base = session.harness().base();
    let view = base.select_list_view()?;
    let first = view.rows.first()?;
    Some(first.label.clone())
}

fn highlighted_option(session: &Session) -> Option<String> {
    let snap = session.harness().doc.snapshot();
    snap.nodes()
        .find(|node| node.state.highlighted)
        .map(|node| node.id.clone())
}

fn select_value(session: &Session, selector: &str) -> Option<String> {
    let node = session.harness().node(selector);
    session.harness().base().select_value(node)
}

fn pointer_event(
    x: f32,
    y: f32,
    button: MouseEventButton,
    buttons: MouseEventButtons,
) -> BlitzPointerEvent {
    BlitzPointerEvent {
        id: BlitzPointerId::MOUSE,
        is_primary: true,
        coords: PointerCoords {
            page_x: x,
            page_y: y,
            screen_x: x,
            screen_y: y,
            client_x: x,
            client_y: y,
        },
        button,
        buttons,
        mods: Modifiers::empty(),
        details: PointerDetails::default(),
        element: Point::default(),
        active_pointers: Default::default(),
    }
}

#[test]
fn non_overflowing_and_closed_selects_expose_no_thumb() {
    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let mut session = hold_stage(Arc::default(), incremental);

        // Closed long select exposes no thumb.
        let snap = session.harness().doc.snapshot();
        assert!(
            snap.get("fx-long///thumb").is_none(),
            "{mode}: closed long select has no thumb"
        );

        // Open short (non-overflowing) select exposes no thumb.
        act(&mut session, &click("fx-short"), &mode);
        let snap = session.harness().doc.snapshot();
        assert!(
            snap.get("fx-short///thumb").is_none(),
            "{mode}: non-overflowing open select has no thumb"
        );

        // Flight Booker 2-option `#flight-type` exposes no thumb when opened.
        let (mut flight, _) = hold(LeanTask::FlightBooker, incremental);
        act(&mut flight, &click("flight-type"), &mode);
        let snap = flight.harness().doc.snapshot();
        assert!(
            snap.get("flight-type///thumb").is_none(),
            "{mode}: flight booker 2-option select has no thumb"
        );
    }
}

#[test]
fn overflowing_open_select_exposes_thumb_across_snapshot_diff_graph_actions_layout_and_lint() {
    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let mut session = hold_stage(Arc::default(), incremental);

        // Open long select -> diff adds `fx-long///thumb`.
        let open_diff = act(&mut session, &click("fx-long"), &mode);
        assert!(
            open_diff.added.iter().any(|n| n.id == "fx-long///thumb"),
            "{mode}: opening long select adds thumb node"
        );

        // Snapshot exposes Role::ScrollBar, fixed engine name "Scroll thumb", enabled, bounds.
        let snap = session.harness().doc.snapshot();
        let thumb_node = snap
            .get("fx-long///thumb")
            .unwrap_or_else(|| panic!("{mode}: snapshot lists thumb node"));
        assert_eq!(thumb_node.role, Role::ScrollBar, "{mode}: thumb role");
        assert_eq!(thumb_node.name, "Scroll thumb", "{mode}: fixed engine name");
        assert_eq!(
            thumb_node.state.enabled,
            Some(true),
            "{mode}: thumb enabled"
        );
        assert!(!thumb_node.state.clickable, "{mode}: thumb not clickable");
        let view_thumb = session
            .harness()
            .base()
            .select_list_view()
            .and_then(|v| v.thumb)
            .unwrap_or_else(|| panic!("{mode}: select_list_view has thumb"));
        assert_eq!(thumb_node.bounds, view_thumb, "{mode}: bounds match view");

        // Graph lists thumb owned by `fx-long` with zero handlers or reads.
        let Ok(Outcome::Graphed { graph: ui_graph }) = session.run(&graph()) else {
            panic!("{mode}: graph answers");
        };
        let graph_thumb = ui_graph
            .nodes
            .iter()
            .find(|n| n.id == "fx-long///thumb")
            .unwrap_or_else(|| panic!("{mode}: graph lists thumb"));
        assert_eq!(
            graph_thumb.owner.as_deref(),
            Some("fx-long"),
            "{mode}: graph owner is select"
        );
        assert!(graph_thumb.handlers.is_empty(), "{mode}: no thumb handlers");
        assert!(graph_thumb.reads.is_empty(), "{mode}: no thumb reads");

        // Actions lists thumb with exact verb parity against `Session::run`.
        let Ok(Outcome::Actions { nodes }) = session.run(&actions()) else {
            panic!("{mode}: actions answers");
        };
        let act_thumb = nodes
            .iter()
            .find(|n| n.id == "fx-long///thumb")
            .unwrap_or_else(|| panic!("{mode}: actions lists thumb"));
        assert_eq!(act_thumb.owner.as_deref(), Some("fx-long"));
        assert!(!act_thumb.keyed);
        let verb_cause = |verb: &str| {
            act_thumb
                .verbs
                .iter()
                .find(|v| v.verb == verb)
                .map(|v| v.cause)
        };
        assert_eq!(verb_cause("drag"), Some(None), "{mode}: drag accepted");
        assert_eq!(verb_cause("click"), Some(None), "{mode}: click accepted");
        assert_eq!(verb_cause("layout"), Some(None), "{mode}: layout accepted");
        for rejected_verb in ["type", "scroll", "screenshot", "canvas"] {
            assert_eq!(
                verb_cause(rejected_verb),
                Some(Some(Cause::NotFound)),
                "{mode}: {rejected_verb} reads not-found"
            );
        }
        // Verify direct `Session::run` matches those four NotFound refusals.
        for call in [
            type_into("fx-long///thumb", "a"),
            scroll("fx-long///thumb"),
            screenshot_of("fx-long///thumb"),
            canvas("fx-long///thumb"),
        ] {
            assert_eq!(
                refused(&mut session, &call),
                Some(Cause::NotFound),
                "{mode}: direct verb call agrees with actions"
            );
        }

        // Layout returns Placer::Engine(PlacedBy::SelectList).
        let Ok(Outcome::Layout { explanation: expl }) = session.run(&layout("fx-long///thumb"))
        else {
            panic!("{mode}: layout answers");
        };
        let select_bounds = snap.get("fx-long").expect("select in snapshot").bounds;
        let snap64 = |v: f64| (v * 64.0).round() / 64.0;
        assert_eq!(
            expl.placed.placer,
            Placer::Engine(PlacedBy::SelectList),
            "{mode}: placer is SelectList"
        );
        assert_eq!(expl.placed.container.as_deref(), Some("fx-long"));
        assert_eq!(
            expl.placed.at,
            (
                snap64(view_thumb.x - select_bounds.x),
                snap64(view_thumb.y - select_bounds.y),
            ),
            "{mode}: snapped offset from select"
        );
        assert!(expl.shifts.is_empty(), "{mode}: no shifts on overlay thumb");
        assert_eq!(expl.width.by, SizeCause::Layout);
        assert_eq!(expl.height.by, SizeCause::Layout);

        // Lint emits zero findings for the thumb.
        let Ok(Outcome::Linted { findings }) = session.run(&lint()) else {
            panic!("{mode}: lint answers");
        };
        assert!(
            !findings.iter().any(|f| f.id == "fx-long///thumb"),
            "{mode}: lint reports no spurious finding on thumb"
        );

        // Closing removes the thumb in diff.
        let close_diff = act(&mut session, &press("escape", false), &mode);
        assert!(
            close_diff.removed.iter().any(|id| id == "fx-long///thumb"),
            "{mode}: closing list removes thumb"
        );
    }
}

#[test]
fn dragging_thumb_scrolls_across_offsets_targets_steps_clamping_drift_and_noop() {
    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let widget_events = Arc::new(AtomicUsize::new(0));
        let mut session = hold_stage(widget_events.clone(), incremental);

        act(&mut session, &click("fx-long"), &mode);
        let initial_y = thumb_y(&session).expect("thumb present");
        let initial_row = first_visible_row(&session);
        let initial_highlight = highlighted_option(&session);
        assert_eq!(select_value(&session, "#fx-long").as_deref(), Some("0"));

        // 0px drag and `click` on thumb keep list open, scroll_y/highlight/selection unchanged.
        act(&mut session, &drag_by("fx-long///thumb", 0, 0), &mode);
        assert_eq!(thumb_y(&session), Some(initial_y), "{mode}: 0px drag no-op");
        assert_eq!(highlighted_option(&session), initial_highlight);
        assert_eq!(select_value(&session, "#fx-long").as_deref(), Some("0"));

        act(&mut session, &click("fx-long///thumb"), &mode);
        assert_eq!(
            session.harness().base().open_select(),
            Some(session.harness().node("#fx-long")),
            "{mode}: click on thumb keeps list open"
        );
        assert_eq!(
            thumb_y(&session),
            Some(initial_y),
            "{mode}: click on thumb no-op"
        );
        assert_eq!(highlighted_option(&session), initial_highlight);
        assert_eq!(select_value(&session, "#fx-long").as_deref(), Some("0"));

        // Drag downward by offset -> thumb moves down, Bounds changed in diff, list stays open.
        let down_diff = act(&mut session, &drag_by("fx-long///thumb", 0, 80), &mode);
        let after_down = thumb_y(&session).expect("thumb present after drag");
        assert!(after_down > initial_y + 40.0, "{mode}: thumb scrolled down");
        assert_ne!(
            first_visible_row(&session),
            initial_row,
            "{mode}: visible rows scrolled"
        );
        assert!(
            down_diff
                .changed
                .iter()
                .any(|c| c.id == "fx-long///thumb" && c.differs.contains(&Reading::Bounds)),
            "{mode}: diff reports thumb Bounds change"
        );
        assert_eq!(highlighted_option(&session), initial_highlight);
        assert_eq!(select_value(&session, "#fx-long").as_deref(), Some("0"));

        // Drag upward by negative offset -> returns to top.
        act(&mut session, &drag_by("fx-long///thumb", 0, -80), &mode);
        let after_up = thumb_y(&session).expect("thumb present");
        assert!(
            (after_up - initial_y).abs() < 1.0,
            "{mode}: negative dy scrolls back to top"
        );

        // Drag to another element (`fx-target`) scrolls down cleanly without closing or selecting.
        act(
            &mut session,
            &drag_to("fx-long///thumb", "fx-target"),
            &mode,
        );
        let after_to = thumb_y(&session).expect("thumb present after drag to target");
        assert!(
            after_to > initial_y + 40.0,
            "{mode}: drag to target scrolled"
        );
        assert_eq!(select_value(&session, "#fx-long").as_deref(), Some("0"));

        // Step-count invariance: steps = 1, 10, 100 land on identical thumb y.
        let mut landed = Vec::new();
        for steps in [1, 10, 100] {
            let mut s = hold_stage(Arc::default(), incremental);
            act(&mut s, &click("fx-long"), &mode);
            act(
                &mut s,
                &drag_by_steps("fx-long///thumb", 0, 90, steps),
                &mode,
            );
            landed.push(thumb_y(&s).expect("thumb after stepped drag"));
        }
        assert!(
            (landed[0] - landed[1]).abs() < 1e-6 && (landed[1] - landed[2]).abs() < 1e-6,
            "{mode}: steps 1, 10, 100 land identically"
        );

        // Clamping at bottom and top (past bounds and back).
        let mut clamp_session = hold_stage(Arc::default(), incremental);
        act(&mut clamp_session, &click("fx-long"), &mode);
        let top_y = thumb_y(&clamp_session).expect("top thumb y");
        act(
            &mut clamp_session,
            &drag_by("fx-long///thumb", 0, 420),
            &mode,
        );
        let view_bottom = clamp_session
            .harness()
            .base()
            .select_list_view()
            .expect("list still open at bottom");
        let bottom_thumb = view_bottom.thumb.expect("thumb at bottom");
        let expected_bottom_y =
            view_bottom.scrollport.y + view_bottom.scrollport.height - bottom_thumb.height;
        assert!(
            (bottom_thumb.y - expected_bottom_y).abs() < 1.0,
            "{mode}: thumb clamped at bottom of scrollport"
        );
        act(
            &mut clamp_session,
            &drag_by("fx-long///thumb", 0, -300),
            &mode,
        );
        let back_top_y = thumb_y(&clamp_session).expect("thumb back at top");
        assert!(
            (back_top_y - top_y).abs() < 1.0,
            "{mode}: thumb clamped back to top"
        );

        // Horizontal drift far outside popup, directly over custom widget (`x ~ 480`) and iframe
        // (`x ~ 640`): widget receives zero hijacked events, thumb still scrolls, drag ends cleanly.
        let before_widget_events = widget_events.load(Ordering::SeqCst);
        act(&mut session, &drag_by("fx-long///thumb", 0, -280), &mode);
        let reset_y = thumb_y(&session).expect("reset thumb y");
        // Drift onto custom widget (+300px right, +70px down)
        act(&mut session, &drag_by("fx-long///thumb", 300, 70), &mode);
        let drifted_widget_y = thumb_y(&session).expect("drifted over widget");
        assert!(
            drifted_widget_y > reset_y + 40.0,
            "{mode}: drag drifting over custom widget scrolled"
        );
        assert_eq!(
            widget_events.load(Ordering::SeqCst),
            before_widget_events,
            "{mode}: custom widget did not hijack thumb drag"
        );
        assert!(
            !session
                .harness()
                .base()
                .is_select_list_thumb_dragging(session.harness().node("#fx-long")),
            "{mode}: drag state cleared after release over widget"
        );
        // Drift onto iframe (+460px right, +50px down)
        act(&mut session, &drag_by("fx-long///thumb", 460, 50), &mode);
        let drifted_iframe_y = thumb_y(&session).expect("drifted over iframe");
        assert!(
            drifted_iframe_y > drifted_widget_y + 20.0,
            "{mode}: drag drifting over iframe scrolled"
        );
        assert!(
            !session
                .harness()
                .base()
                .is_select_list_thumb_dragging(session.harness().node("#fx-long")),
            "{mode}: drag state cleared after release over iframe"
        );
    }
}

#[test]
fn mid_drag_close_removal_cancel_scrolled_viewport_and_clipped_ancestor() {
    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");

        // 1. Mid-drag close_select_list clears drag mode cleanly with zero panic.
        let mut session = hold_stage(Arc::default(), incremental);
        act(&mut session, &click("fx-long"), &mode);
        let select = session.harness().node("#fx-long");
        let thumb = session
            .harness()
            .base()
            .select_list_view()
            .and_then(|v| v.thumb)
            .expect("thumb present");
        let cx = (thumb.x + thumb.width / 2.0) as f32;
        let cy = (thumb.y + thumb.height / 2.0) as f32;
        session.harness_mut().doc.handle_ui_event(UiEvent::untimed(
            blitz_traits::events::UiEventData::PointerDown(pointer_event(
                cx,
                cy,
                MouseEventButton::Main,
                MouseEventButtons::Primary,
            )),
        ));
        assert!(
            session
                .harness()
                .base()
                .is_select_list_thumb_dragging(select),
            "{mode}: thumb drag active after pointerdown"
        );
        session.harness_mut().base_mut().close_select_list();
        assert!(
            !session
                .harness()
                .base()
                .is_select_list_thumb_dragging(select),
            "{mode}: close_select_list clears drag mode"
        );
        session.harness_mut().doc.handle_ui_event(UiEvent::untimed(
            blitz_traits::events::UiEventData::PointerMove(pointer_event(
                cx,
                cy + 50.0,
                MouseEventButton::Main,
                MouseEventButtons::Primary,
            )),
        ));
        session.harness_mut().doc.handle_ui_event(UiEvent::untimed(
            blitz_traits::events::UiEventData::PointerUp(pointer_event(
                cx,
                cy + 50.0,
                MouseEventButton::Main,
                MouseEventButtons::None,
            )),
        ));

        // 2. PointerCancel during active thumb drag clears drag mode cleanly.
        act(&mut session, &click("fx-long"), &mode);
        session.harness_mut().doc.handle_ui_event(UiEvent::untimed(
            blitz_traits::events::UiEventData::PointerDown(pointer_event(
                cx,
                cy,
                MouseEventButton::Main,
                MouseEventButtons::Primary,
            )),
        ));
        assert!(
            session
                .harness()
                .base()
                .is_select_list_thumb_dragging(select)
        );
        session.harness_mut().doc.handle_ui_event(UiEvent::untimed(
            blitz_traits::events::UiEventData::PointerCancel(pointer_event(
                cx,
                cy + 20.0,
                MouseEventButton::Main,
                MouseEventButtons::None,
            )),
        ));
        assert!(
            !session
                .harness()
                .base()
                .is_select_list_thumb_dragging(select),
            "{mode}: PointerCancel clears drag mode"
        );

        // 3. Removing `<select>` mid-drag clears drag mode cleanly with zero panic.
        session.harness_mut().doc.handle_ui_event(UiEvent::untimed(
            blitz_traits::events::UiEventData::PointerDown(pointer_event(
                cx,
                cy,
                MouseEventButton::Main,
                MouseEventButtons::Primary,
            )),
        ));
        assert!(
            session
                .harness()
                .base()
                .is_select_list_thumb_dragging(select)
        );
        let remove_btn = session.harness().node("#fx-remove");
        let remove_rect = session
            .harness()
            .base()
            .get_client_bounding_rect(remove_btn)
            .expect("remove button rect");
        let rx = (remove_rect.x + remove_rect.width / 2.0) as f32;
        let ry = (remove_rect.y + remove_rect.height / 2.0) as f32;
        // Fire DOM click on remove button while thumb drag is active.
        session.harness_mut().click_at(rx, ry);
        assert!(
            session.harness().base().open_select().is_none(),
            "{mode}: removing select closes list"
        );
        assert!(
            !session
                .harness()
                .base()
                .is_select_list_thumb_dragging(select),
            "{mode}: removing select clears drag mode"
        );
        session.harness_mut().doc.handle_ui_event(UiEvent::untimed(
            blitz_traits::events::UiEventData::PointerMove(pointer_event(
                cx,
                cy + 60.0,
                MouseEventButton::Main,
                MouseEventButtons::Primary,
            )),
        ));

        // 4. `<select>` inside an `overflow: hidden` clipping ancestor: overlay scrollport lets
        // `drag` succeed instead of falsely refusing `OffScreen`.
        let mut extra = hold_scrolled_and_clipped(incremental);
        act(&mut extra, &click("fx-clipped"), &mode);
        let clipped_before = thumb_y(&extra).expect("clipped select thumb present");
        act(&mut extra, &drag_by("fx-clipped///thumb", 0, 80), &mode);
        let clipped_after = thumb_y(&extra).expect("clipped select thumb after drag");
        assert!(
            clipped_after > clipped_before + 40.0,
            "{mode}: thumb drag succeeds inside overflow:hidden ancestor"
        );
        act(&mut extra, &press("escape", false), &mode);

        // 5. Scrolled viewport coordinate consistency.
        act(&mut extra, &scroll("fx-far"), &mode);
        assert!(
            extra.harness().base().viewport_scroll().y > 0.0,
            "{mode}: viewport scrolled"
        );
        act(&mut extra, &click("fx-far"), &mode);
        let far_before = thumb_y(&extra).expect("scrolled-viewport thumb present");
        act(&mut extra, &drag_by("fx-far///thumb", 0, 80), &mode);
        let far_after = thumb_y(&extra).expect("scrolled-viewport thumb after drag");
        assert!(
            far_after > far_before + 40.0,
            "{mode}: thumb drag works accurately in scrolled viewport"
        );
    }
}

#[test]
fn thumb_refusals_and_coverage_non_canvas_guard() {
    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let mut session = hold_stage(Arc::default(), incremental);

        // Before ever seeing `fx-long///thumb` -> NotFound.
        let (cause, unchanged) =
            refused_unchanged(&mut session, &drag_by("fx-long///thumb", 0, 40));
        assert!(
            cause == Some(Cause::NotFound) && unchanged,
            "{mode}: unseen closed thumb is NotFound"
        );

        // Non-overflowing open select -> NotFound.
        act(&mut session, &click("fx-short"), &mode);
        let (cause, unchanged) =
            refused_unchanged(&mut session, &drag_by("fx-short///thumb", 0, 40));
        assert!(
            cause == Some(Cause::NotFound) && unchanged,
            "{mode}: non-overflowing thumb is NotFound"
        );
        act(&mut session, &press("escape", false), &mode);

        // Open `fx-long` (seen), then close -> Stale.
        act(&mut session, &click("fx-long"), &mode);
        assert!(session.run(&snapshot()).is_ok());
        // Offset destination outside viewport while open -> OffScreen.
        let (cause, unchanged) =
            refused_unchanged(&mut session, &drag_by("fx-long///thumb", 0, 2000));
        assert!(
            cause == Some(Cause::OffScreen) && unchanged,
            "{mode}: out-of-viewport drag offset is OffScreen"
        );
        act(&mut session, &press("escape", false), &mode);
        let (cause, unchanged) =
            refused_unchanged(&mut session, &drag_by("fx-long///thumb", 0, 40));
        assert!(
            cause == Some(Cause::Stale) && unchanged,
            "{mode}: closed previously-seen thumb is Stale"
        );

        // Re-opening restores live resolution.
        act(&mut session, &click("fx-long"), &mode);
        let before = thumb_y(&session).expect("re-opened thumb present");
        act(&mut session, &drag_by("fx-long///thumb", 0, 60), &mode);
        let after = thumb_y(&session).expect("re-opened thumb moved");
        assert!(after > before + 30.0, "{mode}: re-opened thumb drags again");

        // Handler coverage guard: `fx-long` carries `onclick`, yet `fx-long///thumb` MUST NOT
        // synthesize a spurious unexercised `click` handler requirement.
        #[cfg(unix)]
        {
            let dir = session_common::state_dir(&format!("thumb-cov-{incremental}"));
            let calls = [
                click("fx-long"),
                drag_by("fx-long///thumb", 0, 60),
                snapshot(),
            ];
            let bytes = session_common::record_check(
                &dir,
                || hold_stage(Arc::default(), incremental),
                &calls,
                &mode,
            );
            let check = Check::from_bytes(&bytes).expect("recorded check parses");
            let cov = handler_coverage(&[check], || Ok(hold_stage(Arc::default(), incremental)))
                .expect("handler coverage runs");
            assert_eq!(cov.held, 1, "{mode}: coverage replay held");
            assert!(
                !cov.unexercised.iter().any(|h| h.id == "fx-long///thumb"),
                "{mode}: select thumb never synthesizes a coverage click handler"
            );
        }
    }
}

#[test]
fn thumb_drag_round_trips_over_recording_and_mcp() {
    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");

        // MCP parity against direct Session::run.
        let requests = [
            tool_call(1, "start", r#"{"app":"stage"}"#),
            tool_call(2, "click", r#"{"id":"fx-long"}"#),
            tool_call(
                3,
                "drag",
                r#"{"id":"fx-long///thumb","dx":0,"dy":80,"steps":5}"#,
            ),
            tool_call(4, "layout", r#"{"id":"fx-long///thumb"}"#),
            tool_call(5, "stop", "{}"),
        ];
        let replies = serve_lines(&requests, &["stage"], move |app: &str| {
            let options = stand::options(incremental);
            Session::start(app, move || {
                let vdom = VirtualDom::new_with_props(select_stage, Arc::default());
                blitz_test_harness::Harness::from_vdom(vdom, options)
            })
            .map_err(|_| SessionError::InvalidLabel)
        });
        assert_eq!(replies.len(), 5, "{mode}: one MCP reply per call");

        let mut direct = hold_stage(Arc::default(), incremental);
        let direct_open = direct
            .run(&click("fx-long"))
            .expect("direct open")
            .to_json();
        let direct_drag = direct
            .run(&drag_by_steps("fx-long///thumb", 0, 80, 5))
            .expect("direct thumb drag")
            .to_json();
        let direct_layout = direct
            .run(&layout("fx-long///thumb"))
            .expect("direct thumb layout")
            .to_json();
        assert_eq!(mcp_tool_result(&replies[1]), (false, direct_open));
        assert_eq!(mcp_tool_result(&replies[2]), (false, direct_drag));
        assert_eq!(mcp_tool_result(&replies[3]), (false, direct_layout));

        // Recording & replay (`format: 1`).
        #[cfg(unix)]
        {
            let dir = session_common::state_dir(&format!("thumb-rec-{incremental}"));
            let calls = [
                click("fx-long"),
                drag_by_steps("fx-long///thumb", 0, 80, 5),
                snapshot(),
            ];
            let bytes = session_common::record_check(
                &dir,
                || hold_stage(Arc::default(), incremental),
                &calls,
                &mode,
            );
            let check = Check::from_bytes(&bytes).expect("recorded thumb check parses");
            let mut fresh = hold_stage(Arc::default(), incremental);
            let replay = check.replay(&mut fresh);
            assert!(
                replay.holds() && replay.ran() == calls.len(),
                "{mode}: recorded thumb drag check replays cleanly"
            );
        }
    }
}

#[cfg(unix)]
const SOCKET_DIR: &str = "st-drag";

#[cfg(unix)]
#[test]
#[ignore = "spawned as a socket host by thumb_drag_crosses_the_unix_socket"]
fn thumb_drag_socket_host() {
    let session = hold_stage(Arc::default(), true);
    escher_driver::serve(
        &session_common::state_dir(SOCKET_DIR),
        session,
        std::time::Duration::from_secs(60),
    )
    .expect("thumb drag socket host serves until stopped");
}

#[cfg(unix)]
#[test]
fn thumb_drag_crosses_the_unix_socket() {
    let dir = session_common::state_dir(SOCKET_DIR);
    session_common::clear(&dir);
    let started = escher_driver::start(
        &dir,
        session_common::host_command("thumb_drag_socket_host"),
        session_common::READY,
    )
    .expect("thumb drag socket host starts");
    let mut host = session_common::Host::new(started.child);

    let mut direct = hold_stage(Arc::default(), true);
    let open_call = click("fx-long");
    let drag_call = drag_by_steps("fx-long///thumb", 0, 80, 5);
    let expected_open = direct.run(&open_call).expect("direct open").to_json();
    let expected_drag = direct.run(&drag_call).expect("direct drag").to_json();

    let ans_open = escher_driver::call(&dir, &open_call).expect("socket open answers");
    assert!(
        ans_open.accepted && ans_open.json == expected_open,
        "socket open matches direct run"
    );
    let ans_drag = escher_driver::call(&dir, &drag_call).expect("socket drag answers");
    assert!(
        ans_drag.accepted && ans_drag.json == expected_drag,
        "socket thumb drag matches direct run"
    );

    assert!(
        escher_driver::stop(&dir).is_ok(),
        "thumb drag socket host stops"
    );
    assert_eq!(
        host.exit_code(),
        Some(0),
        "thumb drag socket host exits 0 after stop"
    );
}
