//! Integration tests for ergonomic engine APIs:
//! - Re-exported keyboard and pointer event types via `blitz_traits` and `blitz_traits::events`
//! - Non-panicking `Node::try_final_layout()` across mixed DOM nodes during `BaseDocument::visit`
//! - Zero-allocation `ElementData::attr_str(&str)` exact local-name lookup

use std::sync::Arc;

use blitz_dom::{DocumentConfig, NodeData, local_name, qual_name};
use blitz_html::{HtmlDocument, HtmlProvider};
use blitz_traits::events::{
    BlitzKeyEvent, BlitzPointerEvent, Code as EventCode, Key as EventKey, KeyState,
    Location as EventLocation, Modifiers as EventModifiers, MouseEventButton, MouseEventButtons,
    NamedKey as EventNamedKey, PointerCoords, PointerDetails, PointerId as EventPointerId,
    PointerKind,
};
use blitz_traits::shell::{ColorScheme, Viewport};
use blitz_traits::{BlitzPointerId, Code, Key, Location, Modifiers, NamedKey, PointerId};

#[test]
fn blitz_traits_reexports_keyboard_and_pointer_event_types() {
    // Verify crate-root and events-module re-exports are identical types.
    let key_event = BlitzKeyEvent {
        key: Key::Named(NamedKey::Enter),
        code: Code::Enter,
        modifiers: Modifiers::CONTROL | Modifiers::SHIFT,
        location: Location::Standard,
        is_auto_repeating: false,
        is_composing: false,
        state: KeyState::Pressed,
        text: None,
    };

    assert_eq!(key_event.key, EventKey::Named(EventNamedKey::Enter));
    assert_eq!(key_event.code, EventCode::Enter);
    assert_eq!(
        key_event.modifiers,
        EventModifiers::CONTROL | EventModifiers::SHIFT
    );
    assert_eq!(key_event.location, EventLocation::Standard);
    assert!(key_event.generates_keypress());

    let char_event = BlitzKeyEvent {
        key: Key::Character("k".into()),
        code: Code::KeyK,
        modifiers: Modifiers::empty(),
        location: Location::Standard,
        is_auto_repeating: false,
        is_composing: false,
        state: KeyState::Pressed,
        text: Some("k".into()),
    };
    assert!(matches!(char_event.key, Key::Character(ref s) if s == "k"));

    // Verify PointerId alias constructors and equivalence with BlitzPointerId.
    let mouse: PointerId = PointerId::mouse();
    let pen: PointerId = EventPointerId::pen();
    let finger: PointerId = PointerId::finger(0);

    assert_eq!(mouse, BlitzPointerId::MOUSE);
    assert_eq!(pen, BlitzPointerId::PEN);
    assert_eq!(finger, BlitzPointerId::finger(0));
    assert_eq!(mouse.kind(), PointerKind::Mouse);
    assert_eq!(pen.kind(), PointerKind::Pen);
    assert_eq!(finger.kind(), PointerKind::Finger);
    assert_eq!(finger.finger_index(), Some(0));

    let pointer_event = BlitzPointerEvent {
        id: finger,
        is_primary: true,
        coords: PointerCoords {
            page_x: 10.0,
            page_y: 20.0,
            screen_x: 10.0,
            screen_y: 20.0,
            client_x: 10.0,
            client_y: 20.0,
        },
        button: MouseEventButton::Main,
        buttons: MouseEventButtons::Primary,
        mods: Modifiers::ALT,
        details: PointerDetails::default(),
        element: Default::default(),
        active_pointers: Default::default(),
    };
    assert!(pointer_event.is_finger());
    assert!(!pointer_event.is_mouse());
    assert!(!pointer_event.is_pen());
    assert_eq!(pointer_event.id, PointerId::finger(0));
    assert_eq!(pointer_event.mods, Modifiers::ALT);
}

#[test]
fn try_final_layout_handles_mixed_nodes_during_document_visit_without_panicking() {
    let html = r#"<html><body style="margin: 0">
        <!-- header comment -->
        <div id="visible" style="width: 160px; height: 48px">hello text</div>
        <div id="hidden" style="display: none">
            <span id="hidden-child">invisible</span>
        </div>
    </body></html>"#;

    for incremental in [false, true] {
        let mut doc = HtmlDocument::from_html(
            html,
            DocumentConfig {
                viewport: Some(Viewport::new(400, 300, 1.0, ColorScheme::Light)),
                html_parser_provider: Some(Arc::new(HtmlProvider) as _),
                incremental: Some(incremental),
                ..Default::default()
            },
        );
        let detached_id = doc.mutate().create_element(qual_name!("div", html), vec![]);

        // Before layout, every visited node returns None from try_final_layout().
        let mut pre_layout_visited = 0usize;
        doc.visit(|_id, node| {
            pre_layout_visited += 1;
            assert!(
                node.try_final_layout().is_none(),
                "incremental={incremental}: pre-layout node should have no final layout"
            );
        });
        assert!(pre_layout_visited > 0);
        assert!(
            doc.get_node(detached_id)
                .unwrap()
                .try_final_layout()
                .is_none()
        );

        doc.resolve_at_time_origin();
        // Even if DocumentData allocates layout_data, try_final_layout must return None for Document.
        let root_id = doc.root_node().id;
        let _ = doc.get_node_mut(root_id).unwrap().layout_data_mut();

        let mut doc_nodes = 0usize;
        let mut text_nodes = 0usize;
        let mut comment_nodes = 0usize;
        let mut laid_out_elements = 0usize;
        let mut unlaid_out_elements = 0usize;

        doc.visit(|_id, node| match &node.data {
            NodeData::Document(_) => {
                doc_nodes += 1;
                assert!(
                    node.try_layout_data().is_some(),
                    "incremental={incremental}: document node has allocated layout_data"
                );
                assert!(
                    node.try_final_layout().is_none(),
                    "incremental={incremental}: Document must return None from try_final_layout"
                );
            }
            NodeData::Text(_) => {
                text_nodes += 1;
                assert!(node.try_final_layout().is_none());
            }
            NodeData::Comment { .. } => {
                comment_nodes += 1;
                assert!(node.try_final_layout().is_none());
            }
            NodeData::Element(el) | NodeData::AnonymousBlock(el) => {
                if let Some(layout) = node.try_final_layout() {
                    laid_out_elements += 1;
                    assert_eq!(layout, node.final_layout());
                } else {
                    unlaid_out_elements += 1;
                    assert!(
                        el.layout_data.is_none(),
                        "None only when layout_data was never allocated"
                    );
                }
            }
        });

        assert_eq!(doc_nodes, 1, "incremental={incremental}");
        assert!(text_nodes >= 1, "incremental={incremental}");
        assert!(comment_nodes >= 1, "incremental={incremental}");
        assert!(laid_out_elements >= 1, "incremental={incremental}");
        assert!(
            unlaid_out_elements >= 1,
            "incremental={incremental}: display:none child remains unlaid out"
        );

        let visible_id = doc.query_selector("#visible").unwrap().unwrap();
        let visible_node = doc.get_node(visible_id).unwrap();
        let visible_layout = visible_node
            .try_final_layout()
            .expect("visible element has final layout");
        assert_eq!(visible_layout, visible_node.final_layout());
        assert_eq!(visible_layout.size.width, 160.0);
        assert_eq!(visible_layout.size.height, 48.0);

        let hidden_child_id = doc.query_selector("#hidden-child").unwrap().unwrap();
        assert!(
            doc.get_node(hidden_child_id)
                .unwrap()
                .try_final_layout()
                .is_none(),
            "incremental={incremental}: descendant of display:none has no layout"
        );
        assert!(
            doc.get_node(detached_id)
                .unwrap()
                .try_final_layout()
                .is_none(),
            "incremental={incremental}: detached element has no layout"
        );
    }
}

#[test]
fn element_data_attr_str_matches_exact_local_names_and_attr_parity() {
    let html = r#"<html><body>
        <button
            id="save-btn"
            class="primary action"
            data-action="save-draft"
            data-empty=""
            aria-label="Save Draft"
            disabled
        >Save</button>
    </body></html>"#;

    let doc = HtmlDocument::from_html(
        html,
        DocumentConfig {
            viewport: Some(Viewport::new(400, 300, 1.0, ColorScheme::Light)),
            html_parser_provider: Some(Arc::new(HtmlProvider) as _),
            ..Default::default()
        },
    );

    let btn_id = doc.query_selector("#save-btn").unwrap().unwrap();
    let el = doc.get_node(btn_id).unwrap().element_data().unwrap();

    assert_eq!(el.attr_str("id"), Some("save-btn"));
    assert_eq!(el.attr_str("class"), Some("primary action"));
    assert_eq!(el.attr_str("data-action"), Some("save-draft"));
    assert_eq!(el.attr_str("data-empty"), Some(""));
    assert_eq!(el.attr_str("aria-label"), Some("Save Draft"));
    assert_eq!(el.attr_str("disabled"), Some(""));

    // Absent and case-mismatched names return None.
    assert_eq!(el.attr_str("title"), None);
    assert_eq!(el.attr_str("ID"), None);
    assert_eq!(el.attr_str("DATA-ACTION"), None);
    assert_eq!(el.attr_str("ARIA-LABEL"), None);

    // Exact parity with ElementData::attr(local_name!(...)).
    assert_eq!(el.attr_str("id"), el.attr(local_name!("id")));
    assert_eq!(el.attr_str("class"), el.attr(local_name!("class")));
    assert_eq!(el.attr_str("disabled"), el.attr(local_name!("disabled")));
    assert_eq!(el.attr_str("title"), el.attr(local_name!("title")));
}
