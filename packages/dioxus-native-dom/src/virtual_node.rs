//! The virtual nodes a canvas declares: the targets an element painted from Rust (a
//! [`Widget`](blitz_dom::Widget)) serves inside its content box with no element of their own,
//! read in process, validated and given their reserved ids.
//!
//! A canvas answers its declarations on demand ([`Widget::virtual_nodes`](blitz_dom::Widget::virtual_nodes)).
//! [`DioxusDocument::virtual_nodes`] reads each one in declaration order and takes it, with the id
//! `{owner}///{key}` ([`virtual_node_id`](crate::virtual_node_id)), or refuses it with one closed
//! reason. Nothing here marks the document, logs, or carries a node anywhere.

use crate::{DioxusDocument, NodeId, virtual_node_id};
pub use blitz_dom::{RefusedDeclaration, VirtualNodeRefusal, VirtualNodesUnread};
use blitz_dom::{ValidatedVirtualNodes, VirtualNodeDeclaration};

/// A declaration a canvas's read took: its reserved id and the declaration as the app wrote it.
#[derive(Debug, Clone, PartialEq)]
pub struct VirtualNode {
    /// The node's reserved id, `{owner}///{key}`, the owner the canvas element's stable id.
    pub id: String,
    /// The declaration as the widget answered it.
    pub declaration: VirtualNodeDeclaration,
}

/// What one canvas declares now: the nodes taken, in declaration order, and the declarations
/// refused.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct VirtualNodes {
    /// The declarations taken, each with its id.
    pub nodes: Vec<VirtualNode>,
    /// The declarations refused, in declaration order.
    pub refused: Vec<RefusedDeclaration>,
}

impl DioxusDocument {
    /// The virtual nodes the canvas `canvas` declares now, validated, each taken one with its
    /// reserved id `{owner}///{key}`, the owner the canvas's stable element id.
    ///
    /// A declaration is taken unless, in this order: its key is empty or holds `/`, an earlier
    /// declaration claimed its key (the first claimant keeps it, taken or not), its name is
    /// empty, or its region does not lie wholly inside the canvas's content box with a positive
    /// width and height. A refusal holds the declaration's index alone.
    ///
    /// Reads `NoCanvas` for a stale node, a non-element, an element holding no widget or one
    /// reading no stable id, and `NotLaidOut` before the canvas's first layout. Changes nothing.
    pub fn virtual_nodes(&self, canvas: NodeId) -> Result<VirtualNodes, VirtualNodesUnread> {
        let start = blitz_dom::is_virtual_sync_timing_active().then(std::time::Instant::now);
        let result = self.read_virtual_nodes(canvas);
        if let Some(start) = start {
            blitz_dom::record_virtual_sync_phase(start.elapsed(), None);
        }
        result
    }

    fn read_virtual_nodes(&self, canvas: NodeId) -> Result<VirtualNodes, VirtualNodesUnread> {
        let owner = self
            .element_id(canvas)
            .ok_or(VirtualNodesUnread::NoCanvas)?;
        let validated = self.inner.borrow().validate_canvas_virtual_nodes(canvas)?;
        Ok(attach_owner_ids(&owner, validated))
    }
}

fn attach_owner_ids(owner: &str, validated: ValidatedVirtualNodes) -> VirtualNodes {
    let nodes = validated
        .nodes
        .into_iter()
        .filter_map(|declaration| {
            let id = virtual_node_id(owner, &declaration.key)?;
            Some(VirtualNode { id, declaration })
        })
        .collect();
    VirtualNodes {
        nodes,
        refused: validated.refused,
    }
}

#[cfg(feature = "accessibility")]
impl DioxusDocument {
    /// The page bounds of `region`, a taken node's region in the content box of `canvas`,
    /// mapped through every transform on `canvas`'s containing-block chain (exact under
    /// translate and scale, axis-aligned bounding box under rotation). `None` where the
    /// canvas is absent or any mapped coordinate is non-finite.
    #[cfg(test)]
    pub(crate) fn page_bounds(
        &self,
        canvas: NodeId,
        region: &blitz_dom::BoundingRect,
    ) -> Option<blitz_dom::BoundingRect> {
        self.inner
            .borrow()
            .get_content_rect_client_bounding_rect(canvas, *region)
    }

    /// Appends the synthetic scroll thumb virtual node (`{select_id}///thumb`, `Role::ScrollBar`,
    /// fixed engine name `"Scroll thumb"`) as the last child of the open `<select>` when its list
    /// overflows (`view.thumb.is_some()`).
    pub(crate) fn append_select_list_thumb(
        &self,
        tree: &mut accesskit::TreeUpdate,
        places: &mut std::collections::HashMap<
            accesskit::NodeId,
            crate::dioxus_document::VirtualPlace,
        >,
    ) {
        let (select, thumb, disabled) = {
            let inner = self.inner.borrow();
            let Some(view) = inner.select_list_view() else {
                return;
            };
            let Some(thumb) = view.thumb else {
                return;
            };
            let disabled = inner
                .get_node(view.select)
                .and_then(|node| node.element_data())
                .is_some_and(|el| el.is_disabled());
            (view.select, thumb, disabled)
        };
        let Some(select_id) = self.element_id(select) else {
            return;
        };
        let Some(author_id) = virtual_node_id(&select_id, "thumb") else {
            return;
        };
        let Some(id) = blitz_dom::virtual_node_tree_id(select, 0) else {
            return;
        };
        let parent_tree_id = accesskit::NodeId(select.as_u64());
        let Some((_, parent)) = tree
            .nodes
            .iter_mut()
            .find(|(tid, _)| *tid == parent_tree_id)
        else {
            return;
        };
        let mut node = accesskit::Node::new(accesskit::Role::ScrollBar);
        node.set_label("Scroll thumb");
        node.set_author_id(author_id);
        if let Some(rect) = blitz_dom::finite_accesskit_rect(thumb) {
            node.set_bounds(rect);
        }
        if disabled {
            node.set_disabled();
        }
        parent.push_child(id);
        tree.nodes.push((id, node));
        places.insert(id, crate::dioxus_document::VirtualPlace { bounds: thumb });
    }
}

/// Reads each declaration in order against a content box of `width` × `height` and takes it
/// with its id under `owner`, or refuses it.
#[cfg(test)]
pub(crate) fn validate(
    owner: &str,
    width: f64,
    height: f64,
    declarations: &[VirtualNodeDeclaration],
) -> VirtualNodes {
    attach_owner_ids(
        owner,
        blitz_dom::validate_virtual_declarations(width, height, declarations),
    )
}

#[cfg(test)]
mod tests {
    use super::{
        RefusedDeclaration, VirtualNodeRefusal, VirtualNodes, VirtualNodesUnread, validate,
    };
    use crate::{CustomWidgetAttr, DioxusDocument};
    use blitz_dom::{BoundingRect, Document, DocumentConfig, VirtualNodeDeclaration, Widget};
    use dioxus::prelude::*;
    use dioxus_core::ScopeId;

    /// A declaration of `key` named `name` at `(x, y)`, `width` × `height`.
    fn declared(
        key: &str,
        name: &str,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    ) -> VirtualNodeDeclaration {
        VirtualNodeDeclaration {
            key: key.to_string(),
            role: Default::default(),
            name: name.to_string(),
            region: BoundingRect {
                x,
                y,
                width,
                height,
            },
            disabled: false,
            selected: None,
        }
    }

    /// A valid declaration of `key`.
    fn valid(key: &str) -> VirtualNodeDeclaration {
        declared(key, "named", 10.0, 10.0, 20.0, 20.0)
    }

    /// Validated against a 100 × 60 content box under the owner `canvas`.
    fn read(declarations: &[VirtualNodeDeclaration]) -> VirtualNodes {
        validate("canvas", 100.0, 60.0, declarations)
    }

    fn refused(index: usize, refusal: VirtualNodeRefusal) -> RefusedDeclaration {
        RefusedDeclaration { index, refusal }
    }

    #[test]
    fn an_empty_key_is_refused() {
        let declarations = [valid("")];
        assert!(declarations[0].key.is_empty());
        let read = read(&declarations);
        assert!(read.nodes.is_empty(), "no node is taken");
        assert_eq!(read.refused, [refused(0, VirtualNodeRefusal::EmptyKey)]);
    }

    #[test]
    fn a_key_holding_a_slash_is_refused() {
        let declarations = [valid("a/b"), valid("/")];
        assert!(declarations.iter().all(|d| d.key.contains('/')));
        let read = read(&declarations);
        assert!(read.nodes.is_empty(), "no node is taken");
        assert_eq!(
            read.refused,
            [
                refused(0, VirtualNodeRefusal::KeyHoldsSlash),
                refused(1, VirtualNodeRefusal::KeyHoldsSlash),
            ]
        );
    }

    #[test]
    fn a_later_duplicate_key_is_refused_and_the_first_kept() {
        let declarations = [
            valid("k"),
            valid("k"),
            valid("k"),
            declared("j", "", 10.0, 10.0, 20.0, 20.0),
            valid("j"),
        ];
        assert!(declarations[3].name.is_empty());
        let read = read(&declarations);
        assert_eq!(read.nodes.len(), 1, "one node is taken");
        assert_eq!(read.nodes[0].id, "canvas///k");
        assert_eq!(read.nodes[0].declaration, declarations[0]);
        assert_eq!(
            read.refused,
            [
                refused(1, VirtualNodeRefusal::DuplicateKey),
                refused(2, VirtualNodeRefusal::DuplicateKey),
                refused(3, VirtualNodeRefusal::EmptyName),
                refused(4, VirtualNodeRefusal::DuplicateKey),
            ]
        );
    }

    #[test]
    fn an_empty_name_is_refused() {
        let declarations = [declared("k", "", 10.0, 10.0, 20.0, 20.0)];
        assert!(declarations[0].name.is_empty());
        let read = read(&declarations);
        assert!(read.nodes.is_empty(), "no node is taken");
        assert_eq!(read.refused, [refused(0, VirtualNodeRefusal::EmptyName)]);
    }

    #[test]
    fn a_region_outside_the_content_box_is_refused() {
        let rows = [
            (80.0, 10.0, 21.0, 20.0),
            (10.0, 50.0, 20.0, 11.0),
            (-1.0, 10.0, 20.0, 20.0),
            (10.0, -1.0, 20.0, 20.0),
            (10.0, 10.0, 0.0, 20.0),
            (10.0, 10.0, 20.0, 0.0),
            (f64::NAN, 10.0, 20.0, 20.0),
            (10.0, 10.0, f64::INFINITY, 20.0),
        ];
        assert_eq!(rows.len(), 8);
        for (row, &(x, y, width, height)) in rows.iter().enumerate() {
            let read = read(&[declared("k", "named", x, y, width, height)]);
            assert!(read.nodes.is_empty(), "row {row}: no node is taken");
            assert!(
                read.refused == [refused(0, VirtualNodeRefusal::RegionOutside)],
                "row {row}: refused as outside"
            );
        }
    }

    #[test]
    fn a_region_touching_the_content_edges_is_taken() {
        let declarations = [declared("k", "named", 0.0, 0.0, 100.0, 60.0)];
        let read = read(&declarations);
        assert!(read.refused.is_empty(), "nothing is refused");
        assert_eq!(read.nodes.len(), 1);
        assert_eq!(read.nodes[0].declaration, declarations[0]);
    }

    #[test]
    fn a_taken_node_reads_its_owner_key_id() {
        let read = read(&[valid("a")]);
        assert!(read.refused.is_empty(), "nothing is refused");
        assert_eq!(read.nodes.len(), 1);
        assert_eq!(read.nodes[0].id, "canvas///a");
    }

    /// A widget declaring one valid node.
    struct Declaring;

    impl Widget for Declaring {
        fn virtual_nodes(&self) -> Vec<VirtualNodeDeclaration> {
            vec![valid("a")]
        }
    }

    static SHOW: GlobalSignal<bool> = Signal::global(|| true);

    fn canvas_app() -> Element {
        let attr = use_hook(|| CustomWidgetAttr::new(Declaring));
        rsx! {
            div { id: "plain" }
            if SHOW() {
                object { id: "canvas", "data": attr }
            }
        }
    }

    fn build() -> DioxusDocument {
        let mut doc = DioxusDocument::new(VirtualDom::new(canvas_app), DocumentConfig::default());
        doc.initial_build();
        doc
    }

    fn node(doc: &DioxusDocument, id: &str) -> blitz_dom::NodeId {
        doc.inner
            .borrow()
            .get_element_by_id(id)
            .expect("the fixture's element is in the document")
    }

    #[test]
    fn an_unlaid_canvas_reads_not_laid_out() {
        let doc = build();
        let canvas = node(&doc, "canvas");
        {
            let inner = doc.inner.borrow();
            let element = inner.get_node(canvas).and_then(|n| n.element_data());
            assert!(
                element.and_then(|e| e.custom_widget_data()).is_some(),
                "the canvas holds its widget"
            );
        }
        assert_eq!(
            doc.virtual_nodes(canvas),
            Err(VirtualNodesUnread::NotLaidOut)
        );
    }

    #[test]
    fn a_non_canvas_or_stale_node_reads_no_canvas() {
        let mut doc = build();
        let plain = node(&doc, "plain");
        let canvas = node(&doc, "canvas");
        assert_eq!(doc.virtual_nodes(plain), Err(VirtualNodesUnread::NoCanvas));

        doc.vdom.in_runtime(|| *SHOW.write() = false);
        doc.vdom.mark_dirty(ScopeId::APP);
        doc.poll(None);
        assert!(
            doc.inner.borrow().get_node(canvas).is_none(),
            "the canvas is dropped"
        );
        assert_eq!(doc.virtual_nodes(canvas), Err(VirtualNodesUnread::NoCanvas));
    }

    #[cfg(feature = "accessibility")]
    #[test]
    fn page_bounds_maps_canvas_regions_through_transforms() {
        use blitz_traits::shell::{ColorScheme, Viewport};

        #[derive(Props, Clone, PartialEq)]
        struct TransformProps {
            wrapper_style: String,
        }

        fn transformed_canvas(props: TransformProps) -> Element {
            let attr = use_hook(|| CustomWidgetAttr::new(Declaring));
            rsx! {
                div {
                    style: "{props.wrapper_style}",
                    object {
                        id: "canvas",
                        style: "position: absolute; left: 10px; top: 20px; box-sizing: content-box; \
                                width: 100px; height: 60px; padding: 5px; border: 0;",
                        "data": attr,
                    }
                }
            }
        }

        let build_with = |wrapper_style: &str| {
            let style = wrapper_style.to_string();
            let mut doc = DioxusDocument::new(
                VirtualDom::new_with_props(
                    transformed_canvas,
                    TransformProps {
                        wrapper_style: style,
                    },
                ),
                DocumentConfig {
                    viewport: Some(Viewport::new(800, 600, 1.0, ColorScheme::Light)),
                    ..Default::default()
                },
            );
            doc.initial_build();
            doc.inner.borrow_mut().resolve_at_frame_time();
            doc
        };

        let region = BoundingRect {
            x: 10.0,
            y: 10.0,
            width: 20.0,
            height: 20.0,
        };
        let assert_close = |actual: f64, expected: f64, label: &str| {
            assert!(
                (actual - expected).abs() < 1e-3,
                "{label}: expected {expected}, got {actual}"
            );
        };

        // In wrapper frame: canvas border-box at (10, 20), padding (5, 5), region at (10, 10)
        // => wrapper-local region is x in [25, 45], y in [35, 55].
        let translated = build_with(
            "position: absolute; left: 0; top: 0; width: 300px; height: 200px; \
             transform-origin: 0 0; transform: translate(30px, 15px);",
        );
        let rect = translated
            .page_bounds(node(&translated, "canvas"), &region)
            .expect("translated page_bounds resolves");
        assert_close(rect.x, 55.0, "translate x");
        assert_close(rect.y, 50.0, "translate y");
        assert_close(rect.width, 20.0, "translate width");
        assert_close(rect.height, 20.0, "translate height");

        let scaled = build_with(
            "position: absolute; left: 0; top: 0; width: 300px; height: 200px; \
             transform-origin: 0 0; transform: scale(2);",
        );
        let rect = scaled
            .page_bounds(node(&scaled, "canvas"), &region)
            .expect("scaled page_bounds resolves");
        assert_close(rect.x, 50.0, "scale x");
        assert_close(rect.y, 70.0, "scale y");
        assert_close(rect.width, 40.0, "scale width");
        assert_close(rect.height, 40.0, "scale height");

        let rotated = build_with(
            "position: absolute; left: 200px; top: 100px; width: 300px; height: 200px; \
             transform-origin: 0 0; transform: rotate(90deg);",
        );
        // 90deg CW around (0, 0) + (200, 100): (x, y) -> (200 - y, 100 + x)
        // x in [25, 45], y in [35, 55] -> page x in [145, 165], y in [125, 145]
        let rect = rotated
            .page_bounds(node(&rotated, "canvas"), &region)
            .expect("rotated page_bounds resolves");
        assert_close(rect.x, 145.0, "rotate x");
        assert_close(rect.y, 125.0, "rotate y");
        assert_close(rect.width, 20.0, "rotate width");
        assert_close(rect.height, 20.0, "rotate height");

        let singular = build_with(
            "position: absolute; left: 100px; top: 100px; width: 300px; height: 200px; \
             transform-origin: 0 0; transform: scale(0);",
        );
        let rect = singular
            .page_bounds(node(&singular, "canvas"), &region)
            .expect("scale(0) page_bounds produces finite zero-size rect");
        assert!(rect.x.is_finite() && rect.y.is_finite());
        assert_close(rect.width, 0.0, "scale(0) width");
        assert_close(rect.height, 0.0, "scale(0) height");
    }

    #[cfg(feature = "accessibility")]
    #[test]
    fn accessibility_tree_with_virtual_merges_once_without_duplication() {
        use blitz_traits::shell::{ColorScheme, Viewport};
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};

        struct CountingWidget(Arc<AtomicUsize>);

        impl Widget for CountingWidget {
            fn virtual_nodes(&self) -> Vec<VirtualNodeDeclaration> {
                self.0.fetch_add(1, Ordering::SeqCst);
                vec![
                    VirtualNodeDeclaration {
                        key: "first".to_string(),
                        role: accesskit::Role::Button,
                        name: "First".to_string(),
                        region: BoundingRect {
                            x: 10.0,
                            y: 12.0,
                            width: 30.0,
                            height: 20.0,
                        },
                        disabled: false,
                        selected: Some(true),
                    },
                    VirtualNodeDeclaration {
                        key: "second".to_string(),
                        role: accesskit::Role::CheckBox,
                        name: "Second".to_string(),
                        region: BoundingRect {
                            x: 50.0,
                            y: 12.0,
                            width: 24.0,
                            height: 18.0,
                        },
                        disabled: true,
                        selected: None,
                    },
                ]
            }
        }

        fn app() -> Element {
            let calls = consume_context::<Arc<AtomicUsize>>();
            let attr = use_hook(|| CustomWidgetAttr::new(CountingWidget(Arc::clone(&calls))));
            rsx! {
                div { id: "wrap", style: "position: relative;",
                    p { id: "copy", "Caption" }
                    object {
                        id: "canvas",
                        style: "position: absolute; left: 15px; top: 25px; width: 120px; height: 80px;",
                        "data": attr,
                    }
                }
            }
        }

        let calls = Arc::new(AtomicUsize::new(0));
        let mut doc = DioxusDocument::new(
            VirtualDom::new(app).with_root_context(Arc::clone(&calls)),
            DocumentConfig {
                viewport: Some(Viewport::new(400, 300, 1.0, ColorScheme::Light)),
                ..Default::default()
            },
        );
        doc.initial_build();
        doc.inner.borrow_mut().resolve_at_frame_time();

        let (tree, places) = doc.accessibility_tree_with_virtual();
        assert_eq!(
            calls.load(Ordering::SeqCst),
            1,
            "Widget::virtual_nodes is called once per accessibility_tree_with_virtual"
        );
        let (_, canvas_ak) = tree
            .nodes
            .iter()
            .find(|(_, n)| n.author_id() == Some("canvas"))
            .expect("canvas in tree");
        assert_eq!(
            canvas_ak.children().len(),
            2,
            "virtual children are not duplicated"
        );
        assert_eq!(places.len(), 2);
        for child_id in canvas_ak.children() {
            let (_, child) = tree
                .nodes
                .iter()
                .find(|(id, _)| id == child_id)
                .expect("virtual child in tree");
            let bounds = child
                .bounds()
                .expect("virtual child carries AccessKit bounds");
            let place = places.get(child_id).expect("virtual place recorded");
            assert!((bounds.x0 - place.bounds.x).abs() < 1e-3);
            assert!((bounds.y0 - place.bounds.y).abs() < 1e-3);
            assert!((bounds.width() - place.bounds.width).abs() < 1e-3);
            assert!((bounds.height() - place.bounds.height).abs() < 1e-3);
        }
        assert!(
            tree.nodes.iter().all(|(_, n)| {
                !matches!(
                    n.role(),
                    accesskit::Role::TextRun | accesskit::Role::Window | accesskit::Role::Document
                ) || n.author_id().is_none()
            }),
            "TextRun, Window, and Document never carry author_id"
        );

        let _ = doc.snapshot();
        assert_eq!(
            calls.load(Ordering::SeqCst),
            2,
            "snapshot invokes Widget::virtual_nodes once"
        );
    }

    #[cfg(feature = "accessibility")]
    #[test]
    fn append_select_list_thumb_sets_finite_accesskit_bounds() {
        use blitz_traits::events::{BlitzKeyEvent, KeyState, UiEvent, UiEventData};
        use blitz_traits::shell::{ColorScheme, Viewport};

        fn app() -> Element {
            rsx! {
                select { id: "many", style: "width: 140px; height: 28px;",
                    for i in 0..24 {
                        option { value: "{i}", "Item {i}" }
                    }
                }
            }
        }

        let mut doc = DioxusDocument::new(
            VirtualDom::new(app),
            DocumentConfig {
                viewport: Some(Viewport::new(400, 300, 1.0, ColorScheme::Light)),
                ..Default::default()
            },
        );
        doc.initial_build();
        doc.inner.borrow_mut().resolve_at_frame_time();

        let select = node(&doc, "many");
        doc.inner.borrow_mut().set_focus_to(select);
        doc.handle_ui_event(UiEvent::untimed(UiEventData::KeyDown(BlitzKeyEvent {
            key: ::keyboard_types::Key::Named(::keyboard_types::NamedKey::Enter),
            code: ::keyboard_types::Code::Enter,
            modifiers: ::keyboard_types::Modifiers::empty(),
            location: ::keyboard_types::Location::Standard,
            is_auto_repeating: false,
            is_composing: false,
            state: KeyState::Pressed,
            text: None,
        })));
        doc.inner.borrow_mut().resolve_at_frame_time();

        let expected_thumb = doc
            .inner
            .borrow()
            .select_list_view()
            .and_then(|view| view.thumb)
            .expect("overflowing open select exposes thumb geometry");

        let (tree, places) = doc.accessibility_tree_with_virtual();
        let (thumb_id, thumb_node) = tree
            .nodes
            .iter()
            .find(|(_, n)| n.author_id() == Some("many///thumb"))
            .expect("open select thumb is appended to tree");
        let rect = thumb_node
            .bounds()
            .expect("select list thumb carries AccessKit bounds");
        assert!(
            rect.x0.is_finite()
                && rect.y0.is_finite()
                && rect.x1.is_finite()
                && rect.y1.is_finite()
        );
        assert!((rect.x0 - expected_thumb.x).abs() < 1e-3);
        assert!((rect.y0 - expected_thumb.y).abs() < 1e-3);
        assert!((rect.width() - expected_thumb.width).abs() < 1e-3);
        assert!((rect.height() - expected_thumb.height).abs() < 1e-3);
        assert_eq!(places[thumb_id].bounds, expected_thumb);
        assert_eq!(doc.virtual_node_count(), 1);

        let ((_, active_places), stats) =
            crate::capture_virtual_sync_stats(|| doc.accessibility_tree_with_virtual());
        assert_eq!(active_places.len(), 1);
        assert!(stats.synced);
        assert_eq!(stats.merged_nodes, 1);
    }

    #[cfg(feature = "accessibility")]
    #[test]
    fn virtual_sync_capture_tracks_full_tree_and_preserves_count_across_virtual_nodes_calls() {
        use blitz_traits::shell::{ColorScheme, Viewport};

        fn app() -> Element {
            let attr = use_hook(|| CustomWidgetAttr::new(Declaring));
            rsx! {
                div { id: "wrap", style: "position: relative;",
                    object {
                        id: "canvas",
                        style: "position: absolute; left: 0; top: 0; width: 100px; height: 60px;",
                        "data": attr,
                    }
                }
            }
        }

        let mut doc = DioxusDocument::new(
            VirtualDom::new(app),
            DocumentConfig {
                viewport: Some(Viewport::new(400, 300, 1.0, ColorScheme::Light)),
                ..Default::default()
            },
        );
        doc.initial_build();
        doc.inner.borrow_mut().resolve_at_frame_time();
        let canvas = node(&doc, "canvas");

        // Inactive reads leave timing off and report exact virtual_node_count().
        assert!(!blitz_dom::is_virtual_sync_timing_active());
        assert_eq!(doc.virtual_node_count(), 1);
        assert_eq!(
            doc.virtual_nodes(canvas).expect("canvas reads").nodes.len(),
            1
        );
        assert!(!blitz_dom::is_virtual_sync_timing_active());

        // Active capture records both accessibility_tree_with_virtual and virtual_nodes without
        // clobbering merged_nodes.
        let ((snap_nodes, canvas_nodes), stats) = crate::capture_virtual_sync_stats(|| {
            let (_, places) = doc.accessibility_tree_with_virtual();
            let read = doc.virtual_nodes(canvas).expect("canvas reads");
            (places.len(), read.nodes.len())
        });
        assert_eq!(snap_nodes, 1);
        assert_eq!(canvas_nodes, 1);
        assert!(stats.synced);
        assert_eq!(stats.merged_nodes, 1);
    }
}
