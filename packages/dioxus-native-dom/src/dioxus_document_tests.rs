//! Guards the bridge behaviour no other test reads: a Dioxus key the id grammar refuses — empty,
//! or holding `/` — reads a positional segment; a head element is appended under `<head>`;
//! `mounted` listeners fire after the build and after a poll; the document's id is the inner
//! document's; a handled event reports cancel and stop as its listener left them; and a text
//! node the mutation writer creates is mapped to its element id and left on the writer's stack.
//! A child module of `dioxus_document`, because the event handler's fields are private to it.

use super::*;
use blitz_dom::{EventHandler, local_name};
use blitz_traits::events::BlitzInputEvent;
use dioxus::prelude::*;
use dioxus_core::{ScopeId, WriteMutations};
use std::cell::Cell;

fn build(app: fn() -> Element) -> DioxusDocument {
    let mut doc = DioxusDocument::new(VirtualDom::new(app), DocumentConfig::default());
    doc.initial_build();
    doc
}

fn empty_app() -> Element {
    rsx! {
        div {}
    }
}

/// The ids of the elements the app renders, the document skeleton left out.
fn app_ids(doc: &DioxusDocument) -> Vec<String> {
    doc.element_ids()
        .into_iter()
        .skip(4)
        .map(|(_, id)| id)
        .collect()
}

/// The element children of `parent`.
#[track_caller]
fn element_children(doc: &BaseDocument, parent: NodeId) -> Vec<NodeId> {
    let parent = doc.get_node(parent).expect("the parent resolves");
    parent
        .children
        .iter()
        .copied()
        .filter(|child| doc.get_node(*child).is_some_and(|node| node.is_element()))
        .collect()
}

#[test]
fn a_slashed_dioxus_key_reads_a_positional_segment() {
    fn app() -> Element {
        rsx! {
            ul {
                for key in ["ok", "a/b"] {
                    li { key: "{key}" }
                }
            }
        }
    }
    let ids = app_ids(&build(app));
    assert_eq!(ids[1], "/ul:0/li[ok]", "a Dioxus key reaches its segment");
    assert_eq!(ids, ["/ul:0", "/ul:0/li[ok]", "/ul:0/li:1"]);
}

#[test]
fn an_empty_dioxus_key_reads_a_positional_segment() {
    fn app() -> Element {
        rsx! {
            ul {
                for key in ["ok", ""] {
                    li { key: "{key}" }
                }
            }
        }
    }
    let ids = app_ids(&build(app));
    assert_eq!(ids[1], "/ul:0/li[ok]", "a Dioxus key reaches its segment");
    assert_eq!(ids, ["/ul:0", "/ul:0/li[ok]", "/ul:0/li:1"]);
}

#[test]
fn a_head_element_is_appended_under_head() {
    let mut doc = build(empty_app);
    let main_before = element_children(&doc.inner.borrow(), doc.main_element_id);
    assert!(
        element_children(&doc.inner.borrow(), doc.head_element_id).is_empty(),
        "the head holds no element after the build"
    );

    doc.create_head_element(
        "title",
        &[("lang".to_string(), "en".to_string())],
        &Some("escher".to_string()),
    );

    let inner = doc.inner.borrow();
    let added = element_children(&inner, doc.head_element_id);
    assert_eq!(added.len(), 1, "one element under the head");
    let title = inner.get_node(added[0]).expect("the new element resolves");
    let tag = title.element_data().map(|element| &*element.name.local);
    assert_eq!(tag, Some("title"));
    assert_eq!(title.attr(local_name!("lang")), Some("en"));
    assert_eq!(title.children.len(), 1, "the title holds one node");
    let text = inner
        .get_node(title.children[0])
        .expect("the title's child resolves");
    assert!(text.is_text_node(), "the title's child is text");
    assert_eq!(text.text_content(), "escher");
    assert_eq!(
        element_children(&inner, doc.main_element_id),
        main_before,
        "main holds what it held"
    );
}

/// How many `mounted` listeners fired, and whether the app renders its second element.
#[derive(Default)]
struct Mounts {
    fired: Cell<usize>,
    second: Cell<bool>,
}

#[test]
fn mounted_listeners_fire_after_the_build_and_after_a_poll() {
    fn app(mounts: Rc<Mounts>) -> Element {
        let (first, second) = (Rc::clone(&mounts), Rc::clone(&mounts));
        rsx! {
            div { onmounted: move |_| first.fired.set(first.fired.get() + 1) }
            if mounts.second.get() {
                p { onmounted: move |_| second.fired.set(second.fired.get() + 1) }
            }
        }
    }
    let mounts = Rc::new(Mounts::default());
    let vdom = VirtualDom::new_with_props(app, Rc::clone(&mounts));
    let mut doc = DioxusDocument::new(vdom, DocumentConfig::default());
    assert_eq!(mounts.fired.get(), 0, "nothing is mounted before the build");

    doc.initial_build();
    assert_eq!(mounts.fired.get(), 1, "the build mounted the first element");

    mounts.second.set(true);
    doc.vdom.mark_dirty(ScopeId::APP);
    doc.poll(None);
    assert_eq!(mounts.fired.get(), 2, "the poll mounted the second element");
}

#[test]
fn a_created_text_node_is_mapped_and_left_on_the_stack() {
    let mut doc = build(empty_app);
    let id = ElementId(doc.vdom_state.node_id_mapping.len());
    let stacked = doc.vdom_state.stack.len();
    let mut inner = doc.inner.borrow_mut();
    MutationWriter::new(&mut inner, &mut doc.vdom_state).create_text_node("x", id);

    assert_eq!(
        doc.vdom_state.stack.len(),
        stacked + 1,
        "the stack grew by one"
    );
    let node = doc
        .vdom_state
        .try_element_to_node_id(id)
        .expect("the element id maps to a node");
    let text = inner.get_node(node).expect("the mapped node resolves");
    assert_eq!(text.text_content(), "x");
}

#[test]
fn the_document_id_is_the_inner_documents_id() {
    let (first, second) = (build(empty_app), build(empty_app));
    let inner_ids = [first.inner.borrow().id(), second.inner.borrow().id()];
    assert_ne!(inner_ids[0], inner_ids[1], "two documents, two inner ids");
    assert_eq!(Document::id(&first), inner_ids[0]);
    assert_eq!(Document::id(&second), inner_ids[1]);
}

/// How often the listener of `plain`, `cancel` and `stop` ran, in that order.
type Heard = Rc<[Cell<usize>; 3]>;

fn hear(heard: &Heard, at: usize) {
    heard[at].set(heard[at].get() + 1);
}

#[test]
fn a_handled_event_reports_cancel_and_stop_as_the_listener_left_them() {
    fn app(heard: Heard) -> Element {
        let (plain, cancel, stop) = (Rc::clone(&heard), Rc::clone(&heard), heard);
        rsx! {
            input { id: "plain", oninput: move |_| hear(&plain, 0) }
            input {
                id: "cancel",
                oninput: move |event| {
                    hear(&cancel, 1);
                    event.prevent_default();
                },
            }
            input {
                id: "stop",
                oninput: move |event| {
                    hear(&stop, 2);
                    event.stop_propagation();
                },
            }
        }
    }
    let heard = Heard::default();
    let vdom = VirtualDom::new_with_props(app, Rc::clone(&heard));
    let mut doc = DioxusDocument::new(vdom, DocumentConfig::default());
    doc.initial_build();
    let ids = doc.element_ids();

    let cases = [
        ("plain", false, false),
        ("cancel", true, false),
        ("stop", false, true),
    ];
    for (at, (id, cancelled, stopped)) in cases.into_iter().enumerate() {
        let node = ids
            .iter()
            .find_map(|(node, read)| (read == id).then_some(*node))
            .unwrap_or_else(|| panic!("{id:?} is an element"));
        let data = DomEventData::Input(BlitzInputEvent {
            value: String::new(),
        });
        let mut event = DomEvent::new(
            node,
            data,
            blitz_traits::events::EventDispatchSource::Input,
            blitz_traits::time::Timestamp::ZERO,
        );
        let mut state = EventState::default();
        let mut handler = DioxusEventHandler {
            vdom: &mut doc.vdom,
            vdom_state: &mut doc.vdom_state,
            main_element_id: doc.main_element_id,
        };
        handler.handle_event(&[node], &mut event, &mut doc.inner, &mut state);

        assert_eq!(heard[at].get(), 1, "{id:?}: its listener ran once");
        assert_eq!(
            (state.is_cancelled(), state.propagation_is_stopped()),
            (cancelled, stopped),
            "{id:?}: cancelled and stopped"
        );
    }
}

/// Dispatches an `input` on the element `id` and returns what the page's paragraph then reads.
fn input_on(doc: &mut DioxusDocument, id: &str) -> String {
    let node = doc
        .element_ids()
        .into_iter()
        .find_map(|(node, read)| (read == id).then_some(node))
        .unwrap_or_else(|| panic!("{id:?} is an element"));
    let mut event = DomEvent::new(
        node,
        DomEventData::Input(BlitzInputEvent {
            value: String::new(),
        }),
        blitz_traits::events::EventDispatchSource::Input,
        blitz_traits::time::Timestamp::ZERO,
    );
    doc.dispatch_to_vdom(&[node], &mut event);
    doc.poll(None);
    let inner = doc.inner.borrow();
    let paragraph = doc
        .element_ids()
        .into_iter()
        .find_map(|(node, read)| (read == "heard").then_some(node))
        .expect("the paragraph");
    inner
        .get_node(paragraph)
        .map(|node| node.text_content())
        .unwrap_or_default()
}

#[test]
fn a_dispatch_is_recorded_where_a_state_is_registered_and_acts_as_before_where_none_is() {
    use crate::signal_registry::{DeclaredWrite, SignalRegistry, use_graph_state};

    fn plain() -> Element {
        let mut heard = use_signal(|| 0u32);
        rsx! {
            input { id: "field", oninput: move |_| heard += 1 }
            p { id: "heard", "{heard}" }
        }
    }
    fn registered() -> Element {
        const WRITES: &[DeclaredWrite] = &[DeclaredWrite::new("field", "input")];
        let mut heard = use_signal(|| 0u32);
        use_graph_state("heard", WRITES, heard.subscribers());
        rsx! {
            input { id: "field", oninput: move |_| heard += 1 }
            p { id: "heard", "{heard}" }
        }
    }

    let mut doc = build(plain);
    assert_eq!(
        input_on(&mut doc, "field"),
        "1",
        "the plain page's listener acts"
    );
    assert!(
        doc.vdom
            .runtime()
            .has_context::<SignalRegistry>(ScopeId::ROOT)
            .is_none(),
        "the plain page holds no registry"
    );

    let mut doc = build(registered);
    let registry = doc
        .vdom
        .runtime()
        .has_context::<SignalRegistry>(ScopeId::ROOT)
        .expect("the registered page holds the registry");
    assert!(registry.dispatches().is_empty(), "nothing dispatched yet");
    assert_eq!(
        input_on(&mut doc, "field"),
        "1",
        "the registered page's listener acts"
    );
    let dispatches = registry.dispatches();
    assert_eq!(dispatches.len(), 1, "one dispatch recorded");
    assert_eq!(dispatches[0].event, "input");
    let writes = registry.writes();
    assert_eq!(writes.len(), 1, "one write recorded");
    assert_eq!(writes[0].dispatch.as_ref(), Some(&dispatches[0]));
}

#[test]
fn the_reached_record_holds_on_a_page_with_no_registered_state() {
    use crate::ReachedHandler;
    use crate::signal_registry::SignalRegistry;

    fn plain() -> Element {
        let mut heard = use_signal(|| 0u32);
        rsx! {
            input { id: "field", oninput: move |_| heard += 1 }
            p { id: "heard", "{heard}" }
        }
    }

    let mut doc = build(plain);
    doc.record_reached();
    assert_eq!(input_on(&mut doc, "field"), "1", "the listener acts");
    assert!(
        doc.vdom
            .runtime()
            .has_context::<SignalRegistry>(ScopeId::ROOT)
            .is_none(),
        "the page holds no registry"
    );
    assert_eq!(
        doc.reached_handlers(),
        [ReachedHandler {
            id: "field".to_string(),
            event: "input".to_string(),
        }]
    );
}

fn key_ui_event(key: &str, down: bool) -> UiEvent {
    let data = blitz_traits::events::BlitzKeyEvent {
        key: ::keyboard_types::Key::Character(key.into()),
        code: ::keyboard_types::Code::Unidentified,
        modifiers: ::keyboard_types::Modifiers::empty(),
        location: ::keyboard_types::Location::Standard,
        is_auto_repeating: false,
        is_composing: false,
        state: if down {
            blitz_traits::events::KeyState::Pressed
        } else {
            blitz_traits::events::KeyState::Released
        },
        text: down.then(|| blitz_traits::SmolStr::from(key)),
    };
    UiEvent::new(
        if down {
            blitz_traits::events::UiEventData::KeyDown(data)
        } else {
            blitz_traits::events::UiEventData::KeyUp(data)
        },
        blitz_traits::time::Timestamp::ZERO,
    )
}

#[track_caller]
fn assert_detached_focus_error(err: dioxus_html::MountedError) {
    match err {
        dioxus_html::MountedError::OperationFailed(inner) => {
            assert!(
                inner.is::<crate::DetachedFocusTargetError>(),
                "expected DetachedFocusTargetError, got {inner:?}"
            );
            let display = inner.to_string();
            let debug = format!("{inner:?}");
            assert!(
                !display.chars().any(|ch| ch.is_ascii_digit()) && !display.contains('/'),
                "display must not leak NodeId or paths: {display:?}"
            );
            assert!(
                !debug.chars().any(|ch| ch.is_ascii_digit()) && !debug.contains('/'),
                "debug must not leak NodeId or paths: {debug:?}"
            );
        }
        other => panic!("expected MountedError::OperationFailed, got {other:?}"),
    }
}

fn resolve_mounted_focus(
    mounted: &MountedData,
    focus: bool,
) -> Result<(), dioxus_html::MountedError> {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    let fut = std::pin::pin!(mounted.set_focus(focus));
    match fut.poll(&mut cx) {
        std::task::Poll::Ready(result) => result,
        std::task::Poll::Pending => panic!("set_focus future must resolve immediately"),
    }
}

#[test]
fn detached_in_slab_node_handle_returns_typed_error_and_leaves_focus_untouched() {
    #[derive(Default)]
    struct State {
        target: RefCell<Option<Rc<MountedData>>>,
        other: RefCell<Option<Rc<MountedData>>>,
    }

    fn app() -> Element {
        let state = consume_context::<Rc<State>>();
        let state_other = Rc::clone(&state);
        let state_target = Rc::clone(&state);
        rsx! {
            button {
                id: "other",
                onmounted: move |e| *state_other.other.borrow_mut() = Some(e.data()),
                "Other"
            }
            button {
                id: "target",
                onmounted: move |e| *state_target.target.borrow_mut() = Some(e.data()),
                "Target"
            }
        }
    }

    let state = Rc::new(State::default());
    let vdom = VirtualDom::new(app).with_root_context(Rc::clone(&state));
    let mut doc = DioxusDocument::new(vdom, DocumentConfig::default());
    doc.initial_build();

    let other_mounted = state.other.take().expect("other mounted");
    let target_mounted = state.target.take().expect("target mounted");
    let other_id = doc
        .element_ids()
        .into_iter()
        .find_map(|(n, id)| (id == "other").then_some(n))
        .expect("other node");
    let target_id = doc
        .element_ids()
        .into_iter()
        .find_map(|(n, id)| (id == "target").then_some(n))
        .expect("target node");

    assert!(resolve_mounted_focus(&other_mounted, true).is_ok());
    doc.poll(None);
    assert_eq!(doc.inner.borrow().focused_node_id(), Some(other_id));

    // Blurring an unfocused mounted node leaves the currently focused node untouched.
    assert!(resolve_mounted_focus(&target_mounted, false).is_ok());
    assert_eq!(doc.inner.borrow().focused_node_id(), Some(other_id));
    assert!(!doc.inner.borrow().has_pending_events());

    // Detach `target` from its parent without dropping it from the node slab.
    doc.inner.borrow_mut().mutate().remove_node(target_id);
    assert!(doc.inner.borrow().get_node(target_id).is_some());
    assert!(
        !doc.inner
            .borrow()
            .get_node(target_id)
            .expect("detached node stays in slab")
            .flags
            .is_in_document()
    );

    assert_detached_focus_error(
        resolve_mounted_focus(&target_mounted, true).expect_err("detached set_focus(true)"),
    );
    assert_detached_focus_error(
        resolve_mounted_focus(&target_mounted, false).expect_err("detached set_focus(false)"),
    );
    assert_eq!(doc.inner.borrow().focused_node_id(), Some(other_id));
    assert!(!doc.inner.borrow().has_pending_events());
}

#[test]
fn poll_pending_flushes_focus_events_queued_by_async_task_and_wakes_waker() {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    use std::task::{Wake, Waker};

    struct CountingWaker(AtomicUsize);
    impl Wake for CountingWaker {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
        fn wake_by_ref(self: &Arc<Self>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[derive(Default)]
    struct State {
        ready: Cell<bool>,
        task_waker: Cell<Option<Waker>>,
        events: RefCell<Vec<&'static str>>,
    }

    fn app() -> Element {
        let state = consume_context::<Rc<State>>();
        let state_mount = Rc::clone(&state);
        let state_focus = Rc::clone(&state);
        let state_focusin = Rc::clone(&state);
        rsx! {
            button {
                id: "async-btn",
                onmounted: move |e| {
                    let mounted = e.data();
                    let state_task = Rc::clone(&state_mount);
                    spawn(async move {
                        std::future::poll_fn(|cx| {
                            if state_task.ready.get() {
                                std::task::Poll::Ready(())
                            } else {
                                state_task.task_waker.set(Some(cx.waker().clone()));
                                std::task::Poll::Pending
                            }
                        })
                        .await;
                        mounted.set_focus(true).await.expect("mounted node focuses");
                    });
                },
                onfocus: move |_| state_focus.events.borrow_mut().push("focus"),
                onfocusin: move |_| state_focusin.events.borrow_mut().push("focusin"),
                "Async"
            }
        }
    }

    let state = Rc::new(State::default());
    let vdom = VirtualDom::new(app).with_root_context(Rc::clone(&state));
    let mut doc = DioxusDocument::new(vdom, DocumentConfig::default());
    doc.initial_build();
    while doc.poll(None) {}
    assert!(state.events.borrow().is_empty());

    // Wake the spawned task so `vdom.wait_for_work()` polls it, queues focus events, and
    // returns `Poll::Pending` (no signals were dirtied by the task itself).
    state.ready.set(true);
    state
        .task_waker
        .take()
        .expect("task registered waker")
        .wake();

    let counter = Arc::new(CountingWaker(AtomicUsize::new(0)));
    let waker = Waker::from(Arc::clone(&counter));
    let changed = doc.poll(Some(std::task::Context::from_waker(&waker)));
    assert!(changed, "poll must report work when pending events flushed");
    assert_eq!(
        *state.events.borrow(),
        ["focus", "focusin"],
        "focus and focusin must flush on the Poll::Pending path"
    );
    assert!(
        counter.0.load(Ordering::SeqCst) >= 1,
        "waker must be notified when events flushed on Poll::Pending"
    );
    assert!(
        !doc.poll(None),
        "subsequent poll settles without spinning once events are drained"
    );
}

#[test]
fn unfocused_keys_route_to_active_root_respect_inert_and_skip_descendants() {
    use crate::ReachedHandler;

    #[derive(Default)]
    struct State {
        root_events: RefCell<Vec<String>>,
        child_events: RefCell<Vec<String>>,
    }

    fn app() -> Element {
        let state = consume_context::<Rc<State>>();
        let s_down = Rc::clone(&state);
        let s_up = Rc::clone(&state);
        let s_child = Rc::clone(&state);
        rsx! {
            style { {".x { color: black; }"} }
            div {
                id: "app-root",
                onkeydown: move |e| s_down.root_events.borrow_mut().push(format!("down:{}", e.key())),
                onkeyup: move |e| s_up.root_events.borrow_mut().push(format!("up:{}", e.key())),
                input {
                    id: "child-input",
                    onkeydown: move |e| s_child.child_events.borrow_mut().push(format!("child:{}", e.key())),
                }
            }
        }
    }

    let state = Rc::new(State::default());
    let vdom = VirtualDom::new(app).with_root_context(Rc::clone(&state));
    let mut doc = DioxusDocument::new(vdom, DocumentConfig::default());
    doc.initial_build();
    doc.record_reached();
    assert_eq!(doc.inner.borrow().focused_node_id(), None);

    doc.handle_ui_event(key_ui_event("k", true));
    doc.handle_ui_event(key_ui_event("k", false));
    assert_eq!(*state.root_events.borrow(), ["down:k", "up:k"]);
    assert!(state.child_events.borrow().is_empty());
    assert_eq!(
        doc.reached_handlers(),
        [
            ReachedHandler {
                id: "app-root".to_string(),
                event: "keydown".to_string(),
            },
            ReachedHandler {
                id: "app-root".to_string(),
                event: "keyup".to_string(),
            },
        ]
    );

    // Making the root element `inert` blocks unfocused root keyboard dispatch.
    let root_id = doc
        .element_ids()
        .into_iter()
        .find_map(|(n, id)| (id == "app-root").then_some(n))
        .expect("app-root node");
    let inert_attr = blitz_dom::QualName::new(None, blitz_dom::ns!(), local_name!("inert"));
    doc.inner
        .borrow_mut()
        .mutate()
        .set_attribute(root_id, inert_attr.clone(), "");
    state.root_events.borrow_mut().clear();
    doc.handle_ui_event(key_ui_event("x", true));
    doc.handle_ui_event(key_ui_event("x", false));
    assert!(state.root_events.borrow().is_empty());

    // Clearing `inert` on root and setting it on `<main>` also blocks dispatch.
    doc.inner
        .borrow_mut()
        .mutate()
        .clear_attribute(root_id, inert_attr.clone());
    doc.inner
        .borrow_mut()
        .mutate()
        .set_attribute(doc.main_element_id, inert_attr.clone(), "");
    doc.handle_ui_event(key_ui_event("y", true));
    assert!(state.root_events.borrow().is_empty());

    // Clearing `inert` restores unfocused root routing.
    doc.inner
        .borrow_mut()
        .mutate()
        .clear_attribute(doc.main_element_id, inert_attr);
    doc.handle_ui_event(key_ui_event("z", true));
    assert_eq!(*state.root_events.borrow(), ["down:z"]);
}

#[test]
fn unfocused_keys_do_not_leak_to_non_root_descendant_listeners() {
    #[derive(Default)]
    struct State {
        child_hits: Cell<usize>,
    }

    fn app() -> Element {
        let state = consume_context::<Rc<State>>();
        let s_child = Rc::clone(&state);
        rsx! {
            div { id: "plain-root",
                input {
                    id: "nested-input",
                    onkeydown: move |_| s_child.child_hits.set(s_child.child_hits.get() + 1),
                }
            }
        }
    }

    let state = Rc::new(State::default());
    let vdom = VirtualDom::new(app).with_root_context(Rc::clone(&state));
    let mut doc = DioxusDocument::new(vdom, DocumentConfig::default());
    doc.initial_build();
    assert_eq!(doc.inner.borrow().focused_node_id(), None);

    doc.handle_ui_event(key_ui_event("a", true));
    assert_eq!(
        state.child_hits.get(),
        0,
        "unfocused keys must never leak to non-root descendant listeners"
    );
}

#[test]
fn unfocused_keys_do_not_leak_to_multi_sibling_fragment_controls() {
    #[derive(Default)]
    struct State {
        sibling_hits: Cell<usize>,
    }

    fn app() -> Element {
        let state = consume_context::<Rc<State>>();
        let s_hits = Rc::clone(&state);
        rsx! {
            div { id: "first-sibling", "Header" }
            div {
                id: "focusable-sibling",
                tabindex: "0",
                onkeydown: move |_| s_hits.sibling_hits.set(s_hits.sibling_hits.get() + 1),
                "Control"
            }
        }
    }

    let state = Rc::new(State::default());
    let vdom = VirtualDom::new(app).with_root_context(Rc::clone(&state));
    let mut doc = DioxusDocument::new(vdom, DocumentConfig::default());
    doc.initial_build();
    assert_eq!(doc.inner.borrow().focused_node_id(), None);

    doc.handle_ui_event(key_ui_event("a", true));
    assert_eq!(
        state.sibling_hits.get(),
        0,
        "unfocused keys must not dispatch into sibling controls of a multi-root fragment"
    );
}

#[test]
fn resolve_unfocused_root_keyboard_target_guards_event_kind_focus_main_state_and_text_siblings() {
    use blitz_dom::node::NodeFlags;

    fn app() -> Element {
        rsx! {
            "sibling text"
            div {
                id: "only-root",
                onkeydown: move |_| {},
                oninput: move |_| {},
                button { id: "focusable-btn", "Focus me" }
            }
        }
    }

    let mut doc = build(app);
    let root_id = doc
        .element_ids()
        .into_iter()
        .find_map(|(n, id)| (id == "only-root").then_some(n))
        .expect("only-root element");
    let button_id = doc
        .element_ids()
        .into_iter()
        .find_map(|(n, id)| (id == "focusable-btn").then_some(n))
        .expect("focusable-btn element");

    let key_down = DomEvent::new(
        doc.main_element_id,
        DomEventData::KeyDown(blitz_traits::events::BlitzKeyEvent {
            key: ::keyboard_types::Key::Character("k".into()),
            code: ::keyboard_types::Code::Unidentified,
            modifiers: ::keyboard_types::Modifiers::empty(),
            location: ::keyboard_types::Location::Standard,
            is_auto_repeating: false,
            is_composing: false,
            state: blitz_traits::events::KeyState::Pressed,
            text: Some(blitz_traits::SmolStr::from("k")),
        }),
        blitz_traits::events::EventDispatchSource::Input,
        blitz_traits::time::Timestamp::ZERO,
    );
    let input_event = DomEvent::new(
        doc.main_element_id,
        DomEventData::Input(BlitzInputEvent {
            value: String::new(),
        }),
        blitz_traits::events::EventDispatchSource::Input,
        blitz_traits::time::Timestamp::ZERO,
    );

    let resolve = |doc: &mut DioxusDocument, ev: &DomEvent| -> Option<(NodeId, ElementId)> {
        let inner = doc.inner.borrow();
        let handler = DioxusEventHandler {
            vdom: &mut doc.vdom,
            vdom_state: &mut doc.vdom_state,
            main_element_id: doc.main_element_id,
        };
        handler.resolve_unfocused_root_keyboard_target(ev, &inner)
    };

    // Text-node sibling under `<main>` is ignored so the sole element root resolves.
    assert_eq!(
        resolve(&mut doc, &key_down).map(|(id, _)| id),
        Some(root_id)
    );

    // Unfocused non-keyboard event must return None even when root listens to `input`.
    assert_eq!(resolve(&mut doc, &input_event), None);

    // Focused document must return None for keyboard events.
    assert!(doc.inner.borrow_mut().set_focus_to(button_id));
    assert_eq!(resolve(&mut doc, &key_down), None);
    doc.inner.borrow_mut().clear_focus();
    assert_eq!(
        resolve(&mut doc, &key_down).map(|(id, _)| id),
        Some(root_id)
    );

    // In-document `<main inert>` must return None.
    let inert_attr = blitz_dom::QualName::new(None, blitz_dom::ns!(), local_name!("inert"));
    doc.inner
        .borrow_mut()
        .mutate()
        .set_attribute(doc.main_element_id, inert_attr.clone(), "");
    assert_eq!(resolve(&mut doc, &key_down), None);
    doc.inner
        .borrow_mut()
        .mutate()
        .clear_attribute(doc.main_element_id, inert_attr);
    assert_eq!(
        resolve(&mut doc, &key_down).map(|(id, _)| id),
        Some(root_id)
    );

    // Non-inert `<main>` marked not-in-document must return None even while child keeps flag.
    doc.inner
        .borrow_mut()
        .get_node_mut(doc.main_element_id)
        .expect("main node")
        .flags
        .remove(NodeFlags::IS_IN_DOCUMENT);
    assert_eq!(resolve(&mut doc, &key_down), None);
}
