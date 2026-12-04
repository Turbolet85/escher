//! Integration between Dioxus and Blitz
use crate::NodeId;
use crate::events::{
    BlitzKeyboardData, NativeConverter, NativeDragData, NativeFocusData, NativeFormData,
    NativePointerData, NativeResizeData, NativeScrollData, NativeTouchData, NativeWheelData,
    NodeHandle,
};
use crate::mutation_buffer::MutationBuffer;
use crate::mutation_writer::{DioxusState, MutationWriter};
use crate::qual_name;
use crate::reached::ReachedRecord;
use crate::signal_registry::SignalRegistry;
use blitz_dom::{
    Attribute, BaseDocument, DocGuard, DocGuardMut, Document, DocumentConfig, EventDriver,
    EventHandler, Node, local_name,
};
use blitz_traits::events::{DomEvent, DomEventData, EventState, UiEvent};
use dioxus_core::{ElementId, Event, ScopeId, VirtualDom};
use dioxus_html::{FormValue, PlatformEventData, set_event_converter};
use futures_util::task::noop_waker;
use std::cell::RefCell;
#[cfg(feature = "accessibility")]
use std::collections::HashMap;
use std::future::Future;
use std::mem;
use std::pin::pin;
use std::sync::LazyLock;
use std::task::{Context as TaskContext, Waker};
use std::{any::Any, rc::Rc};

fn wrap_event_data<T: Any>(value: T) -> Rc<dyn Any> {
    Rc::new(PlatformEventData::new(Box::new(value)))
}

/// What a form event's `values()` reads for a `multiple` select: one entry under its name per
/// chosen option. Empty for any other target, whose `value()` says it all.
fn multiple_select_values(doc: &BaseDocument, target: NodeId) -> Vec<(String, FormValue)> {
    let Some(element) = doc.get_node(target).and_then(Node::element_data) else {
        return Vec::new();
    };
    if element.name.local != local_name!("select") || !element.has_attr(local_name!("multiple")) {
        return Vec::new();
    }
    let name = element.attr(local_name!("name")).unwrap_or_default();
    doc.select_values(target)
        .into_iter()
        .map(|value| (name.to_string(), FormValue::Text(value)))
        .collect()
}

/// Get the value of the "dioxus-data-id" attribute parsed aa usize
fn get_dioxus_id(node: &Node) -> Option<ElementId> {
    node.element_data()?
        .attrs
        .iter()
        .find(|attr| *attr.name.local == *"data-dioxus-id")
        .and_then(|attr| attr.value.parse::<usize>().ok())
        .map(ElementId)
}

/// Integrates [`BaseDocument`] from  [`blitz-dom`](blitz_dom)  with [`VirtualDom`] from [`dioxus-core`](dioxus_core)
///
/// ### Example
///
/// ```rust
/// use blitz_traits::shell::{Viewport, ColorScheme};
/// use dioxus_native_dom::{DioxusDocument, DocumentConfig};
/// use dioxus::prelude::*;
///
/// // Example Dioxus app
/// fn app() -> Element {
///     rsx! {
///         div { "Hello, world!" }
///     }
/// }
///
/// fn main() {
///    let vdom = VirtualDom::new(app);
///    let mut doc = DioxusDocument::new(vdom, DocumentConfig {
///         viewport: Some(Viewport::new(800, 600, 1.0, ColorScheme::Light)),
///         ..Default::default()
///    });
///    doc.initial_build();
/// }
/// ```
///
/// You can just push events into the [`DioxusDocument`] with [`doc.handle_ui_event(..)`](Self::handle_ui_event)
/// and then flush the changes with [`doc.poll(..)`](Self::poll)
pub struct DioxusDocument {
    pub inner: Rc<RefCell<BaseDocument>>,
    pub vdom: VirtualDom,
    pub vdom_state: DioxusState,
    /// The mutations of the render in progress, applied to `inner` once the vdom has run.
    pub(crate) buffered_mutations: MutationBuffer,

    #[allow(unused)]
    pub(crate) html_element_id: NodeId,
    #[allow(unused)]
    pub(crate) head_element_id: NodeId,
    #[allow(unused)]
    pub(crate) body_element_id: NodeId,
    #[allow(unused)]
    pub(crate) main_element_id: NodeId,
}

impl DioxusDocument {
    /// Create a new [`DioxusDocument`] from a [`VirtualDom`].
    pub fn new(vdom: VirtualDom, mut config: DocumentConfig) -> Self {
        // Only really needs to happen once
        set_event_converter(Box::new(NativeConverter {}));
        crate::boundary::provide_boundary_registry(&vdom);

        config.base_url = Some(
            config
                .base_url
                .unwrap_or_else(|| String::from("dioxus://index.html")),
        );
        let mut doc = BaseDocument::new(config);

        // Create some minimal HTML to render the app into.
        // HTML is equivalent to:
        //
        // <html>
        // <head></head>
        // <body>
        //    <div id="main"></div>
        // </body>
        // </html>
        //
        // TODO: Support arbitrary "index.html" templates

        // Create the html element
        let mut mutr = doc.mutate();
        let html_element_id = mutr.create_element(qual_name("html", None), vec![]);
        mutr.append_children(mutr.doc.root_node().id, &[html_element_id]);

        // Create the body element
        let head_element_id = mutr.create_element(qual_name("head", None), vec![]);
        mutr.append_children(html_element_id, &[head_element_id]);

        // Create the body element
        let body_element_id = mutr.create_element(qual_name("body", None), vec![]);
        mutr.append_children(html_element_id, &[body_element_id]);

        // Create another virtual element to hold the root <div id="main"></div> under the html element
        let main_attr = blitz_dom::Attribute {
            name: qual_name("id", Some("")),
            value: "main".to_string(),
        };
        let main_element_id = mutr.create_element(qual_name("main", None), vec![main_attr]);
        mutr.append_children(body_element_id, &[main_element_id]);

        drop(mutr);

        let vdom_state = DioxusState::create(main_element_id);
        Self {
            vdom,
            vdom_state,
            buffered_mutations: MutationBuffer::default(),
            inner: Rc::new(RefCell::new(doc)),
            html_element_id,
            head_element_id,
            body_element_id,
            main_element_id,
        }
    }

    /// Run an initial build of the Dioxus vdom
    pub fn initial_build(&mut self) {
        // Mutations are buffered and only applied once the vdom has finished running. This means
        // that the document is not borrowed while user code (which may access it) is running.
        self.vdom.rebuild(&mut self.buffered_mutations);
        let mut inner = self.inner.borrow_mut();
        let mut writer = MutationWriter::new(&mut inner, &mut self.vdom_state);
        self.buffered_mutations.replay(&mut writer);
        drop(writer);
        drop(inner);
        self.flush_queued_mounted_events();
    }

    /// Used to respond to a `CreateHeadElement` event generated by Dioxus. These
    /// events allow Dioxus to create elements in the `<head>` of the document.
    #[doc(hidden)]
    pub fn create_head_element(
        &mut self,
        name: &str,
        attributes: &[(String, String)],
        contents: &Option<String>,
    ) {
        let mut inner = self.inner.borrow_mut();
        let mut mutr = inner.mutate();

        let attributes = attributes
            .iter()
            .map(|(name, value)| Attribute {
                name: qual_name(name, Some("")),
                value: value.clone(),
            })
            .collect();

        let new_elem_id = mutr.create_element(qual_name(name, None), attributes);
        mutr.append_children(self.head_element_id, &[new_elem_id]);
        if let Some(contents) = contents {
            let text_node_id = mutr.create_text_node(contents);
            mutr.append_children(new_elem_id, &[text_node_id]);
        }
    }

    /// The stable element id of `node`: a semantic name an agent can aim at, unlike the
    /// versioned slot index a [`NodeId`] is. It is, in order of precedence:
    ///
    /// 1. the **author key** — the element's HTML `id` attribute, verbatim, when it is
    ///    non-empty, contains no `/` and no element earlier in document order claimed it;
    /// 2. the **anchored path** — for an element under an element of its own component that
    ///    reads an author key: that key, `//`, then one segment per DOM level below the keyed
    ///    element, e.g. `toolbar//div:0/span:1`. The nearest such element anchors, so an
    ///    edit outside it leaves the id as it was;
    /// 3. the **component path** — the `/`-joined names of the components from the app root
    ///    to the element's owning component (a later instance of a name its owner already
    ///    rendered reads `{name}:{k}`), then one segment per DOM level below that component's
    ///    template root. A component's template root always reads this path, whatever keyed
    ///    element it is mounted under;
    /// 4. the **document path** — for an element no component renders (the `html`, `head`
    ///    and `body` skeleton): `/` then one `{tag}:{n}` segment per DOM level, e.g.
    ///    `/html:0/body:0`.
    ///
    /// A segment is `{tag}[{key}]` for the root of a Dioxus-keyed node, else `{tag}:{n}` with
    /// `n` its index among same-owner, same-tag element siblings. Paths always contain `/`
    /// and keys never do, and an anchored path is the only id holding `//`: a key holds no
    /// `/`, a component path has no empty segment, and a document path starts with `/`.
    ///
    /// Returns `None` for a non-element, stale or detached node.
    pub fn element_id(&self, node: NodeId) -> Option<String> {
        crate::element_id::element_id(&self.vdom, &self.vdom_state, &self.inner.borrow(), node)
    }

    /// Every element of the document with its stable element id (see
    /// [`element_id`](Self::element_id)), in document pre-order. The ids are pairwise distinct.
    pub fn element_ids(&self) -> Vec<(NodeId, String)> {
        crate::element_id::element_ids(&self.vdom, &self.vdom_state, &self.inner.borrow())
    }

    /// Hands `event`, along `chain`, to the bridge's event handler alone: what the event driver
    /// does for each event it dispatches, with no default action.
    #[cfg(test)]
    pub(crate) fn dispatch_to_vdom(&mut self, chain: &[NodeId], event: &mut DomEvent) {
        let mut handler = DioxusEventHandler {
            vdom: &mut self.vdom,
            vdom_state: &mut self.vdom_state,
        };
        let mut state = EventState::default();
        handler.handle_event(chain, event, &mut self.inner, &mut state);
    }

    pub(crate) fn flush_queued_mounted_events(&mut self) {
        let mut queued_mounted_events = mem::take(&mut self.vdom_state.queued_mounted_events);
        for element_id in queued_mounted_events.drain(..) {
            // The element may have been removed again since its mounted event was queued (in the
            // same render), which unmaps its `ElementId`.
            let Some(node_id) = self.vdom_state.try_element_to_node_id(element_id) else {
                continue;
            };

            if self.inner.borrow().get_node(node_id).is_some() {
                let event = Event::new(
                    Rc::new(PlatformEventData::new(Box::new(NodeHandle {
                        doc: Rc::clone(&self.inner),
                        node_id,
                    }))) as Rc<dyn Any>,
                    false,
                );
                self.vdom
                    .runtime()
                    .handle_event("mounted", event, element_id);
            }
        }

        self.vdom_state.queued_mounted_events = queued_mounted_events;
    }
}

// Implement DocumentLike and required traits for DioxusDocument
impl Document for DioxusDocument {
    fn id(&self) -> usize {
        self.inner.borrow().id()
    }

    fn inner(&self) -> DocGuard<'_> {
        DocGuard::RefCell(self.inner.borrow())
    }

    fn inner_mut(&mut self) -> DocGuardMut<'_> {
        DocGuardMut::RefCell(self.inner.borrow_mut())
    }

    fn poll(&mut self, cx: Option<TaskContext>) -> bool {
        static NOOP_WAKER: LazyLock<Waker> = LazyLock::new(noop_waker);
        let waker = cx
            .as_ref()
            .map(|cx| cx.waker().clone())
            .unwrap_or_else(|| NOOP_WAKER.clone());

        // Poll any sub-documents, which may have pending async operations of
        // their own (e.g. JavaScript timers)
        let subdoc_changes = self.inner.borrow_mut().poll_subdocuments(Some(&waker));

        // Dispatch events queued on the document since it was last driven, before running
        // the vdom so that it picks up any work their handlers schedule.
        self.flush_pending_dom_events();

        {
            let fut = self.vdom.wait_for_work();
            let mut pinned_fut = pin!(fut);

            let mut cx = TaskContext::from_waker(&waker);
            match pinned_fut.as_mut().poll(&mut cx) {
                std::task::Poll::Ready(_) => {}
                std::task::Poll::Pending => return subdoc_changes,
            }
        }

        // Mutations are buffered and only applied once the vdom has finished running. This means
        // that the document is not borrowed while user code (which may access it) is running.
        crate::boundary::prune_dropped_boundaries(&self.vdom);
        self.vdom.render_immediate(&mut self.buffered_mutations);
        let mut inner = self.inner.borrow_mut();
        let mut writer = MutationWriter::new(&mut inner, &mut self.vdom_state);
        self.buffered_mutations.replay(&mut writer);
        drop(writer);
        drop(inner);
        self.flush_queued_mounted_events();

        // Applying mutations and running mounted handlers can queue events (e.g. focus
        // events from a mounted handler calling `set_focus`). Their handlers may leave the
        // vdom with more work, so ask to be polled again.
        if self.flush_pending_dom_events() {
            waker.wake_by_ref();
        }

        true
    }

    fn handle_ui_event(&mut self, event: UiEvent) {
        let handler = DioxusEventHandler {
            vdom: &mut self.vdom,
            vdom_state: &mut self.vdom_state,
        };
        let mut driver = EventDriver::new(&mut self.inner, handler);
        driver.handle_ui_event(event);
    }

    /// The base tree, with each element's node carrying its stable element id (see
    /// [`element_id`](DioxusDocument::element_id)) as its AccessKit `author_id`, and each
    /// canvas's taken virtual nodes (see [`virtual_nodes`](DioxusDocument::virtual_nodes)) as
    /// children of its node, after its own.
    #[cfg(feature = "accessibility")]
    fn accessibility_tree(&self) -> accesskit::TreeUpdate {
        self.accessibility_tree_with_virtual().0
    }
}

impl DioxusDocument {
    /// The accessibility tree, and where each virtual node in it stands, its page bounds, keyed
    /// by its tree id.
    ///
    /// The virtual nodes are added after the author ids are set, so no DOM-keyed lookup meets
    /// one. A canvas the base tree leaves out (hidden, collapsed or inert) takes none, and a
    /// canvas whose declarations cannot be read takes none.
    #[cfg(feature = "accessibility")]
    pub(crate) fn accessibility_tree_with_virtual(
        &self,
    ) -> (
        accesskit::TreeUpdate,
        HashMap<accesskit::NodeId, VirtualPlace>,
    ) {
        let mut tree = self.inner.borrow().build_accessibility_tree();
        let mut ids: HashMap<u64, String> = self
            .element_ids()
            .into_iter()
            .map(|(node, id)| (node.as_u64(), id))
            .collect();
        for (node_id, node) in &mut tree.nodes {
            if let Some(id) = ids.remove(&node_id.0) {
                node.set_author_id(id);
            }
        }

        let canvases: Vec<(usize, NodeId)> = {
            let inner = self.inner.borrow();
            tree.nodes
                .iter()
                .enumerate()
                .filter_map(|(index, (tree_id, _))| {
                    let node = NodeId::from_u64(tree_id.0);
                    inner.get_node(node)?.element_data()?.custom_widget_data()?;
                    Some((index, node))
                })
                .collect()
        };
        let mut places = HashMap::new();
        let mut added = Vec::new();
        for (index, canvas) in canvases {
            let Ok(read) = self.virtual_nodes(canvas) else {
                continue;
            };
            for (n, taken) in read.nodes.into_iter().enumerate() {
                let Some(id) = crate::virtual_node::tree_id(canvas, n) else {
                    break;
                };
                let declaration = &taken.declaration;
                let Some(bounds) = self.page_bounds(canvas, &declaration.region) else {
                    continue;
                };
                let mut node = accesskit::Node::new(declaration.role);
                node.set_label(declaration.name.clone());
                node.set_author_id(taken.id);
                if declaration.disabled {
                    node.set_disabled();
                }
                if let Some(selected) = declaration.selected {
                    node.set_selected(selected);
                }
                tree.nodes[index].1.push_child(id);
                added.push((id, node));
                places.insert(id, VirtualPlace { bounds });
            }
        }
        tree.nodes.extend(added);
        self.append_select_list_thumb(&mut tree, &mut places);
        (tree, places)
    }
}

/// Where a virtual node in the accessibility tree stands: its page bounds. Read by the snapshot
/// alone; it crosses nothing.
#[cfg(feature = "accessibility")]
pub(crate) struct VirtualPlace {
    /// The node's region moved by its canvas's content-box origin, in CSS px of the viewport.
    pub(crate) bounds: blitz_dom::BoundingRect,
}

impl DioxusDocument {
    /// Dispatch the events queued on the document to the vdom. Returns whether there were any.
    fn flush_pending_dom_events(&mut self) -> bool {
        if !self.inner.borrow().has_pending_events() {
            return false;
        }
        let handler = DioxusEventHandler {
            vdom: &mut self.vdom,
            vdom_state: &mut self.vdom_state,
        };
        EventDriver::new(&mut self.inner, handler).flush_pending_events();
        true
    }
}

pub struct DioxusEventHandler<'v> {
    vdom: &'v mut VirtualDom,
    vdom_state: &'v mut DioxusState,
}

impl EventHandler for DioxusEventHandler<'_> {
    fn handle_event(
        &mut self,
        chain: &[NodeId],
        event: &mut DomEvent,
        doc: &mut dyn Document,
        event_state: &mut EventState,
    ) {
        // As an optimisation we maintain a count of the total number event handlers of a given type
        // If this count is zero then we can skip handling that kind of event entirely.
        let event_kind_idx = event.data.discriminant() as usize;
        let event_kind_count = self.vdom_state.event_handler_counts[event_kind_idx];
        if event_kind_count == 0 {
            return;
        }

        let event_data = match &event.data {
            DomEventData::PointerMove(mevent)
            | DomEventData::PointerDown(mevent)
            | DomEventData::PointerUp(mevent)
            | DomEventData::PointerCancel(mevent)
            | DomEventData::GotPointerCapture(mevent)
            | DomEventData::LostPointerCapture(mevent)
            | DomEventData::PointerLeave(mevent)
            | DomEventData::PointerEnter(mevent)
            | DomEventData::PointerOver(mevent)
            | DomEventData::PointerOut(mevent)
            | DomEventData::MouseMove(mevent)
            | DomEventData::MouseDown(mevent)
            | DomEventData::MouseUp(mevent)
            | DomEventData::MouseLeave(mevent)
            | DomEventData::MouseEnter(mevent)
            | DomEventData::MouseOver(mevent)
            | DomEventData::MouseOut(mevent)
            | DomEventData::Click(mevent)
            | DomEventData::ContextMenu(mevent)
            | DomEventData::DoubleClick(mevent) => {
                Some(wrap_event_data(NativePointerData(mevent.clone())))
            }

            DomEventData::TouchStart(tevent)
            | DomEventData::TouchMove(tevent)
            | DomEventData::TouchEnd(tevent)
            | DomEventData::TouchCancel(tevent) => {
                Some(wrap_event_data(NativeTouchData(tevent.clone())))
            }

            DomEventData::Scroll(sevent) | DomEventData::ScrollEnd(sevent) => {
                Some(wrap_event_data(NativeScrollData(sevent.clone())))
            }
            DomEventData::Wheel(wevent) => Some(wrap_event_data(NativeWheelData(wevent.clone()))),
            DomEventData::Resize(revent) => Some(wrap_event_data(NativeResizeData(*revent))),

            DomEventData::Focus(_) => Some(wrap_event_data(NativeFocusData)),
            DomEventData::Blur(_) => Some(wrap_event_data(NativeFocusData)),
            DomEventData::FocusIn(_) => Some(wrap_event_data(NativeFocusData)),
            DomEventData::FocusOut(_) => Some(wrap_event_data(NativeFocusData)),

            DomEventData::KeyDown(kevent)
            | DomEventData::KeyUp(kevent)
            | DomEventData::KeyPress(kevent) => {
                Some(wrap_event_data(BlitzKeyboardData(kevent.clone())))
            }

            DomEventData::Input(data) | DomEventData::Change(data) => {
                Some(wrap_event_data(NativeFormData {
                    value: data.value.clone(),
                    values: multiple_select_values(&doc.inner(), event.target),
                }))
            }

            // TODO: Implement IME handling
            DomEventData::Ime(_) => None,

            // AppleStandardKeybinding events are not exposed to script
            DomEventData::AppleStandardKeybinding(_) => None,

            DomEventData::DragEnter(devent)
            | DomEventData::DragOver(devent)
            | DomEventData::DragLeave(devent)
            | DomEventData::Drop(devent) => Some(wrap_event_data(NativeDragData(devent.clone()))),
        };

        let Some(event_data) = event_data else {
            return;
        };

        // Get dioxus vdom id for node
        let dioxus_id = chain.iter().find_map(|node_id| {
            doc.inner()
                .get_node(*node_id)
                .and_then(get_dioxus_id)
                .map(|id| (*node_id, id))
        });
        let Some((target, id)) = dioxus_id else {
            return;
        };

        // Handle event in vdom, the graph's registry (when an app registered a state) recording
        // each write against this dispatch. The reached record (when coverage switched it on)
        // resolves its ids now, before a handler can remove its element, and writes them once the
        // dispatch has returned, when whether it was stopped can be read — or, should a handler's
        // panic unwind out of it, as a stopped dispatch when its pending write drops.
        let dx_event = Event::new(event_data.clone(), event.bubbles);
        let runtime = self.vdom.runtime();
        let reached = runtime
            .has_context::<ReachedRecord>(ScopeId::ROOT)
            .map(|record| {
                let resolved = ReachedRecord::resolve(
                    self.vdom,
                    self.vdom_state,
                    &doc.inner(),
                    chain,
                    event.name(),
                );
                record.pending(resolved, target, event.bubbles)
            });
        let registry = runtime.has_context::<SignalRegistry>(ScopeId::ROOT);
        if let Some(registry) = &registry {
            registry.begin_dispatch(chain, event.name());
        }
        runtime.handle_event(event.name(), dx_event.clone(), id);
        if let Some(registry) = &registry {
            registry.end_dispatch();
        }
        if let Some(reached) = reached {
            reached.finish(dx_event.propagates());
        }

        // Update event state
        if !dx_event.default_action_enabled() {
            event_state.prevent_default();
        }
        if !dx_event.propagates() {
            event_state.stop_propagation();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use blitz_dom::DocumentConfig;
    use dioxus::prelude::*;
    use dioxus_core::ScopeId;
    use std::cell::{Cell, RefCell};
    use std::collections::HashMap;

    #[test]
    // Regression test for a panic. The keyed `div`s are re-ordered as the (unordered) `HashMap` grows,
    // which previously caused a crash when moving keyed nodes within their parent.
    fn keyed_nodes_do_not_crash() {
        type SharedData = Rc<RefCell<HashMap<usize, usize>>>;
        let data: SharedData = Rc::new(RefCell::new(HashMap::new()));

        fn app(data: SharedData) -> Element {
            let entries: Vec<usize> = data.borrow().keys().copied().collect();
            rsx!(
                for id in entries {
                    div {
                        key: "item_{id}",
                        "{id}"
                    }
                }
            )
        }

        let vdom = VirtualDom::new_with_props(app, Rc::clone(&data));
        let mut doc = DioxusDocument::new(vdom, DocumentConfig::default());
        doc.initial_build();

        // Mirror `examples/crash.rs`: incrementally insert 100 items, flushing
        // the resulting mutations after each insert.
        for i in 0..100 {
            data.borrow_mut().insert(i, i);
            doc.vdom.mark_dirty(ScopeId::APP);
            doc.poll(None);
        }

        // The `<main>` element should end up with exactly one keyed `div` per
        // inserted item, and applying the mutations must not have panicked.
        let inner = doc.inner.borrow();
        let main = inner.get_node(doc.main_element_id).unwrap();
        assert_eq!(main.children.len(), 100);
    }

    fn node_count(doc: &DioxusDocument) -> usize {
        doc.inner.borrow().tree().len()
    }

    fn rerender(doc: &mut DioxusDocument) {
        doc.vdom.mark_dirty(ScopeId::APP);
        poll_until_idle(doc);
    }

    fn poll_until_idle(doc: &mut DioxusDocument) {
        for _ in 0..8 {
            if !doc.poll(None) {
                return;
            }
        }
        panic!("document did not become idle");
    }

    fn main_text(doc: &DioxusDocument) -> String {
        let inner = doc.inner.borrow();
        let mut text = String::new();
        let mut stack = vec![doc.main_element_id];
        while let Some(id) = stack.pop() {
            let node = inner.get_node(id).unwrap();
            if let Some(data) = node.text_data() {
                text.push_str(&data.content);
            }
            stack.extend(node.children.iter().rev().copied());
        }
        text
    }

    #[test]
    fn removed_nodes_are_dropped() {
        fn app() -> Element {
            let item_count = consume_context::<Rc<Cell<usize>>>();
            rsx!(
                for id in 0..item_count.get() {
                    div { key: "{id}", span { "{id}" } }
                }
            )
        }

        let item_count = Rc::new(Cell::new(0usize));
        let vdom = VirtualDom::new(app).with_root_context(Rc::clone(&item_count));
        let mut doc = DioxusDocument::new(vdom, DocumentConfig::default());
        doc.initial_build();

        let cycle = |doc: &mut DioxusDocument| {
            item_count.set(50);
            rerender(doc);
            let main_id = doc.main_element_id;
            assert_eq!(
                doc.inner.borrow().get_node(main_id).unwrap().children.len(),
                50
            );
            item_count.set(0);
            rerender(doc);
            node_count(doc)
        };

        // The first cycle creates the (retained) template prototype nodes.
        let baseline = cycle(&mut doc);
        for _ in 0..5 {
            assert_eq!(cycle(&mut doc), baseline);
        }
    }

    #[test]
    fn suspended_nodes_are_dropped_and_recreated() {
        #[derive(Default)]
        struct State {
            suspended: Cell<bool>,
            generation: Cell<usize>,
            waker: Cell<Option<std::task::Waker>>,
        }

        // `generation` only exists to defeat memoization so that the component re-renders
        #[component]
        fn Child(generation: usize) -> Element {
            let state = consume_context::<Rc<State>>();
            let mut resolved = use_signal(|| false);
            if state.suspended.get() {
                resolved.set(false);
                let task = spawn(async move {
                    std::future::poll_fn(|cx| {
                        if state.suspended.get() {
                            state.waker.set(Some(cx.waker().clone()));
                            std::task::Poll::Pending
                        } else {
                            std::task::Poll::Ready(())
                        }
                    })
                    .await;
                    resolved.set(true);
                });
                suspend(task)?;
            }
            rsx!( div { span { "content" } } )
        }

        fn app() -> Element {
            let state = consume_context::<Rc<State>>();
            rsx!(
                SuspenseBoundary {
                    fallback: |_| rsx!( p { "loading" } ),
                    Child { generation: state.generation.get() }
                }
            )
        }

        let state = Rc::new(State::default());
        let vdom = VirtualDom::new(app).with_root_context(Rc::clone(&state));
        let mut doc = DioxusDocument::new(vdom, DocumentConfig::default());
        doc.initial_build();
        assert_eq!(main_text(&doc), "content");

        let cycle = |doc: &mut DioxusDocument| {
            state.suspended.set(true);
            state.generation.set(state.generation.get() + 1);
            rerender(doc);
            assert_eq!(main_text(doc), "loading");
            state.suspended.set(false);
            state.waker.take().unwrap().wake();
            poll_until_idle(doc);
            assert_eq!(main_text(doc), "content");
            node_count(doc)
        };

        let baseline = cycle(&mut doc);
        for _ in 0..5 {
            assert_eq!(cycle(&mut doc), baseline);
        }
    }

    #[test]
    fn todo_like_stress() {
        use std::cell::RefCell;
        #[derive(Clone, PartialEq)]
        struct Item {
            id: u32,
            checked: bool,
            editing: bool,
        }
        #[derive(Default)]
        struct State {
            items: RefCell<Vec<Item>>,
            filter: Cell<u8>,
        }

        #[component]
        fn Entry(item: Item) -> Element {
            rsx! {
                li { class: if item.checked { "completed" },
                    div { class: "view",
                        input { r#type: "checkbox", id: "cbg-{item.id}" }
                        label { "todo {item.id}" }
                        button { class: "destroy" }
                    }
                    if item.editing {
                        input { class: "edit", value: "todo {item.id}" }
                    }
                }
            }
        }

        fn app() -> Element {
            let state = consume_context::<Rc<State>>();
            let items = state.items.borrow().clone();
            let filter = state.filter.get();
            let active = items.iter().filter(|i| !i.checked).count();
            let visible: Vec<Item> = items
                .iter()
                .filter(|i| match filter {
                    1 => !i.checked,
                    2 => i.checked,
                    _ => true,
                })
                .cloned()
                .collect();
            rsx! {
                section {
                    if !items.is_empty() {
                        input { id: "toggle-all", r#type: "checkbox" }
                        label { r#for: "toggle-all" }
                    }
                    ul {
                        for item in visible {
                            Entry { key: "{item.id}", item }
                        }
                    }
                    if !items.is_empty() {
                        footer {
                            span { strong { "{active} " } span { match active { 1 => "item", _ => "items" } " left" } }
                            if items.iter().any(|i| i.checked) {
                                button { "Clear completed" }
                            }
                        }
                    }
                }
            }
        }

        let state = Rc::new(State::default());
        let vdom = VirtualDom::new(app).with_root_context(Rc::clone(&state));
        let mut doc = DioxusDocument::new(vdom, DocumentConfig::default());
        doc.initial_build();

        let mut seed = 0x2545F4914F6CDD1Du64;
        let mut rng = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let mut next_id = 0;
        let mut counts = Vec::new();
        for step in 1..=3000 {
            let r = rng();
            {
                let mut items = state.items.borrow_mut();
                let len = items.len();
                match r % 8 {
                    0 | 1 => {
                        items.push(Item {
                            id: next_id,
                            checked: false,
                            editing: false,
                        });
                        next_id += 1;
                    }
                    2 if len > 0 => {
                        items.remove((r >> 8) as usize % len);
                    }
                    3 if len > 0 => {
                        let i = (r >> 8) as usize % len;
                        items[i].checked ^= true;
                    }
                    4 if len > 0 => {
                        let i = (r >> 8) as usize % len;
                        items[i].editing ^= true;
                    }
                    5 => state.filter.set(((r >> 8) % 3) as u8),
                    6 => items.retain(|i| !i.checked),
                    7 if len > 12 => items.clear(),
                    _ => {}
                }
            }
            rerender(&mut doc);
            if step % 1000 == 0 {
                state.items.borrow_mut().clear();
                rerender(&mut doc);
                counts.push(node_count(&doc));
            }
        }
        // The first round creates the (retained) template prototype nodes.
        assert_eq!(counts[1], counts[2]);
    }

    #[test]
    // Regression test: an input focused from `onmounted` (as in TodoMVC) is focused before its
    // text editor is created by layout. IME must still end up enabled, as on macOS the standard
    // key bindings (e.g. `deleteBackward:` for Backspace) are only delivered while it is.
    fn input_focused_on_mount_enables_ime() {
        use std::sync::atomic::{AtomicBool, Ordering};

        #[derive(Default)]
        struct ImeShellProvider(AtomicBool);
        impl blitz_traits::shell::ShellProvider for ImeShellProvider {
            fn set_ime_enabled(&self, is_enabled: bool) {
                self.0.store(is_enabled, Ordering::SeqCst);
            }
        }

        fn app() -> Element {
            rsx!(input {
                r#type: "text",
                onmounted: async move |evt| evt.set_focus(true).await.unwrap(),
            })
        }

        let shell_provider = std::sync::Arc::new(ImeShellProvider::default());
        let config = DocumentConfig {
            shell_provider: Some(shell_provider.clone() as _),
            ..Default::default()
        };
        let mut doc = DioxusDocument::new(VirtualDom::new(app), config);
        doc.initial_build();
        poll_until_idle(&mut doc);
        doc.inner.borrow_mut().resolve(0.0);

        assert!(doc.inner.borrow().get_focussed_node_id().is_some());
        assert!(shell_provider.0.load(Ordering::SeqCst));
    }

    #[test]
    fn mounted_data_of_removed_element_reports_error() {
        #[derive(Default)]
        struct State {
            show: Cell<bool>,
            mounted: RefCell<Option<Rc<MountedData>>>,
        }

        fn app() -> Element {
            let state = consume_context::<Rc<State>>();
            rsx!(if state.show.get() {
                div {
                    onmounted: move |e| *state.mounted.borrow_mut() = Some(e.data()),
                }
            })
        }

        let state = Rc::new(State::default());
        state.show.set(true);
        let vdom = VirtualDom::new(app).with_root_context(Rc::clone(&state));
        let mut doc = DioxusDocument::new(vdom, DocumentConfig::default());
        doc.initial_build();
        let mounted = state.mounted.take().unwrap();
        let focus = |focus: bool| {
            let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
            let fut = std::pin::pin!(mounted.set_focus(focus));
            matches!(fut.poll(&mut cx), std::task::Poll::Ready(Ok(())))
        };
        assert!(focus(true));
        let focussed = |doc: &DioxusDocument| doc.inner.borrow().get_focussed_node_id();
        let mounted_id = focussed(&doc).unwrap();
        state.show.set(false);
        rerender(&mut doc);
        assert!(doc.inner.borrow().get_node(mounted_id).is_none());
        assert_ne!(focussed(&doc), Some(mounted_id));

        // Focussing or blurring the removed element is a no-op.
        let focussed_after_removal = focussed(&doc);
        assert!(focus(true));
        assert!(focus(false));
        assert_eq!(focussed(&doc), focussed_after_removal);

        fn is_err<T>(fut: impl Future<Output = Result<T, MountedError>>) -> bool {
            let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
            let fut = std::pin::pin!(fut);
            matches!(fut.poll(&mut cx), std::task::Poll::Ready(Err(_)))
        }
        assert!(is_err(mounted.get_scroll_offset()));
        assert!(is_err(mounted.get_scroll_size()));
        assert!(is_err(mounted.get_client_rect()));
        assert!(is_err(mounted.scroll_to(ScrollBehavior::Instant)));
        assert!(is_err(
            mounted.scroll(Default::default(), ScrollBehavior::Instant)
        ));
    }

    #[test]
    // Regression test for a panic. Tasks are polled while the vdom renders, at which point
    // the document must not be borrowed.
    fn task_polled_during_render_can_access_document() {
        #[derive(Default)]
        struct State {
            focus: Cell<bool>,
            mounted: RefCell<Option<Rc<MountedData>>>,
        }

        fn app() -> Element {
            let state = consume_context::<Rc<State>>();
            if state.focus.get() {
                let mounted = state.mounted.borrow().clone().unwrap();
                spawn(async move {
                    mounted.set_focus(true).await.unwrap();
                    mounted.get_client_rect().await.unwrap();
                });
            }
            let focus = state.focus.get();
            rsx!(input {
                "data-focus": "{focus}",
                onmounted: move |e| *state.mounted.borrow_mut() = Some(e.data()),
            })
        }

        let state = Rc::new(State::default());
        let vdom = VirtualDom::new(app).with_root_context(Rc::clone(&state));
        let mut doc = DioxusDocument::new(vdom, DocumentConfig::default());
        doc.initial_build();
        state.focus.set(true);
        rerender(&mut doc);
        let inner = doc.inner.borrow();
        let focussed = inner.get_node(inner.get_focussed_node_id().unwrap());
        assert_eq!(
            focussed.unwrap().attr(crate::LocalName::from("data-focus")),
            Some("true")
        );
    }
}

#[cfg(test)]
#[path = "dioxus_document_tests.rs"]
mod bridge_tests;
