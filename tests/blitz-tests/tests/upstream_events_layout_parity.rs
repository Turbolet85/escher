//! Dual-layout-mode (`incremental in [false, true]`) and `DioxusDocument` regression tests for
//! synchronized upstream event, password-clipboard security, viewport resize, and inline layout
//! behaviors under deterministic headless execution.

use std::range::Range;
use std::sync::{Arc, Mutex};

use ::keyboard_types::{Key, Modifiers, NamedKey};
use blitz_dom::{
    BaseDocument, Document, DocumentConfig, EventDriver, EventHandler, NodeId, node::TextLayout,
};
use blitz_html::HtmlDocument;
use blitz_test_harness::{Harness, HarnessOptions, key_event, mouse_pointer_event};
use blitz_traits::events::{
    BlitzBeforeInputEvent, BlitzImeEvent, BlitzInputType, BlitzSelectEvent,
    BlitzSelectionDirection, BlitzWindowResizeEvent, DomEvent, DomEventData, EventState, KeyState,
    UiEvent, UiEventData,
};
use blitz_traits::shell::{ClipboardError, ColorScheme, ShellProvider, Viewport};
use dioxus::prelude::*;
use dioxus_native_dom::{
    DioxusDocument, MASKED_VALUE, NativeClipboardData, NativeSelectionData, Snapshot,
};
use seven_guis::stand;

#[cfg(target_os = "macos")]
const ACTION: Modifiers = Modifiers::META;
#[cfg(not(target_os = "macos"))]
const ACTION: Modifiers = Modifiers::CONTROL;

fn html_doc(html: &str, inc: bool) -> Harness<HtmlDocument> {
    Harness::<HtmlDocument>::from_html_with(
        html,
        HarnessOptions {
            font_ctx: Some(stand::font_ctx()),
            incremental: Some(inc),
            ..Default::default()
        },
    )
}

fn dx_doc(app: fn() -> Element, inc: bool) -> Harness<DioxusDocument> {
    Harness::from_vdom(VirtualDom::new(app), stand::options(inc))
}

fn kd(key: Key, mods: Modifiers) -> UiEvent {
    UiEvent::untimed(UiEventData::KeyDown(key_event(
        key,
        KeyState::Pressed,
        mods,
    )))
}

fn ch(s: &str) -> UiEvent {
    kd(Key::Character(s.into()), Modifiers::empty())
}

fn nk(k: NamedKey) -> UiEvent {
    kd(Key::Named(k), Modifiers::empty())
}

fn paste(s: &str) -> UiEvent {
    UiEvent::untimed(UiEventData::Paste(s.into()))
}

fn shortcut(k: &str) -> [UiEvent; 2] {
    let key = Key::Character(k.into());
    let down = key_event(key.clone(), KeyState::Pressed, ACTION);
    let up = key_event(key, KeyState::Released, ACTION);
    [
        UiEvent::untimed(UiEventData::KeyDown(down)),
        UiEvent::untimed(UiEventData::KeyUp(up)),
    ]
}

fn send_shortcuts<D: Document>(h: &mut Harness<D>, keys: &[&str]) {
    for k in keys {
        for ev in shortcut(k) {
            h.dispatch(ev);
        }
    }
    h.pump();
}

fn key_backspace() -> UiEvent {
    #[cfg(target_os = "macos")]
    {
        UiEvent::untimed(UiEventData::AppleStandardKeybinding(
            "deleteBackward:".into(),
        ))
    }
    #[cfg(not(target_os = "macos"))]
    {
        nk(NamedKey::Backspace)
    }
}

fn editor_state<D: Document>(h: &Harness<D>, id: NodeId) -> (String, String) {
    let doc = h.base();
    let el = doc.get_node(id).expect("node").element_data().expect("el");
    let ed = &el.text_input_data().expect("input").editor;
    (ed.text().into_owned(), ed.displayed_text().to_string())
}

#[track_caller]
fn assert_snapshot_masked(snap: &Snapshot, id: &str, secret: &str, inc: bool) {
    let node = snap.get(id).expect("snapshot node");
    assert_eq!(node.state.value.as_deref(), Some(MASKED_VALUE), "inc={inc}");
    for n in snap.nodes() {
        assert!(!n.name.contains(secret), "inc={inc}: leaked in name");
        let leaked = n.state.value.as_deref().is_some_and(|v| v.contains(secret));
        assert!(!leaked, "inc={inc}: leaked in value");
    }
}

#[derive(Default)]
struct RecordingClipboard(Mutex<Vec<String>>);

impl RecordingClipboard {
    fn writes(&self) -> Vec<String> {
        self.0.lock().expect("lock").clone()
    }
}

impl ShellProvider for RecordingClipboard {
    fn set_clipboard_text(&self, text: String) -> Result<(), ClipboardError> {
        self.0.lock().expect("lock").push(text);
        Ok(())
    }
}

struct FnHandler<F>(F);

impl<F: FnMut(&mut DomEvent, &mut EventState)> EventHandler for FnHandler<F> {
    fn handle_event(
        &mut self,
        _: &[NodeId],
        ev: &mut DomEvent,
        _: &mut dyn Document,
        st: &mut EventState,
    ) {
        (self.0)(ev, st);
    }
}

fn drive_with(
    h: &mut Harness<HtmlDocument>,
    evs: impl IntoIterator<Item = UiEvent>,
    f: impl FnMut(&mut DomEvent, &mut EventState),
) {
    let mut doc = h.base_mut();
    let mut drv = EventDriver::new(&mut *doc, FnHandler(f));
    for ev in evs {
        drv.handle_ui_event(ev);
    }
}

fn run_bi(
    h: &mut Harness<HtmlDocument>,
    evs: impl IntoIterator<Item = UiEvent>,
    prevent: bool,
) -> (Vec<String>, Vec<BlitzBeforeInputEvent>) {
    let (mut names, mut bis) = (Vec::new(), Vec::new());
    drive_with(h, evs, |ev, st| {
        names.push(ev.name().to_string());
        if let DomEventData::BeforeInput(d) = &ev.data {
            bis.push(d.clone());
            if prevent {
                st.prevent_default();
            }
        }
    });
    (names, bis)
}

#[track_caller]
fn check_bi(
    h: &mut Harness<HtmlDocument>,
    id: NodeId,
    mk: impl Fn() -> Vec<UiEvent>,
    kind: BlitzInputType,
    before: &str,
    after: &str,
    inc: bool,
) {
    assert_eq!(run_bi(h, mk(), true).1[0].input_type, kind, "inc={inc}");
    assert_eq!(editor_state(h, id).0, before, "inc={inc}");
    assert_eq!(run_bi(h, mk(), false).1[0].input_type, kind, "inc={inc}");
    assert_eq!(editor_state(h, id).0, after, "inc={inc}");
}

#[test]
fn password_clipboard_blocking_and_paste_masking_hold_in_both_layout_modes() {
    fn pw_app() -> Element {
        rsx! { div { id: "root", input { id: "pw", r#type: "password", value: "s3cr3t" } } }
    }

    for inc in [false, true] {
        let mut h = html_doc(
            r#"<html><body><input id="pw" type="password" autofocus value="s3cr3t"></body></html>"#,
            inc,
        );
        let clip = Arc::new(RecordingClipboard::default());
        h.base_mut().set_shell_provider(clip.clone());
        let pw = h.node("#pw");
        assert_eq!(h.focused(), Some(pw), "inc={inc}");
        assert_eq!(editor_state(&h, pw), ("s3cr3t".into(), "••••••".into()));

        h.dispatch_recorded(shortcut("a"));
        let copy = h.dispatch_recorded(shortcut("c"));
        let cut = h.dispatch_recorded(shortcut("x"));
        assert!(clip.writes().is_empty(), "inc={inc}");
        assert!(
            !copy
                .iter()
                .chain(&cut)
                .any(|e| e == "beforeinput" || e == "input")
        );
        assert_eq!(editor_state(&h, pw), ("s3cr3t".into(), "••••••".into()));

        let (names, bis) = run_bi(&mut h, [paste("newpw")], false);
        assert_eq!(
            names,
            ["paste", "beforeinput", "input", "selectionchange"],
            "inc={inc}"
        );
        assert_eq!(
            bis,
            [BlitzBeforeInputEvent {
                input_type: BlitzInputType::InsertFromPaste,
                data: Some("newpw".into()),
                is_composing: false,
            }]
        );
        assert_eq!(editor_state(&h, pw), ("newpw".into(), "•••••".into()));

        let mut dx = dx_doc(pw_app, inc);
        let dx_clip = Arc::new(RecordingClipboard::default());
        dx.base_mut().set_shell_provider(dx_clip.clone());
        dx.click("#pw");
        let dx_pw = dx.node("#pw");
        assert_eq!(dx.focused(), Some(dx_pw), "inc={inc}");
        assert_snapshot_masked(&dx.doc.snapshot(), "pw", "s3cr3t", inc);

        send_shortcuts(&mut dx, &["a", "c", "x"]);
        assert!(dx_clip.writes().is_empty(), "inc={inc}");
        assert_eq!(editor_state(&dx, dx_pw), ("s3cr3t".into(), "••••••".into()));
        assert_snapshot_masked(&dx.doc.snapshot(), "pw", "s3cr3t", inc);

        dx.dispatch(paste("pasted99"));
        dx.pump();
        assert_eq!(
            editor_state(&dx, dx_pw),
            ("pasted99".into(), "••••••••".into())
        );
        assert_snapshot_masked(&dx.doc.snapshot(), "pw", "pasted99", inc);
    }
}

#[test]
fn normal_clipboard_copy_cut_paste_round_trips_in_both_layout_modes() {
    fn clip_app() -> Element {
        let mut pasted = use_signal(String::new);
        let set_dt = |e: &Event<ClipboardData>, val: &str| {
            let d = e.data();
            let dt = d
                .downcast::<NativeClipboardData>()
                .expect("clip")
                .data_transfer();
            dt.set_data("text/plain", val).expect("set");
            e.prevent_default();
        };
        rsx! {
            div {
                oncopy: move |e| set_dt(&e, "dx-copy"),
                oncut: move |e| set_dt(&e, "dx-cut"),
                onpaste: move |e| {
                    let d = e.data();
                    let dt = d.downcast::<NativeClipboardData>().expect("clip").data_transfer();
                    pasted.set(dt.get_as_text().expect("text"));
                },
                input { id: "plain", value: "alpha" }
            }
            output { id: "pasted", "{pasted}" }
        }
    }

    for inc in [false, true] {
        for tag in [
            r#"<input id="f" autofocus value="hello">"#,
            r#"<textarea id="f" autofocus>hello</textarea>"#,
        ] {
            let mut h = html_doc(&format!("<html><body>{tag}</body></html>"), inc);
            let clip = Arc::new(RecordingClipboard::default());
            h.base_mut().set_shell_provider(clip.clone());
            let f = h.node("#f");
            assert_eq!(h.focused(), Some(f), "inc={inc}");

            h.dispatch_recorded(shortcut("a"));
            let copy = h.dispatch_recorded(shortcut("c"));
            assert!(!copy.iter().any(|e| e == "input"), "inc={inc}");
            let cut = h.dispatch_recorded(shortcut("x"));
            assert!(cut.iter().any(|e| e == "beforeinput") && cut.iter().any(|e| e == "input"));
            assert_eq!(editor_state(&h, f).0, "", "inc={inc}");
            assert_eq!(clip.writes(), ["hello", "hello"], "inc={inc}");

            h.dispatch_recorded([paste("restored")]);
            assert_eq!(editor_state(&h, f).0, "restored", "inc={inc}");
        }

        let mut dx = dx_doc(clip_app, inc);
        let clip = Arc::new(RecordingClipboard::default());
        dx.base_mut().set_shell_provider(clip.clone());
        dx.click("#plain");
        let plain = dx.node("#plain");
        assert_eq!(dx.focused(), Some(plain), "inc={inc}");
        send_shortcuts(&mut dx, &["a", "c", "x"]);
        assert_eq!(clip.writes(), ["dx-copy", "dx-cut"], "inc={inc}");
        assert_eq!(editor_state(&dx, plain).0, "alpha", "inc={inc}");

        dx.dispatch(paste("beta"));
        dx.pump();
        assert_eq!(dx.text_content("#pasted"), "beta", "inc={inc}");
        assert_eq!(editor_state(&dx, plain).0, "beta", "inc={inc}");
    }
}

#[test]
fn beforeinput_cancelability_ime_and_dioxus_edits_match_across_layout_modes() {
    fn edit_app() -> Element {
        rsx! { div { id: "root", input { id: "edit", value: "" } } }
    }

    for inc in [false, true] {
        let mut h = html_doc(
            r#"<html><body><input id="f" autofocus value="abc"></body></html>"#,
            inc,
        );
        let f = h.node("#f");
        assert_eq!(h.focused(), Some(f), "inc={inc}");
        h.dispatch_recorded([nk(NamedKey::End)]);

        check_bi(
            &mut h,
            f,
            || vec![ch("!")],
            BlitzInputType::InsertText,
            "abc",
            "abc!",
            inc,
        );
        check_bi(
            &mut h,
            f,
            || vec![key_backspace()],
            BlitzInputType::DeleteContentBackward,
            "abc!",
            "abc",
            inc,
        );
        check_bi(
            &mut h,
            f,
            || vec![paste("Z")],
            BlitzInputType::InsertFromPaste,
            "abc",
            "abcZ",
            inc,
        );
        run_bi(&mut h, shortcut("a"), false);
        check_bi(
            &mut h,
            f,
            || shortcut("x").to_vec(),
            BlitzInputType::DeleteByCut,
            "abcZ",
            "",
            inc,
        );

        let ime_evs = [
            UiEvent::untimed(UiEventData::Ime(BlitzImeEvent::Preedit(
                "に".into(),
                Some((0, 3)),
            ))),
            UiEvent::untimed(UiEventData::Ime(BlitzImeEvent::Commit("日".into()))),
        ];
        assert_eq!(
            run_bi(&mut h, ime_evs, true).1,
            [BlitzBeforeInputEvent {
                input_type: BlitzInputType::InsertCompositionText,
                data: Some("日".into()),
                is_composing: true,
            }]
        );
        assert_eq!(editor_state(&h, f).0, "日", "inc={inc}");

        let mut ta_h = html_doc(
            r#"<html><body><textarea id="ta" autofocus>a</textarea></body></html>"#,
            inc,
        );
        let ta = ta_h.node("#ta");
        assert_eq!(ta_h.focused(), Some(ta), "inc={inc}");
        check_bi(
            &mut ta_h,
            ta,
            || vec![nk(NamedKey::Enter)],
            BlitzInputType::InsertLineBreak,
            "a",
            "\na",
            inc,
        );

        let mut dx = dx_doc(edit_app, inc);
        let clip = Arc::new(RecordingClipboard::default());
        dx.base_mut().set_shell_provider(clip.clone());
        dx.click("#edit");
        let edit = dx.node("#edit");
        assert_eq!(dx.focused(), Some(edit), "inc={inc}");
        dx.type_text("hi");
        assert_eq!(editor_state(&dx, edit).0, "hi", "inc={inc}");
        dx.dispatch(paste("!"));
        dx.pump();
        assert_eq!(editor_state(&dx, edit).0, "hi!", "inc={inc}");
        send_shortcuts(&mut dx, &["a", "x"]);
        assert_eq!(editor_state(&dx, edit).0, "", "inc={inc}");
        assert_eq!(clip.writes(), ["hi!"], "inc={inc}");
    }
}

#[test]
fn onselect_utf8_utf16_ranges_and_direction_match_across_layout_modes() {
    fn select_app() -> Element {
        let mut seen = use_signal(String::new);
        rsx! {
            div {
                onselect: move |e| {
                    let d = e.data();
                    let s = d
                        .downcast::<NativeSelectionData>()
                        .expect("sel")
                        .selection()
                        .expect("selection");
                    seen.set(format!(
                        "{:?}|{:?}|{:?}",
                        s.utf8_range.start..s.utf8_range.end,
                        s.utf16_range.start..s.utf16_range.end,
                        s.direction
                    ));
                },
                input { id: "field", value: "a💜b" }
            }
            output { id: "seen", "{seen}" }
        }
    }

    let mk = |u8r, u16r, dir| BlitzSelectEvent {
        utf8_range: Range::from(u8r),
        utf16_range: Range::from(u16r),
        direction: dir,
    };
    let expected = [
        mk(1..5, 1..3, BlitzSelectionDirection::Forward),
        mk(1..5, 1..3, BlitzSelectionDirection::Backward),
        mk(0..6, 0..4, BlitzSelectionDirection::Forward),
    ];

    for inc in [false, true] {
        for tag in [
            r#"<input id="field" value="a💜b">"#,
            r#"<textarea id="field">a💜b</textarea>"#,
        ] {
            let mut h = html_doc(&format!("<div>{tag}</div>"), inc);
            h.click("#field");
            let f = h.node("#field");
            assert_eq!(h.focused(), Some(f), "inc={inc}");
            let mut seen = Vec::new();
            let seq = [
                nk(NamedKey::Home),
                nk(NamedKey::ArrowRight),
                kd(Key::Named(NamedKey::ArrowRight), Modifiers::SHIFT),
                nk(NamedKey::ArrowLeft),
                UiEvent::untimed(UiEventData::AppleStandardKeybinding("moveForward:".into())),
                UiEvent::untimed(UiEventData::AppleStandardKeybinding(
                    "moveBackwardAndModifySelection:".into(),
                )),
                kd(Key::Character("a".into()), ACTION),
            ];
            drive_with(&mut h, seq, |ev, _| {
                if let DomEventData::Select(s) = &ev.data {
                    assert_eq!(ev.target, f);
                    seen.push(s.clone());
                }
            });
            assert_eq!(seen, expected, "inc={inc}: {tag}");
        }

        let mut dx = dx_doc(select_app, inc);
        dx.click("#field");
        assert_eq!(dx.focused(), Some(dx.node("#field")), "inc={inc}");
        dx.press_with(Key::Character("a".into()), ACTION);
        assert_eq!(dx.text_content("#seen"), "0..6|0..4|Forward", "inc={inc}");
    }
}

#[test]
fn input_and_textarea_change_commit_order_holds_across_layout_modes() {
    type Entry = (&'static str, NodeId, Option<String>);
    fn run_log(
        h: &mut Harness<HtmlDocument>,
        evs: impl IntoIterator<Item = UiEvent>,
    ) -> Vec<Entry> {
        let mut out = Vec::new();
        drive_with(h, evs, |ev, _| {
            let val = match &ev.data {
                DomEventData::Input(d) | DomEventData::Change(d) => Some(d.value.clone()),
                DomEventData::Blur(_) | DomEventData::Submit(_) => None,
                _ => return,
            };
            out.push((ev.name(), ev.target, val));
        });
        h.pump();
        out
    }
    fn click_of(h: &Harness<HtmlDocument>, sel: &str) -> [UiEvent; 2] {
        let (x, y) = h.center_of(sel);
        let p = mouse_pointer_event(x, y);
        [
            UiEvent::untimed(UiEventData::PointerDown(p.clone())),
            UiEvent::untimed(UiEventData::PointerUp(p)),
        ]
    }
    fn change_app() -> Element {
        let mut log = use_signal(Vec::<String>::new);
        rsx! {
            div { id: "root",
                input { id: "txt", r#type: "text", value: "hi", onchange: move |e| log.write().push(format!("txt:{}", e.value())) }
                input { id: "pw", r#type: "password", value: "a", onchange: move |e| log.write().push(format!("pw:{}", e.value())) }
                textarea { id: "ta", onchange: move |e| log.write().push(format!("ta:{}", e.value())) }
                button { id: "other", "Other" }
                output { id: "log", "{log.read().join(\"|\")}" }
            }
        }
    }

    for inc in [false, true] {
        // Single-input form triggers HTML implicit submission on Enter.
        let mut h = html_doc(
            r#"<html><body>
                <form id="f"><input id="txt" type="text" value="hi" style="width:100px;height:24px"></form>
                <input id="pw" type="password" value="a" style="width:100px;height:24px">
                <textarea id="ta" style="width:120px;height:60px"></textarea>
                <button id="other" type="button" style="width:60px;height:24px">Other</button>
            </body></html>"#,
            inc,
        );
        let (form, txt, pw, ta) = (h.node("#f"), h.node("#txt"), h.node("#pw"), h.node("#ta"));
        let c_txt = click_of(&h, "#txt");
        let c_other = click_of(&h, "#other");

        let log = run_log(
            &mut h,
            c_txt.into_iter().chain([ch("!"), nk(NamedKey::Enter)]),
        );
        let ci = log
            .iter()
            .position(|e| e == &("change", txt, Some("hi!".into())))
            .expect("ch");
        let si = log
            .iter()
            .position(|e| e == &("submit", form, None))
            .expect("sub");
        assert!(ci < si, "inc={inc}");

        let log = run_log(&mut h, [ch("?")].into_iter().chain(c_other.clone()));
        let ci = log
            .iter()
            .position(|e| e == &("change", txt, Some("hi!?".into())))
            .expect("ch");
        let bi = log
            .iter()
            .position(|e| e == &("blur", txt, None))
            .expect("blur");
        assert!(ci < bi, "inc={inc}");

        let pw_evs =
            click_of(&h, "#pw")
                .into_iter()
                .chain([key_backspace(), ch("z"), nk(NamedKey::Enter)]);
        assert!(run_log(&mut h, pw_evs).contains(&("change", pw, Some("z".into()))));
        assert_eq!(editor_state(&h, pw), ("z".into(), "•".into()), "inc={inc}");

        let ta_evs = click_of(&h, "#ta")
            .into_iter()
            .chain([ch("a"), nk(NamedKey::Enter), ch("b")]);
        assert!(
            !run_log(&mut h, ta_evs)
                .iter()
                .any(|(n, _, _)| *n == "change")
        );
        let log = run_log(&mut h, c_other);
        let ci = log
            .iter()
            .position(|e| e == &("change", ta, Some("a\nb".into())))
            .expect("ch");
        let bi = log
            .iter()
            .position(|e| e == &("blur", ta, None))
            .expect("blur");
        assert!(ci < bi, "inc={inc}");

        let mut dx = dx_doc(change_app, inc);
        dx.click("#txt");
        dx.type_text("!");
        dx.press(Key::Named(NamedKey::Enter));
        assert_eq!(dx.text_content("#log"), "txt:hi!", "inc={inc}");

        dx.click("#pw");
        dx.type_text("9");
        dx.press(Key::Named(NamedKey::Enter));
        assert_eq!(dx.text_content("#log"), "txt:hi!|pw:a9", "inc={inc}");
        let snap = dx.doc.snapshot();
        let pw_node = snap.get("pw").expect("pw snapshot");
        assert_eq!(
            pw_node.state.value.as_deref(),
            Some(MASKED_VALUE),
            "inc={inc}"
        );
        assert!(!pw_node.name.contains("a9"), "inc={inc}");

        dx.click("#ta");
        dx.type_text("a");
        dx.press(Key::Named(NamedKey::Enter));
        dx.type_text("b");
        assert_eq!(dx.text_content("#log"), "txt:hi!|pw:a9", "inc={inc}");
        dx.click("#other");
        assert_eq!(
            dx.text_content("#log"),
            "txt:hi!|pw:a9|ta:a\nb",
            "inc={inc}"
        );
    }
}

#[test]
fn viewport_resize_parity_holds_across_layout_modes_and_dioxus() {
    let drain = |doc: &mut HtmlDocument| {
        let mut out = Vec::new();
        EventDriver::new(
            doc,
            FnHandler(|ev: &mut DomEvent, _: &mut EventState| {
                if let DomEventData::WindowResize(s) = ev.data {
                    out.push(s);
                }
            }),
        )
        .flush_pending_events();
        out
    };
    fn box_app() -> Element {
        rsx! { div { id: "panel", style: "position: fixed; left: 0; top: 0; width: 100vw; height: 40px;" } }
    }
    let vr = |width, height| BlitzWindowResizeEvent { width, height };

    for inc in [false, true] {
        let mut doc = HtmlDocument::from_html(
            "<!doctype html><html><body></body></html>",
            DocumentConfig {
                viewport: Some(Viewport::new(800, 600, 1.0, ColorScheme::Light)),
                incremental: Some(inc),
                ..Default::default()
            },
        );
        doc.resolve_at_time_origin();
        assert!(drain(&mut doc).is_empty(), "inc={inc}");

        doc.set_viewport(Viewport::new(900, 700, 2.0, ColorScheme::Light));
        doc.resolve_at_time_origin();
        assert_eq!(drain(&mut doc), [vr(450.0, 350.0)], "inc={inc}");

        doc.viewport_mut().set_zoom(2.0);
        doc.resolve_at_time_origin();
        assert_eq!(drain(&mut doc), [vr(225.0, 175.0)], "inc={inc}");

        doc.set_viewport(Viewport::new(450, 350, 1.0, ColorScheme::Light));
        doc.resolve_at_time_origin();
        let _ = drain(&mut doc);
        doc.set_viewport(Viewport::new(900, 700, 2.0, ColorScheme::Dark));
        doc.resolve_at_time_origin();
        assert!(drain(&mut doc).is_empty(), "inc={inc}");

        doc.viewport_mut().window_size = (1000, 800);
        doc.resolve_at_time_origin();
        doc.viewport_mut().window_size = (1200, 900);
        doc.resolve_at_time_origin();
        assert_eq!(drain(&mut doc), [vr(600.0, 450.0)], "inc={inc}");

        let mut dx = dx_doc(box_app, inc);
        dx.set_viewport_size(640, 480);
        assert_eq!(dx.layout_rect("#panel").width, 640.0, "inc={inc}");
        dx.base_mut()
            .set_viewport(Viewport::new(1000, 600, 2.0, ColorScheme::Light));
        dx.pump();
        assert_eq!(dx.layout_rect("#panel").width, 500.0, "inc={inc}");
        dx.base_mut().viewport_mut().set_zoom(2.0);
        dx.pump();
        assert_eq!(dx.layout_rect("#panel").width, 250.0, "inc={inc}");
    }
}

fn inline_layout<'a>(doc: &'a BaseDocument, sel: &str) -> &'a TextLayout {
    let id = doc.query_selector(sel).expect("sel").expect("node");
    let node = doc.get_node(id).expect("node");
    if let Some(il) = node
        .element_data()
        .and_then(|e| e.inline_layout_data.as_deref())
    {
        return il;
    }
    let child = node.layout_children.borrow().as_ref().expect("children")[0];
    let c = doc
        .get_node(child)
        .expect("child")
        .element_data()
        .expect("el");
    c.inline_layout_data.as_deref().expect("inline")
}

const FLEX_TABS_CSS: &str = r#"
    :not(:hover) { scrollbar-color: rgb(0 0 0 / 0%) rgb(0 0 0 / 0%); }
    :hover { scrollbar-color: #888 rgb(0 0 0 / 0%); }
    .outer { display: flex; width: 800px; } .pane { display: flex; flex: 1; flex-direction: column; }
    .row { display: flex; } .tabs { display: flex; flex-direction: column; }
    .tabs-list { display: flex; width: fit-content; flex: 1; flex-direction: row; gap: 4px; }
    .tab { padding: 4px 8px; border: none; color: #555; } .tab:hover { color: #111; }
    img { max-width: 100%; }
"#;

#[test]
fn inline_measure_clobber_scenarios_match_between_full_and_incremental_layout() {
    let text_html = format!(
        r#"<style>{FLEX_TABS_CSS}</style>
        <div class="outer"><div class="pane"><div class="row"><div class="tabs"><div class="tabs-list">
            <button id="t1" class="tab">All <span>210</span></button>
            <button id="t2" class="tab">Unread <span>10</span></button>
            <button id="t3" class="tab">Flagged <span>35</span></button>
        </div></div></div></div></div>"#
    );
    let run_text = |inc: bool| {
        let mut h = html_doc(&text_html, inc);
        for s in ["#t1", "#t2", "#t3"] {
            assert_eq!(inline_layout(&h.base(), s).layout.len(), 1);
        }
        let pos = h.layout_rect("#t2");
        h.move_mouse_to(pos.x + 5.0, pos.y + 5.0);
        h.pump();
        for s in ["#t1", "#t2", "#t3"] {
            assert_eq!(
                inline_layout(&h.base(), s).layout.len(),
                1,
                "inc={inc}: {s}"
            );
        }
        (
            h.layout_rect("#t1"),
            h.layout_rect("#t2"),
            h.layout_rect("#t3"),
        )
    };
    assert_eq!(run_text(false), run_text(true));

    let img_html = format!(
        r#"<style>{FLEX_TABS_CSS}</style>
        <div class="outer"><div class="pane"><div class="row"><div class="tabs"><div class="tabs-list">
            <button id="t1" class="tab">All <img id="pic" src="data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAYAAAD0In+KAAAADUlEQVR4nGNgYGD4DwABBAEAX+XBhAAAAABJRU5ErkJggg==" width="100" height="20"></button>
            <button id="t2" class="tab">Unread <span>10</span></button>
            <button id="t3" class="tab">Flagged <span>35</span></button>
        </div></div></div></div></div>"#
    );
    let run_img = |inc: bool| {
        let mut h = html_doc(&img_html, inc);
        let before = h.layout_rect("#pic");
        assert_eq!(before.width, 100.0);
        let pos = h.layout_rect("#t2");
        h.move_mouse_to(pos.x + 5.0, pos.y + 5.0);
        h.pump();
        let after = h.layout_rect("#pic");
        assert_eq!(after, before);
        (
            h.layout_rect("#t1"),
            h.layout_rect("#t2"),
            h.layout_rect("#t3"),
            after,
        )
    };
    assert_eq!(run_img(false), run_img(true));
}
