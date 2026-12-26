//! HTML table row and section (`<thead>`, `<tbody>`, `<tfoot>`, `<tr>`) bounds propagation
//! and visual lint accuracy across full and incremental layout modes.
//!
//! Verifies that:
//! - Native HTML table rows and row groups resolve finite, non-zero bounds covering their placed
//!   cells that agree across DOM (`final_layout` and `get_client_bounding_rect`), AccessKit
//!   (`build_accessibility_tree` and `accessibility_tree`), and `DioxusDocument::snapshot()`,
//!   including multiple `<tbody>` groups, `<tfoot>`-before-`<tbody>` DOM order, and direct `<tr>`
//!   children under `<table>`, while `Session::lint()` emits zero findings.
//! - Complex table geometry (`colspan`, `rowspan` within and across sections, `border-collapse`,
//!   `cellspacing`/`cellpadding`, `table-layout: fixed`, viewport and container scroll, CSS
//!   `translate`/`scale` transforms, and `hidpi_scale`/`zoom`) maintains exact DOM/AccessKit/
//!   snapshot agreement with zero false `ZeroSize`, `Overlap`, or `Clipped` findings.
//! - `visibility: collapse`, `visibility: hidden`, `display: none`, and `inert` rows and sections
//!   remain excluded from AccessKit, snapshot, and lint reads, while `display: contents`
//!   sections/rows, pre-layout tables, and adversarial non-finite transforms deterministically
//!   omit AccessKit bounds without panicking.
//! - Genuine `Defect::ZeroSize` and `Defect::Overlap` defects remain accurately detected
//!   alongside tables, and incremental mutations preserve full/incremental parity.

use std::sync::Arc;

use accesskit::{Node as AkNode, NodeId as AkNodeId, Rect as AkRect, TreeUpdate};
use blitz_dom::{BaseDocument, BoundingRect, Document, DocumentConfig, NodeId, Point};
use blitz_html::{HtmlDocument, HtmlProvider};
use blitz_traits::shell::{ColorScheme, Viewport};
use dioxus::prelude::*;
use escher_driver::{Defect, Reason, Session};

mod fixtures;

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
fn assert_bounds_eq(a: BoundingRect, b: BoundingRect, at: &str) {
    assert!(
        (a.x - b.x).abs() <= TOLERANCE
            && (a.y - b.y).abs() <= TOLERANCE
            && (a.width - b.width).abs() <= TOLERANCE
            && (a.height - b.height).abs() <= TOLERANCE,
        "{at}: bounds mismatch {a:?} vs {b:?}"
    );
}

#[track_caller]
fn assert_dom_a11y_snapshot_agree(session: &Session, element_id: &str, at: &str) -> BoundingRect {
    let doc = session.harness().base();
    let dom_id = doc
        .get_element_by_id(element_id)
        .unwrap_or_else(|| panic!("{at}: #{element_id} missing from DOM"));
    let final_layout = *doc
        .get_node(dom_id)
        .unwrap_or_else(|| panic!("{at}: #{element_id} missing node"))
        .final_layout();
    assert!(
        final_layout.size.width.is_finite()
            && final_layout.size.height.is_finite()
            && final_layout.size.width > 0.0
            && final_layout.size.height > 0.0,
        "{at}: #{element_id} final_layout must be finite and non-zero, got {final_layout:?}"
    );
    let client = doc
        .get_client_bounding_rect(dom_id)
        .unwrap_or_else(|| panic!("{at}: #{element_id} missing get_client_bounding_rect"));
    assert!(
        client.width > 0.0 && client.height > 0.0,
        "{at}: #{element_id} client rect must be non-zero, got {client:?}"
    );
    let raw_tree = doc.build_accessibility_tree();
    let raw_ak = find_dom_ak_node(&raw_tree, dom_id, at)
        .bounds()
        .unwrap_or_else(|| panic!("{at}: #{element_id} missing build_accessibility_tree bounds"));
    assert_rect_matches_bounding(raw_ak, client, &format!("{at} build_a11y #{element_id}"));
    drop(doc);

    let dioxus_tree = session.harness().doc.accessibility_tree();
    let dioxus_ak = find_dom_ak_node(&dioxus_tree, dom_id, at)
        .bounds()
        .unwrap_or_else(|| panic!("{at}: #{element_id} missing accessibility_tree bounds"));
    assert_rect_matches_bounding(
        dioxus_ak,
        client,
        &format!("{at} dioxus_a11y #{element_id}"),
    );

    let snapshot = session.harness().doc.snapshot();
    let snap_node = snapshot
        .get(element_id)
        .unwrap_or_else(|| panic!("{at}: #{element_id} missing from snapshot"));
    assert_bounds_eq(
        snap_node.bounds,
        client,
        &format!("{at} snapshot #{element_id}"),
    );
    client
}

#[track_caller]
fn assert_contains_rect(outer: BoundingRect, inner: BoundingRect, at: &str) {
    assert!(
        inner.x >= outer.x - TOLERANCE
            && inner.y >= outer.y - TOLERANCE
            && inner.x + inner.width <= outer.x + outer.width + TOLERANCE
            && inner.y + inner.height <= outer.y + outer.height + TOLERANCE,
        "{at}: expected {outer:?} to cover {inner:?}"
    );
}

#[track_caller]
fn assert_html_dom_and_a11y_agree(
    doc: &BaseDocument,
    tree: &TreeUpdate,
    element_id: &str,
    at: &str,
) -> AkRect {
    let dom_id = doc
        .get_element_by_id(element_id)
        .unwrap_or_else(|| panic!("{at}: #{element_id} missing from DOM"));
    let client = doc
        .get_client_bounding_rect(dom_id)
        .unwrap_or_else(|| panic!("{at}: #{element_id} missing get_client_bounding_rect"));
    let ak_rect = find_dom_ak_node(tree, dom_id, at)
        .bounds()
        .unwrap_or_else(|| panic!("{at}: #{element_id} missing AccessKit bounds"));
    assert_rect_matches_bounding(ak_rect, client, &format!("{at} #{element_id}"));
    ak_rect
}

const STANDARD_TABLES_CSS: &str = r#"
    html, body { margin: 0; padding: 0; background: #ffffff; color: #111111; font-size: 14px; }
    table { margin: 8px; border-collapse: separate; border-spacing: 2px; }
    th, td { padding: 4px 8px; border: 1px solid #444444; background: #ffffff; color: #111111; }
"#;

fn standard_tables_page() -> Element {
    rsx! {
        style { {STANDARD_TABLES_CSS} }
        div { id: "page-root", style: "width: 780px;",
            table { id: "t-multi",
                tfoot { id: "t-multi-foot",
                    tr { id: "t-multi-rfoot",
                        td { id: "t-multi-f1", "Foot A" }
                        td { id: "t-multi-f2", "Foot B" }
                    }
                }
                thead { id: "t-multi-head",
                    tr { id: "t-multi-rhead",
                        th { id: "t-multi-h1", "Col A" }
                        th { id: "t-multi-h2", "Col B" }
                    }
                }
                tbody { id: "t-multi-body1",
                    tr { id: "t-multi-r1",
                        td { id: "t-multi-c1", "Row 1 A" }
                        td { id: "t-multi-c2", "Row 1 B" }
                    }
                }
                tbody { id: "t-multi-body2",
                    tr { id: "t-multi-r2",
                        td { id: "t-multi-c3", "Row 2 A" }
                        td { id: "t-multi-c4", "Row 2 B" }
                    }
                }
            }
            table { id: "t-direct",
                tr { id: "t-direct-r1",
                    td { id: "t-direct-c1", "Direct 1A" }
                    td { id: "t-direct-c2", "Direct 1B" }
                }
                tr { id: "t-direct-r2",
                    td { id: "t-direct-c3", "Direct 2A" }
                    td { id: "t-direct-c4", "Direct 2B" }
                }
            }
        }
    }
}

#[test]
fn native_table_sections_and_rows_agree_across_dom_a11y_snapshot_and_lint_clean() {
    for incremental in [false, true] {
        let at = mode(incremental);
        let mut session = fixtures::hold("table-std", standard_tables_page, incremental);

        let head = assert_dom_a11y_snapshot_agree(&session, "t-multi-head", &at);
        let rhead = assert_dom_a11y_snapshot_agree(&session, "t-multi-rhead", &at);
        let body1 = assert_dom_a11y_snapshot_agree(&session, "t-multi-body1", &at);
        let r1 = assert_dom_a11y_snapshot_agree(&session, "t-multi-r1", &at);
        let body2 = assert_dom_a11y_snapshot_agree(&session, "t-multi-body2", &at);
        let r2 = assert_dom_a11y_snapshot_agree(&session, "t-multi-r2", &at);
        let foot = assert_dom_a11y_snapshot_agree(&session, "t-multi-foot", &at);
        let rfoot = assert_dom_a11y_snapshot_agree(&session, "t-multi-rfoot", &at);
        let c1 = assert_dom_a11y_snapshot_agree(&session, "t-multi-c1", &at);
        let c2 = assert_dom_a11y_snapshot_agree(&session, "t-multi-c2", &at);

        assert_contains_rect(head, rhead, &format!("{at}: thead covers header row"));
        assert_contains_rect(body1, r1, &format!("{at}: tbody1 covers r1"));
        assert_contains_rect(r1, c1, &format!("{at}: r1 covers c1"));
        assert_contains_rect(r1, c2, &format!("{at}: r1 covers c2"));
        assert_contains_rect(body2, r2, &format!("{at}: tbody2 covers r2"));
        assert_contains_rect(foot, rfoot, &format!("{at}: tfoot covers footer row"));

        // Visual order: thead -> tbody1 -> tbody2 -> tfoot (even though tfoot precedes tbody in DOM).
        assert!(head.y + head.height <= body1.y + TOLERANCE, "{at}");
        assert!(body1.y + body1.height <= body2.y + TOLERANCE, "{at}");
        assert!(body2.y + body2.height <= foot.y + TOLERANCE, "{at}");

        // Direct <tr> children under <table>.
        let dr1 = assert_dom_a11y_snapshot_agree(&session, "t-direct-r1", &at);
        let dr2 = assert_dom_a11y_snapshot_agree(&session, "t-direct-r2", &at);
        let dc1 = assert_dom_a11y_snapshot_agree(&session, "t-direct-c1", &at);
        let dc4 = assert_dom_a11y_snapshot_agree(&session, "t-direct-c4", &at);
        assert_contains_rect(dr1, dc1, &format!("{at}: direct r1 covers c1"));
        assert_contains_rect(dr2, dc4, &format!("{at}: direct r2 covers c4"));
        assert!(dr1.y + dr1.height <= dr2.y + TOLERANCE, "{at}");

        let findings = session.lint().expect("lint succeeds on standard tables");
        assert!(
            findings.is_empty(),
            "{at}: expected zero lint findings on standard tables, got {findings:?}"
        );
    }
}

const COMPLEX_TABLE_CSS: &str = r#"
    html, body { margin: 0; padding: 0; background: #ffffff; color: #111111; font-size: 13px; }
    #t-collapsed {
        margin: 8px;
        width: 340px;
        table-layout: fixed;
        border-collapse: collapse;
    }
    #t-collapsed th, #t-collapsed td {
        border: 2px solid #222222;
        padding: 4px 6px;
        background: #ffffff;
        color: #111111;
    }
    #t-spaced {
        margin: 8px;
        width: 340px;
        border-collapse: separate;
        border-spacing: 6px 4px;
    }
    #t-spaced th, #t-spaced td {
        border: 1px solid #333333;
        padding: 5px;
        background: #ffffff;
        color: #111111;
    }
"#;

fn complex_table_lint_page() -> Element {
    rsx! {
        style { {COMPLEX_TABLE_CSS} }
        div { id: "complex-root", style: "width: 780px;",
            table { id: "t-collapsed",
                thead { id: "tc-head",
                    tr { id: "tc-rh",
                        th { id: "tc-h1", colspan: "2", "Combined" }
                        th { id: "tc-h2", "Value" }
                    }
                }
                tbody { id: "tc-body1",
                    tr { id: "tc-r1",
                        td { id: "tc-span-inner", rowspan: "2",
                            span { id: "tc-span-inner-label", "Within section" }
                        }
                        td { id: "tc-c1", "A1" }
                        td { id: "tc-c2", "10" }
                    }
                    tr { id: "tc-r2",
                        td { id: "tc-c3", "A2" }
                        td { id: "tc-c4", "20" }
                    }
                }
                tbody { id: "tc-body2",
                    tr { id: "tc-r3",
                        td { id: "tc-span-cross", rowspan: "2", "Across sections" }
                        td { id: "tc-c5", "B1" }
                        td { id: "tc-c6", "30" }
                    }
                }
                tfoot { id: "tc-foot",
                    tr { id: "tc-rf",
                        td { id: "tc-f1", "Total" }
                        td { id: "tc-f2", "60" }
                    }
                }
            }
            table { id: "t-spaced", "cellspacing": "6", "cellpadding": "5",
                tbody { id: "ts-body",
                    tr { id: "ts-r1",
                        td { id: "ts-c1", "S1" }
                        td { id: "ts-c2", "S2" }
                    }
                    tr { id: "ts-r2",
                        td { id: "ts-c3", colspan: "2", "Wide S3" }
                    }
                }
            }
        }
    }
}

#[test]
fn complex_table_geometry_rowspan_colspan_border_collapse_spacing_scroll_transforms_and_scale() {
    // Part 1: Full DOM/AccessKit/snapshot agreement and zero lint findings for complex tables.
    for incremental in [false, true] {
        let at = mode(incremental);
        let mut session = fixtures::hold("table-complex", complex_table_lint_page, incremental);

        for id in [
            "tc-head", "tc-rh", "tc-body1", "tc-r1", "tc-r2", "tc-body2", "tc-r3", "tc-foot",
            "tc-rf", "ts-body", "ts-r1", "ts-r2",
        ] {
            assert_dom_a11y_snapshot_agree(&session, id, &at);
        }

        let findings = session.lint().expect("lint succeeds on complex tables");
        assert!(
            findings.is_empty(),
            "{at}: expected zero lint findings on complex table geometry, got {findings:?}"
        );
    }

    // Part 2: Viewport scroll, nested container scroll, CSS transforms on table and row/section,
    // and hidpi_scale / zoom without double-scaling.
    let geometry_html = r#"<!doctype html><html><head><style>
        html, body { margin: 0; padding: 0; }
        body { width: 1200px; height: 1800px; }
        #scroller {
            position: absolute; left: 40px; top: 60px;
            width: 320px; height: 180px; overflow: auto;
        }
        #scroller-inner { width: 600px; height: 500px; position: relative; }
        #t-scroll {
            position: absolute; left: 30px; top: 50px;
            width: 220px; table-layout: fixed; border-collapse: collapse;
        }
        #t-scroll td { border: 1px solid #222; height: 26px; padding: 2px; }
        #t-xform {
            position: absolute; left: 50px; top: 300px;
            width: 200px; border-collapse: separate; border-spacing: 0;
            transform-origin: 0 0; transform: translate(20px, 10px) scale(1.5);
        }
        #t-xform td { height: 24px; padding: 0; }
        #tx-row-moved {
            transform-origin: 0 0; transform: translate(10px, 4px);
        }
    </style></head><body>
        <div id="scroller">
            <div id="scroller-inner">
                <table id="t-scroll">
                    <tbody id="tsc-body">
                        <tr id="tsc-r1"><td id="tsc-c1">One</td><td id="tsc-c2">Two</td></tr>
                        <tr id="tsc-r2"><td id="tsc-c3">Three</td><td id="tsc-c4">Four</td></tr>
                    </tbody>
                </table>
            </div>
        </div>
        <table id="t-xform">
            <tbody id="tx-body">
                <tr id="tx-row-plain"><td id="tx-c1">Plain</td></tr>
                <tr id="tx-row-moved"><td id="tx-c2">Moved</td></tr>
            </tbody>
        </table>
    </body></html>"#;

    let scale_cases = [
        ("1x", 800, 600, 1.0f32, 1.0f32),
        ("hidpi=2", 1600, 1200, 2.0, 1.0),
        ("zoom=2", 1600, 1200, 1.0, 2.0),
    ];

    for incremental in [false, true] {
        let mut baseline_r1: Option<AkRect> = None;
        let mut baseline_moved: Option<AkRect> = None;

        for (label, pw, ph, hidpi, zoom) in scale_cases {
            let at = format!("{} {label}", mode(incremental));
            let mut vp = Viewport::new(pw, ph, hidpi, ColorScheme::Light);
            vp.set_zoom(zoom);
            let mut doc = html_doc(geometry_html, vp, incremental);

            let tree0 = doc.build_accessibility_tree();
            let r1_before = assert_html_dom_and_a11y_agree(&doc, &tree0, "tsc-r1", &at);
            let body_before = assert_html_dom_and_a11y_agree(&doc, &tree0, "tsc-body", &at);
            assert!(r1_before.width() > 0.0 && r1_before.height() > 0.0, "{at}");
            assert!(body_before.height() > r1_before.height(), "{at}");

            let tx_plain = assert_html_dom_and_a11y_agree(&doc, &tree0, "tx-row-plain", &at);
            let tx_moved = assert_html_dom_and_a11y_agree(&doc, &tree0, "tx-row-moved", &at);
            // #t-xform is at (50, 300) translated by (20, 10) and scaled by 1.5 -> width ~300.
            assert!(
                (tx_plain.x0 - 70.0).abs() <= 1.0
                    && (tx_plain.y0 - 310.0).abs() <= 1.0
                    && (tx_plain.width() - 300.0).abs() <= 2.0,
                "{at}: transformed row must reflect parent table transform without double-scaling, got {tx_plain:?}"
            );
            // #tx-row-moved adds a local translate(10px, 4px) under the 1.5x parent scale -> +15px x.
            assert!(
                (tx_moved.x0 - (tx_plain.x0 + 15.0)).abs() <= 1.0,
                "{at}: direct row transform must resolve in table frame, plain={tx_plain:?} moved={tx_moved:?}"
            );

            if let Some(prev) = baseline_r1 {
                assert!(
                    (r1_before.x0 - prev.x0).abs() <= 1.0
                        && (r1_before.y0 - prev.y0).abs() <= 1.0
                        && (r1_before.width() - prev.width()).abs() <= 1.0
                        && (r1_before.height() - prev.height()).abs() <= 1.0,
                    "{at}: logical bounds must not double-scale across DPR/zoom: {r1_before:?} vs {prev:?}"
                );
            } else {
                baseline_r1 = Some(r1_before);
            }
            if let Some(prev) = baseline_moved {
                assert!(
                    (tx_moved.x0 - prev.x0).abs() <= 1.0
                        && (tx_moved.y0 - prev.y0).abs() <= 1.0
                        && (tx_moved.width() - prev.width()).abs() <= 1.0,
                    "{at}: transformed logical bounds must not double-scale: {tx_moved:?} vs {prev:?}"
                );
            } else {
                baseline_moved = Some(tx_moved);
            }

            // Scroll viewport by (12, 24) and container by (18, 16) and verify shifted bounds.
            doc.scroll_viewport_by(-12.0, -24.0);
            let scroller_id = doc.get_element_by_id("scroller").expect("scroller exists");
            doc.scroll_node_by(scroller_id, -18.0, -16.0);
            doc.resolve_at_time_origin();
            assert_eq!(doc.viewport_scroll(), Point { x: 12.0, y: 24.0 }, "{at}");

            let tree1 = doc.build_accessibility_tree();
            let r1_after = assert_html_dom_and_a11y_agree(&doc, &tree1, "tsc-r1", &at);
            assert!(
                ((r1_before.x0 - r1_after.x0) - 30.0).abs() <= 1.0
                    && ((r1_before.y0 - r1_after.y0) - 40.0).abs() <= 1.0,
                "{at}: table row must shift by viewport + container scroll, before={r1_before:?} after={r1_after:?}"
            );
        }
    }
}

const EXCLUSION_AND_CONTENTS_CSS: &str = r#"
    html, body { margin: 0; padding: 0; background: #ffffff; color: #111111; font-size: 13px; }
    table { margin: 8px; border-collapse: collapse; }
    td { border: 1px solid #333; padding: 4px; background: #ffffff; color: #111111; }
    #tr-collapse { visibility: collapse; }
    #tr-hidden { visibility: hidden; }
    #tb-none { display: none; }
    #tb-contents { display: contents; }
    #tr-contents { display: contents; }
"#;

fn exclusion_and_contents_page() -> Element {
    rsx! {
        style { {EXCLUSION_AND_CONTENTS_CSS} }
        div { id: "excl-root", style: "width: 780px;",
            table { id: "t-excl",
                tbody { id: "tb-vis",
                    tr { id: "tr-vis",
                        td { id: "td-vis", "Visible" }
                    }
                    tr { id: "tr-collapse",
                        td { id: "td-collapse", "Collapsed" }
                    }
                    tr { id: "tr-hidden",
                        td { id: "td-hidden", "Hidden" }
                    }
                    tr { id: "tr-inert", "inert": "true",
                        td { id: "td-inert", "Inert" }
                    }
                }
                tbody { id: "tb-none",
                    tr { id: "tr-none",
                        td { id: "td-none", "Display None" }
                    }
                }
                tbody { id: "tb-contents",
                    tr { id: "tr-in-contents",
                        td { id: "td-in-contents", "Inside Contents" }
                    }
                    tr { id: "tr-contents" }
                }
            }
        }
    }
}

#[test]
fn table_exclusion_and_boxless_bounds_omission_semantics() {
    for incremental in [false, true] {
        let at = mode(incremental);
        let mut session = fixtures::hold("table-excl", exclusion_and_contents_page, incremental);

        let tree = session.harness().doc.accessibility_tree();
        let snapshot = session.harness().doc.snapshot();
        let doc = session.harness().base();

        // Visible row and section carry bounds.
        for visible_id in ["tb-vis", "tr-vis", "td-vis"] {
            let dom_id = doc.get_element_by_id(visible_id).expect("exists");
            let ak_bounds = find_dom_ak_node(&tree, dom_id, &at).bounds();
            assert!(
                ak_bounds.is_some(),
                "{at}: #{visible_id} must carry AccessKit bounds"
            );
            assert!(
                snapshot.get(visible_id).is_some(),
                "{at}: #{visible_id} must appear in snapshot"
            );
        }

        // visibility: collapse, visibility: hidden, display: none, and inert are excluded.
        for excluded_id in [
            "tr-collapse",
            "td-collapse",
            "tr-hidden",
            "td-hidden",
            "tr-inert",
            "td-inert",
            "tb-none",
            "tr-none",
            "td-none",
        ] {
            let dom_id = doc.get_element_by_id(excluded_id).expect("exists");
            assert!(
                !tree
                    .nodes
                    .iter()
                    .any(|(id, _)| *id == AkNodeId(dom_id.as_u64())),
                "{at}: excluded #{excluded_id} must be absent from accessibility tree"
            );
            assert!(
                snapshot.get(excluded_id).is_none(),
                "{at}: excluded #{excluded_id} must be absent from snapshot"
            );
        }

        // display: contents section and row omit AccessKit bounds deterministically.
        for contents_id in ["tb-contents", "tr-contents"] {
            let dom_id = doc.get_element_by_id(contents_id).expect("exists");
            let ak_node = find_dom_ak_node(&tree, dom_id, &at);
            assert!(
                ak_node.bounds().is_none(),
                "{at}: display: contents #{contents_id} must omit AccessKit bounds"
            );
        }
        drop(doc);

        let findings = session.lint().expect("lint succeeds");
        for finding in &findings {
            assert!(
                !matches!(
                    finding.id.as_str(),
                    "tr-collapse"
                        | "td-collapse"
                        | "tr-hidden"
                        | "td-hidden"
                        | "tr-inert"
                        | "td-inert"
                        | "tb-none"
                        | "tr-none"
                        | "td-none"
                ),
                "{at}: excluded node must not appear in lint findings: {finding:?}"
            );
        }

        // Pre-layout table (before resolve) deterministically omits bounds without panicking.
        let pre_html = r#"<!doctype html><html><body>
            <table id="pre-t">
                <tbody id="pre-tb"><tr id="pre-tr"><td id="pre-td">Pre</td></tr></tbody>
            </table>
        </body></html>"#;
        let pre_doc = html_doc_unresolved(
            pre_html,
            Viewport::new(800, 600, 1.0, ColorScheme::Light),
            incremental,
        );
        let pre_tree = pre_doc.build_accessibility_tree();
        for pre_id in ["pre-t", "pre-tb", "pre-tr", "pre-td"] {
            let dom_id = pre_doc.get_element_by_id(pre_id).expect("exists");
            let ak_node = find_dom_ak_node(&pre_tree, dom_id, &at);
            assert!(
                ak_node.bounds().is_none(),
                "{at}: pre-layout #{pre_id} must omit AccessKit bounds"
            );
        }

        // Adversarial extreme and non-finite transforms on both <table> and <tbody>/<tr> never
        // panic; non-finite transforms deterministically omit AccessKit bounds, and any emitted
        // bounds remain strictly finite.
        let extreme_html = r#"<!doctype html><html><head><style>
            html, body { margin: 0; padding: 0; }
            #t-extreme { transform: scale(1e38) translate(1e38px, 1e38px); }
            #tb-extreme { transform: scale(1e38) translate(1e38px, 1e38px); }
            #tr-extreme { transform: scale(1e38) translate(1e38px, 1e38px); }
            .scale-chain { scale: 1e38; transform: scale(1e38); }
            #t-nonfinite { scale: 1e38; transform: scale(1e38); }
            #tb-nonfinite { scale: 1e38; transform: scale(1e38); }
            #tr-nonfinite { scale: 1e38; transform: scale(1e38); }
        </style></head><body>
            <table id="t-extreme">
                <tbody id="t-ext-body"><tr id="t-ext-row"><td>Extreme Table</td></tr></tbody>
            </table>
            <table id="t-normal">
                <tbody id="tb-extreme">
                    <tr id="tr-normal"><td>Row A</td></tr>
                </tbody>
                <tbody id="tb-normal">
                    <tr id="tr-extreme"><td>Row B</td></tr>
                </tbody>
            </table>
            <div class="scale-chain"><div class="scale-chain"><div class="scale-chain"><div class="scale-chain">
                <table id="t-nonfinite">
                    <tbody id="t-nf-body"><tr id="t-nf-row"><td>Inf Table</td></tr></tbody>
                </table>
                <table id="t-nf-host">
                    <tbody id="tb-nonfinite">
                        <tr id="tr-nf-child"><td>Inf Body</td></tr>
                    </tbody>
                    <tbody id="tb-nf-normal">
                        <tr id="tr-nonfinite"><td>Inf Row</td></tr>
                    </tbody>
                </table>
            </div></div></div></div>
        </body></html>"#;
        let ext_doc = html_doc(
            extreme_html,
            Viewport::new(800, 600, 1.0, ColorScheme::Light),
            incremental,
        );
        let ext_tree = ext_doc.build_accessibility_tree();
        for (node_id, node) in &ext_tree.nodes {
            if let Some(rect) = node.bounds() {
                assert_rect_finite(rect, &format!("{at} extreme ({node_id:?})"));
            }
        }
        for ext_id in [
            "t-extreme",
            "t-ext-body",
            "t-ext-row",
            "tb-extreme",
            "tr-extreme",
        ] {
            let dom_id = ext_doc.get_element_by_id(ext_id).expect("exists");
            let ak_node = find_dom_ak_node(&ext_tree, dom_id, &at);
            if let Some(rect) = ak_node.bounds() {
                assert_rect_finite(rect, &format!("{at} #{ext_id}"));
            }
        }
        for nf_id in [
            "t-nonfinite",
            "t-nf-body",
            "t-nf-row",
            "tb-nonfinite",
            "tr-nonfinite",
        ] {
            let dom_id = ext_doc.get_element_by_id(nf_id).expect("exists");
            let ak_node = find_dom_ak_node(&ext_tree, dom_id, &at);
            assert!(
                ak_node.bounds().is_none(),
                "{at}: non-finite transform #{nf_id} must omit AccessKit bounds, got {:?}",
                ak_node.bounds()
            );
        }
    }
}

const GENUINE_DEFECTS_CSS: &str = r#"
    html, body { margin: 0; padding: 0; background: #ffffff; color: #111111; font-size: 13px; }
    #defect-root { position: relative; width: 780px; height: 560px; }
    table { border-collapse: separate; border-spacing: 2px; }
    td { border: 1px solid #333; padding: 4px; background: #ffffff; color: #111111; }
"#;

fn genuine_defects_alongside_table_page() -> Element {
    rsx! {
        style { {GENUINE_DEFECTS_CSS} }
        div { id: "defect-root",
            table { id: "t-defects", style: "position: absolute; left: 20px; top: 20px; width: 320px;",
                tbody { id: "td-body",
                    tr { id: "td-r1",
                        td { id: "td-shifted", style: "position: relative; top: 26px;", "Shifted" }
                        td { id: "td-intra",
                            div { id: "intra-host", style: "position: relative; width: 120px; height: 40px;",
                                div { id: "intra-a", style: "position: absolute; left: 0; top: 0; width: 60px; height: 24px; background: #eeeeee;", "A" }
                                div { id: "intra-b", style: "position: absolute; left: 30px; top: 8px; width: 60px; height: 24px; background: #dddddd;", "B" }
                            }
                        }
                    }
                    tr { id: "td-r2",
                        td { id: "td-target", "Target" }
                        td { id: "td-zero-host",
                            button { id: "zero-inside-cell", style: "width: 0; height: 0; padding: 0; border: 0; overflow: hidden;", "ZeroInCell" }
                        }
                    }
                    tr { id: "td-r3",
                        td { id: "td-r3-c1", "Row 3 A" }
                        td { id: "td-r3-c2", "Row 3 B" }
                    }
                }
            }
            div {
                id: "external-overlay",
                style: "position: absolute; left: 30px; top: 100px; width: 120px; height: 40px; background: #cccccc;",
                "Overlay"
            }
            button {
                id: "zero-outside-table",
                style: "position: absolute; left: 420px; top: 40px; width: 0; height: 0; padding: 0; border: 0; overflow: hidden;",
                "ZeroOutside"
            }
        }
    }
}

#[test]
fn genuine_zero_size_and_overlap_defects_remain_detected_alongside_tables() {
    for incremental in [false, true] {
        let at = mode(incremental);
        let mut session = fixtures::hold(
            "table-defects",
            genuine_defects_alongside_table_page,
            incremental,
        );
        let findings = session.lint().expect("lint succeeds");

        // ZeroSize inside a table cell and outside the table.
        assert!(
            findings
                .iter()
                .any(|f| f.id == "zero-inside-cell" && f.defect == Defect::ZeroSize),
            "{at}: expected ZeroSize on #zero-inside-cell, got {findings:?}"
        );
        assert!(
            findings
                .iter()
                .any(|f| f.id == "zero-outside-table" && f.defect == Defect::ZeroSize),
            "{at}: expected ZeroSize on #zero-outside-table, got {findings:?}"
        );
        // No table row or section falsely flagged as ZeroSize.
        assert!(
            !findings.iter().any(|f| f.defect == Defect::ZeroSize
                && matches!(f.id.as_str(), "td-body" | "td-r1" | "td-r2" | "td-r3")),
            "{at}: table rows/sections must not be falsely flagged ZeroSize, got {findings:?}"
        );

        // Shifted rowspan=1 cell overlaps adjacent row/cell.
        assert!(
            findings.iter().any(|f| f.id == "td-shifted"
                && f.defect == Defect::Overlap
                && matches!(&f.reason, Reason::Overlap { other, .. } if other == "td-r2" || other == "td-target")),
            "{at}: expected Overlap for shifted rowspan=1 cell #td-shifted, got {findings:?}"
        );

        // Intra-cell overlapping siblings remain detected.
        assert!(
            findings.iter().any(|f| f.id == "intra-a"
                && f.defect == Defect::Overlap
                && matches!(&f.reason, Reason::Overlap { other, .. } if other == "intra-b")),
            "{at}: expected Overlap between #intra-a and #intra-b, got {findings:?}"
        );

        // External overlay colliding with the table/row remains detected.
        assert!(
            findings.iter().any(|f| f.defect == Defect::Overlap
                && matches!(&f.reason, Reason::Overlap { other, .. } if other == "external-overlay")),
            "{at}: expected Overlap involving #external-overlay, got {findings:?}"
        );
    }
}

const MUTABLE_TABLE_CSS: &str = r#"
    html, body { margin: 0; padding: 0; background: #ffffff; color: #111111; font-size: 13px; }
    table { margin: 8px; border-collapse: collapse; width: 320px; }
    th, td { border: 1px solid #333; padding: 4px; background: #ffffff; color: #111111; }
    .hidden-row { display: none; }
"#;

fn mutable_table_page() -> Element {
    let mut long_text = use_signal(|| false);
    let mut show_extra_row = use_signal(|| false);
    let mut empty_second_body = use_signal(|| false);
    let mut hide_row = use_signal(|| false);
    let mut tall_sibling = use_signal(|| false);

    rsx! {
        style { {MUTABLE_TABLE_CSS} }
        div { id: "mut-root", style: "width: 780px;",
            div { id: "controls", style: "display: flex; gap: 6px; padding: 4px;",
                button { id: "btn-text", onclick: move |_| long_text.set(true), "GrowText" }
                button { id: "btn-row", onclick: move |_| show_extra_row.toggle(), "ToggleRow" }
                button { id: "btn-empty", onclick: move |_| empty_second_body.set(true), "EmptyBody" }
                button { id: "btn-hide", onclick: move |_| hide_row.toggle(), "ToggleHide" }
                button { id: "btn-sib", onclick: move |_| tall_sibling.set(true), "GrowSib" }
            }
            div {
                id: "mut-sibling",
                style: if tall_sibling() { "height: 60px; width: 320px;" } else { "height: 16px; width: 320px;" },
                "Above"
            }
            table { id: "mut-table",
                thead { id: "mut-head",
                    tr { id: "mut-rh",
                        th { id: "mut-h1", "Name" }
                        th { id: "mut-h2", "Note" }
                    }
                }
                tbody { id: "mut-body1",
                    tr { id: "mut-r1",
                        td { id: "mut-c1",
                            if long_text() {
                                "Expanded text that wraps onto multiple lines inside the first cell"
                            } else {
                                "Short"
                            }
                        }
                        td { id: "mut-c2", "One" }
                    }
                    tr {
                        id: "mut-r2",
                        class: if hide_row() { "hidden-row" } else { "" },
                        td { id: "mut-c3", "Two" }
                        td { id: "mut-c4", "Row 2" }
                    }
                    if show_extra_row() {
                        tr { id: "mut-r-extra",
                            td { id: "mut-ce1", "Added" }
                            td { id: "mut-ce2", "Row" }
                        }
                    }
                }
                tbody { id: "mut-body2",
                    if !empty_second_body() {
                        tr { id: "mut-r3",
                            td { id: "mut-c5", "Second" }
                            td { id: "mut-c6", "Section" }
                        }
                    }
                }
            }
        }
    }
}

fn collect_snapshot_bounds(session: &Session, ids: &[&str]) -> Vec<(String, Option<BoundingRect>)> {
    let snap = session.harness().doc.snapshot();
    ids.iter()
        .map(|&id| (id.to_string(), snap.get(id).map(|n| n.bounds)))
        .collect()
}

#[test]
fn table_incremental_mutations_preserve_bounds_and_lint_parity() {
    let mut full = fixtures::hold("table-mut-full", mutable_table_page, false);
    let mut inc = fixtures::hold("table-mut-inc", mutable_table_page, true);

    let tracked = [
        "mut-head",
        "mut-rh",
        "mut-body1",
        "mut-r1",
        "mut-r2",
        "mut-r-extra",
        "mut-body2",
        "mut-r3",
    ];

    let steps: [(&str, Option<&str>); 8] = [
        ("initial", None),
        ("grow text", Some("btn-text")),
        ("insert extra row", Some("btn-row")),
        ("remove extra row", Some("btn-row")),
        ("empty second tbody", Some("btn-empty")),
        ("hide r2", Some("btn-hide")),
        ("restore r2", Some("btn-hide")),
        ("grow sibling above table", Some("btn-sib")),
    ];

    for (step_name, click_id) in steps {
        if let Some(button_id) = click_id {
            for session in [&mut full, &mut inc] {
                session.harness_mut().click(&format!("#{button_id}"));
                let _ = session.harness_mut().settle();
            }
        }

        let full_bounds = collect_snapshot_bounds(&full, &tracked);
        let inc_bounds = collect_snapshot_bounds(&inc, &tracked);
        assert_eq!(
            full_bounds.len(),
            inc_bounds.len(),
            "{step_name}: tracked count matches"
        );
        for ((id_f, bf), (id_i, bi)) in full_bounds.iter().zip(inc_bounds.iter()) {
            assert_eq!(id_f, id_i);
            match (bf, bi) {
                (Some(a), Some(b)) => assert_bounds_eq(*a, *b, &format!("{step_name} #{id_f}")),
                (None, None) => {}
                other => panic!("{step_name} #{id_f}: presence mismatch {other:?}"),
            }
        }

        // Verify DOM/AccessKit/snapshot agreement on always-present elements.
        for id in ["mut-head", "mut-rh", "mut-body1", "mut-r1"] {
            assert_dom_a11y_snapshot_agree(&full, id, &format!("{step_name} full"));
            assert_dom_a11y_snapshot_agree(&inc, id, &format!("{step_name} inc"));
        }

        let full_findings = full.lint().expect("full lint succeeds");
        let inc_findings = inc.lint().expect("inc lint succeeds");
        assert!(
            full_findings.is_empty(),
            "{step_name}: full mode expected zero lint findings, got {full_findings:?}"
        );
        assert!(
            inc_findings.is_empty(),
            "{step_name}: incremental mode expected zero lint findings, got {inc_findings:?}"
        );
    }

    // Confirm emptied second tbody dropped to zero height with no stale bounds.
    for (label, session) in [("full", &full), ("inc", &inc)] {
        let doc = session.harness().base();
        let tb2 = doc
            .get_element_by_id("mut-body2")
            .expect("mut-body2 exists");
        let l = doc.get_node(tb2).expect("node exists").final_layout();
        assert_eq!(
            l.size.height, 0.0,
            "{label}: emptied tbody must drop to zero height, got {l:?}"
        );
    }
}

const PADDED_INSET_TABLE_CSS: &str = r#"
    html, body { margin: 0; padding: 0; background: #ffffff; color: #111111; font-size: 14px; }
    #t-padded {
        border-collapse: separate;
        border-spacing: 0;
        padding-left: 16px;
        border-left: 4px solid #222222;
        background: #ffffff;
    }
    #t-padded th, #t-padded td {
        padding: 0;
        border: 0;
        height: 24px;
        background: #ffffff;
        color: #111111;
    }
    #t-padded .col-a { width: 80px; }
    #t-padded .col-b { width: 120px; }
"#;

fn padded_left_inset_table_page() -> Element {
    rsx! {
        style { {PADDED_INSET_TABLE_CSS} }
        div { id: "padded-root", style: "width: 780px;",
            table { id: "t-padded",
                thead { id: "tp-head",
                    tr { id: "tp-rh",
                        th { id: "tp-h1", class: "col-a", "A" }
                        th { id: "tp-h2", class: "col-b", "B" }
                    }
                }
                tbody { id: "tp-body",
                    tr { id: "tp-r1",
                        td { id: "tp-c1", class: "col-a", "1" }
                        td { id: "tp-c2", class: "col-b", "2" }
                    }
                }
            }
        }
    }
}

#[test]
fn table_padded_left_inset_row_and_section_width_matches_col_span() {
    for incremental in [false, true] {
        let at = mode(incremental);
        let mut session = fixtures::hold("table-padded", padded_left_inset_table_page, incremental);

        for id in ["tp-head", "tp-rh", "tp-body", "tp-r1"] {
            let final_layout = {
                let doc = session.harness().base();
                let dom_id = doc
                    .get_element_by_id(id)
                    .unwrap_or_else(|| panic!("{at}: #{id} missing from DOM"));
                *doc.get_node(dom_id)
                    .unwrap_or_else(|| panic!("{at}: #{id} missing node"))
                    .final_layout()
            };
            assert!(
                final_layout.location.x > 0.0 && final_layout.location.x >= 20.0 - 0.01,
                "{at}: #{id} must have positive left inset from padding+border, got {final_layout:?}"
            );
            assert!(
                (final_layout.size.width - 200.0).abs() <= 0.01,
                "{at}: #{id} final_layout width must equal col_end - col_start (200.0), got {final_layout:?}"
            );

            let rect = assert_dom_a11y_snapshot_agree(&session, id, &at);
            assert!(
                (rect.width - 200.0).abs() <= TOLERANCE,
                "{at}: #{id} client/a11y/snapshot width must equal 200.0, got {rect:?}"
            );
        }

        let findings = session.lint().expect("lint succeeds on padded table");
        assert!(
            findings.is_empty(),
            "{at}: expected zero lint findings on padded table, got {findings:?}"
        );
    }
}
