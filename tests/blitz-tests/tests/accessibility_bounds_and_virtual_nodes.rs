//! Accessibility tree element bounding rectangles and single-path custom-widget virtual-node
//! merging across full and incremental layout modes.
//!
//! Verifies that:
//! - Visible laid-out DOM elements in [`BaseDocument::build_accessibility_tree`] and
//!   [`DioxusDocument::accessibility_tree`] carry finite logical-viewport [`accesskit::Rect`]
//!   bounds matching [`BaseDocument::get_client_bounding_rect`] under normal flow, viewport and
//!   nested container scroll offsets, `position: fixed`, CSS transforms (`translate`, `scale`,
//!   `rotate`, nested parent transforms), non-atomic inline spans (plain and transformed), and
//!   `hidpi_scale` / `zoom` scaling without double scaling.
//! - Boxless and special nodes are handled deterministically without panicking: `Window`,
//!   `Document`, and `TextRun` omit element bounds; `display: contents`, empty non-atomic inline
//!   elements, and pre-layout elements omit bounds; closed drop-down `<select>` options/groups
//!   use the parent `<select>` rect; open drop-down `<select>` options/groups use
//!   `select_list_bounds` overlay rects and overflowing scroll thumbs carry finite thumb bounds;
//!   list-box `<select>` options carry their own client rects; adversarial non-finite/singular
//!   CSS transforms emit strictly finite rects only.
//! - Custom-widget `VirtualNodeDeclaration`s (canvas [`Widget`] and [`WgpuViewportWidget`]) are
//!   merged directly inside [`BaseDocument::build_accessibility_tree`] through a single
//!   non-duplicating merge path (invoking `Widget::virtual_nodes` once per built canvas across
//!   `accessibility_tree()` and `snapshot()`), enforcing all 5 validation rules, excluding
//!   hidden/collapsed/`inert` canvases, keeping zero `author_id` on plain `BaseDocument` and
//!   `{owner}///{key}` on `DioxusDocument`, and never assigning `TreeUpdate::focus` to a virtual
//!   node.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use accesskit::{Node as AkNode, NodeId as AkNodeId, Rect as AkRect, Role, TreeUpdate};
use blitz_dom::{
    BaseDocument, BoundingRect, Document, DocumentConfig, NodeId, Point, RefusedDeclaration,
    VirtualNodeDeclaration, VirtualNodeRefusal, Widget,
};
use blitz_html::{HtmlDocument, HtmlProvider};
use blitz_test_harness::{
    Raster, ViewportInteractionCallbacks, WgpuViewportOptions, WgpuViewportWidget,
};
use blitz_traits::events::{BlitzKeyEvent, KeyState, UiEvent, UiEventData};
use blitz_traits::shell::{ColorScheme, Viewport};
use dioxus::prelude::*;
use dioxus_native_dom::{CustomWidgetAttr, DioxusDocument};

const TOLERANCE: f64 = 1.0 / 32.0;

fn mode(incremental: bool) -> String {
    format!("incremental={incremental}")
}

fn html_doc(html: &str, viewport: Viewport, incremental: bool) -> HtmlDocument {
    let mut doc = HtmlDocument::from_html(
        html,
        DocumentConfig {
            viewport: Some(viewport),
            html_parser_provider: Some(Arc::new(HtmlProvider) as _),
            incremental: Some(incremental),
            ..Default::default()
        },
    );
    doc.resolve_at_time_origin();
    doc
}

fn html_doc_unresolved(html: &str, viewport: Viewport, incremental: bool) -> HtmlDocument {
    HtmlDocument::from_html(
        html,
        DocumentConfig {
            viewport: Some(viewport),
            html_parser_provider: Some(Arc::new(HtmlProvider) as _),
            incremental: Some(incremental),
            ..Default::default()
        },
    )
}

#[track_caller]
fn find_dom_ak_node<'a>(tree: &'a TreeUpdate, dom_id: NodeId, at: &str) -> &'a AkNode {
    tree.nodes
        .iter()
        .find(|(id, _)| *id == AkNodeId(dom_id.as_u64()))
        .map(|(_, node)| node)
        .unwrap_or_else(|| panic!("{at}: DOM node {dom_id:?} missing from accessibility tree"))
}

#[track_caller]
fn assert_rect_finite(rect: AkRect, at: &str) {
    assert!(
        rect.x0.is_finite()
            && rect.y0.is_finite()
            && rect.x1.is_finite()
            && rect.y1.is_finite()
            && rect.x1 >= rect.x0
            && rect.y1 >= rect.y0,
        "{at}: AccessKit rect must be finite and non-negative, got {rect:?}"
    );
}

#[track_caller]
fn assert_rect_matches_bounding(actual: AkRect, expected: BoundingRect, at: &str) {
    assert_rect_finite(actual, at);
    assert!(
        (actual.x0 - expected.x).abs() <= TOLERANCE
            && (actual.y0 - expected.y).abs() <= TOLERANCE
            && (actual.width() - expected.width).abs() <= TOLERANCE
            && (actual.height() - expected.height).abs() <= TOLERANCE,
        "{at}: expected {expected:?}, got {actual:?}"
    );
}

#[track_caller]
fn assert_dom_bounds_match_client_rect(
    doc: &BaseDocument,
    tree: &TreeUpdate,
    element_id: &str,
    at: &str,
) -> AkRect {
    let dom_id = doc
        .get_element_by_id(element_id)
        .unwrap_or_else(|| panic!("{at}: #{element_id} missing from DOM"));
    let expected = doc
        .get_client_bounding_rect(dom_id)
        .unwrap_or_else(|| panic!("{at}: #{element_id} missing get_client_bounding_rect"));
    let ak_node = find_dom_ak_node(tree, dom_id, at);
    let actual = ak_node
        .bounds()
        .unwrap_or_else(|| panic!("{at}: #{element_id} missing AccessKit bounds"));
    assert_rect_matches_bounding(actual, expected, &format!("{at} (#{element_id})"));
    actual
}

fn send_enter(doc: &mut dyn Document) {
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
}

#[test]
fn visible_dom_bounds_match_client_rect_across_flow_scroll_and_fixed() {
    let html = r#"<!doctype html><html><head><style>
        html, body { margin: 0; padding: 0; }
        body { width: 1200px; height: 2000px; }
        #flow { position: absolute; left: 40px; top: 120px; width: 150px; height: 60px; }
        #fixed { position: fixed; left: 25px; top: 30px; width: 90px; height: 40px; }
        #scroller {
            position: absolute; left: 100px; top: 240px;
            width: 220px; height: 120px; overflow: auto;
        }
        #scroller-spacer { width: 600px; height: 500px; position: relative; }
        #nested-child { position: absolute; left: 50px; top: 70px; width: 80px; height: 30px; }
    </style></head><body>
        <div id="flow">Flow</div>
        <button id="fixed">Fixed</button>
        <div id="scroller">
            <div id="scroller-spacer">
                <div id="nested-child">Nested</div>
            </div>
        </div>
    </body></html>"#;

    for incremental in [false, true] {
        let at = mode(incremental);
        let mut doc = html_doc(
            html,
            Viewport::new(800, 600, 1.0, ColorScheme::Light),
            incremental,
        );

        // Before scrolling
        let tree = doc.build_accessibility_tree();
        let flow0 = assert_dom_bounds_match_client_rect(&doc, &tree, "flow", &at);
        let fixed0 = assert_dom_bounds_match_client_rect(&doc, &tree, "fixed", &at);
        let scroller0 = assert_dom_bounds_match_client_rect(&doc, &tree, "scroller", &at);
        let child0 = assert_dom_bounds_match_client_rect(&doc, &tree, "nested-child", &at);
        assert!((flow0.x0 - 40.0).abs() <= TOLERANCE && (flow0.y0 - 120.0).abs() <= TOLERANCE);
        assert!((fixed0.x0 - 25.0).abs() <= TOLERANCE && (fixed0.y0 - 30.0).abs() <= TOLERANCE);
        assert!(
            (scroller0.x0 - 100.0).abs() <= TOLERANCE && (scroller0.y0 - 240.0).abs() <= TOLERANCE
        );
        assert!((child0.x0 - 150.0).abs() <= TOLERANCE && (child0.y0 - 310.0).abs() <= TOLERANCE);

        // Scroll both the viewport and the nested scroll container (scroll_*_by takes content delta).
        doc.scroll_viewport_by(-15.0, -50.0);
        let scroller_id = doc.get_element_by_id("scroller").expect("scroller exists");
        doc.scroll_node_by(scroller_id, -20.0, -35.0);
        doc.resolve_at_time_origin();
        assert_eq!(
            doc.viewport_scroll(),
            Point { x: 15.0, y: 50.0 },
            "{at}: viewport scroll applied"
        );
        assert_eq!(
            *doc.get_node(scroller_id)
                .expect("scroller exists")
                .scroll_offset(),
            Point { x: 20.0, y: 35.0 },
            "{at}: nested container scroll applied"
        );

        let tree = doc.build_accessibility_tree();
        let flow1 = assert_dom_bounds_match_client_rect(&doc, &tree, "flow", &at);
        let fixed1 = assert_dom_bounds_match_client_rect(&doc, &tree, "fixed", &at);
        let scroller1 = assert_dom_bounds_match_client_rect(&doc, &tree, "scroller", &at);
        let child1 = assert_dom_bounds_match_client_rect(&doc, &tree, "nested-child", &at);

        assert!(
            (flow1.x0 - 25.0).abs() <= TOLERANCE && (flow1.y0 - 70.0).abs() <= TOLERANCE,
            "{at}: flow shifts by viewport scroll"
        );
        assert!(
            (fixed1.x0 - 25.0).abs() <= TOLERANCE && (fixed1.y0 - 30.0).abs() <= TOLERANCE,
            "{at}: position: fixed stays anchored under viewport scroll"
        );
        assert!(
            (scroller1.x0 - 85.0).abs() <= TOLERANCE && (scroller1.y0 - 190.0).abs() <= TOLERANCE,
            "{at}: scroll container ignores its own scroll offset and shifts by viewport scroll"
        );
        assert!(
            (child1.x0 - 115.0).abs() <= TOLERANCE && (child1.y0 - 225.0).abs() <= TOLERANCE,
            "{at}: nested child shifts by both container scroll and viewport scroll"
        );
    }
}

#[test]
fn visible_dom_bounds_match_transforms_inlines_and_viewport_scale_zoom() {
    let html = r#"<!doctype html><html><head><style>
        html, body { margin: 0; padding: 0; font-size: 16px; }
        #translated {
            position: absolute; left: 20px; top: 30px; width: 100px; height: 40px;
            transform-origin: 0 0; transform: translate(35px, 15px);
        }
        #scaled {
            position: absolute; left: 50px; top: 100px; width: 60px; height: 25px;
            transform-origin: 0 0; transform: scale(2, 3);
        }
        #rotated {
            position: absolute; left: 200px; top: 100px; width: 80px; height: 20px;
            transform-origin: 0 0; transform: rotate(90deg);
        }
        #nested-outer {
            position: absolute; left: 10px; top: 200px; width: 200px; height: 100px;
            transform-origin: 0 0; transform: translate(20px, 10px) scale(2);
        }
        #nested-inner {
            position: absolute; left: 5px; top: 10px; width: 30px; height: 15px;
            transform-origin: 0 0; transform: translate(10px, 5px);
        }
        #plain-para { position: absolute; left: 20px; top: 400px; width: 300px; }
        #xform-para {
            position: absolute; left: 20px; top: 450px; width: 300px;
            transform-origin: 0 0; transform: translate(40px, 10px) scale(1.5);
        }
    </style></head><body>
        <div id="translated">T</div>
        <div id="scaled">S</div>
        <div id="rotated">R</div>
        <div id="nested-outer"><div id="nested-inner">NI</div></div>
        <p id="plain-para">Prefix <span id="plain-inline">Inline Span</span> suffix</p>
        <p id="xform-para">Prefix <span id="xform-inline">Transformed Span</span> suffix</p>
    </body></html>"#;

    let scale_cases = [
        ("scale=1 zoom=1", 800, 600, 1.0f32, 1.0f32),
        ("hidpi=2 zoom=1", 1600, 1200, 2.0, 1.0),
        ("hidpi=1 zoom=2", 1600, 1200, 1.0, 2.0),
        ("hidpi=2 zoom=2", 3200, 2400, 2.0, 2.0),
    ];

    for incremental in [false, true] {
        for (label, pw, ph, hidpi, zoom) in scale_cases {
            let at = format!("{} {label}", mode(incremental));
            let mut vp = Viewport::new(pw, ph, hidpi, ColorScheme::Light);
            vp.set_zoom(zoom);
            let doc = html_doc(html, vp, incremental);
            let tree = doc.build_accessibility_tree();

            let t = assert_dom_bounds_match_client_rect(&doc, &tree, "translated", &at);
            assert!(
                (t.x0 - 55.0).abs() <= TOLERANCE
                    && (t.y0 - 45.0).abs() <= TOLERANCE
                    && (t.width() - 100.0).abs() <= TOLERANCE
                    && (t.height() - 40.0).abs() <= TOLERANCE,
                "{at}: translated logical CSS px must not double-scale, got {t:?}"
            );

            let s = assert_dom_bounds_match_client_rect(&doc, &tree, "scaled", &at);
            assert!(
                (s.x0 - 50.0).abs() <= TOLERANCE
                    && (s.y0 - 100.0).abs() <= TOLERANCE
                    && (s.width() - 120.0).abs() <= TOLERANCE
                    && (s.height() - 75.0).abs() <= TOLERANCE,
                "{at}: scaled bounds mismatch, got {s:?}"
            );

            let r = assert_dom_bounds_match_client_rect(&doc, &tree, "rotated", &at);
            assert!(
                (r.x0 - 180.0).abs() <= TOLERANCE
                    && (r.y0 - 100.0).abs() <= TOLERANCE
                    && (r.width() - 20.0).abs() <= TOLERANCE
                    && (r.height() - 80.0).abs() <= TOLERANCE,
                "{at}: rotated 90deg bounds mismatch, got {r:?}"
            );

            let ni = assert_dom_bounds_match_client_rect(&doc, &tree, "nested-inner", &at);
            assert!(
                (ni.x0 - 60.0).abs() <= TOLERANCE
                    && (ni.y0 - 240.0).abs() <= TOLERANCE
                    && (ni.width() - 60.0).abs() <= TOLERANCE
                    && (ni.height() - 30.0).abs() <= TOLERANCE,
                "{at}: nested transform bounds mismatch, got {ni:?}"
            );

            let plain_span = assert_dom_bounds_match_client_rect(&doc, &tree, "plain-inline", &at);
            assert!(
                plain_span.width() > 0.0 && plain_span.height() > 0.0,
                "{at}: plain non-atomic inline span has positive size"
            );

            let xform_span = assert_dom_bounds_match_client_rect(&doc, &tree, "xform-inline", &at);
            assert!(
                xform_span.width() > plain_span.width(),
                "{at}: transformed non-atomic inline span reflects 1.5x scale"
            );
        }
    }
}

#[test]
fn boxless_pre_layout_text_window_and_adversarial_transforms_are_deterministic() {
    let html = r#"<!doctype html><html><head><style>
        html, body { margin: 0; padding: 0; }
        #contents { display: contents; }
        #inside-contents { width: 110px; height: 35px; }
        #singular { width: 50px; height: 50px; transform: scale(0); }
        #extreme { width: 50px; height: 50px; transform: scale(1e38) translate(1e38px, 1e38px); }
    </style></head><body>
        <div id="contents">
            <div id="inside-contents">Inside contents</div>
        </div>
        <p id="inline-host">Text <span id="empty-inline"></span> tail</p>
        <div id="singular">Zero</div>
        <div id="extreme">Extreme</div>
    </body></html>"#;

    for incremental in [false, true] {
        let at = mode(incremental);

        // Pre-layout: elements omit bounds without panicking.
        let pre = html_doc_unresolved(
            html,
            Viewport::new(800, 600, 1.0, ColorScheme::Light),
            incremental,
        );
        let pre_tree = pre.build_accessibility_tree();
        for id in ["contents", "inside-contents", "empty-inline", "singular"] {
            let dom_id = pre.get_element_by_id(id).expect("element exists");
            assert!(
                find_dom_ak_node(&pre_tree, dom_id, &at).bounds().is_none(),
                "{at}: pre-layout #{id} omits bounds"
            );
        }

        // Post-layout:
        let doc = html_doc(
            html,
            Viewport::new(800, 600, 1.0, ColorScheme::Light),
            incremental,
        );
        let tree = doc.build_accessibility_tree();

        // Every emitted AccessKit rect is strictly finite and non-negative;
        // Window, Document, and TextRun never carry element bounds.
        for (node_id, node) in &tree.nodes {
            if matches!(node.role(), Role::Window | Role::Document | Role::TextRun) {
                assert!(
                    node.bounds().is_none(),
                    "{at}: {:?} ({node_id:?}) must not carry element bounds",
                    node.role()
                );
            }
            if let Some(rect) = node.bounds() {
                assert_rect_finite(rect, &format!("{at} ({node_id:?})"));
            }
        }

        // display: contents omits bounds while its laid-out child carries finite bounds.
        let contents_id = doc.get_element_by_id("contents").expect("contents exists");
        assert!(
            find_dom_ak_node(&tree, contents_id, &at).bounds().is_none(),
            "{at}: display: contents omits bounds"
        );
        let child_rect = assert_dom_bounds_match_client_rect(&doc, &tree, "inside-contents", &at);
        assert!(
            (child_rect.width() - 110.0).abs() <= TOLERANCE
                && (child_rect.height() - 35.0).abs() <= TOLERANCE,
            "{at}: child of display: contents keeps laid-out bounds"
        );

        // Empty non-atomic inline omits bounds.
        let empty_id = doc
            .get_element_by_id("empty-inline")
            .expect("empty-inline exists");
        assert!(
            find_dom_ak_node(&tree, empty_id, &at).bounds().is_none(),
            "{at}: empty inline <span></span> omits bounds"
        );

        // Singular scale(0) transform produces finite zero-size bounds without panicking.
        let singular_id = doc.get_element_by_id("singular").expect("singular exists");
        let singular_rect = find_dom_ak_node(&tree, singular_id, &at)
            .bounds()
            .expect("scale(0) produces finite zero-size rect");
        assert_rect_finite(singular_rect, &at);
        assert!(
            singular_rect.width().abs() <= TOLERANCE && singular_rect.height().abs() <= TOLERANCE,
            "{at}: scale(0) yields 0x0 rect"
        );

        // Extreme transform either omits bounds or produces strictly finite bounds (already checked above).
        let extreme_id = doc.get_element_by_id("extreme").expect("extreme exists");
        if let Some(rect) = find_dom_ak_node(&tree, extreme_id, &at).bounds() {
            assert_rect_finite(rect, &format!("{at} (#extreme)"));
        }
    }
}

#[test]
fn select_closed_open_listbox_and_scroll_thumb_bounds() {
    fn select_app() -> Element {
        rsx! {
            div { id: "sel-wrap", style: "padding: 16px;",
                select { id: "dd", style: "display: block; width: 160px; height: 28px;",
                    optgroup { id: "dd-grp", label: "Group A",
                        option { id: "dd-opt0", value: "0", "Zero" }
                        option { id: "dd-opt1", value: "1", "One" }
                    }
                    for i in 2..24 {
                        option { value: "{i}", "Item {i}" }
                    }
                }
                select {
                    id: "lb-multi",
                    multiple: true,
                    style: "display: block; margin-top: 12px; width: 160px; height: 90px;",
                    option { id: "lb-m0", value: "a", "Alpha" }
                    option { id: "lb-m1", value: "b", "Beta" }
                }
                select {
                    id: "lb-size",
                    size: "3",
                    style: "display: block; margin-top: 12px; width: 160px;",
                    option { id: "lb-s0", value: "x", "X-ray" }
                    option { id: "lb-s1", value: "y", "Yankee" }
                    option { id: "lb-s2", value: "z", "Zulu" }
                }
            }
        }
    }

    for incremental in [false, true] {
        let at = mode(incremental);
        let mut doc = DioxusDocument::new(
            VirtualDom::new(select_app),
            DocumentConfig {
                viewport: Some(Viewport::new(800, 600, 1.0, ColorScheme::Light)),
                incremental: Some(incremental),
                ..Default::default()
            },
        );
        doc.initial_build();
        doc.inner.borrow_mut().resolve_at_time_origin();

        // Closed drop-down: options & optgroup carry the parent <select>'s rect.
        let closed_tree = doc.accessibility_tree();
        {
            let inner = doc.inner.borrow();
            let dd_id = inner.get_element_by_id("dd").expect("dd exists");
            let dd_rect = inner
                .get_client_bounding_rect(dd_id)
                .expect("dd client rect");
            for child_name in ["dd-grp", "dd-opt0", "dd-opt1"] {
                let child_id = inner.get_element_by_id(child_name).expect("child exists");
                let actual = find_dom_ak_node(&closed_tree, child_id, &at)
                    .bounds()
                    .unwrap_or_else(|| panic!("{at}: closed #{child_name} carries parent bounds"));
                assert_rect_matches_bounding(
                    actual,
                    dd_rect,
                    &format!("{at} closed #{child_name}"),
                );
            }

            // List-box <select multiple> and <select size="3"> rows carry their own client rects.
            for row_name in ["lb-m0", "lb-m1", "lb-s0", "lb-s1", "lb-s2"] {
                let actual =
                    assert_dom_bounds_match_client_rect(&inner, &closed_tree, row_name, &at);
                assert!(
                    actual.width() > 0.0 && actual.height() > 0.0,
                    "{at}: list-box row #{row_name} has positive bounds"
                );
            }
            let m0 = find_dom_ak_node(
                &closed_tree,
                inner.get_element_by_id("lb-m0").expect("lb-m0"),
                &at,
            )
            .bounds()
            .expect("lb-m0 bounds");
            let m1 = find_dom_ak_node(
                &closed_tree,
                inner.get_element_by_id("lb-m1").expect("lb-m1"),
                &at,
            )
            .bounds()
            .expect("lb-m1 bounds");
            assert!(
                m1.y0 > m0.y0,
                "{at}: list-box rows stack at distinct y positions"
            );
        }

        // Open drop-down: options/optgroup carry select_list_bounds overlay rects and scroll thumb carries thumb bounds.
        let dd_id = doc
            .inner
            .borrow()
            .get_element_by_id("dd")
            .expect("dd exists");
        doc.inner.borrow_mut().set_focus_to(dd_id);
        send_enter(&mut doc);
        doc.inner.borrow_mut().resolve_at_time_origin();

        let open_tree = doc.accessibility_tree();
        let inner = doc.inner.borrow();
        assert_eq!(inner.open_select(), Some(dd_id), "{at}: drop-down is open");
        for child_name in ["dd-grp", "dd-opt0", "dd-opt1"] {
            let child_id = inner.get_element_by_id(child_name).expect("child exists");
            let expected = inner
                .select_list_bounds(child_id)
                .unwrap_or_else(|| panic!("{at}: open #{child_name} has select_list_bounds"));
            let actual = find_dom_ak_node(&open_tree, child_id, &at)
                .bounds()
                .unwrap_or_else(|| panic!("{at}: open #{child_name} carries overlay bounds"));
            assert_rect_matches_bounding(actual, expected, &format!("{at} open #{child_name}"));
        }

        let expected_thumb = inner
            .select_list_view()
            .and_then(|v| v.thumb)
            .unwrap_or_else(|| panic!("{at}: overflowing open select exposes thumb"));
        let (_, thumb_node) = open_tree
            .nodes
            .iter()
            .find(|(_, n)| n.author_id() == Some("dd///thumb"))
            .unwrap_or_else(|| panic!("{at}: open select appends dd///thumb"));
        let thumb_rect = thumb_node
            .bounds()
            .unwrap_or_else(|| panic!("{at}: dd///thumb carries AccessKit bounds"));
        assert_rect_matches_bounding(thumb_rect, expected_thumb, &format!("{at} dd///thumb"));
    }
}

struct CountingCanvasWidget {
    calls: Arc<AtomicUsize>,
    declarations: Vec<VirtualNodeDeclaration>,
}

impl Widget for CountingCanvasWidget {
    fn virtual_nodes(&self) -> Vec<VirtualNodeDeclaration> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.declarations.clone()
    }
}

fn vdecl(
    key: &str,
    role: Role,
    name: &str,
    region: (f64, f64, f64, f64),
    disabled: bool,
    selected: Option<bool>,
) -> VirtualNodeDeclaration {
    VirtualNodeDeclaration {
        key: key.to_string(),
        role,
        name: name.to_string(),
        region: BoundingRect {
            x: region.0,
            y: region.1,
            width: region.2,
            height: region.3,
        },
        disabled,
        selected,
    }
}

fn mixed_declarations() -> Vec<VirtualNodeDeclaration> {
    vec![
        vdecl(
            "alpha",
            Role::Button,
            "Alpha",
            (10.0, 5.0, 40.0, 20.0),
            false,
            Some(true),
        ),
        vdecl(
            "beta",
            Role::CheckBox,
            "Beta",
            (60.0, 25.0, 30.0, 20.0),
            true,
            Some(false),
        ),
        vdecl(
            "",
            Role::Button,
            "EmptyKey",
            (0.0, 0.0, 10.0, 10.0),
            false,
            None,
        ),
        vdecl(
            "bad/key",
            Role::Button,
            "SlashKey",
            (0.0, 0.0, 10.0, 10.0),
            false,
            None,
        ),
        vdecl(
            "alpha",
            Role::Button,
            "DupKey",
            (0.0, 0.0, 10.0, 10.0),
            false,
            None,
        ),
        vdecl(
            "no-name",
            Role::Button,
            "",
            (0.0, 0.0, 10.0, 10.0),
            false,
            None,
        ),
        vdecl(
            "outside",
            Role::Button,
            "Out",
            (100.0, 0.0, 30.0, 10.0),
            false,
            None,
        ),
        vdecl(
            "nan-box",
            Role::Button,
            "NaN",
            (f64::NAN, 0.0, 10.0, 10.0),
            false,
            None,
        ),
        vdecl(
            "inf-box",
            Role::Button,
            "Inf",
            (0.0, 0.0, f64::INFINITY, 10.0),
            false,
            None,
        ),
    ]
}

#[test]
fn plain_base_document_merges_virtual_nodes_once_with_zero_author_id_and_dom_only_focus() {
    let html = r#"<!doctype html><html><head><style>
        html, body { margin: 0; padding: 0; }
        #xform {
            position: absolute; left: 20px; top: 30px; width: 300px; height: 200px;
            transform-origin: 0 0; transform: translate(10px, 15px) scale(2);
        }
        #canvas {
            position: absolute; left: 5px; top: 10px;
            box-sizing: content-box; width: 120px; height: 80px;
            padding: 4px; border: 0;
        }
        #hidden-none { display: none; width: 100px; height: 60px; }
        #hidden-vis { visibility: hidden; width: 100px; height: 60px; }
        #hidden-collapse { visibility: collapse; width: 100px; height: 60px; }
        #inert-canvas { display: block; width: 100px; height: 60px; }
    </style></head><body>
        <div id="xform">
            <object id="canvas" tabindex="0"><span id="fallback">Fallback</span></object>
        </div>
        <object id="hidden-none"></object>
        <object id="hidden-vis"></object>
        <object id="hidden-collapse"></object>
        <div inert><object id="inert-canvas"></object></div>
    </body></html>"#;

    for incremental in [false, true] {
        let at = mode(incremental);
        let mut doc = html_doc_unresolved(
            html,
            Viewport::new(800, 600, 1.0, ColorScheme::Light),
            incremental,
        );

        let visible_calls = Arc::new(AtomicUsize::new(0));
        let hidden_calls = Arc::new(AtomicUsize::new(0));

        let canvas_id = doc.get_element_by_id("canvas").expect("canvas exists");
        let hidden_ids = [
            doc.get_element_by_id("hidden-none").expect("hidden-none"),
            doc.get_element_by_id("hidden-vis").expect("hidden-vis"),
            doc.get_element_by_id("hidden-collapse")
                .expect("hidden-collapse"),
            doc.get_element_by_id("inert-canvas").expect("inert-canvas"),
        ];

        {
            let mut mutr = doc.mutate();
            mutr.set_custom_widget(
                canvas_id,
                Box::new(CountingCanvasWidget {
                    calls: Arc::clone(&visible_calls),
                    declarations: mixed_declarations(),
                }),
            );
            for hid in hidden_ids {
                mutr.set_custom_widget(
                    hid,
                    Box::new(CountingCanvasWidget {
                        calls: Arc::clone(&hidden_calls),
                        declarations: vec![vdecl(
                            "nope",
                            Role::Button,
                            "Hidden",
                            (0.0, 0.0, 20.0, 20.0),
                            false,
                            None,
                        )],
                    }),
                );
            }
        }
        doc.resolve_at_time_origin();

        // Validation refuses all 5 reasons in exact declaration order.
        let validated = doc
            .validate_canvas_virtual_nodes(canvas_id)
            .expect("laid-out canvas validates");
        assert_eq!(
            visible_calls.load(Ordering::SeqCst),
            1,
            "{at}: 1 validation call"
        );
        let taken_keys: Vec<&str> = validated.nodes.iter().map(|d| d.key.as_str()).collect();
        assert_eq!(taken_keys, ["alpha", "beta"], "{at}: only valid keys taken");
        assert_eq!(
            validated.refused,
            [
                RefusedDeclaration {
                    index: 2,
                    refusal: VirtualNodeRefusal::EmptyKey,
                },
                RefusedDeclaration {
                    index: 3,
                    refusal: VirtualNodeRefusal::KeyHoldsSlash,
                },
                RefusedDeclaration {
                    index: 4,
                    refusal: VirtualNodeRefusal::DuplicateKey,
                },
                RefusedDeclaration {
                    index: 5,
                    refusal: VirtualNodeRefusal::EmptyName,
                },
                RefusedDeclaration {
                    index: 6,
                    refusal: VirtualNodeRefusal::RegionOutside,
                },
                RefusedDeclaration {
                    index: 7,
                    refusal: VirtualNodeRefusal::RegionOutside,
                },
                RefusedDeclaration {
                    index: 8,
                    refusal: VirtualNodeRefusal::RegionOutside,
                },
            ],
            "{at}: all 5 refusal rules enforced in order"
        );

        // Reset counter and build accessibility tree on plain BaseDocument with canvas focused.
        visible_calls.store(0, Ordering::SeqCst);
        doc.set_focus_to(canvas_id);
        let tree = doc.build_accessibility_tree();

        assert_eq!(
            visible_calls.load(Ordering::SeqCst),
            1,
            "{at}: build_accessibility_tree calls Widget::virtual_nodes once"
        );
        assert_eq!(
            hidden_calls.load(Ordering::SeqCst),
            0,
            "{at}: hidden/collapsed/inert canvases are never merged"
        );
        assert_eq!(
            tree.focus,
            AkNodeId(canvas_id.as_u64()),
            "{at}: tree focus stays on DOM canvas, never on a selected virtual node"
        );
        assert!(
            tree.nodes.iter().all(|(_, n)| n.author_id().is_none()),
            "{at}: plain BaseDocument emits zero author_id"
        );

        let canvas_ak = find_dom_ak_node(&tree, canvas_id, &at);
        let fallback_id = doc.get_element_by_id("fallback").expect("fallback exists");
        let children = canvas_ak.children();
        assert!(
            children.len() == 3 && children[0] == AkNodeId(fallback_id.as_u64()),
            "{at}: DOM children precede the two merged virtual children"
        );

        let expected_regions = [
            BoundingRect {
                x: 10.0,
                y: 5.0,
                width: 40.0,
                height: 20.0,
            },
            BoundingRect {
                x: 60.0,
                y: 25.0,
                width: 30.0,
                height: 20.0,
            },
        ];
        for (i, &vid) in children[1..].iter().enumerate() {
            assert_eq!(
                (vid.0 >> 32) % 2,
                0,
                "{at}: virtual node {i} has even high half"
            );
            let (_, vnode) = tree
                .nodes
                .iter()
                .find(|(id, _)| *id == vid)
                .expect("virtual node in tree");
            assert_ne!(tree.focus, vid, "{at}: focus never names virtual node {i}");
            let expected = doc
                .get_content_rect_client_bounding_rect(canvas_id, expected_regions[i])
                .expect("expected transformed content rect");
            let actual = vnode
                .bounds()
                .expect("virtual node carries transformed AccessKit bounds");
            assert_rect_matches_bounding(actual, expected, &format!("{at} plain virtual {i}"));
        }
    }
}

fn solid_raster(width: u32, height: u32, rgba: [u8; 4]) -> Raster {
    let mut bytes = Vec::with_capacity((width as usize) * (height as usize) * 4);
    for _ in 0..(width as usize * height as usize) {
        bytes.extend_from_slice(&rgba);
    }
    Raster {
        width,
        height,
        rgba: bytes,
    }
}

#[test]
fn dioxus_document_single_path_merges_canvas_and_wgpu_virtual_nodes_without_duplication() {
    #[derive(Clone)]
    struct Counters {
        canvas: Arc<AtomicUsize>,
        wgpu: Arc<AtomicUsize>,
        hidden: Arc<AtomicUsize>,
    }

    fn dual_widget_app() -> Element {
        let counters = consume_context::<Counters>();
        let canvas_attr = use_hook(|| {
            CustomWidgetAttr::new(CountingCanvasWidget {
                calls: Arc::clone(&counters.canvas),
                declarations: mixed_declarations(),
            })
        });
        let wgpu_attr = use_hook(|| {
            let wgpu_calls = Arc::clone(&counters.wgpu);
            let widget =
                WgpuViewportWidget::from_raster_fn(WgpuViewportOptions::default(), |w, h, _, _| {
                    Ok(solid_raster(w, h, [30, 60, 90, 255]))
                })
                .with_interaction(
                    ViewportInteractionCallbacks::new().on_virtual_nodes(move || {
                        wgpu_calls.fetch_add(1, Ordering::SeqCst);
                        mixed_declarations()
                    }),
                );
            CustomWidgetAttr::new(widget)
        });
        let hidden_attr = use_hook(|| {
            CustomWidgetAttr::new(CountingCanvasWidget {
                calls: Arc::clone(&counters.hidden),
                declarations: vec![vdecl(
                    "gone",
                    Role::Button,
                    "Hidden",
                    (0.0, 0.0, 20.0, 20.0),
                    false,
                    Some(true),
                )],
            })
        });
        let inert_attr = use_hook(|| {
            CustomWidgetAttr::new(CountingCanvasWidget {
                calls: Arc::clone(&counters.hidden),
                declarations: vec![vdecl(
                    "inert-item",
                    Role::Button,
                    "Inert",
                    (0.0, 0.0, 20.0, 20.0),
                    false,
                    Some(true),
                )],
            })
        });

        rsx! {
            div { id: "stage", style: "position: relative; width: 700px; height: 500px;",
                p { id: "heading-text", "Dual widget stage" }
                div {
                    id: "canvas-wrap",
                    style: "position: absolute; left: 20px; top: 30px; transform-origin: 0 0; transform: translate(15px, 10px);",
                    object {
                        id: "c2d",
                        tabindex: "0",
                        style: "display: block; box-sizing: content-box; width: 120px; height: 80px; padding: 6px; border: 0;",
                        "data": canvas_attr,
                    }
                }
                div {
                    id: "wgpu-wrap",
                    style: "position: absolute; left: 260px; top: 40px; transform-origin: 0 0; transform: scale(1.5);",
                    object {
                        id: "wgpu-vp",
                        tabindex: "0",
                        style: "display: block; box-sizing: content-box; width: 120px; height: 80px; padding: 4px; border: 0;",
                        "data": wgpu_attr,
                    }
                }
                object {
                    id: "hidden-c2d",
                    style: "display: none; width: 100px; height: 60px;",
                    "data": hidden_attr,
                }
                div { "inert": "true",
                    object {
                        id: "inert-c2d",
                        style: "display: block; width: 100px; height: 60px;",
                        "data": inert_attr,
                    }
                }
            }
        }
    }

    for incremental in [false, true] {
        let at = mode(incremental);
        let counters = Counters {
            canvas: Arc::new(AtomicUsize::new(0)),
            wgpu: Arc::new(AtomicUsize::new(0)),
            hidden: Arc::new(AtomicUsize::new(0)),
        };

        let mut doc = DioxusDocument::new(
            VirtualDom::new(dual_widget_app).with_root_context(counters.clone()),
            DocumentConfig {
                viewport: Some(Viewport::new(800, 600, 1.0, ColorScheme::Light)),
                incremental: Some(incremental),
                ..Default::default()
            },
        );
        doc.initial_build();
        doc.inner.borrow_mut().resolve_at_time_origin();

        let c2d_id = doc.inner.borrow().get_element_by_id("c2d").expect("c2d");
        let wgpu_id = doc
            .inner
            .borrow()
            .get_element_by_id("wgpu-vp")
            .expect("wgpu-vp");
        doc.inner.borrow_mut().set_focus_to(wgpu_id);

        // 1. accessibility_tree() invokes each built widget's virtual_nodes() exactly ONCE.
        let tree = doc.accessibility_tree();
        assert_eq!(
            counters.canvas.load(Ordering::SeqCst),
            1,
            "{at}: canvas Widget::virtual_nodes called once during accessibility_tree()"
        );
        assert_eq!(
            counters.wgpu.load(Ordering::SeqCst),
            1,
            "{at}: WgpuViewportWidget::virtual_nodes called once during accessibility_tree()"
        );
        assert_eq!(
            counters.hidden.load(Ordering::SeqCst),
            0,
            "{at}: hidden/inert canvases never invoke virtual_nodes()"
        );
        assert_eq!(
            tree.focus,
            AkNodeId(wgpu_id.as_u64()),
            "{at}: tree focus stays on DOM wgpu-vp, never on a selected virtual node"
        );

        // Verify author_id rules: DOM elements carry element_id, virtual nodes carry owner///key,
        // TextRun/Document/Window carry None.
        for (_, node) in &tree.nodes {
            if matches!(node.role(), Role::TextRun | Role::Document | Role::Window) {
                assert!(
                    node.author_id().is_none(),
                    "{at}: {:?} must not carry author_id",
                    node.role()
                );
                assert!(
                    node.bounds().is_none(),
                    "{at}: {:?} must not carry element bounds",
                    node.role()
                );
            }
        }

        // Verify both canvas and WGPU virtual children are merged once with matching bounds.
        for (owner_name, owner_dom_id) in [("c2d", c2d_id), ("wgpu-vp", wgpu_id)] {
            let owner_ak = find_dom_ak_node(&tree, owner_dom_id, &at);
            assert_eq!(
                owner_ak.author_id(),
                Some(owner_name),
                "{at}: owner {owner_name} carries its author_id"
            );
            assert_eq!(
                owner_ak.children().len(),
                2,
                "{at}: {owner_name} has exactly 2 virtual children (no duplication)"
            );
            let inner = doc.inner.borrow();
            let expected_keys = [
                (
                    "alpha",
                    (10.0, 5.0, 40.0, 20.0),
                    Role::Button,
                    false,
                    Some(true),
                ),
                (
                    "beta",
                    (60.0, 25.0, 30.0, 20.0),
                    Role::CheckBox,
                    true,
                    Some(false),
                ),
            ];
            for (idx, &child_id) in owner_ak.children().iter().enumerate() {
                let (key, (x, y, w, h), role, disabled, selected) = expected_keys[idx];
                let (_, vnode) = tree
                    .nodes
                    .iter()
                    .find(|(id, _)| *id == child_id)
                    .expect("virtual child in tree");
                let expected_author = format!("{owner_name}///{key}");
                assert_eq!(vnode.author_id(), Some(expected_author.as_str()));
                assert_eq!(vnode.role(), role);
                assert_eq!(vnode.is_disabled(), disabled);
                assert_eq!(vnode.is_selected(), selected);
                assert_ne!(tree.focus, child_id);
                let expected_rect = inner
                    .get_content_rect_client_bounding_rect(
                        owner_dom_id,
                        BoundingRect {
                            x,
                            y,
                            width: w,
                            height: h,
                        },
                    )
                    .expect("transformed virtual node rect");
                let actual_rect = vnode
                    .bounds()
                    .expect("virtual child carries transformed AccessKit bounds");
                assert_rect_matches_bounding(
                    actual_rect,
                    expected_rect,
                    &format!("{at} {expected_author}"),
                );
            }
        }

        // 2. snapshot() also invokes each built widget's virtual_nodes() exactly ONCE more,
        //    and its bounds agree with AccessKit bounds.
        let snap = doc.snapshot();
        assert_eq!(
            counters.canvas.load(Ordering::SeqCst),
            2,
            "{at}: canvas Widget::virtual_nodes called once during snapshot()"
        );
        assert_eq!(
            counters.wgpu.load(Ordering::SeqCst),
            2,
            "{at}: WgpuViewportWidget::virtual_nodes called once during snapshot()"
        );
        for vid in [
            "c2d///alpha",
            "c2d///beta",
            "wgpu-vp///alpha",
            "wgpu-vp///beta",
        ] {
            let snap_node = snap
                .get(vid)
                .unwrap_or_else(|| panic!("{at}: snapshot contains {vid}"));
            let (_, ak_node) = tree
                .nodes
                .iter()
                .find(|(_, n)| n.author_id() == Some(vid))
                .unwrap_or_else(|| panic!("{at}: tree contains {vid}"));
            let ak_bounds = ak_node.bounds().expect("ak bounds");
            assert_rect_matches_bounding(ak_bounds, snap_node.bounds, &format!("{at} snap {vid}"));
        }
        assert!(snap.get("hidden-c2d///gone").is_none());
        assert!(snap.get("inert-c2d///inert-item").is_none());
    }
}
