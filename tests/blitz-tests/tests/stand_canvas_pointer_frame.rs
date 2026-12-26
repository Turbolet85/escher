//! A widget painted from Rust hears pointer events in the frame it paints in. The pointer events
//! blitz-dom forwards to a widget's `handle_event` carry page and client coordinates mapped into
//! the element's content-box origin — inverse-transformed along its containing-block chain (with
//! ancestor scroll offsets applied, matching `Node::hit_inner`) minus its left and top border and
//! padding — so a padded, bordered `<object>` under scroll, translate, scale, or rotation hears a
//! press and a move where its paint, placed at the content box, stands. Read on components booted
//! alone through the stand, in both layout modes. The paint's own placement is upstream's
//! <https://github.com/DioxusLabs/blitz/issues/1578>; this is its companion on the event side. A
//! failure message carries a layout mode and the coordinates read only.

use std::sync::{Arc, Mutex};

use blitz_dom::Widget;
use blitz_dom::node::ComputedStyles;
use blitz_traits::events::UiEvent;
use dioxus::prelude::*;
use dioxus_native_dom::CustomWidgetAttr;
use escher_driver::Session;
use seven_guis::stand;

/// The id of the element the widget listens on.
const CANVAS: &str = "pointer-canvas";

/// A content-box object of 100 × 60 with 12 px of padding and a 3 px border: its border box
/// stands at (8, 8)–(138, 98) past the body's margin, its content box at (23, 23)–(123, 83).
const PADDED: &str = "display: block; box-sizing: content-box; width: 100px; height: 60px; \
                      padding: 12px; border: 3px solid black;";

/// One pointer event the widget heard: its kind and its page and client coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Heard {
    Down {
        page: (f32, f32),
        client: (f32, f32),
    },
    Move {
        page: (f32, f32),
        client: (f32, f32),
    },
}

type Log = Arc<Mutex<Vec<Heard>>>;

/// A widget that paints nothing and records each pointer down and move it hears.
struct PointerLog(Log);

impl Widget for PointerLog {
    fn handle_event(&mut self, event: &UiEvent) {
        let heard = match &event.data {
            blitz_traits::events::UiEventData::PointerDown(e) => Heard::Down {
                page: (e.coords.page_x, e.coords.page_y),
                client: (e.coords.client_x, e.coords.client_y),
            },
            blitz_traits::events::UiEventData::PointerMove(e) => Heard::Move {
                page: (e.coords.page_x, e.coords.page_y),
                client: (e.coords.client_x, e.coords.client_y),
            },
            _ => return,
        };
        self.0.lock().expect("the log is not poisoned").push(heard);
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

#[derive(Props, Clone)]
struct CanvasProps {
    log: Log,
}

impl PartialEq for CanvasProps {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.log, &other.log)
    }
}

/// One padded `<object>` carrying the widget.
fn pointer_canvas(props: CanvasProps) -> Element {
    let log = props.log.clone();
    let attr = use_hook(move || CustomWidgetAttr::new(PointerLog(log)));
    rsx! {
        object { id: CANVAS, style: PADDED, "data": attr }
    }
}

/// A session on the padded canvas, booted alone through the stand, and the log its widget
/// records into.
fn canvas_session(incremental: bool) -> (Session, Log) {
    let log: Log = Arc::new(Mutex::new(Vec::new()));
    let given = log.clone();
    let session = Session::start("canvas", move || {
        stand::boot_alone(
            pointer_canvas,
            move || CanvasProps { log: given.clone() },
            stand::options(incremental),
        )
    })
    .expect("canvas is a label");
    (session, log)
}

#[test]
fn a_padded_widget_hears_pointer_events_from_its_content_box() {
    for incremental in [false, true] {
        let at = format!("incremental={incremental}");
        let (mut session, log) = canvas_session(incremental);

        session.harness_mut().mouse_down_at(50.0, 50.0);
        let downs = log
            .lock()
            .expect("the log is not poisoned")
            .iter()
            .filter(|heard| matches!(heard, Heard::Down { .. }))
            .count();
        assert!(downs == 1, "{at}: the press reaches the widget once");

        session.harness_mut().move_mouse_to(120.0, 80.0);
        let heard = log.lock().expect("the log is not poisoned").clone();
        assert!(
            heard
                == [
                    Heard::Down {
                        page: (27.0, 27.0),
                        client: (27.0, 27.0),
                    },
                    Heard::Move {
                        page: (97.0, 57.0),
                        client: (97.0, 57.0),
                    },
                ],
            "{at}: the widget hears the press and the move from its content-box origin, \
             heard {heard:?}"
        );
    }
}

#[derive(Props, Clone)]
struct WrappedCanvasProps {
    log: Log,
    wrapper_style: String,
    canvas_style: String,
}

impl PartialEq for WrappedCanvasProps {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.log, &other.log)
            && self.wrapper_style == other.wrapper_style
            && self.canvas_style == other.canvas_style
    }
}

fn wrapped_canvas(props: WrappedCanvasProps) -> Element {
    let log = props.log.clone();
    let attr = use_hook(move || CustomWidgetAttr::new(PointerLog(log)));
    rsx! {
        div {
            id: "wrapper",
            style: "{props.wrapper_style}",
            object {
                id: CANVAS,
                style: "{props.canvas_style}",
                "data": attr,
            }
        }
    }
}

fn wrapped_session(wrapper_style: &str, canvas_style: &str, incremental: bool) -> (Session, Log) {
    let log: Log = Arc::new(Mutex::new(Vec::new()));
    let given = log.clone();
    let ws = wrapper_style.to_string();
    let cs = canvas_style.to_string();
    let session = Session::start("canvas", move || {
        stand::boot_alone(
            wrapped_canvas,
            move || WrappedCanvasProps {
                log: given.clone(),
                wrapper_style: ws.clone(),
                canvas_style: cs.clone(),
            },
            stand::options(incremental),
        )
    })
    .expect("canvas is a label");
    (session, log)
}

#[track_caller]
fn assert_pair_close(actual: (f32, f32), expected: (f32, f32), label: &str) {
    assert!(
        (actual.0 - expected.0).abs() < 0.05 && (actual.1 - expected.1).abs() < 0.05,
        "{label}: expected {expected:?}, got {actual:?}"
    );
}

#[test]
fn a_scrolled_ancestor_widget_hears_scrolled_content_box_coordinates() {
    let wrapper_style =
        "position: absolute; left: 20px; top: 30px; width: 240px; height: 120px; overflow: auto;";
    let canvas_style = "display: block; margin-left: 10px; margin-top: 150px; \
                        box-sizing: content-box; width: 100px; height: 60px; \
                        padding: 12px; border: 3px solid black;";
    for incremental in [false, true] {
        let at = format!("incremental={incremental}: scrolled ancestor");
        let (mut session, log) = wrapped_session(wrapper_style, canvas_style, incremental);
        let wrapper = session.harness().node("#wrapper");
        session.harness_mut().base_mut().scroll_to(
            wrapper,
            0.0,
            100.0,
            blitz_dom::ScrollBehavior::Instant,
        );
        let actual_scroll = session
            .harness()
            .base()
            .get_node(wrapper)
            .expect("wrapper node exists")
            .scroll_offset()
            .y;
        assert!(
            (actual_scroll - 100.0).abs() < 1e-3,
            "{at}: wrapper scrolled to 100px, got {actual_scroll}"
        );

        // Wrapper at (20, 30), scrolled by 100px: canvas border-box at (30, 80),
        // content-box origin (padding 12 + border 3) at (45, 95).
        // Pressing at (70, 125) -> content-box local (25, 30).
        // Moving to (115, 135) -> content-box local (70, 40).
        session.harness_mut().mouse_down_at(70.0, 125.0);
        session.harness_mut().move_mouse_to(115.0, 135.0);
        let heard = log.lock().expect("the log is not poisoned").clone();
        assert!(heard.len() == 2, "{at}: heard down and move, got {heard:?}");
        match heard[0] {
            Heard::Down { page, client } => {
                assert_pair_close(page, (25.0, 30.0), &format!("{at}: down page"));
                assert_pair_close(client, (25.0, 30.0), &format!("{at}: down client"));
            }
            other => panic!("{at}: expected down first, got {other:?}"),
        }
        match heard[1] {
            Heard::Move { page, client } => {
                assert_pair_close(page, (70.0, 40.0), &format!("{at}: move page"));
                assert_pair_close(client, (70.0, 40.0), &format!("{at}: move client"));
            }
            other => panic!("{at}: expected move second, got {other:?}"),
        }
    }
}

#[test]
fn a_transformed_widget_hears_inverse_mapped_content_box_coordinates() {
    let canvas_style = "position: absolute; left: 10px; top: 20px; box-sizing: content-box; \
                        width: 100px; height: 60px; padding: 12px; border: 3px solid black;";
    // Content-box origin in wrapper frame is (10 + 15, 20 + 15) = (25, 35).
    // Local content points tested: down=(20, 15) => wrapper=(45, 50), move=(60, 45) => wrapper=(85, 80).
    let cases = [
        (
            "translate",
            "position: absolute; left: 0; top: 0; width: 300px; height: 240px; \
             transform-origin: 0 0; transform: translate(40px, 25px);",
            (85.0_f32, 75.0_f32),
            (125.0_f32, 105.0_f32),
        ),
        (
            "scale(2)",
            "position: absolute; left: 0; top: 0; width: 300px; height: 240px; \
             transform-origin: 0 0; transform: scale(2);",
            (90.0_f32, 100.0_f32),
            (170.0_f32, 160.0_f32),
        ),
        (
            "scale(0.5)",
            "position: absolute; left: 100px; top: 80px; width: 300px; height: 240px; \
             transform-origin: 0 0; transform: scale(0.5);",
            (122.5_f32, 105.0_f32),
            (142.5_f32, 120.0_f32),
        ),
        (
            "rotate(90deg)",
            "position: absolute; left: 260px; top: 60px; width: 300px; height: 240px; \
             transform-origin: 0 0; transform: rotate(90deg);",
            // 90deg CW around (0, 0) + (260, 60): (x, y) -> (260 - y, 60 + x)
            (210.0_f32, 105.0_f32),
            (180.0_f32, 145.0_f32),
        ),
    ];

    for incremental in [false, true] {
        for (name, wrapper_style, down_pt, move_pt) in cases {
            let at = format!("incremental={incremental}: {name}");
            let (mut session, log) = wrapped_session(wrapper_style, canvas_style, incremental);

            session.harness_mut().mouse_down_at(down_pt.0, down_pt.1);
            session.harness_mut().move_mouse_to(move_pt.0, move_pt.1);

            let heard = log.lock().expect("the log is not poisoned").clone();
            assert!(heard.len() == 2, "{at}: heard down and move, got {heard:?}");
            match heard[0] {
                Heard::Down { page, client } => {
                    assert_pair_close(page, (20.0, 15.0), &format!("{at}: down page"));
                    assert_pair_close(client, (20.0, 15.0), &format!("{at}: down client"));
                }
                other => panic!("{at}: expected down first, got {other:?}"),
            }
            match heard[1] {
                Heard::Move { page, client } => {
                    assert_pair_close(page, (60.0, 45.0), &format!("{at}: move page"));
                    assert_pair_close(client, (60.0, 45.0), &format!("{at}: move client"));
                }
                other => panic!("{at}: expected move second, got {other:?}"),
            }
        }
    }
}
