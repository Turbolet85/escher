//! Custom widget redraw scheduling on interactive input events across both layout modes
//! (`incremental = false` and `incremental = true`).
//!
//! Forwarding interactive input (`PointerDown`, `PointerMove`, `PointerUp`, `PointerCancel`,
//! `PointerLeave`, `Wheel`, `KeyDown`, `KeyUp`, `Ime`, `AppleStandardKeybinding`, `DragOver`,
//! `DragLeave`, and `Drop`) to a custom widget schedules a shell redraw via
//! `ShellProvider::request_redraw` without forcing a Dioxus VDOM re-render, advancing
//! `VirtualClock`, setting `is_animating()`, entering an idle redraw loop, or dirtying
//! `changed_nodes` on non-mutating input. Open `<select>` popups, visible overlay scrollbars,
//! non-forwarded or prevented events, and non-invertible transforms (`scale(0)`) never leak
//! events or widget redraws, while `Tab` and `Shift+Tab` pass-through preserve 3-way focus
//! agreement across DOM, AccessKit, and snapshot.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use ::keyboard_types::{Code, Key, Location, Modifiers, NamedKey};
use blitz_dom::node::ComputedStyles;
use blitz_dom::{Clock, Document, DocumentConfig, NodeId, ScrollBehavior, VirtualClock, Widget};
use blitz_html::{HtmlDocument, HtmlProvider};
use blitz_test_harness::{Harness, Settled};
use blitz_traits::events::{
    BlitzDataTransfer, BlitzDragEvent, BlitzDragOperation, BlitzImeEvent, BlitzKeyEvent,
    BlitzPointerEvent, BlitzPointerId, BlitzWheelDelta, BlitzWheelEvent, KeyState,
    MouseEventButton, MouseEventButtons, Point, PointerCoords, PointerDetails, UiEvent,
    UiEventData,
};
use blitz_traits::shell::{ColorScheme, ShellProvider, Viewport};
use dioxus::prelude::*;
use dioxus_native_dom::{CustomWidgetAttr, DEFAULT_SEED, DioxusDocument, SeededRandom};

#[derive(Default)]
struct RecordingShell {
    redraws: AtomicUsize,
}

impl ShellProvider for RecordingShell {
    fn request_redraw(&self) {
        self.redraws.fetch_add(1, Ordering::Relaxed);
    }
}

impl RecordingShell {
    fn take_redraws(&self) -> usize {
        self.redraws.swap(0, Ordering::Relaxed)
    }
}

type EventLog = Arc<Mutex<Vec<&'static str>>>;

struct RecordingWidget {
    log: EventLog,
}

impl Widget for RecordingWidget {
    fn handle_event(&mut self, event: &UiEvent) {
        let tag = match &event.data {
            UiEventData::PointerMove(_) => "pointermove",
            UiEventData::PointerUp(_) => "pointerup",
            UiEventData::PointerDown(_) => "pointerdown",
            UiEventData::PointerCancel(_) => "pointercancel",
            UiEventData::PointerLeave(_) => "pointerleave",
            UiEventData::Wheel(_) => "wheel",
            UiEventData::KeyUp(_) => "keyup",
            UiEventData::KeyDown(_) => "keydown",
            UiEventData::Ime(_) => "ime",
            UiEventData::AppleStandardKeybinding(_) => "apple_keybinding",
            UiEventData::DragOver(drag) => {
                drag.data_transfer_mut()
                    .set_drop_effect(BlitzDragOperation::Copy);
                "dragover"
            }
            UiEventData::DragLeave(_) => "dragleave",
            UiEventData::Drop(_) => "drop",
            _ => "other",
        };
        self.log
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(tag);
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
}

fn take_log(log: &EventLog) -> Vec<&'static str> {
    std::mem::take(&mut *log.lock().unwrap_or_else(PoisonError::into_inner))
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
        active_pointers: Arc::default(),
    }
}

fn wheel_event(x: f32, y: f32, dy: f64) -> BlitzWheelEvent {
    BlitzWheelEvent {
        delta: BlitzWheelDelta::Pixels(0.0, dy),
        phase: Default::default(),
        source: Default::default(),
        coords: PointerCoords {
            page_x: x,
            page_y: y,
            screen_x: x,
            screen_y: y,
            client_x: x,
            client_y: y,
        },
        buttons: MouseEventButtons::None,
        mods: Modifiers::empty(),
        element: Point::default(),
    }
}

fn drag_event(x: f32, y: f32) -> BlitzDragEvent {
    BlitzDragEvent::new(
        PointerCoords {
            page_x: x,
            page_y: y,
            screen_x: x,
            screen_y: y,
            client_x: x,
            client_y: y,
        },
        BlitzDataTransfer::default(),
    )
}

fn char_key(ch: &str, code: Code, state: KeyState) -> BlitzKeyEvent {
    BlitzKeyEvent {
        key: Key::Character(ch.to_string()),
        code,
        modifiers: Modifiers::empty(),
        location: Location::Standard,
        is_auto_repeating: false,
        is_composing: false,
        state,
        text: (state == KeyState::Pressed).then(|| ch.into()),
    }
}

fn tab_key(shift: bool, state: KeyState) -> BlitzKeyEvent {
    BlitzKeyEvent {
        key: Key::Named(NamedKey::Tab),
        code: Code::Tab,
        modifiers: if shift {
            Modifiers::SHIFT
        } else {
            Modifiers::empty()
        },
        location: Location::Standard,
        is_auto_repeating: false,
        is_composing: false,
        state,
        text: None,
    }
}

fn html_harness(
    html: &str,
    incremental: bool,
) -> (
    Harness<HtmlDocument>,
    NodeId,
    Arc<RecordingShell>,
    VirtualClock,
    EventLog,
) {
    let shell = Arc::new(RecordingShell::default());
    let clock = VirtualClock::new();
    let log: EventLog = Arc::new(Mutex::new(Vec::new()));
    let doc = HtmlDocument::from_html(
        html,
        DocumentConfig {
            viewport: Some(Viewport::new(800, 600, 1.0, ColorScheme::Light)),
            html_parser_provider: Some(Arc::new(HtmlProvider) as _),
            shell_provider: Some(shell.clone() as _),
            clock: Some(Arc::new(clock.clone()) as _),
            incremental: Some(incremental),
            ..Default::default()
        },
    );
    let mut harness = Harness::wrap(doc);
    let widget = harness.node("#widget");
    harness.base_mut().mutate().set_custom_widget(
        widget,
        Box::new(RecordingWidget {
            log: Arc::clone(&log),
        }),
    );
    harness.pump();
    (harness, widget, shell, clock, log)
}

#[derive(Props, Clone)]
struct WidgetAppProps {
    renders: Arc<AtomicUsize>,
    log: EventLog,
}

impl PartialEq for WidgetAppProps {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.renders, &other.renders) && Arc::ptr_eq(&self.log, &other.log)
    }
}

fn widget_app(props: WidgetAppProps) -> Element {
    props.renders.fetch_add(1, Ordering::Relaxed);
    let log = Arc::clone(&props.log);
    let attr = use_hook(move || CustomWidgetAttr::new(RecordingWidget { log }));
    rsx! {
        div { id: "stage", style: "margin: 0; padding: 0;",
            object {
                id: "widget",
                tabindex: "0",
                style: "display: block; width: 320px; height: 240px;",
                "data": attr,
            }
        }
    }
}

fn tab_widget_app(props: WidgetAppProps) -> Element {
    props.renders.fetch_add(1, Ordering::Relaxed);
    let log = Arc::clone(&props.log);
    let attr = use_hook(move || CustomWidgetAttr::new(RecordingWidget { log }));
    rsx! {
        div { id: "stage", style: "margin: 0; padding: 0;",
            button { id: "btn-before", "Before" }
            object {
                id: "widget",
                tabindex: "0",
                style: "display: block; width: 320px; height: 240px;",
                "data": attr,
            }
            button { id: "btn-after", "After" }
        }
    }
}

fn dioxus_harness(
    app: fn(WidgetAppProps) -> Element,
    incremental: bool,
) -> (
    Harness<DioxusDocument>,
    Arc<RecordingShell>,
    VirtualClock,
    Arc<AtomicUsize>,
    EventLog,
) {
    let shell = Arc::new(RecordingShell::default());
    let clock = VirtualClock::new();
    let renders = Arc::new(AtomicUsize::new(0));
    let log: EventLog = Arc::new(Mutex::new(Vec::new()));
    let vdom = VirtualDom::new_with_props(
        app,
        WidgetAppProps {
            renders: Arc::clone(&renders),
            log: Arc::clone(&log),
        },
    );
    vdom.provide_root_context(SeededRandom::from_seed(DEFAULT_SEED));
    vdom.provide_root_context(clock.clone());
    let mut doc = DioxusDocument::new(
        vdom,
        DocumentConfig {
            viewport: Some(Viewport::new(800, 600, 1.0, ColorScheme::Light)),
            html_parser_provider: Some(Arc::new(HtmlProvider) as _),
            shell_provider: Some(shell.clone() as _),
            clock: Some(Arc::new(clock.clone()) as _),
            incremental: Some(incremental),
            ..Default::default()
        },
    );
    doc.initial_build();
    let mut harness = Harness::wrap(doc);
    harness.pump();
    (harness, shell, clock, renders, log)
}

#[track_caller]
fn assert_three_way_focus(harness: &Harness<DioxusDocument>, expected_id: &str, context: &str) {
    let expected_node = harness.node(&format!("#{expected_id}"));
    assert_eq!(
        harness.base().get_focussed_node_id(),
        Some(expected_node),
        "{context}: DOM focus mismatch"
    );

    let tree = harness.doc.accessibility_tree();
    let ak_focused: Vec<&str> = tree
        .nodes
        .iter()
        .filter(|(id, _)| *id == tree.focus)
        .filter_map(|(_, node)| node.author_id())
        .collect();
    assert_eq!(
        ak_focused,
        vec![expected_id],
        "{context}: AccessKit focus mismatch"
    );

    let snap = harness.doc.snapshot();
    let snap_focused: Vec<&str> = snap
        .nodes()
        .filter(|node| node.state.focused)
        .map(|node| node.id.as_str())
        .collect();
    assert_eq!(
        snap_focused,
        vec![expected_id],
        "{context}: snapshot focus mismatch"
    );
}

#[test]
fn forwarded_interactive_events_request_redraw_without_clock_or_animation_side_effects() {
    let html = r#"<html><body style="margin: 0;">
        <object id="widget" tabindex="0" style="display: block; width: 320px; height: 240px;"></object>
    </body></html>"#;

    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let (mut harness, widget, shell, clock, log) = html_harness(html, incremental);

        // Focus and hover the widget first so subsequent input tests pure widget redraws.
        assert!(harness.base_mut().set_focus_to(widget), "{mode}: focus");
        harness.dispatch(UiEvent::untimed(UiEventData::PointerMove(pointer_event(
            60.0,
            60.0,
            MouseEventButton::Main,
            MouseEventButtons::None,
        ))));
        harness.pump();
        shell.take_redraws();
        take_log(&log);
        harness.base_mut().take_changed_nodes();

        let accepted_drag = drag_event(130.0, 110.0);
        let sequence: [(&'static str, UiEventData); 17] = [
            // Left-button press and drag sequence
            (
                "pointerdown",
                UiEventData::PointerDown(pointer_event(
                    60.0,
                    60.0,
                    MouseEventButton::Main,
                    MouseEventButtons::Primary,
                )),
            ),
            (
                "pointermove",
                UiEventData::PointerMove(pointer_event(
                    80.0,
                    75.0,
                    MouseEventButton::Main,
                    MouseEventButtons::Primary,
                )),
            ),
            (
                "pointerup",
                UiEventData::PointerUp(pointer_event(
                    80.0,
                    75.0,
                    MouseEventButton::Main,
                    MouseEventButtons::None,
                )),
            ),
            // Middle-button pan sequence
            (
                "pointerdown",
                UiEventData::PointerDown(pointer_event(
                    80.0,
                    75.0,
                    MouseEventButton::Auxiliary,
                    MouseEventButtons::Auxiliary,
                )),
            ),
            (
                "pointermove",
                UiEventData::PointerMove(pointer_event(
                    110.0,
                    95.0,
                    MouseEventButton::Auxiliary,
                    MouseEventButtons::Auxiliary,
                )),
            ),
            (
                "pointermove",
                UiEventData::PointerMove(pointer_event(
                    130.0,
                    110.0,
                    MouseEventButton::Auxiliary,
                    MouseEventButtons::Auxiliary,
                )),
            ),
            (
                "pointerup",
                UiEventData::PointerUp(pointer_event(
                    130.0,
                    110.0,
                    MouseEventButton::Auxiliary,
                    MouseEventButtons::None,
                )),
            ),
            (
                "pointercancel",
                UiEventData::PointerCancel(pointer_event(
                    130.0,
                    110.0,
                    MouseEventButton::Main,
                    MouseEventButtons::None,
                )),
            ),
            (
                "wheel",
                UiEventData::Wheel(wheel_event(130.0, 110.0, -30.0)),
            ),
            (
                "keydown",
                UiEventData::KeyDown(char_key("a", Code::KeyA, KeyState::Pressed)),
            ),
            (
                "keyup",
                UiEventData::KeyUp(char_key("a", Code::KeyA, KeyState::Released)),
            ),
            (
                "ime",
                UiEventData::Ime(BlitzImeEvent::Commit("ok".to_string())),
            ),
            (
                "apple_keybinding",
                UiEventData::AppleStandardKeybinding("moveRight:".into()),
            ),
            ("dragover", UiEventData::DragOver(accepted_drag.clone())),
            ("drop", UiEventData::Drop(accepted_drag)),
            ("dragover", UiEventData::DragOver(drag_event(130.0, 110.0))),
            (
                "dragleave",
                UiEventData::DragLeave(drag_event(130.0, 110.0)),
            ),
        ];

        for (step, (expected, event_data)) in sequence.into_iter().enumerate() {
            shell.take_redraws();
            take_log(&log);
            harness.dispatch(UiEvent::untimed(event_data));

            assert_eq!(
                take_log(&log),
                vec![expected],
                "{mode}: step {step}: widget should receive {expected}"
            );
            assert!(
                shell.take_redraws() >= 1,
                "{mode}: step {step}: {expected} should schedule a redraw"
            );
            assert_eq!(
                clock.now(),
                Duration::ZERO,
                "{mode}: step {step}: VirtualClock must remain stationary"
            );
            assert!(
                !harness.base().is_animating(),
                "{mode}: step {step}: widget input must not mark document animating"
            );
            assert!(
                harness.base_mut().take_changed_nodes().is_empty(),
                "{mode}: step {step}: non-mutating input must not dirty changed_nodes"
            );
            assert_eq!(
                harness.settle(),
                Ok(Settled {
                    passes: 1,
                    animating: false,
                }),
                "{mode}: step {step}: settle must be quiescent"
            );
        }

        // PointerLeave after hovering the widget also forwards and schedules a redraw.
        shell.take_redraws();
        take_log(&log);
        harness.dispatch(UiEvent::untimed(UiEventData::PointerLeave(pointer_event(
            130.0,
            110.0,
            MouseEventButton::Main,
            MouseEventButtons::None,
        ))));
        assert_eq!(
            take_log(&log),
            vec!["pointerleave"],
            "{mode}: pointerleave forwarded"
        );
        assert!(
            shell.take_redraws() >= 1,
            "{mode}: pointerleave schedules redraw"
        );
        assert_eq!(clock.now(), Duration::ZERO, "{mode}: clock stays zero");
        assert!(
            harness.base_mut().take_changed_nodes().is_empty(),
            "{mode}: pointerleave does not dirty changed_nodes"
        );

        // Idle quiescence: repeated settle passes emit zero redraws and keep animating == false.
        shell.take_redraws();
        for pass in 0..3 {
            assert_eq!(
                harness.settle(),
                Ok(Settled {
                    passes: 1,
                    animating: false,
                }),
                "{mode}: idle pass {pass}"
            );
            assert_eq!(
                shell.take_redraws(),
                0,
                "{mode}: idle pass {pass} must emit zero redraws"
            );
        }
    }
}

#[test]
fn dioxus_custom_widget_input_schedules_redraw_without_vdom_rerender() {
    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let (mut harness, shell, clock, renders, log) = dioxus_harness(widget_app, incremental);
        assert_eq!(
            renders.load(Ordering::Relaxed),
            1,
            "{mode}: initial VDOM render count is 1"
        );

        let widget = harness.node("#widget");
        assert!(harness.base_mut().set_focus_to(widget), "{mode}: focus");
        harness.dispatch(UiEvent::untimed(UiEventData::PointerMove(pointer_event(
            80.0,
            80.0,
            MouseEventButton::Main,
            MouseEventButtons::None,
        ))));
        harness.pump();
        shell.take_redraws();
        take_log(&log);
        harness.base_mut().take_changed_nodes();

        let inputs: [(&'static str, UiEventData); 6] = [
            (
                "pointermove",
                UiEventData::PointerMove(pointer_event(
                    100.0,
                    90.0,
                    MouseEventButton::Auxiliary,
                    MouseEventButtons::Auxiliary,
                )),
            ),
            (
                "pointermove",
                UiEventData::PointerMove(pointer_event(
                    120.0,
                    105.0,
                    MouseEventButton::Main,
                    MouseEventButtons::Primary,
                )),
            ),
            ("wheel", UiEventData::Wheel(wheel_event(120.0, 105.0, 40.0))),
            (
                "keydown",
                UiEventData::KeyDown(char_key("z", Code::KeyZ, KeyState::Pressed)),
            ),
            (
                "keyup",
                UiEventData::KeyUp(char_key("z", Code::KeyZ, KeyState::Released)),
            ),
            (
                "ime",
                UiEventData::Ime(BlitzImeEvent::Commit("v".to_string())),
            ),
        ];

        for (step, (expected, data)) in inputs.into_iter().enumerate() {
            shell.take_redraws();
            take_log(&log);
            harness.dispatch(UiEvent::untimed(data));
            harness.pump();

            assert_eq!(
                take_log(&log),
                vec![expected],
                "{mode}: step {step}: widget heard {expected}"
            );
            assert!(
                shell.take_redraws() >= 1,
                "{mode}: step {step}: {expected} requested redraw"
            );
            assert_eq!(
                renders.load(Ordering::Relaxed),
                1,
                "{mode}: step {step}: must not force Dioxus VDOM re-render"
            );
            assert_eq!(
                clock.now(),
                Duration::ZERO,
                "{mode}: step {step}: VirtualClock stays at zero"
            );
            assert_eq!(
                harness.settle(),
                Ok(Settled {
                    passes: 1,
                    animating: false,
                }),
                "{mode}: step {step}: settle quiescent"
            );
            assert!(
                harness.base_mut().take_changed_nodes().is_empty(),
                "{mode}: step {step}: changed_nodes stays empty"
            );
        }
    }
}

#[test]
fn open_select_popup_intercepts_input_without_widget_redraw() {
    let mut options = String::new();
    for idx in 0..40 {
        options.push_str(&format!("<option value=\"{idx}\">Option {idx}</option>"));
    }
    let html = format!(
        r#"<html><body style="margin: 0; position: relative;">
            <select id="picker" style="position: absolute; left: 20px; top: 20px; width: 180px; height: 28px;">
                {options}
            </select>
            <object id="widget" tabindex="0" style="position: absolute; left: 20px; top: 60px; width: 400px; height: 320px;"></object>
        </body></html>"#
    );

    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let (mut harness, _widget, shell, _clock, log) = html_harness(&html, incremental);
        let picker = harness.node("#picker");

        // Open the select popup over the custom widget.
        harness.click_at(60.0, 34.0);
        harness.pump();
        assert_eq!(
            harness.base().open_select(),
            Some(picker),
            "{mode}: select popup must be open"
        );
        let view = harness
            .base()
            .select_list_view()
            .expect("open select list has view");
        let thumb = view.thumb.expect("40-option select popup has scroll thumb");
        let row_rect = view.rows.get(1).expect("select list has row 1").bounds;
        let row_x = (row_rect.x + row_rect.width / 2.0) as f32;
        let row_y = (row_rect.y + row_rect.height / 2.0) as f32;
        let thumb_x = (thumb.x + thumb.width / 2.0) as f32;
        let thumb_y = (thumb.y + thumb.height / 2.0) as f32;

        // First move onto the popup row to settle hover, then drain counters.
        harness.dispatch(UiEvent::untimed(UiEventData::PointerMove(pointer_event(
            row_x,
            row_y,
            MouseEventButton::Main,
            MouseEventButtons::None,
        ))));
        harness.pump();
        take_log(&log);
        shell.take_redraws();

        // PointerMove within the same row and Wheel over the open popup reach the popup, never the widget.
        harness.dispatch(UiEvent::untimed(UiEventData::PointerMove(pointer_event(
            row_x + 2.0,
            row_y,
            MouseEventButton::Main,
            MouseEventButtons::None,
        ))));
        assert!(
            take_log(&log).is_empty(),
            "{mode}: popup hover must not reach widget"
        );
        assert_eq!(
            shell.take_redraws(),
            0,
            "{mode}: same-row popup hover must not schedule widget redraw"
        );

        harness.dispatch(UiEvent::untimed(UiEventData::Wheel(wheel_event(
            row_x, row_y, -40.0,
        ))));
        assert!(
            take_log(&log).is_empty(),
            "{mode}: popup wheel must not reach widget"
        );

        // Pointer press and release on a popup row chooses an option and delivers zero widget events.
        harness.dispatch(UiEvent::untimed(UiEventData::PointerDown(pointer_event(
            row_x,
            row_y,
            MouseEventButton::Main,
            MouseEventButtons::Primary,
        ))));
        harness.dispatch(UiEvent::untimed(UiEventData::PointerUp(pointer_event(
            row_x,
            row_y,
            MouseEventButton::Main,
            MouseEventButtons::None,
        ))));
        harness.pump();
        assert!(
            take_log(&log).is_empty(),
            "{mode}: popup row press/up must not reach widget"
        );
        assert_eq!(
            harness.base().open_select(),
            None,
            "{mode}: popup closed after selecting a row"
        );

        // Re-open the popup and verify SelectListThumbDrag across the widget delivers zero widget events.
        harness.click_at(60.0, 34.0);
        harness.pump();
        assert_eq!(
            harness.base().open_select(),
            Some(picker),
            "{mode}: select popup re-opened for thumb drag"
        );
        take_log(&log);
        harness.dispatch(UiEvent::untimed(UiEventData::PointerDown(pointer_event(
            thumb_x,
            thumb_y,
            MouseEventButton::Main,
            MouseEventButtons::Primary,
        ))));
        harness.dispatch(UiEvent::untimed(UiEventData::PointerMove(pointer_event(
            320.0,
            thumb_y + 50.0,
            MouseEventButton::Main,
            MouseEventButtons::Primary,
        ))));
        harness.dispatch(UiEvent::untimed(UiEventData::PointerMove(pointer_event(
            thumb_x,
            thumb_y + 60.0,
            MouseEventButton::Main,
            MouseEventButtons::Primary,
        ))));
        harness.dispatch(UiEvent::untimed(UiEventData::PointerUp(pointer_event(
            thumb_x,
            thumb_y + 60.0,
            MouseEventButton::Main,
            MouseEventButtons::None,
        ))));
        assert!(
            take_log(&log).is_empty(),
            "{mode}: SelectListThumbDrag over widget must deliver zero widget events"
        );
        assert_eq!(
            harness.base().open_select(),
            Some(picker),
            "{mode}: select popup stays open after thumb drag"
        );
    }
}

#[test]
fn overlay_scrollbar_intercepts_input_without_widget_redraw() {
    let html = r#"<html><body style="margin: 0;">
        <div id="scroller" style="width: 100px; height: 100px; overflow-y: auto;">
            <object id="widget" tabindex="0" style="display: block; width: 100px; height: 1000px;"></object>
        </div>
    </body></html>"#;

    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let (mut harness, widget, shell, _clock, log) = html_harness(html, incremental);
        let scroller = harness.node("#scroller");

        // Scroll to the bottom so the overlay scrollbar is visible and clamped at the end of the track.
        harness
            .base_mut()
            .scroll_by(scroller, 0.0, 900.0, ScrollBehavior::Instant);
        harness.pump();
        assert!(
            harness.base().scrollbar_opacity(scroller) > 0.0,
            "{mode}: precondition: overlay scrollbar is visible"
        );

        // At scroll_y=900 (of 900) in a 100px container, the 32px thumb sits near y in [66, 98].
        let thumb_x = 97.0;
        let thumb_y = 82.0;

        // First move onto the visible thumb to settle scrollbar hover, then verify steady hover emits zero widget events & zero redraws.
        harness.dispatch(UiEvent::untimed(UiEventData::PointerMove(pointer_event(
            thumb_x,
            thumb_y,
            MouseEventButton::Main,
            MouseEventButtons::None,
        ))));
        take_log(&log);
        shell.take_redraws();

        harness.dispatch(UiEvent::untimed(UiEventData::PointerMove(pointer_event(
            thumb_x,
            thumb_y + 1.0,
            MouseEventButton::Main,
            MouseEventButtons::None,
        ))));
        assert!(
            take_log(&log).is_empty(),
            "{mode}: uncaptured hover over visible thumb must not reach widget"
        );
        assert_eq!(
            shell.take_redraws(),
            0,
            "{mode}: steady hover over visible thumb must emit zero redraws"
        );

        // PointerDown(Main) on visible thumb enters ScrollbarDrag with zero widget events and no widget focus.
        harness.dispatch(UiEvent::untimed(UiEventData::PointerDown(pointer_event(
            thumb_x,
            thumb_y,
            MouseEventButton::Main,
            MouseEventButtons::Primary,
        ))));
        assert!(
            take_log(&log).is_empty(),
            "{mode}: PointerDown on visible thumb must not reach widget"
        );
        assert_ne!(
            harness.base().get_focussed_node_id(),
            Some(widget),
            "{mode}: PointerDown on visible thumb must not focus widget"
        );

        // Clamped PointerMove inside the scroller (at scroll max) emits zero widget events and zero redraws.
        shell.take_redraws();
        harness.dispatch(UiEvent::untimed(UiEventData::PointerMove(pointer_event(
            thumb_x,
            thumb_y + 10.0,
            MouseEventButton::Main,
            MouseEventButtons::Primary,
        ))));
        assert!(
            take_log(&log).is_empty(),
            "{mode}: clamped ScrollbarDrag move must not reach widget"
        );
        assert_eq!(
            shell.take_redraws(),
            0,
            "{mode}: clamped ScrollbarDrag move must emit zero redraws"
        );

        // Moving outside the scroller bounds during ScrollbarDrag also delivers zero widget events (including PointerLeave).
        harness.dispatch(UiEvent::untimed(UiEventData::PointerMove(pointer_event(
            thumb_x,
            thumb_y + 40.0,
            MouseEventButton::Main,
            MouseEventButtons::Primary,
        ))));
        assert!(
            take_log(&log).is_empty(),
            "{mode}: out-of-bounds ScrollbarDrag move must not leak PointerLeave to widget"
        );

        // Dragging up scrolls the container back up while still delivering zero widget events.
        harness.dispatch(UiEvent::untimed(UiEventData::PointerMove(pointer_event(
            thumb_x,
            thumb_y - 34.0,
            MouseEventButton::Main,
            MouseEventButtons::Primary,
        ))));
        let scrolled_up = harness.base().get_node(scroller).unwrap().scroll_offset().y;
        assert!(
            scrolled_up < 800.0,
            "{mode}: ScrollbarDrag must actually scroll the container (got {scrolled_up})"
        );
        assert!(
            take_log(&log).is_empty(),
            "{mode}: ScrollbarDrag move must not reach widget"
        );

        // PointerUp ends ScrollbarDrag with zero widget events.
        harness.dispatch(UiEvent::untimed(UiEventData::PointerUp(pointer_event(
            thumb_x,
            thumb_y - 34.0,
            MouseEventButton::Main,
            MouseEventButtons::None,
        ))));
        assert!(
            take_log(&log).is_empty(),
            "{mode}: PointerUp ending ScrollbarDrag must not reach widget"
        );

        // A mid-widget drag (started in content area) crossing over the visible thumb still forwards and redraws.
        harness.dispatch(UiEvent::untimed(UiEventData::PointerDown(pointer_event(
            40.0,
            40.0,
            MouseEventButton::Main,
            MouseEventButtons::Primary,
        ))));
        take_log(&log);
        shell.take_redraws();
        harness.dispatch(UiEvent::untimed(UiEventData::PointerMove(pointer_event(
            thumb_x,
            thumb_y - 34.0,
            MouseEventButton::Main,
            MouseEventButtons::Primary,
        ))));
        assert_eq!(
            take_log(&log),
            vec!["pointermove"],
            "{mode}: mid-widget drag over visible thumb must still forward"
        );
        assert!(
            shell.take_redraws() >= 1,
            "{mode}: mid-widget drag over visible thumb must schedule redraw"
        );
        harness.dispatch(UiEvent::untimed(UiEventData::PointerUp(pointer_event(
            thumb_x,
            thumb_y - 34.0,
            MouseEventButton::Main,
            MouseEventButtons::None,
        ))));

        // After the overlay scrollbar fades out (fresh unscrolled document), hits at the thumb coordinates forward and redraw.
        let (mut faded, _faded_widget, faded_shell, _faded_clock, faded_log) =
            html_harness(html, incremental);
        let faded_scroller = faded.node("#scroller");
        assert_eq!(
            faded.base().scrollbar_opacity(faded_scroller),
            0.0,
            "{mode}: precondition: unscrolled scrollbar opacity is 0"
        );
        faded_shell.take_redraws();
        faded.dispatch(UiEvent::untimed(UiEventData::PointerDown(pointer_event(
            97.0,
            10.0,
            MouseEventButton::Main,
            MouseEventButtons::Primary,
        ))));
        assert_eq!(
            take_log(&faded_log),
            vec!["pointerdown"],
            "{mode}: faded-out scrollbar hit must forward to widget"
        );
        assert!(
            faded_shell.take_redraws() >= 1,
            "{mode}: faded-out scrollbar hit must schedule widget redraw"
        );
    }
}

#[test]
fn non_invertible_transform_suppresses_widget_event_and_redraw() {
    let html = r#"<html><body style="margin: 0;">
        <div id="holder" style="width: 300px; height: 200px; transform: scale(0);">
            <object id="widget" tabindex="0" style="display: block; width: 200px; height: 150px;"></object>
        </div>
    </body></html>"#;

    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let (mut harness, widget, shell, _clock, log) = html_harness(html, incremental);

        // Capture mouse pointer directly to the non-invertibly transformed widget and settle hover
        // once so subsequent captured events isolate `WidgetEventMapping::Suppressed`.
        assert!(
            harness
                .base_mut()
                .set_pointer_capture(widget, BlitzPointerId::MOUSE),
            "{mode}: pointer capture succeeds"
        );
        harness.dispatch(UiEvent::untimed(UiEventData::PointerMove(pointer_event(
            40.0,
            40.0,
            MouseEventButton::Main,
            MouseEventButtons::Primary,
        ))));
        harness.pump();
        assert!(
            take_log(&log).is_empty(),
            "{mode}: initial captured PointerMove on scale(0) widget must be suppressed"
        );
        shell.take_redraws();

        for event in [
            UiEventData::PointerMove(pointer_event(
                44.0,
                42.0,
                MouseEventButton::Main,
                MouseEventButtons::Primary,
            )),
            UiEventData::PointerDown(pointer_event(
                44.0,
                42.0,
                MouseEventButton::Main,
                MouseEventButtons::Primary,
            )),
            UiEventData::Wheel(wheel_event(44.0, 42.0, -20.0)),
        ] {
            harness.dispatch(UiEvent::untimed(event));
        }
        assert!(
            take_log(&log).is_empty(),
            "{mode}: captured scale(0) widget must receive zero coordinate events"
        );
        assert_eq!(
            shell.take_redraws(),
            0,
            "{mode}: captured scale(0) widget must emit zero redraws"
        );

        // PointerUp and PointerCancel release capture cleanly with zero widget events.
        harness.dispatch(UiEvent::untimed(UiEventData::PointerUp(pointer_event(
            44.0,
            42.0,
            MouseEventButton::Main,
            MouseEventButtons::None,
        ))));
        assert!(
            harness
                .base_mut()
                .set_pointer_capture(widget, BlitzPointerId::MOUSE),
            "{mode}: pointer re-capture succeeds"
        );
        harness.dispatch(UiEvent::untimed(UiEventData::PointerCancel(pointer_event(
            44.0,
            42.0,
            MouseEventButton::Main,
            MouseEventButtons::None,
        ))));
        assert!(
            take_log(&log).is_empty(),
            "{mode}: PointerUp/PointerCancel on scale(0) widget must receive zero events"
        );

        // Uncaptured drag events over the scale(0) region also emit zero widget calls and zero redraws.
        shell.take_redraws();
        for event in [
            UiEventData::DragOver(drag_event(40.0, 40.0)),
            UiEventData::DragLeave(drag_event(40.0, 40.0)),
            UiEventData::Drop(drag_event(40.0, 40.0)),
        ] {
            harness.dispatch(UiEvent::untimed(event));
        }

        assert!(
            take_log(&log).is_empty(),
            "{mode}: scale(0) widget must receive zero drag events"
        );
        assert_eq!(
            shell.take_redraws(),
            0,
            "{mode}: scale(0) widget must emit zero drag redraws"
        );
    }
}

#[test]
fn tab_passthrough_and_three_way_focus_parity_with_widget_redraw() {
    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let (mut harness, shell, clock, _renders, log) =
            dioxus_harness(tab_widget_app, incremental);

        let steps: [(bool, &str, &[&str]); 5] = [
            (false, "btn-before", &[]),
            (false, "widget", &[]),
            (false, "btn-after", &["keydown"]),
            (true, "widget", &[]),
            (true, "btn-before", &["keydown"]),
        ];

        for (idx, (shift, expected_focus, expected_widget_events)) in steps.into_iter().enumerate()
        {
            let ctx = format!("{mode}: step {idx} (shift={shift})");
            shell.take_redraws();
            take_log(&log);
            harness.dispatch(UiEvent::untimed(UiEventData::KeyDown(tab_key(
                shift,
                KeyState::Pressed,
            ))));
            harness.pump();

            assert_eq!(
                take_log(&log),
                expected_widget_events,
                "{ctx}: widget key forwarding mismatch"
            );
            assert!(
                shell.take_redraws() >= 1,
                "{ctx}: Tab navigation must schedule redraw"
            );
            assert_three_way_focus(&harness, expected_focus, &ctx);
            assert_eq!(clock.now(), Duration::ZERO, "{ctx}: clock must stay zero");
            assert_eq!(
                harness.settle(),
                Ok(Settled {
                    passes: 1,
                    animating: false,
                }),
                "{ctx}: settle must be quiescent"
            );
        }
    }
}
