//! Pan and zoom under CSS transforms across DOM controls and canvas-declared virtual nodes on
//! the headless stand's `PanZoomPage` (`seven_guis::stand::boot_pan_zoom`). Proves `matrix#v040-13`
//! (transformed bounds, hits, clicks, drags, inverse-transformed widget pointer events, `layout`
//! `bounds` vs `laid_out`/`placed.at` + `ShiftBy::Transform`, non-invertible `scale(0)` safety,
//! in-process `Harness::wheel_at` zoom, deterministic 200-node work/hit stability, and release-mode
//! 200-node wall-clock performance budget with an in-path slowdown red-control) and closes the
//! final carried `off-screen` stand clause of `matrix#v040-11` (panned canvas virtual node refused
//! `Cause::OffScreen` on `click`, `drag`, and `actions`, both in-process and over Unix socket).
//! Every interactive case runs in both layout modes (`incremental = false | true`). Failure
//! messages carry layout mode and case labels only — never element ids or screen coordinates.

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use blitz_dom::node::ComputedStyles;
use blitz_dom::{BoundingRect, VirtualNodeDeclaration, VirtualNodeRole, Widget};
use blitz_traits::events::{
    BlitzPointerEvent, BlitzPointerId, DomEvent, DomEventData, EventDispatchSource,
    MouseEventButton, MouseEventButtons, Point, PointerCoords, PointerDetails, UiEvent,
};
use dioxus::prelude::*;
use dioxus_native_dom::{CustomWidgetAttr, ShiftBy};
use escher_driver::{Cause, Placer, Session};
use seven_guis::stand;

mod session_common;
use session_common::{
    act, actioned, actions, click, drag_by_steps, explained, layout, lint, linted, refused,
    snapshot,
};

/// Fixed release-mode wall-clock budget (ms per pan+zoom+snapshot+hit cycle at 200 nodes),
/// calibrated from real `--release` measurements on this surface with bounded headroom.
const RELEASE_PAN_ZOOM_BUDGET_MS: f64 = 50.0;

/// Deterministic in-path per-node work iterations injected via `stand::boot_pan_zoom_with_work`
/// exclusively in the release slowdown red-control test so the measured surface honestly trips
/// `RELEASE_PAN_ZOOM_BUDGET_MS`.
const SLOWDOWN_WORK_PER_NODE: usize = 250_000;

fn check_release_pan_zoom_budget(median_ms: f64) -> Result<(), String> {
    if !median_ms.is_finite() {
        return Err("median cycle latency is not finite".to_string());
    }
    if median_ms <= RELEASE_PAN_ZOOM_BUDGET_MS {
        Ok(())
    } else {
        Err(format!(
            "release median cycle latency {median_ms:.2} ms exceeded budget {RELEASE_PAN_ZOOM_BUDGET_MS:.2} ms"
        ))
    }
}

fn hold_pan_zoom(incremental: bool) -> Session {
    Session::start("pan-zoom", move || {
        stand::boot_pan_zoom(stand::options(incremental))
    })
    .expect("pan-zoom is a label")
}

fn hold_pan_zoom_nodes(
    node_count: usize,
    extra_work_per_node: usize,
    incremental: bool,
) -> Session {
    Session::start("pan-zoom", move || {
        stand::boot_pan_zoom_with_work(node_count, extra_work_per_node, stand::options(incremental))
    })
    .expect("pan-zoom is a label")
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

fn snap_name(session: &Session, id: &str) -> String {
    let snap = session.harness().doc.snapshot();
    snap.get(id)
        .expect("expected node in snapshot")
        .name
        .clone()
}

fn close(actual: f64, expected: f64) -> bool {
    (actual - expected).abs() < 0.75
}

#[test]
fn pan_zoom_dom_targets_transformed_read_click_layout_and_off_screen() {
    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let mut session = hold_pan_zoom(incremental);

        assert!(
            session.harness().doc.unkeyed_actionable().is_empty(),
            "{mode}: every actionable element carries an author key"
        );
        let findings = linted(&mut session, &lint()).expect("lint succeeds");
        assert!(
            findings.is_empty(),
            "{mode}: pan/zoom boots with zero lint findings"
        );

        let (x0, y0, w0, h0) = snap_bounds(&session, "pz-node-0");
        assert!(
            close(w0, 76.0) && close(h0, 28.0),
            "{mode}: initial DOM target size matches authored dimensions"
        );

        // Pan by (+60, +30) via unobstructed viewport centre drag.
        let panned = act(&mut session, &drag_by_steps("pz-viewport", 60, 30, 5))
            .expect("viewport pan drag succeeds");
        assert!(panned.settled, "{mode}: pan drag settles");
        let (px, py, pw, ph) = snap_bounds(&session, "pz-node-0");
        assert!(
            close(px, x0 + 60.0) && close(py, y0 + 30.0) && close(pw, 76.0) && close(ph, 28.0),
            "{mode}: panned DOM target bounds move by drag delta"
        );

        let clicked = act(&mut session, &click("pz-node-0")).expect("panned click accepted");
        assert!(clicked.settled, "{mode}: panned click settles");
        assert!(
            session.harness().text_content("#pz-hits") == "hits=1 last=pz-node-0",
            "{mode}: click on panned DOM target lands"
        );

        let reading = explained(&mut session, &layout("pz-node-0")).expect("layout succeeds");
        assert!(
            close(reading.bounds.x, x0 + 60.0)
                && close(reading.bounds.y, y0 + 30.0)
                && close(reading.laid_out.x, x0)
                && close(reading.laid_out.y, y0)
                && reading.shifts.iter().any(|s| s.by == ShiftBy::Transform),
            "{mode}: panned DOM target layout separates transformed bounds from laid_out"
        );

        // Zoom in to 2.0x.
        assert!(
            act(&mut session, &click("pz-zoom-in")).is_some_and(|a| a.settled),
            "{mode}: zoom in settles"
        );
        let (_, _, w2, h2) = snap_bounds(&session, "pz-node-0");
        assert!(
            close(w2, 152.0) && close(h2, 56.0),
            "{mode}: 2x zoom doubles DOM target bounds"
        );
        assert!(
            act(&mut session, &click("pz-node-1")).is_some_and(|a| a.settled),
            "{mode}: click on 2x zoomed DOM target lands"
        );
        assert!(
            session.harness().text_content("#pz-hits") == "hits=2 last=pz-node-1",
            "{mode}: 2x zoomed DOM click updates counter"
        );

        // Zoom out twice to 0.5x.
        assert!(
            act(&mut session, &click("pz-zoom-out")).is_some_and(|a| a.settled),
            "{mode}: first zoom out settles"
        );
        assert!(
            act(&mut session, &click("pz-zoom-out")).is_some_and(|a| a.settled),
            "{mode}: second zoom out settles"
        );
        let (_, _, wh, hh) = snap_bounds(&session, "pz-node-0");
        assert!(
            close(wh, 38.0) && close(hh, 14.0),
            "{mode}: 0.5x zoom halves DOM target bounds"
        );
        assert!(
            act(&mut session, &click("pz-node-0")).is_some_and(|a| a.settled),
            "{mode}: click on 0.5x zoomed DOM target lands"
        );
        assert!(
            session.harness().text_content("#pz-hits") == "hits=3 last=pz-node-0",
            "{mode}: 0.5x zoomed DOM click updates counter"
        );

        // Reset, then rotate 90deg.
        assert!(
            act(&mut session, &click("pz-reset")).is_some_and(|a| a.settled),
            "{mode}: reset settles"
        );
        assert!(
            act(&mut session, &click("pz-rotate")).is_some_and(|a| a.settled),
            "{mode}: rotate 90deg settles"
        );
        let (_, _, wr, hr) = snap_bounds(&session, "pz-node-0");
        assert!(
            close(wr, 28.0) && close(hr, 76.0),
            "{mode}: 90deg rotation swaps DOM target width and height"
        );
        assert!(
            act(&mut session, &click("pz-node-0")).is_some_and(|a| a.settled),
            "{mode}: click on rotated DOM target lands"
        );
        assert!(
            session.harness().text_content("#pz-hits") == "hits=1 last=pz-node-0",
            "{mode}: rotated DOM click updates counter"
        );
        let rot_reading = explained(&mut session, &layout("pz-node-0")).expect("layout succeeds");
        assert!(
            close(rot_reading.laid_out.width, 76.0)
                && close(rot_reading.laid_out.height, 28.0)
                && rot_reading
                    .shifts
                    .iter()
                    .any(|s| s.by == ShiftBy::Transform),
            "{mode}: rotated DOM layout preserves untransformed laid_out size"
        );

        // Reset, then pan DOM target outside overflow:hidden viewport.
        assert!(
            act(&mut session, &click("pz-reset")).is_some_and(|a| a.settled),
            "{mode}: second reset settles"
        );
        assert!(
            act(&mut session, &drag_by_steps("pz-viewport", -260, 0, 4)).is_some_and(|a| a.settled),
            "{mode}: pan off-screen settles"
        );
        assert!(
            refused(&mut session, &click("pz-node-0")) == Some(Cause::OffScreen),
            "{mode}: panned-out DOM target is refused off-screen"
        );
    }
}

#[test]
fn pan_zoom_canvas_virtual_nodes_transformed_click_drag_layout_and_refusals() {
    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let mut session = hold_pan_zoom(incremental);

        let (vx0, vy0, vw0, vh0) = snap_bounds(&session, "pz-canvas///v0");
        assert!(
            close(vw0, 60.0) && close(vh0, 32.0),
            "{mode}: initial virtual node size matches declaration"
        );

        // 1. Translated canvas virtual nodes.
        assert!(
            act(&mut session, &drag_by_steps("pz-viewport", 40, 20, 4)).is_some_and(|a| a.settled),
            "{mode}: translate drag settles"
        );
        let (tx, ty, tw, th) = snap_bounds(&session, "pz-canvas///v0");
        assert!(
            close(tx, vx0 + 40.0) && close(ty, vy0 + 20.0) && close(tw, 60.0) && close(th, 32.0),
            "{mode}: translated virtual node bounds shift by pan delta"
        );
        assert!(
            act(&mut session, &click("pz-canvas///v0")).is_some_and(|a| a.settled),
            "{mode}: click on translated virtual node settles"
        );
        assert!(
            snap_name(&session, "pz-canvas///v0") == "Canvas v0 hits=1 drags=0 local=40,24",
            "{mode}: translated canvas widget hears exact content-box centre"
        );

        // 2. Scaled 2.0x canvas virtual nodes: click, drag, and layout reading.
        assert!(
            act(&mut session, &click("pz-reset")).is_some_and(|a| a.settled),
            "{mode}: reset before 2x settles"
        );
        assert!(
            act(&mut session, &click("pz-zoom-in")).is_some_and(|a| a.settled),
            "{mode}: 2x zoom settles"
        );
        let (_, _, sw2, sh2) = snap_bounds(&session, "pz-canvas///v0");
        assert!(
            close(sw2, 120.0) && close(sh2, 64.0),
            "{mode}: 2x zoomed virtual node doubles snapshot size"
        );
        assert!(
            act(&mut session, &click("pz-canvas///v0")).is_some_and(|a| a.settled),
            "{mode}: click on 2x virtual node settles"
        );
        assert!(
            snap_name(&session, "pz-canvas///v0") == "Canvas v0 hits=1 drags=0 local=40,24",
            "{mode}: 2x zoomed canvas widget inverse-maps click to exact content-box centre"
        );
        assert!(
            act(&mut session, &drag_by_steps("pz-canvas///v1", 20, 10, 4))
                .is_some_and(|a| a.settled),
            "{mode}: drag on 2x virtual node settles"
        );
        // v1 centre is (110, 24); +20/+10 screen px at 2x scale is +10/+5 content-box px => (120, 29).
        assert!(
            snap_name(&session, "pz-canvas///v1") == "Canvas v1 hits=1 drags=1 local=120,29",
            "{mode}: 2x zoomed canvas widget inverse-maps drag release into content-box frame"
        );

        let v0_layout =
            explained(&mut session, &layout("pz-canvas///v0")).expect("virtual layout succeeds");
        assert!(
            matches!(
                v0_layout.placed.placer,
                Placer::App { ref canvas } if canvas == "pz-canvas"
            ) && close(v0_layout.bounds.width, 120.0)
                && close(v0_layout.bounds.height, 64.0)
                && close(v0_layout.laid_out.width, 60.0)
                && close(v0_layout.laid_out.height, 32.0)
                && close(v0_layout.placed.at.0, 16.0)
                && close(v0_layout.placed.at.1, 14.0)
                && close(v0_layout.width.px, 60.0)
                && close(v0_layout.height.px, 32.0)
                && v0_layout.shifts.iter().any(|s| s.by == ShiftBy::Transform),
            "{mode}: 2x virtual node layout separates transformed bounds from untransformed laid_out/at"
        );

        // Refusals under 2x transform: covered, disabled, stale.
        assert!(
            act(&mut session, &click("pz-toggle-cover")).is_some_and(|a| a.settled),
            "{mode}: toggle cover settles"
        );
        assert!(
            refused(&mut session, &click("pz-canvas///v0")) == Some(Cause::Covered),
            "{mode}: covered transformed virtual node is refused covered"
        );
        assert!(
            act(&mut session, &click("pz-toggle-cover")).is_some_and(|a| a.settled),
            "{mode}: clear cover settles"
        );

        assert!(
            act(&mut session, &click("pz-toggle-disable")).is_some_and(|a| a.settled),
            "{mode}: disable v1 settles"
        );
        assert!(
            refused(&mut session, &click("pz-canvas///v1")) == Some(Cause::Disabled),
            "{mode}: disabled transformed virtual node is refused disabled"
        );
        assert!(
            act(&mut session, &click("pz-toggle-disable")).is_some_and(|a| a.settled),
            "{mode}: re-enable v1 settles"
        );

        assert!(
            act(&mut session, &click("pz-toggle-hide")).is_some_and(|a| a.settled),
            "{mode}: hide v1 settles"
        );
        assert!(
            refused(&mut session, &click("pz-canvas///v1")) == Some(Cause::Stale),
            "{mode}: hidden previously-seen transformed virtual node is refused stale"
        );

        // 3. Scaled 0.5x canvas virtual nodes.
        assert!(
            act(&mut session, &click("pz-reset")).is_some_and(|a| a.settled),
            "{mode}: reset before 0.5x settles"
        );
        assert!(
            act(&mut session, &click("pz-zoom-out")).is_some_and(|a| a.settled),
            "{mode}: 0.5x zoom settles"
        );
        let (_, _, swh, shh) = snap_bounds(&session, "pz-canvas///v0");
        assert!(
            close(swh, 30.0) && close(shh, 16.0),
            "{mode}: 0.5x zoomed virtual node halves snapshot size"
        );
        assert!(
            act(&mut session, &click("pz-canvas///v0")).is_some_and(|a| a.settled),
            "{mode}: click on 0.5x virtual node settles"
        );
        assert!(
            snap_name(&session, "pz-canvas///v0") == "Canvas v0 hits=1 drags=0 local=40,24",
            "{mode}: 0.5x zoomed canvas widget inverse-maps click to exact content-box centre"
        );

        // 4. Rotated 90deg canvas virtual nodes.
        assert!(
            act(&mut session, &click("pz-reset")).is_some_and(|a| a.settled),
            "{mode}: reset before rotate settles"
        );
        assert!(
            act(&mut session, &click("pz-rotate")).is_some_and(|a| a.settled),
            "{mode}: 90deg rotate settles"
        );
        let (_, _, rw, rh) = snap_bounds(&session, "pz-canvas///v0");
        assert!(
            close(rw, 32.0) && close(rh, 60.0),
            "{mode}: 90deg rotated virtual node swaps snapshot width and height"
        );
        assert!(
            act(&mut session, &click("pz-canvas///v0")).is_some_and(|a| a.settled),
            "{mode}: click on 90deg rotated virtual node settles"
        );
        assert!(
            snap_name(&session, "pz-canvas///v0") == "Canvas v0 hits=1 drags=0 local=40,24",
            "{mode}: 90deg rotated canvas widget inverse-maps click to exact content-box centre"
        );
        let rot_layout =
            explained(&mut session, &layout("pz-canvas///v0")).expect("rotated layout succeeds");
        assert!(
            close(rot_layout.bounds.width, 32.0)
                && close(rot_layout.bounds.height, 60.0)
                && close(rot_layout.laid_out.width, 60.0)
                && close(rot_layout.laid_out.height, 32.0)
                && close(rot_layout.placed.at.0, 16.0)
                && close(rot_layout.placed.at.1, 14.0)
                && rot_layout.shifts.iter().any(|s| s.by == ShiftBy::Transform),
            "{mode}: rotated virtual node layout keeps unrotated laid_out and placed.at"
        );
    }
}

#[test]
fn panned_canvas_virtual_node_refused_off_screen() {
    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let mut session = hold_pan_zoom(incremental);

        // Precondition: v-far is initially clickable inside pz-viewport.
        assert!(
            act(&mut session, &click("pz-canvas///v-far")).is_some_and(|a| a.settled),
            "{mode}: v-far accepts click before panning off-screen"
        );

        // Pan viewport left so pz-canvas///v-far moves strictly outside pz-viewport's clip.
        assert!(
            act(&mut session, &drag_by_steps("pz-viewport", -260, 0, 4)).is_some_and(|a| a.settled),
            "{mode}: pan off-screen settles"
        );

        assert!(
            refused(&mut session, &click("pz-canvas///v-far")) == Some(Cause::OffScreen),
            "{mode}: panned-out virtual node refuses click off-screen"
        );
        assert!(
            refused(&mut session, &drag_by_steps("pz-canvas///v-far", 10, 0, 2))
                == Some(Cause::OffScreen),
            "{mode}: panned-out virtual node refuses drag off-screen"
        );

        let listed = actioned(&mut session, &actions()).expect("actions succeeds");
        let vfar = listed
            .iter()
            .find(|node| node.id == "pz-canvas///v-far")
            .expect("v-far is listed in actions");
        let click_cause = vfar
            .verbs
            .iter()
            .find(|v| v.verb == "click")
            .and_then(|v| v.cause);
        let drag_cause = vfar
            .verbs
            .iter()
            .find(|v| v.verb == "drag")
            .and_then(|v| v.cause);
        assert!(
            click_cause == Some(Cause::OffScreen) && drag_cause == Some(Cause::OffScreen),
            "{mode}: actions reports off-screen for click and drag on panned-out virtual node"
        );
    }
}

struct ScaleZeroWidget {
    heard_events: Arc<AtomicUsize>,
}

impl Widget for ScaleZeroWidget {
    fn handle_event(&mut self, _event: &UiEvent) {
        self.heard_events.fetch_add(1, Ordering::SeqCst);
    }

    fn paint(
        &mut self,
        _ctx: &mut dyn anyrender::RenderContext,
        _styles: &ComputedStyles,
        _width: u32,
        _height: u32,
        _scale: f64,
    ) -> anyrender::Scene {
        anyrender::Scene::new()
    }

    fn virtual_nodes(&self) -> Vec<VirtualNodeDeclaration> {
        vec![VirtualNodeDeclaration {
            key: "v0".to_string(),
            role: VirtualNodeRole::Button,
            name: "Collapsed node".to_string(),
            region: BoundingRect {
                x: 10.0,
                y: 10.0,
                width: 40.0,
                height: 24.0,
            },
            disabled: false,
            selected: None,
        }]
    }
}

#[derive(Props, Clone)]
struct ScaleZeroProps {
    heard_events: Arc<AtomicUsize>,
    dom_clicks: Arc<AtomicUsize>,
}

impl PartialEq for ScaleZeroProps {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.heard_events, &other.heard_events)
            && Arc::ptr_eq(&self.dom_clicks, &other.dom_clicks)
    }
}

fn scale_zero_scene(props: ScaleZeroProps) -> Element {
    let heard = props.heard_events.clone();
    let clicks = props.dom_clicks.clone();
    let attr = use_hook(move || {
        CustomWidgetAttr::new(ScaleZeroWidget {
            heard_events: heard,
        })
    });
    rsx! {
        div {
            id: "sz-world",
            style: "position: absolute; left: 50px; top: 50px; width: 200px; height: 120px; \
                    transform-origin: 0 0; transform: scale(0);",
            button {
                id: "sz-btn",
                style: "width: 80px; height: 30px;",
                "Zero"
            }
            object {
                id: "sz-canvas",
                role: "group",
                aria_label: "Singular canvas",
                style: "display: block; width: 120px; height: 60px;",
                "data": attr,
                onclick: move |_| {
                    clicks.fetch_add(1, Ordering::SeqCst);
                },
            }
        }
    }
}

#[test]
fn scale_zero_transform_is_panic_and_nan_free_and_skips_phantom_widget_click() {
    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let heard_events = Arc::new(AtomicUsize::new(0));
        let dom_clicks = Arc::new(AtomicUsize::new(0));
        let h_clone = heard_events.clone();
        let c_clone = dom_clicks.clone();

        let mut session = Session::start("scale-zero", move || {
            stand::boot_alone(
                scale_zero_scene,
                move || ScaleZeroProps {
                    heard_events: h_clone.clone(),
                    dom_clicks: c_clone.clone(),
                },
                stand::options(incremental),
            )
        })
        .expect("scale-zero is a label");

        // Snapshot, layout, hit, click, drag all remain finite and panic-free.
        let snap = session.harness().doc.snapshot();
        for node in snap.nodes() {
            assert!(
                node.bounds.x.is_finite()
                    && node.bounds.y.is_finite()
                    && node.bounds.width.is_finite()
                    && node.bounds.height.is_finite(),
                "{mode}: snapshot bounds contain no NaN or infinity"
            );
        }
        let _ = session.harness().base().hit(50.0, 50.0);
        let _ = session.run(&click("sz-btn"));
        let _ = session.run(&click("sz-canvas"));
        let _ = session.run(&click("sz-canvas///v0"));
        let _ = session.run(&drag_by_steps("sz-canvas///v0", 10, 10, 2));

        let lay = explained(&mut session, &layout("sz-canvas///v0")).expect("layout succeeds");
        assert!(
            lay.bounds.x.is_finite()
                && lay.bounds.y.is_finite()
                && lay.bounds.width.is_finite()
                && lay.bounds.height.is_finite()
                && lay.laid_out.x.is_finite()
                && lay.laid_out.y.is_finite(),
            "{mode}: layout under scale(0) stays finite"
        );

        // Even when PointerDown/PointerUp are dispatched directly to sz-canvas,
        // map_page_point_to_local returns None so widget forwarding, focus, and
        // widget_click_synthesis are all cleanly skipped (no phantom click).
        let canvas_node = session.harness().node("#sz-canvas");
        let make_pointer = |buttons: MouseEventButtons| BlitzPointerEvent {
            id: BlitzPointerId::mouse(),
            is_primary: true,
            coords: PointerCoords {
                page_x: 50.0,
                page_y: 50.0,
                client_x: 50.0,
                client_y: 50.0,
                screen_x: 50.0,
                screen_y: 50.0,
            },
            button: MouseEventButton::Main,
            buttons,
            mods: Default::default(),
            details: PointerDetails::default(),
            element: Point::default(),
            active_pointers: Default::default(),
        };
        let mut down_evt = DomEvent::new(
            canvas_node,
            DomEventData::PointerDown(make_pointer(MouseEventButtons::Primary)),
            EventDispatchSource::Input,
            blitz_traits::time::Timestamp::ZERO,
        );
        session
            .harness_mut()
            .base_mut()
            .handle_dom_event(&mut down_evt, false);
        let mut up_evt = DomEvent::new(
            canvas_node,
            DomEventData::PointerUp(make_pointer(MouseEventButtons::None)),
            EventDispatchSource::Input,
            blitz_traits::time::Timestamp::ZERO,
        );
        session
            .harness_mut()
            .base_mut()
            .handle_dom_event(&mut up_evt, false);
        session.harness_mut().pump();

        assert!(
            heard_events.load(Ordering::SeqCst) == 0,
            "{mode}: singular transform skips widget pointer forwarding"
        );
        assert!(
            dom_clicks.load(Ordering::SeqCst) == 0,
            "{mode}: singular transform synthesizes no phantom widget click"
        );
    }
}

#[test]
fn in_process_wheel_zoom_updates_world_and_target_click() {
    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let mut session = hold_pan_zoom(incremental);

        let (_, _, w0, h0) = snap_bounds(&session, "pz-node-0");
        assert!(
            close(w0, 76.0) && close(h0, 28.0),
            "{mode}: initial node size"
        );

        // Wheel near the upper-left of pz-viewport zooms 1x -> 2x around cursor,
        // keeping pz-node-0 inside the viewport at its new transformed position.
        let (vpx, vpy, _, _) = snap_bounds(&session, "pz-viewport");
        let wx = (vpx + 20.0) as f32;
        let wy = (vpy + 20.0) as f32;
        session.harness_mut().wheel_at(wx, wy, 0.0, 120.0);
        let settled = session.harness_mut().settle();
        assert!(settled.is_ok(), "{mode}: wheel zoom settles");
        assert!(
            session
                .harness()
                .text_content("#pz-status")
                .contains("zoom=2.00"),
            "{mode}: wheel event updates zoom factor"
        );

        let (_, _, w1, h1) = snap_bounds(&session, "pz-node-0");
        assert!(
            close(w1, 152.0) && close(h1, 56.0),
            "{mode}: wheel zoom doubles target bounds"
        );

        assert!(
            act(&mut session, &click("pz-node-0")).is_some_and(|a| a.settled),
            "{mode}: click lands on wheel-zoomed target"
        );
        assert!(
            session.harness().text_content("#pz-hits") == "hits=1 last=pz-node-0",
            "{mode}: wheel-zoomed click increments counter"
        );
    }
}

#[test]
fn pan_zoom_200_nodes_deterministic_work_and_hits() {
    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let mut session = hold_pan_zoom_nodes(200, 0, incremental);

        assert!(
            session.harness().doc.unkeyed_actionable().is_empty(),
            "{mode}: all 200 positioned nodes and controls are keyed"
        );

        let initial = session.harness().doc.snapshot();
        let dom_count = initial
            .nodes()
            .filter(|n| n.id.starts_with("pz-node-"))
            .count();
        let virtual_count = initial
            .nodes()
            .filter(|n| n.id.starts_with("pz-canvas///"))
            .count();
        assert!(
            dom_count == 200 && virtual_count == 3,
            "{mode}: 200 positioned DOM nodes and 3 virtual nodes present at boot"
        );

        let deltas = [(12, 8), (-8, 6), (10, -6), (-6, 4), (4, -4)];
        for (cycle, &(dx, dy)) in deltas.iter().enumerate() {
            assert!(
                act(&mut session, &drag_by_steps("pz-viewport", dx, dy, 2))
                    .is_some_and(|a| a.settled),
                "{mode}: cycle {cycle} pan settles"
            );
            let zoom_btn = if cycle % 2 == 0 {
                "pz-zoom-in"
            } else {
                "pz-zoom-out"
            };
            assert!(
                act(&mut session, &click(zoom_btn)).is_some_and(|a| a.settled),
                "{mode}: cycle {cycle} zoom settles"
            );
            let settled = session
                .harness_mut()
                .settle()
                .expect("200-node settle stays quiescent");
            assert!(
                settled.passes <= 8,
                "{mode}: cycle {cycle} settle pass count stays bounded"
            );

            let snap = session.harness().doc.snapshot();
            let count = snap
                .nodes()
                .filter(|n| n.id.starts_with("pz-node-"))
                .count();
            let vcount = snap
                .nodes()
                .filter(|n| n.id.starts_with("pz-canvas///"))
                .count();
            assert!(
                count == 200 && vcount == 3,
                "{mode}: cycle {cycle} preserves exact 200 DOM + 3 virtual nodes"
            );

            // Hit-test pz-node-0 and pz-canvas///v0 at their transformed snapshot centres.
            let n0 = snap.get("pz-node-0").expect("node-0 present");
            let hit_n0 = session.harness().base().hit(
                (n0.bounds.x + n0.bounds.width / 2.0) as f32,
                (n0.bounds.y + n0.bounds.height / 2.0) as f32,
            );
            assert!(
                hit_n0.is_some(),
                "{mode}: cycle {cycle} hits transformed DOM target"
            );

            let v0 = snap.get("pz-canvas///v0").expect("v0 present");
            let hit_v0 = session.harness().base().hit(
                (v0.bounds.x + v0.bounds.width / 2.0) as f32,
                (v0.bounds.y + v0.bounds.height / 2.0) as f32,
            );
            let canvas_id = session.harness().node("#pz-canvas");
            assert!(
                hit_v0.is_some_and(|h| h.node_id == canvas_id),
                "{mode}: cycle {cycle} hits transformed canvas virtual node"
            );
        }
    }
}

fn run_one_200_node_cycle(session: &mut Session, cycle: usize) {
    let (dx, dy) = if cycle % 2 == 0 { (12, 8) } else { (-12, -8) };
    let _ = session
        .run(&drag_by_steps("pz-viewport", dx, dy, 2))
        .expect("pan drag succeeds");
    let zoom_btn = if cycle % 2 == 0 {
        "pz-zoom-in"
    } else {
        "pz-zoom-out"
    };
    let _ = session.run(&click(zoom_btn)).expect("zoom click succeeds");
    let snap = session.harness().doc.snapshot();
    let n0 = snap.get("pz-node-0").expect("node-0 present");
    let hit = session.harness().base().hit(
        (n0.bounds.x + n0.bounds.width / 2.0) as f32,
        (n0.bounds.y + n0.bounds.height / 2.0) as f32,
    );
    assert!(hit.is_some(), "transformed target hits during timed cycle");
}

fn measure_200_node_release_median_ms(extra_work_per_node: usize, incremental: bool) -> f64 {
    let mut session = hold_pan_zoom_nodes(200, extra_work_per_node, incremental);
    // 1 warm-up cycle.
    run_one_200_node_cycle(&mut session, 0);
    // 5 timed cycles.
    let mut samples = Vec::with_capacity(5);
    for cycle in 1..=5 {
        let start = std::time::Instant::now();
        run_one_200_node_cycle(&mut session, cycle);
        samples.push(start.elapsed().as_secs_f64() * 1000.0);
    }
    samples.sort_by(f64::total_cmp);
    samples[2]
}

#[test]
#[ignore = "release-mode 200-node pan/zoom speed budget; run with --release -- --ignored"]
fn pan_zoom_200_nodes_release_speed_budget() {
    for incremental in [false, true] {
        let median_ms = measure_200_node_release_median_ms(0, incremental);
        eprintln!(
            "pan_zoom_200_nodes_release_speed_budget incremental={incremental} median_ms={median_ms:.3} budget_ms={RELEASE_PAN_ZOOM_BUDGET_MS:.3}"
        );
        check_release_pan_zoom_budget(median_ms).unwrap_or_else(|err| {
            panic!("incremental={incremental}: {err}");
        });
    }
}

#[test]
#[ignore = "release-mode 200-node pan/zoom slowdown red-control; run with --release -- --ignored"]
fn pan_zoom_200_nodes_release_speed_budget_red_control() {
    for incremental in [false, true] {
        let slowed_median_ms =
            measure_200_node_release_median_ms(SLOWDOWN_WORK_PER_NODE, incremental);
        eprintln!(
            "pan_zoom_200_nodes_release_speed_budget_red_control incremental={incremental} slowed_median_ms={slowed_median_ms:.3} budget_ms={RELEASE_PAN_ZOOM_BUDGET_MS:.3} work_per_node={SLOWDOWN_WORK_PER_NODE}"
        );
        assert!(
            check_release_pan_zoom_budget(slowed_median_ms).is_err(),
            "incremental={incremental}: in-path slowdown must exceed fixed release budget"
        );
    }
}

#[cfg(unix)]
const SOCKET_DIR: &str = "st-pz";

#[cfg(unix)]
#[test]
#[ignore = "spawned as a socket host by pan_zoom_crosses_the_unix_socket"]
fn pan_zoom_socket_host() {
    let session = hold_pan_zoom(true);
    escher_driver::serve(
        &session_common::state_dir(SOCKET_DIR),
        session,
        std::time::Duration::from_secs(60),
    )
    .expect("pan-zoom socket host serves until stopped");
}

#[cfg(unix)]
#[test]
fn pan_zoom_crosses_the_unix_socket() {
    let dir = session_common::state_dir(SOCKET_DIR);
    session_common::clear(&dir);
    let started = escher_driver::start(
        &dir,
        session_common::host_command("pan_zoom_socket_host"),
        session_common::READY,
    )
    .expect("pan-zoom socket host starts");
    let mut host = session_common::Host::new(started.child);

    let mut direct = hold_pan_zoom(true);
    let zoom_call = click("pz-zoom-in");
    let v0_click = click("pz-canvas///v0");
    let snap_call = snapshot();
    let reset_call = click("pz-reset");
    let pan_off = drag_by_steps("pz-viewport", -260, 0, 4);
    let vfar_click = click("pz-canvas///v-far");

    let expected_zoom = direct.run(&zoom_call).expect("direct zoom").to_json();
    let got_zoom = escher_driver::call(&dir, &zoom_call).expect("socket zoom");
    assert!(
        got_zoom.accepted && got_zoom.json == expected_zoom,
        "socket zoom matches direct"
    );

    let expected_v0 = direct.run(&v0_click).expect("direct v0 click").to_json();
    let got_v0 = escher_driver::call(&dir, &v0_click).expect("socket v0 click");
    assert!(
        got_v0.accepted && got_v0.json == expected_v0,
        "socket transformed virtual-node click matches direct"
    );

    let expected_snap = direct.run(&snap_call).expect("direct snapshot").to_json();
    let got_snap = escher_driver::call(&dir, &snap_call).expect("socket snapshot");
    assert!(
        got_snap.accepted && got_snap.json == expected_snap,
        "socket snapshot after transformed virtual-node click matches direct"
    );

    let _ = direct.run(&reset_call).expect("direct reset");
    let got_reset = escher_driver::call(&dir, &reset_call).expect("socket reset");
    assert!(got_reset.accepted, "socket reset accepted");

    let _ = direct.run(&pan_off).expect("direct pan off");
    let got_pan = escher_driver::call(&dir, &pan_off).expect("socket pan off");
    assert!(got_pan.accepted, "socket pan off accepted");

    let expected_refusal = direct.run(&vfar_click).expect_err("direct off-screen");
    let got_refusal = escher_driver::call(&dir, &vfar_click).expect("socket off-screen transport");
    assert!(
        expected_refusal.cause() == Cause::OffScreen
            && !got_refusal.accepted
            && got_refusal.json == expected_refusal.to_json(),
        "socket panned virtual node refuses off-screen"
    );

    assert!(
        escher_driver::stop(&dir).is_ok(),
        "pan-zoom socket host stops"
    );
    assert_eq!(
        host.exit_code(),
        Some(0),
        "pan-zoom socket host exits 0 after stop"
    );
}
