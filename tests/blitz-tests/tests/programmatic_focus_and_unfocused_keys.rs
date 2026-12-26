//! Programmatic focus transitions, detached mounted-handle error reporting, silent focus fixup,
//! versioned `NodeId` handler-removal safety, and unfocused keyboard routing across both full
//! and incremental layout modes.
//!
//! <https://html.spec.whatwg.org/multipage/interaction.html#focus>
//! <https://html.spec.whatwg.org/multipage/interaction.html#focus-fixup-rule>
//! <https://html.spec.whatwg.org/multipage/interaction.html#the-inert-attribute>
//! <https://w3c.github.io/uievents/#events-focus-types>

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use ::keyboard_types::{Key, Modifiers, NamedKey};
use accesskit::NodeId as TreeNodeId;
use blitz_dom::{Document, EventDriver, EventHandler, NodeId, QualName, local_name, ns};
use blitz_html::HtmlDocument;
use blitz_test_harness::{Harness, HarnessOptions, key_event};
use blitz_traits::events::{DomEvent, EventState, KeyState, UiEvent, UiEventData};
use dioxus::prelude::*;
use dioxus_native_dom::{DetachedFocusTargetError, DioxusDocument};
use seven_guis::stand;

mod fixtures;
mod session_common;
use session_common::{act, type_into};

/// Verifies 3-way focus agreement across engine (`focused_node_id`), snapshot (`state.focused`),
/// and AccessKit (`accessibility_tree().focus`).
#[track_caller]
fn assert_three_way_focus(
    harness: &Harness<DioxusDocument>,
    expected: Option<(&str, NodeId)>,
    context: &str,
) {
    let dom_focus = harness.base().focused_node_id();
    let snap_focused: Vec<String> = harness
        .doc
        .snapshot()
        .nodes()
        .filter(|node| node.state.focused)
        .map(|node| node.id.clone())
        .collect();
    let tree = harness.doc.accessibility_tree();

    match expected {
        Some((expected_id, expected_node)) => {
            assert_eq!(dom_focus, Some(expected_node), "{context}: DOM focus");
            assert_eq!(snap_focused, [expected_id], "{context}: snapshot focus");
            assert_eq!(
                tree.focus,
                TreeNodeId(expected_node.as_u64()),
                "{context}: AccessKit focus"
            );
        }
        None => {
            assert_eq!(dom_focus, None, "{context}: DOM focus must be none");
            assert!(
                snap_focused.is_empty(),
                "{context}: snapshot focus must be empty, got {snap_focused:?}"
            );
            assert_eq!(
                tree.focus,
                TreeNodeId(u64::MAX),
                "{context}: AccessKit focus must be window"
            );
        }
    }
}

#[track_caller]
fn poll_set_focus(mounted: &MountedData, focus: bool) -> Result<(), MountedError> {
    let mut cx = Context::from_waker(Waker::noop());
    let fut = std::pin::pin!(mounted.set_focus(focus));
    match fut.poll(&mut cx) {
        Poll::Ready(result) => result,
        Poll::Pending => panic!("MountedData::set_focus must resolve immediately"),
    }
}

#[track_caller]
fn assert_detached_focus_error(err: MountedError, context: &str) {
    match err {
        MountedError::OperationFailed(inner) => {
            assert!(
                inner.is::<DetachedFocusTargetError>(),
                "{context}: expected DetachedFocusTargetError, got {inner:?}"
            );
            let display = inner.to_string();
            let debug = format!("{inner:?}");
            assert!(
                !display.chars().any(|c| c.is_ascii_digit()) && !display.contains('/'),
                "{context}: Display must not leak NodeId or paths: {display:?}"
            );
            assert!(
                !debug.chars().any(|c| c.is_ascii_digit()) && !debug.contains('/'),
                "{context}: Debug must not leak NodeId or paths: {debug:?}"
            );
        }
        other => panic!("{context}: expected MountedError::OperationFailed, got {other:?}"),
    }
}

#[derive(Default)]
struct FocusLogState {
    events: RefCell<Vec<String>>,
    a_handle: RefCell<Option<Rc<MountedData>>>,
    b_handle: RefCell<Option<Rc<MountedData>>>,
}

fn focus_order_app() -> Element {
    let state = consume_context::<Rc<FocusLogState>>();
    let push = {
        let state = Rc::clone(&state);
        move |label: &'static str| {
            state.events.borrow_mut().push(label.to_string());
        }
    };
    let (p1, p2, p3, p4) = (push.clone(), push.clone(), push.clone(), push.clone());
    let (a1, a2, a3, a4) = (push.clone(), push.clone(), push.clone(), push.clone());
    let (b1, b2, b3, b4) = (push.clone(), push.clone(), push.clone(), push);
    let st_a = Rc::clone(&state);
    let st_b = Rc::clone(&state);

    rsx! {
        div {
            id: "wrap",
            onfocus: move |_| p1("wrap:focus"),
            onblur: move |_| p2("wrap:blur"),
            onfocusin: move |_| p3("wrap:focusin"),
            onfocusout: move |_| p4("wrap:focusout"),
            button {
                id: "btn-a",
                onmounted: move |e| *st_a.a_handle.borrow_mut() = Some(e.data()),
                onfocus: move |_| a1("a:focus"),
                onblur: move |_| a2("a:blur"),
                onfocusin: move |_| a3("a:focusin"),
                onfocusout: move |_| a4("a:focusout"),
                "A"
            }
            button {
                id: "btn-b",
                onmounted: move |e| *st_b.b_handle.borrow_mut() = Some(e.data()),
                onfocus: move |_| b1("b:focus"),
                onblur: move |_| b2("b:blur"),
                onfocusin: move |_| b3("b:focusin"),
                onfocusout: move |_| b4("b:focusout"),
                "B"
            }
        }
    }
}

#[test]
fn programmatic_focus_transitions_fire_deferred_events_in_order_with_three_way_agreement() {
    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let state = Rc::new(FocusLogState::default());
        let vdom = VirtualDom::new(focus_order_app).with_root_context(Rc::clone(&state));
        let mut harness = Harness::from_vdom(vdom, stand::options(incremental));
        let a_node = harness.node("#btn-a");
        let b_node = harness.node("#btn-b");

        assert_three_way_focus(&harness, None, &format!("{mode}: boot"));
        assert!(state.events.borrow().is_empty());

        // 1. BaseDocument::set_focus_to(a) -> deferred focus + bubbling focusin.
        assert!(harness.base_mut().set_focus_to(a_node));
        assert!(
            state.events.borrow().is_empty(),
            "{mode}: focus events are deferred until flush/poll"
        );
        assert!(harness.base().has_pending_events());
        harness.pump();
        assert_eq!(
            *state.events.borrow(),
            ["a:focus", "a:focusin", "wrap:focusin"],
            "{mode}: focus does not bubble while focusin bubbles"
        );
        assert_three_way_focus(&harness, Some(("btn-a", a_node)), &format!("{mode}: a"));

        // 2. MountedData::set_focus(true) synchronously on B -> blur, focusout, focus, focusin.
        state.events.borrow_mut().clear();
        let b_handle = state.b_handle.borrow().clone().expect("b mounted");
        assert!(poll_set_focus(&b_handle, true).is_ok());
        assert!(
            state.events.borrow().is_empty(),
            "{mode}: mounted set_focus queues deferred events"
        );
        harness.pump();
        assert_eq!(
            *state.events.borrow(),
            [
                "a:blur",
                "a:focusout",
                "wrap:focusout",
                "b:focus",
                "b:focusin",
                "wrap:focusin",
            ],
            "{mode}: transition event order and bubbling"
        );
        assert_three_way_focus(&harness, Some(("btn-b", b_node)), &format!("{mode}: b"));

        // 3. MountedData::set_focus(false) on B -> blur, focusout, 3-way none.
        state.events.borrow_mut().clear();
        assert!(poll_set_focus(&b_handle, false).is_ok());
        harness.pump();
        assert_eq!(
            *state.events.borrow(),
            ["b:blur", "b:focusout", "wrap:focusout"],
            "{mode}: mounted clear focus order"
        );
        assert_three_way_focus(
            &harness,
            None,
            &format!("{mode}: after mounted clear_focus"),
        );

        // 4. BaseDocument::set_focus_to(a) then clear_focus() in one batch.
        state.events.borrow_mut().clear();
        assert!(harness.base_mut().set_focus_to(a_node));
        harness.base_mut().clear_focus();
        harness.pump();
        assert_eq!(
            *state.events.borrow(),
            [
                "a:focus",
                "a:focusin",
                "wrap:focusin",
                "a:blur",
                "a:focusout",
                "wrap:focusout",
            ],
            "{mode}: batched set_focus_to + clear_focus"
        );
        assert_three_way_focus(&harness, None, &format!("{mode}: after clear_focus"));
    }
}

#[derive(Default)]
struct AsyncMountFocusState {
    release_async: Cell<bool>,
    waker: Cell<Option<Waker>>,
    events: RefCell<Vec<&'static str>>,
}

fn onmounted_and_async_focus_app() -> Element {
    let state = consume_context::<Rc<AsyncMountFocusState>>();
    let s_mount_a = Rc::clone(&state);
    let s_mount_b = Rc::clone(&state);
    let s_a_focus = Rc::clone(&state);
    let s_a_blur = Rc::clone(&state);
    let s_b_focus = Rc::clone(&state);
    let s_b_focusin = Rc::clone(&state);

    rsx! {
        div { id: "async-root",
            button {
                id: "mount-a",
                onmounted: move |e| {
                    let _ = &s_mount_a;
                    let mounted = e.data();
                    spawn(async move {
                        mounted.set_focus(true).await.expect("mount-a focus");
                    });
                },
                onfocus: move |_| s_a_focus.events.borrow_mut().push("a:focus"),
                onblur: move |_| s_a_blur.events.borrow_mut().push("a:blur"),
                "Mount A"
            }
            button {
                id: "async-b",
                onmounted: move |e| {
                    let mounted = e.data();
                    let st = Rc::clone(&s_mount_b);
                    spawn(async move {
                        std::future::poll_fn(|cx| {
                            if st.release_async.get() {
                                Poll::Ready(())
                            } else {
                                st.waker.set(Some(cx.waker().clone()));
                                Poll::Pending
                            }
                        })
                        .await;
                        mounted.set_focus(true).await.expect("async-b focus");
                    });
                },
                onfocus: move |_| s_b_focus.events.borrow_mut().push("b:focus"),
                onfocusin: move |_| s_b_focusin.events.borrow_mut().push("b:focusin"),
                "Async B"
            }
        }
    }
}

#[test]
fn onmounted_and_spawned_async_set_focus_flush_deterministically() {
    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let state = Rc::new(AsyncMountFocusState::default());
        let vdom =
            VirtualDom::new(onmounted_and_async_focus_app).with_root_context(Rc::clone(&state));
        let mut harness = Harness::from_vdom(vdom, stand::options(incremental));
        let a_node = harness.node("#mount-a");
        let b_node = harness.node("#async-b");

        harness.settle().expect("initial settle succeeds");
        assert_eq!(
            *state.events.borrow(),
            ["a:focus"],
            "{mode}: onmounted focus flushed during settle"
        );
        assert_three_way_focus(&harness, Some(("mount-a", a_node)), &format!("{mode}: a"));

        // Release the async task while the vdom has no dirty scopes (Poll::Pending path).
        state.events.borrow_mut().clear();
        state.release_async.set(true);
        state.waker.take().expect("task registered waker").wake();

        assert!(harness.settle().is_ok(), "{mode}: settle completes cleanly");
        assert_eq!(
            *state.events.borrow(),
            ["a:blur", "b:focus", "b:focusin"],
            "{mode}: async task focus transition flushed deterministically"
        );
        assert_three_way_focus(&harness, Some(("async-b", b_node)), &format!("{mode}: b"));
    }
}

#[test]
fn silent_focus_fixup_select_typing_and_versioned_node_id_safety() {
    // 1. Silent focus fixup on unshown (`hidden`, `display:none`, `visibility:hidden`) and `inert`
    // emits zero blur/focusout with 3-way none agreement in both layout modes.
    fn fixup_app() -> Element {
        let mut blurs = use_signal(|| 0u32);
        let mut focusouts = use_signal(|| 0u32);
        rsx! {
            div { id: "fixup-root",
                button {
                    id: "fixup-btn",
                    onblur: move |_| blurs += 1,
                    onfocusout: move |_| focusouts += 1,
                    "Fixup"
                }
                span { id: "blurs", "{blurs}" }
                span { id: "focusouts", "{focusouts}" }
            }
        }
    }

    let mutations = [
        (QualName::new(None, ns!(), local_name!("hidden")), ""),
        (
            QualName::new(None, ns!(), local_name!("style")),
            "display:none",
        ),
        (
            QualName::new(None, ns!(), local_name!("style")),
            "visibility:hidden",
        ),
        (QualName::new(None, ns!(), local_name!("inert")), ""),
    ];

    for incremental in [false, true] {
        for (idx, (attr, val)) in mutations.iter().enumerate() {
            let mode = format!("incremental={incremental}, case={idx}");
            let mut harness = fixtures::boot(fixup_app, incremental);
            let btn = harness.node("#fixup-btn");
            assert!(harness.base_mut().set_focus_to(btn));
            harness.pump();
            assert_three_way_focus(
                &harness,
                Some(("fixup-btn", btn)),
                &format!("{mode}: focused before fixup"),
            );

            harness
                .base_mut()
                .mutate()
                .set_attribute(btn, attr.clone(), val);
            harness.pump();
            assert_three_way_focus(&harness, None, &format!("{mode}: after silent fixup"));
            assert_eq!(harness.text_content("#blurs"), "0", "{mode}: zero blur");
            assert_eq!(
                harness.text_content("#focusouts"),
                "0",
                "{mode}: zero focusout"
            );
        }
    }

    // 2. `<select>` silent focus/typing emits zero DOM focus/focusin events.
    fn select_app() -> Element {
        let mut focus_events = use_signal(|| 0u32);
        let mut choice = use_signal(|| "alpha".to_string());
        rsx! {
            div { id: "sel-root",
                select {
                    id: "sel",
                    aria_label: "Fruit",
                    onfocus: move |_| focus_events += 1,
                    onfocusin: move |_| focus_events += 1,
                    oninput: move |e| choice.set(e.value()),
                    option { value: "alpha", "Alpha" }
                    option { value: "banana", "Banana" }
                }
                span { id: "sel-focus-count", "{focus_events}" }
                span { id: "sel-choice", "{choice}" }
            }
        }
    }

    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let mut session = fixtures::hold("select-silent", select_app, incremental);
        let typed = act(&mut session, &type_into("sel", "Banana"));
        assert!(
            typed.is_some_and(|step| step.settled),
            "{mode}: driver type on select settles"
        );
        assert_eq!(
            session.harness().text_content("#sel-choice"),
            "banana",
            "{mode}: select typing updates value"
        );
        assert_eq!(
            session.harness().text_content("#sel-focus-count"),
            "0",
            "{mode}: silent select typing emits zero DOM focus/focusin events"
        );
    }

    // 3. Versioned NodeId safety: stale IDs and handler-triggered node removal during blur/focus.
    struct RemoveOnBlur {
        victim: NodeId,
        seen: Rc<RefCell<Vec<(NodeId, String)>>>,
    }
    impl EventHandler for RemoveOnBlur {
        fn handle_event(
            &mut self,
            _chain: &[NodeId],
            event: &mut DomEvent,
            doc: &mut dyn Document,
            _event_state: &mut EventState,
        ) {
            self.seen
                .borrow_mut()
                .push((event.target, event.name().to_string()));
            if event.name() == "blur" {
                doc.inner_mut().mutate().remove_and_drop_node(self.victim);
            }
        }
    }

    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let mut harness = Harness::from_html_with(
            r#"<html><body><button id="a">A</button><button id="b">B</button></body></html>"#,
            HarnessOptions {
                incremental: Some(incremental),
                ..Default::default()
            },
        );
        let a = harness.node("#a");
        let b = harness.node("#b");
        assert!(harness.base_mut().set_focus_to(a));
        harness.pump();

        // Transition a -> b, where blur handler drops b mid-flush.
        assert!(harness.base_mut().set_focus_to(b));
        let seen = Rc::new(RefCell::new(Vec::new()));
        {
            let mut doc = harness.base_mut();
            let handler = RemoveOnBlur {
                victim: b,
                seen: Rc::clone(&seen),
            };
            EventDriver::new(&mut *doc, handler).flush_pending_events();
        }
        let names: Vec<String> = seen.borrow().iter().map(|(_, n)| n.clone()).collect();
        assert_eq!(
            names,
            ["blur", "focusout"],
            "{mode}: queued focus/focusin for dropped victim discarded without panic"
        );
        assert!(
            harness.base().get_node(b).is_none(),
            "{mode}: stale NodeId resolves to None"
        );
        assert!(
            !harness.base_mut().set_focus_to(b),
            "{mode}: lower-level set_focus_to returns false on stale NodeId"
        );
    }
}

#[test]
fn detached_and_unmounted_mounted_handle_set_focus_returns_typed_error() {
    #[derive(Default)]
    struct State {
        show_b: Cell<bool>,
        a_handle: RefCell<Option<Rc<MountedData>>>,
        b_handle: RefCell<Option<Rc<MountedData>>>,
        c_handle: RefCell<Option<Rc<MountedData>>>,
    }

    fn app() -> Element {
        let state = consume_context::<Rc<State>>();
        let (sa, sb, sc) = (Rc::clone(&state), Rc::clone(&state), Rc::clone(&state));
        rsx! {
            div { id: "det-root",
                button {
                    id: "keep",
                    onmounted: move |e| *sa.a_handle.borrow_mut() = Some(e.data()),
                    "Keep"
                }
                if state.show_b.get() {
                    button {
                        id: "unmount-me",
                        onmounted: move |e| *sb.b_handle.borrow_mut() = Some(e.data()),
                        "Unmount"
                    }
                }
                button {
                    id: "detach-me",
                    onmounted: move |e| *sc.c_handle.borrow_mut() = Some(e.data()),
                    "Detach"
                }
            }
        }
    }

    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let state = Rc::new(State::default());
        state.show_b.set(true);
        let vdom = VirtualDom::new(app).with_root_context(Rc::clone(&state));
        let mut harness = Harness::from_vdom(vdom, stand::options(incremental));

        let keep_node = harness.node("#keep");
        let unmount_node = harness.node("#unmount-me");
        let detach_node = harness.node("#detach-me");
        let keep_handle = state.a_handle.borrow().clone().expect("keep mounted");
        let unmount_handle = state.b_handle.borrow().clone().expect("unmount mounted");
        let detach_handle = state.c_handle.borrow().clone().expect("detach mounted");

        assert!(poll_set_focus(&keep_handle, true).is_ok());
        harness.pump();
        assert_three_way_focus(
            &harness,
            Some(("keep", keep_node)),
            &format!("{mode}: keep"),
        );

        // Unmount `#unmount-me` via VDOM re-render.
        state.show_b.set(false);
        harness.doc.vdom.mark_dirty(ScopeId::APP);
        harness.settle().expect("unmount settle succeeds");
        assert!(harness.base().get_node(unmount_node).is_none());
        assert!(!harness.base_mut().set_focus_to(unmount_node));

        for flag in [true, false] {
            let err = poll_set_focus(&unmount_handle, flag)
                .expect_err("unmounted handle must return DetachedFocusTargetError");
            assert_detached_focus_error(err, &format!("{mode}: unmounted focus={flag}"));
        }

        // Detach `#detach-me` from document while keeping it in slab.
        harness.base_mut().mutate().remove_node(detach_node);
        assert!(harness.base().get_node(detach_node).is_some());
        assert!(!harness.base_mut().set_focus_to(detach_node));

        for flag in [true, false] {
            let err = poll_set_focus(&detach_handle, flag)
                .expect_err("detached handle must return DetachedFocusTargetError");
            assert_detached_focus_error(err, &format!("{mode}: detached focus={flag}"));
        }

        // Focus remains on `#keep` and zero events were queued.
        assert!(!harness.base().has_pending_events());
        assert_three_way_focus(
            &harness,
            Some(("keep", keep_node)),
            &format!("{mode}: focus preserved"),
        );
    }
}

#[derive(Default)]
struct RecordingKeyHandler(Rc<RefCell<Vec<(NodeId, String)>>>);

impl EventHandler for RecordingKeyHandler {
    fn handle_event(
        &mut self,
        _chain: &[NodeId],
        event: &mut DomEvent,
        _doc: &mut dyn Document,
        _event_state: &mut EventState,
    ) {
        if matches!(event.name(), "keydown" | "keyup") {
            self.0
                .borrow_mut()
                .push((event.target, event.name().to_string()));
        }
    }
}

fn key_down_ui(key: Key) -> UiEvent {
    UiEvent::untimed(UiEventData::KeyDown(key_event(
        key,
        KeyState::Pressed,
        Modifiers::empty(),
    )))
}

fn key_up_ui(key: Key) -> UiEvent {
    UiEvent::untimed(UiEventData::KeyUp(key_event(
        key,
        KeyState::Released,
        Modifiers::empty(),
    )))
}

#[test]
fn html_document_unfocused_keys_route_to_body_respect_inert_and_preserve_tab() {
    const HTML: &str = r#"<html><body id="doc-body">
        <button id="first">First</button>
        <button id="second">Second</button>
    </body></html>"#;

    let inert_attr = QualName::new(None, ns!(), local_name!("inert"));

    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let mut harness: Harness<HtmlDocument> = Harness::from_html_with(
            HTML,
            HarnessOptions {
                incremental: Some(incremental),
                ..Default::default()
            },
        );
        let body = harness.node("#doc-body");
        let html = harness.base().try_root_element().expect("html root").id;
        let first = harness.node("#first");
        let second = harness.node("#second");
        assert_eq!(harness.base().focused_node_id(), None, "{mode}: unfocused");

        // Unfocused KeyDown/KeyUp target <body>.
        let seen = Rc::new(RefCell::new(Vec::new()));
        {
            let mut doc = harness.base_mut();
            let mut driver = EventDriver::new(&mut *doc, RecordingKeyHandler(Rc::clone(&seen)));
            driver.handle_ui_event(key_down_ui(Key::Character("s".into())));
            driver.handle_ui_event(key_up_ui(Key::Character("s".into())));
        }
        assert_eq!(
            *seen.borrow(),
            [(body, "keydown".to_string()), (body, "keyup".to_string())],
            "{mode}: unfocused keys target <body>"
        );

        // `inert` on <body> suppresses unfocused KeyDown/KeyUp.
        seen.borrow_mut().clear();
        harness
            .base_mut()
            .mutate()
            .set_attribute(body, inert_attr.clone(), "");
        {
            let mut doc = harness.base_mut();
            let mut driver = EventDriver::new(&mut *doc, RecordingKeyHandler(Rc::clone(&seen)));
            driver.handle_ui_event(key_down_ui(Key::Character("x".into())));
            driver.handle_ui_event(key_up_ui(Key::Character("x".into())));
        }
        assert!(
            seen.borrow().is_empty(),
            "{mode}: inert <body> suppresses unfocused keys"
        );

        // `inert` on <html> also suppresses unfocused KeyDown/KeyUp.
        harness
            .base_mut()
            .mutate()
            .clear_attribute(body, inert_attr.clone());
        harness
            .base_mut()
            .mutate()
            .set_attribute(html, inert_attr.clone(), "");
        {
            let mut doc = harness.base_mut();
            let mut driver = EventDriver::new(&mut *doc, RecordingKeyHandler(Rc::clone(&seen)));
            driver.handle_ui_event(key_down_ui(Key::Character("y".into())));
        }
        assert!(
            seen.borrow().is_empty(),
            "{mode}: inert <html> suppresses unfocused keys"
        );

        // Clearing `inert` restores initial Tab and Shift+Tab focus traversal.
        harness
            .base_mut()
            .mutate()
            .clear_attribute(html, inert_attr.clone());
        harness.pump();
        harness.press(Key::Named(NamedKey::Tab));
        assert_eq!(
            harness.base().focused_node_id(),
            Some(first),
            "{mode}: initial Tab reaches first button"
        );
        harness.base_mut().clear_focus();
        harness.pump();
        harness.press_with(Key::Named(NamedKey::Tab), Modifiers::SHIFT);
        assert_eq!(
            harness.base().focused_node_id(),
            Some(second),
            "{mode}: initial Shift+Tab reaches last button"
        );
    }
}

#[test]
fn dioxus_unfocused_keys_route_to_root_skip_descendants_respect_inert_and_preserve_tab() {
    #[derive(Default)]
    struct KeyLog {
        root: RefCell<Vec<String>>,
        child: RefCell<Vec<String>>,
    }

    fn root_shortcut_app() -> Element {
        let log = consume_context::<Rc<KeyLog>>();
        let (r_down, r_up, c_down) = (Rc::clone(&log), Rc::clone(&log), Rc::clone(&log));
        rsx! {
            style { {".root-box { display: block; }"} }
            div {
                id: "app-root",
                class: "root-box",
                onkeydown: move |e| r_down.root.borrow_mut().push(format!("down:{}", e.key())),
                onkeyup: move |e| r_up.root.borrow_mut().push(format!("up:{}", e.key())),
                button { id: "first-btn", "First" }
                input {
                    id: "nested-input",
                    onkeydown: move |e| c_down.child.borrow_mut().push(format!("child:{}", e.key())),
                }
            }
        }
    }

    let inert_attr = QualName::new(None, ns!(), local_name!("inert"));

    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let log = Rc::new(KeyLog::default());
        let vdom = VirtualDom::new(root_shortcut_app).with_root_context(Rc::clone(&log));
        let mut harness = Harness::from_vdom(vdom, stand::options(incremental));
        let app_root = harness.node("#app-root");
        let main_node = harness.node("#main");
        let first_btn = harness.node("#first-btn");
        let nested_input = harness.node("#nested-input");

        assert_three_way_focus(&harness, None, &format!("{mode}: boot unfocused"));

        // Unfocused shortcut reaches root component (skipping sibling `<style>`) and not child input.
        harness.press(Key::Character("g".into()));
        assert_eq!(
            *log.root.borrow(),
            ["down:g", "up:g"],
            "{mode}: unfocused keydown/keyup reach root component"
        );
        assert!(
            log.child.borrow().is_empty(),
            "{mode}: non-root descendant onkeydown does not fire when unfocused"
        );

        // `inert` on root, `<main>`, `<body>`, and `<html>` all suppress unfocused keys.
        let body = harness.base().find_body_node().expect("body").id;
        let html = harness.base().try_root_element().expect("html").id;
        for (label, target) in [
            ("root", app_root),
            ("main", main_node),
            ("body", body),
            ("html", html),
        ] {
            log.root.borrow_mut().clear();
            harness
                .base_mut()
                .mutate()
                .set_attribute(target, inert_attr.clone(), "");
            harness.press(Key::Character("q".into()));
            assert!(
                log.root.borrow().is_empty(),
                "{mode}: inert on {label} suppresses unfocused keys"
            );
            harness
                .base_mut()
                .mutate()
                .clear_attribute(target, inert_attr.clone());
        }

        // Initial Tab and Shift+Tab still traverse focusable controls from unfocused state.
        harness.pump();
        harness.press(Key::Named(NamedKey::Tab));
        assert_three_way_focus(
            &harness,
            Some(("first-btn", first_btn)),
            &format!("{mode}: initial Tab"),
        );

        harness.base_mut().clear_focus();
        harness.pump();
        harness.press_with(Key::Named(NamedKey::Tab), Modifiers::SHIFT);
        assert_three_way_focus(
            &harness,
            Some(("nested-input", nested_input)),
            &format!("{mode}: initial Shift+Tab"),
        );
    }

    // Without a root listener, unfocused keys never fire a descendant's `onkeydown`.
    fn descendant_only_app() -> Element {
        let hits = consume_context::<Rc<Cell<usize>>>();
        rsx! {
            div { id: "plain-root",
                input {
                    id: "desc-input",
                    onkeydown: move |_| hits.set(hits.get() + 1),
                }
            }
        }
    }

    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let hits = Rc::new(Cell::new(0usize));
        let vdom = VirtualDom::new(descendant_only_app).with_root_context(Rc::clone(&hits));
        let mut harness = Harness::from_vdom(vdom, stand::options(incremental));
        assert_three_way_focus(
            &harness,
            None,
            &format!("{mode}: descendant-only unfocused"),
        );
        harness.press(Key::Character("k".into()));
        assert_eq!(
            hits.get(),
            0,
            "{mode}: unfocused keys must not fire non-root descendant listeners"
        );
    }
}
