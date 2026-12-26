//! Integration tests for unified multiline `<textarea>` value and child-text
//! synchronization across HTML parsing, reactive `DioxusDocument` updates,
//! controlled `oninput` echoing, `Snapshot`, `escher_driver::Session` replay,
//! single-line/password `<input>` non-regression, and incremental vs.
//! non-incremental layout parity.

use std::range::Range;
use std::sync::{Arc, Mutex};

use blitz_dom::{
    BaseDocument, Document, DocumentConfig, EventDriver, EventHandler, LocalName, NodeId, QualName,
    local_name, ns,
};
use blitz_html::{HtmlDocument, HtmlProvider};
use blitz_test_harness::{Harness, HarnessOptions, key_event};
use blitz_traits::events::{DomEvent, DomEventData, EventState, KeyState, UiEvent, UiEventData};
use blitz_traits::shell::{ColorScheme, Viewport};
use blitz_traits::time::Timestamp;
use blitz_traits::{Key, Modifiers, NamedKey};
use dioxus::prelude::*;
use dioxus_native_dom::{DioxusDocument, MASKED_VALUE};
use escher_driver::{ArgValue, Call, Outcome, Session};
use seven_guis::stand;

fn html_harness(html: &str, incremental: bool) -> Harness<HtmlDocument> {
    Harness::<HtmlDocument>::from_html_with(
        html,
        HarnessOptions {
            font_ctx: Some(stand::font_ctx()),
            incremental: Some(incremental),
            ..Default::default()
        },
    )
}

fn html_doc(html: &str, incremental: bool) -> HtmlDocument {
    let mut doc = HtmlDocument::from_html(
        html,
        DocumentConfig {
            viewport: Some(Viewport::new(400, 300, 1.0, ColorScheme::Light)),
            html_parser_provider: Some(Arc::new(HtmlProvider) as _),
            font_ctx: Some(stand::font_ctx()),
            incremental: Some(incremental),
            ..Default::default()
        },
    );
    doc.resolve_at_time_origin();
    doc
}

fn dx_harness(app: fn() -> Element, incremental: bool) -> Harness<DioxusDocument> {
    Harness::from_vdom(VirtualDom::new(app), stand::options(incremental))
}

fn attr_qname(name: &str) -> QualName {
    QualName::new(None, ns!(), LocalName::from(name))
}

#[track_caller]
fn editor_text_by_selector<D: Document>(harness: &Harness<D>, selector: &str) -> String {
    let doc = harness.base();
    let id = doc
        .query_selector(selector)
        .ok()
        .flatten()
        .unwrap_or_else(|| panic!("missing selector {selector}"));
    doc.get_node(id)
        .unwrap()
        .element_data()
        .unwrap()
        .text_input_data()
        .expect("node has text_input_data")
        .editor
        .raw_text()
        .to_string()
}

#[track_caller]
fn selection_by_selector<D: Document>(harness: &Harness<D>, selector: &str) -> Range<usize> {
    let doc = harness.base();
    let id = doc
        .query_selector(selector)
        .ok()
        .flatten()
        .unwrap_or_else(|| panic!("missing selector {selector}"));
    doc.get_node(id)
        .unwrap()
        .element_data()
        .unwrap()
        .text_input_data()
        .expect("node has text_input_data")
        .editor
        .selection_range()
}

fn char_key_down(s: &str) -> UiEvent {
    UiEvent::untimed(UiEventData::KeyDown(key_event(
        Key::Character(s.into()),
        KeyState::Pressed,
        Modifiers::empty(),
    )))
}

fn named_key_down(k: NamedKey) -> UiEvent {
    UiEvent::untimed(UiEventData::KeyDown(key_event(
        Key::Named(k),
        KeyState::Pressed,
        Modifiers::empty(),
    )))
}

#[test]
fn html_parsed_textarea_hydration_and_form_reset_parity() {
    let html = r#"<html><body>
        <form id="f">
            <textarea id="val-only" value="line 1&#10;line 2"></textarea>
            <textarea id="child-only">alpha&#10;beta</textarea>
            <textarea id="both" value="ignored">original</textarea>
            <textarea id="empty"></textarea>
            <button id="reset" type="reset">Reset</button>
        </form>
    </body></html>"#;

    for incremental in [false, true] {
        let mut harness = html_harness(html, incremental);

        assert_eq!(
            editor_text_by_selector(&harness, "#val-only"),
            "line 1\nline 2",
            "incremental={incremental}"
        );
        assert_eq!(
            editor_text_by_selector(&harness, "#child-only"),
            "alpha\nbeta",
            "incremental={incremental}"
        );
        assert_eq!(
            editor_text_by_selector(&harness, "#both"),
            "original",
            "incremental={incremental}"
        );
        assert_eq!(
            editor_text_by_selector(&harness, "#empty"),
            "",
            "incremental={incremental}"
        );

        // Comment-only child mutations must not wipe a value-seeded textarea.
        {
            let mut doc = harness.base_mut();
            let val_id = doc.query_selector("#val-only").unwrap().unwrap();
            let comment = {
                let mut m = doc.mutate();
                let c = m.create_comment_node("anchor");
                m.append_children(val_id, &[c]);
                c
            };
            {
                let mut m = doc.mutate();
                m.remove_and_drop_node(comment);
            }
            doc.resolve_frame(Timestamp::ZERO);
        }
        assert_eq!(
            editor_text_by_selector(&harness, "#val-only"),
            "line 1\nline 2",
            "incremental={incremental}: comment churn kept value-seeded text"
        );

        // Mutate every textarea editor and reset the form.
        for sel in ["#val-only", "#child-only", "#both", "#empty"] {
            let mut doc = harness.base_mut();
            let id = doc.query_selector(sel).unwrap().unwrap();
            doc.with_text_input(id, |mut driver| {
                driver.select_all();
                driver.insert_or_replace_selection("user edit");
            });
        }
        assert_eq!(editor_text_by_selector(&harness, "#val-only"), "user edit");
        assert_eq!(
            editor_text_by_selector(&harness, "#child-only"),
            "user edit"
        );
        assert_eq!(editor_text_by_selector(&harness, "#both"), "user edit");
        assert_eq!(editor_text_by_selector(&harness, "#empty"), "user edit");

        harness.click("#reset");

        assert_eq!(
            editor_text_by_selector(&harness, "#val-only"),
            "line 1\nline 2",
            "incremental={incremental}: value-seeded textarea reset"
        );
        assert_eq!(
            editor_text_by_selector(&harness, "#child-only"),
            "alpha\nbeta",
            "incremental={incremental}: child-seeded textarea reset"
        );
        assert_eq!(
            editor_text_by_selector(&harness, "#both"),
            "original",
            "incremental={incremental}: child text precedence preserved on reset"
        );
        assert_eq!(
            editor_text_by_selector(&harness, "#empty"),
            "",
            "incremental={incremental}: empty textarea reset"
        );
    }
}

#[test]
fn dioxus_reactive_textarea_value_and_child_text_sync() {
    fn app() -> Element {
        let mut content = use_signal(|| "first\nline".to_string());
        let mut show_comment_branch = use_signal(|| false);

        rsx! {
            div {
                textarea { id: "by-val", value: "{content}" }
                textarea { id: "by-child", "{content}" }
                textarea {
                    id: "val-with-placeholder",
                    value: "{content}",
                    if show_comment_branch() {
                        ""
                    }
                }
                button {
                    id: "set-two",
                    onclick: move |_| content.set("second\nblock".to_string()),
                    "Update"
                }
                button {
                    id: "toggle-branch",
                    onclick: move |_| show_comment_branch.toggle(),
                    "Toggle"
                }
                button {
                    id: "clear",
                    onclick: move |_| content.set(String::new()),
                    "Clear"
                }
            }
        }
    }

    for incremental in [false, true] {
        let mut harness = dx_harness(app, incremental);

        for id in ["by-val", "by-child", "val-with-placeholder"] {
            assert_eq!(
                editor_text_by_selector(&harness, &format!("#{id}")),
                "first\nline",
                "incremental={incremental}, id={id} initial editor"
            );
            assert_eq!(
                harness
                    .doc
                    .snapshot()
                    .get(id)
                    .and_then(|n| n.state.value.as_deref()),
                Some("first\nline"),
                "incremental={incremental}, id={id} initial snapshot"
            );
        }

        // Reactive update across both value-seeded and child-seeded textareas.
        harness.click("#set-two");
        for id in ["by-val", "by-child", "val-with-placeholder"] {
            assert_eq!(
                editor_text_by_selector(&harness, &format!("#{id}")),
                "second\nblock",
                "incremental={incremental}, id={id} updated editor"
            );
            assert_eq!(
                harness
                    .doc
                    .snapshot()
                    .get(id)
                    .and_then(|n| n.state.value.as_deref()),
                Some("second\nblock"),
                "incremental={incremental}, id={id} updated snapshot"
            );
        }

        // Toggling a dynamic placeholder branch inside a value-seeded textarea must not wipe it.
        harness.click("#toggle-branch");
        assert_eq!(
            editor_text_by_selector(&harness, "#val-with-placeholder"),
            "second\nblock",
            "incremental={incremental}: placeholder branch preserves value"
        );

        // Clearing to empty string synchronizes every textarea cleanly.
        harness.click("#clear");
        for id in ["by-val", "by-child", "val-with-placeholder"] {
            assert_eq!(
                editor_text_by_selector(&harness, &format!("#{id}")),
                "",
                "incremental={incremental}, id={id} cleared editor"
            );
            assert_eq!(
                harness
                    .doc
                    .snapshot()
                    .get(id)
                    .and_then(|n| n.state.value.as_deref()),
                Some(""),
                "incremental={incremental}, id={id} cleared snapshot"
            );
        }
    }
}

#[test]
fn controlled_textarea_oninput_echo_preserves_caret_and_event_ordering() {
    fn controlled_app() -> Element {
        let mut by_val = use_signal(|| "hello world".to_string());
        let mut by_child = use_signal(|| "hello world".to_string());

        rsx! {
            div {
                textarea {
                    id: "ctrl-val",
                    value: "{by_val}",
                    oninput: move |ev| by_val.set(ev.value()),
                }
                textarea {
                    id: "ctrl-child",
                    oninput: move |ev| by_child.set(ev.value()),
                    "{by_child}"
                }
            }
        }
    }

    for incremental in [false, true] {
        let mut harness = dx_harness(controlled_app, incremental);

        for selector in ["#ctrl-val", "#ctrl-child"] {
            assert_eq!(
                editor_text_by_selector(&harness, selector),
                "hello world",
                "incremental={incremental}, {selector} initial"
            );
            let node_id = harness.node(selector);
            harness.base_mut().set_focus_to(node_id);
            harness.base_mut().with_text_input(node_id, |mut driver| {
                driver.select_byte_range(5, 5);
            });
            assert_eq!(
                selection_by_selector(&harness, selector),
                Range::from(5..5),
                "incremental={incremental}, {selector} caret placed"
            );

            harness.dispatch(char_key_down("!"));
            harness.pump();
            assert_eq!(
                editor_text_by_selector(&harness, selector),
                "hello! world",
                "incremental={incremental}, {selector} first mid-string insert"
            );
            assert_eq!(
                selection_by_selector(&harness, selector),
                Range::from(6..6),
                "incremental={incremental}, {selector} caret preserved after controlled echo"
            );

            harness.dispatch(char_key_down("?"));
            harness.pump();
            assert_eq!(
                editor_text_by_selector(&harness, selector),
                "hello!? world",
                "incremental={incremental}, {selector} second mid-string insert"
            );
            assert_eq!(
                selection_by_selector(&harness, selector),
                Range::from(7..7),
                "incremental={incremental}, {selector} caret still preserved"
            );
        }

        // Verify beforeinput -> input -> change ordering on a value-seeded HTML textarea.
        let mut html_h = html_harness(
            r#"<html><body>
                <textarea id="ta" value="seed" autofocus></textarea>
                <button id="other">Other</button>
            </body></html>"#,
            incremental,
        );
        assert_eq!(editor_text_by_selector(&html_h, "#ta"), "seed");

        struct Recorder(Arc<Mutex<Vec<String>>>);
        impl EventHandler for Recorder {
            fn handle_event(
                &mut self,
                _chain: &[NodeId],
                event: &mut DomEvent,
                _doc: &mut dyn Document,
                _state: &mut EventState,
            ) {
                match &event.data {
                    DomEventData::BeforeInput(_) => {
                        self.0.lock().unwrap().push("beforeinput".into());
                    }
                    DomEventData::Input(ev) => {
                        self.0.lock().unwrap().push(format!("input:{}", ev.value));
                    }
                    DomEventData::Change(ev) => {
                        self.0.lock().unwrap().push(format!("change:{}", ev.value));
                    }
                    _ => {}
                }
            }
        }

        let log = Arc::new(Mutex::new(Vec::new()));
        {
            let mut doc = html_h.base_mut();
            let mut driver = EventDriver::new(&mut *doc, Recorder(log.clone()));
            driver.handle_ui_event(named_key_down(NamedKey::End));
            driver.handle_ui_event(char_key_down("!"));
            driver.handle_ui_event(named_key_down(NamedKey::Tab));
        }
        assert_eq!(
            *log.lock().unwrap(),
            vec!["beforeinput", "input:seed!", "change:seed!"],
            "incremental={incremental}: beforeinput/input/change order"
        );
    }
}

#[test]
fn escher_driver_session_replay_and_snapshot_parity_for_textarea() {
    fn session_app() -> Element {
        let mut note = use_signal(|| "seed-val".to_string());
        let mut child_note = use_signal(|| "seed-child".to_string());
        rsx! {
            div {
                textarea {
                    id: "val-ta",
                    value: "{note}",
                    oninput: move |ev| note.set(ev.value()),
                }
                textarea {
                    id: "child-ta",
                    oninput: move |ev| child_note.set(ev.value()),
                    "{child_note}"
                }
                button {
                    id: "sync-btn",
                    onclick: move |_| {
                        note.set("synced-a\nline2".to_string());
                        child_note.set("synced-b\nline2".to_string());
                    },
                    "Sync"
                }
            }
        }
    }

    let run_script = |incremental: bool| -> Vec<String> {
        let mut session = Session::start("textarea-sync", || dx_harness(session_app, incremental))
            .expect("session starts");
        let calls = [
            Call {
                verb: "snapshot".into(),
                args: vec![],
            },
            Call {
                verb: "type".into(),
                args: vec![
                    ("id".into(), ArgValue::Text("val-ta".into())),
                    ("text".into(), ArgValue::Text("typed-one".into())),
                ],
            },
            Call {
                verb: "press".into(),
                args: vec![("key".into(), ArgValue::Text("enter".into()))],
            },
            Call {
                verb: "type".into(),
                args: vec![
                    ("id".into(), ArgValue::Text("child-ta".into())),
                    ("text".into(), ArgValue::Text("typed-two".into())),
                ],
            },
            Call {
                verb: "click".into(),
                args: vec![("id".into(), ArgValue::Text("sync-btn".into()))],
            },
            Call {
                verb: "snapshot".into(),
                args: vec![],
            },
        ];

        let mut outputs = Vec::new();
        for call in &calls {
            let outcome = session.run(call).expect("driver call succeeds");
            outputs.push(outcome.to_json());
        }

        let snap = session.harness().doc.snapshot();
        assert_eq!(
            snap.get("val-ta").and_then(|n| n.state.value.as_deref()),
            Some("synced-a\nline2"),
            "incremental={incremental}"
        );
        assert_eq!(
            snap.get("child-ta").and_then(|n| n.state.value.as_deref()),
            Some("synced-b\nline2"),
            "incremental={incremental}"
        );

        let final_screen = session
            .run(&Call {
                verb: "snapshot".into(),
                args: vec![],
            })
            .expect("final snapshot");
        assert!(matches!(final_screen, Outcome::Screen { .. }));
        outputs
    };

    let non_inc = run_script(false);
    let inc = run_script(true);
    assert_eq!(
        inc, non_inc,
        "deterministic session replay matches across incremental and non-incremental modes"
    );
}

#[test]
fn single_line_input_and_password_masking_non_regression() {
    const SECRET: &str = "synthetic-secret-99";
    fn app() -> Element {
        let mut plain = use_signal(|| "hello".to_string());
        rsx! {
            div {
                input {
                    id: "plain",
                    value: "{plain}",
                    oninput: move |ev| plain.set(ev.value()),
                }
                input { id: "pw", r#type: "password", value: SECRET }
                button {
                    id: "set-plain",
                    onclick: move |_| plain.set("updated".to_string()),
                    "Set"
                }
            }
        }
    }

    for incremental in [false, true] {
        let mut harness = dx_harness(app, incremental);
        assert_eq!(
            editor_text_by_selector(&harness, "#plain"),
            "hello",
            "incremental={incremental}"
        );
        assert_eq!(
            editor_text_by_selector(&harness, "#pw"),
            SECRET,
            "incremental={incremental}"
        );

        let snap = harness.doc.snapshot();
        assert_eq!(
            snap.get("plain").and_then(|n| n.state.value.as_deref()),
            Some("hello")
        );
        assert_eq!(
            snap.get("pw").and_then(|n| n.state.value.as_deref()),
            Some(MASKED_VALUE)
        );
        for n in snap.nodes() {
            assert!(
                !n.state.value.as_deref().is_some_and(|v| v.contains(SECRET)),
                "incremental={incremental}: password secret must never leak into snapshot"
            );
        }

        harness.click("#set-plain");
        assert_eq!(editor_text_by_selector(&harness, "#plain"), "updated");
        assert_eq!(
            harness
                .doc
                .snapshot()
                .get("plain")
                .and_then(|n| n.state.value.as_deref()),
            Some("updated")
        );
    }
}

fn layout_signature(
    doc: &BaseDocument,
) -> Vec<(String, Option<(f32, f32, f32, f32)>, Option<String>)> {
    let mut rows = Vec::new();
    doc.visit(|_id, node| {
        let label = if let Some(el) = node.element_data() {
            match el.attr(local_name!("id")) {
                Some(id) => format!("<{}#{}>", el.name.local, id),
                None => format!("<{}>", el.name.local),
            }
        } else {
            format!("{:?}", node.data.kind())
        };
        let layout = node
            .try_final_layout()
            .map(|l| (l.location.x, l.location.y, l.size.width, l.size.height));
        let editor = node
            .element_data()
            .and_then(|el| el.text_input_data())
            .map(|ti| ti.editor.raw_text().to_string());
        rows.push((label, layout, editor));
    });
    rows
}

#[test]
fn incremental_and_non_incremental_layout_parity_across_textarea_mutations() {
    let html = r#"<html><body style="margin: 0">
        <textarea id="ta-val" rows="3" cols="20" value="initial attr"></textarea>
        <textarea id="ta-child" rows="3" cols="20">initial child</textarea>
        <div id="after" style="height: 20px">tail</div>
    </body></html>"#;

    let mut non_inc = html_doc(html, false);
    let mut inc = html_doc(html, true);

    assert_eq!(
        layout_signature(&inc),
        layout_signature(&non_inc),
        "initial parity"
    );

    let step = |doc: &mut HtmlDocument, f: &dyn Fn(&mut BaseDocument)| {
        f(doc);
        doc.resolve_frame(Timestamp::ZERO);
    };

    // Step 1: update value attribute on value-seeded textarea
    let s1 = |doc: &mut BaseDocument| {
        let id = doc.query_selector("#ta-val").unwrap().unwrap();
        doc.mutate()
            .set_attribute(id, attr_qname("value"), "attr line 1\nattr line 2");
    };
    step(&mut non_inc, &s1);
    step(&mut inc, &s1);
    assert_eq!(layout_signature(&inc), layout_signature(&non_inc), "step 1");

    // Step 2: update child text on child-seeded textarea
    let s2 = |doc: &mut BaseDocument| {
        let ta = doc.query_selector("#ta-child").unwrap().unwrap();
        let text_id = doc.get_node(ta).unwrap().children[0];
        let mut m = doc.mutate();
        m.set_node_text(text_id, "mutated child");
        m.append_text_to_node(text_id, "\nline 2").unwrap();
    };
    step(&mut non_inc, &s2);
    step(&mut inc, &s2);
    assert_eq!(layout_signature(&inc), layout_signature(&non_inc), "step 2");

    // Step 3: comment placeholder on value-seeded textarea + replace child text on child-seeded textarea
    let s3 = |doc: &mut BaseDocument| {
        let ta_val = doc.query_selector("#ta-val").unwrap().unwrap();
        let ta_child = doc.query_selector("#ta-child").unwrap().unwrap();
        let old_child = doc.get_node(ta_child).unwrap().children[0];
        let mut m = doc.mutate();
        let comment = m.create_comment_node("placeholder");
        m.append_children(ta_val, &[comment]);
        let replacement = m.create_text_node("replaced");
        m.replace_node_with(old_child, &[replacement]);
    };
    step(&mut non_inc, &s3);
    step(&mut inc, &s3);
    assert_eq!(layout_signature(&inc), layout_signature(&non_inc), "step 3");

    // Step 4: clear value attribute and remove all children
    let s4 = |doc: &mut BaseDocument| {
        let ta_val = doc.query_selector("#ta-val").unwrap().unwrap();
        let ta_child = doc.query_selector("#ta-child").unwrap().unwrap();
        let mut m = doc.mutate();
        m.clear_attribute(ta_val, attr_qname("value"));
        m.remove_and_drop_all_children(ta_child);
    };
    step(&mut non_inc, &s4);
    step(&mut inc, &s4);
    assert_eq!(layout_signature(&inc), layout_signature(&non_inc), "step 4");
}
