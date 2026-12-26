//! Accessibility-tree mapping for ARIA live regions (`aria-live`, `aria-busy`), finite numeric
//! range attributes (`aria-valuenow`, `aria-valuemin`, `aria-valuemax` on `spinbutton` and ARIA
//! range roles), `aria-activedescendant`, and HTML-AAM 1.0 contextual landmark roles (`<header>`,
//! `<footer>`, and named `<section>`), verified in both layout modes at a fixed 800 × 600 viewport.
//!
//! <https://www.w3.org/TR/wai-aria-1.2/#aria-live>
//! <https://www.w3.org/TR/wai-aria-1.2/#aria-busy>
//! <https://www.w3.org/TR/wai-aria-1.2/#spinbutton>
//! <https://www.w3.org/TR/wai-aria-1.2/#aria-activedescendant>
//! <https://www.w3.org/TR/html-aam-1.0/#el-header>
//! <https://www.w3.org/TR/html-aam-1.0/#el-footer>
//! <https://www.w3.org/TR/html-aam-1.0/#el-section>

use ::keyboard_types::Key;
use accesskit::{Live, Node as AccessKitNode, NodeId, Role, TreeUpdate};
use blitz_dom::{Document, DocumentConfig, local_name};
use blitz_html::{HtmlDocument, HtmlProvider};
use blitz_traits::shell::{ColorScheme, Viewport};
use dioxus::prelude::*;
use std::sync::Arc;

mod fixtures;

const UNRECOGNIZED: &str = "zqx-no-such-value";
const LONG_PART: &str = "long-value-";

fn page(html: &str, incremental: bool) -> HtmlDocument {
    let mut doc = HtmlDocument::from_html(
        html,
        DocumentConfig {
            viewport: Some(Viewport::new(800, 600, 1.0, ColorScheme::Light)),
            html_parser_provider: Some(Arc::new(HtmlProvider) as _),
            ..Default::default()
        },
    );
    doc.set_incremental_layout(incremental);
    doc.resolve_at_frame_time();
    doc
}

#[track_caller]
fn find_node<'a>(doc: &HtmlDocument, tree: &'a TreeUpdate, id: &str) -> &'a AccessKitNode {
    let dom_id = doc
        .get_element_by_id(id)
        .unwrap_or_else(|| panic!("fixture holds #{id}"));
    tree.nodes
        .iter()
        .find(|(tree_id, _)| *tree_id == NodeId(dom_id.as_u64()))
        .map(|(_, node)| node)
        .unwrap_or_else(|| panic!("accessibility tree keeps #{id}"))
}

#[track_caller]
fn dom_tree_id(doc: &HtmlDocument, id: &str) -> NodeId {
    NodeId(
        doc.get_element_by_id(id)
            .unwrap_or_else(|| panic!("fixture holds #{id}"))
            .as_u64(),
    )
}

#[test]
fn aria_live_reads_closed_set_and_ignores_invalid_or_long_values() {
    let long = LONG_PART.repeat(500);
    assert_eq!(long.chars().count(), 5_500);
    let rows: [(Option<&str>, Option<Live>); 10] = [
        (Some("off"), Some(Live::Off)),
        (Some("polite"), Some(Live::Polite)),
        (Some("assertive"), Some(Live::Assertive)),
        (Some(" polite "), Some(Live::Polite)),
        (Some("\toff\n"), Some(Live::Off)),
        (Some("POLITE"), None),
        (Some("Assertive"), None),
        (Some(""), None),
        (Some(UNRECOGNIZED), None),
        (Some(long.as_str()), None),
    ];
    let body: String = rows
        .iter()
        .enumerate()
        .map(|(idx, (value, _))| match value {
            Some(v) => format!(r#"<div id="live-{idx}" aria-live="{v}"></div>"#),
            None => format!(r#"<div id="live-{idx}"></div>"#),
        })
        .collect();
    let html = format!("<html><body><div id=\"absent\"></div>{body}</body></html>");

    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let doc = page(&html, incremental);
        let tree = doc.build_accessibility_tree();
        assert_eq!(
            find_node(&doc, &tree, "absent").live(),
            None,
            "{mode}: absent aria-live"
        );
        for (idx, (_, expected)) in rows.iter().enumerate() {
            assert_eq!(
                find_node(&doc, &tree, &format!("live-{idx}")).live(),
                *expected,
                "{mode}: row {idx}"
            );
        }
        let debug = format!("{tree:?}");
        assert!(
            !debug.contains(UNRECOGNIZED) && !debug.contains(LONG_PART),
            "{mode}: untrusted aria-live text must not appear in tree"
        );
    }
}

#[test]
fn aria_busy_sets_flag_strictly_for_trimmed_lowercase_true() {
    let long = LONG_PART.repeat(500);
    let rows: [(Option<&str>, bool); 8] = [
        (Some("true"), true),
        (Some(" true "), true),
        (Some("false"), false),
        (Some("TRUE"), false),
        (Some(""), false),
        (Some("   "), false),
        (Some(UNRECOGNIZED), false),
        (Some(long.as_str()), false),
    ];
    let body: String = rows
        .iter()
        .enumerate()
        .map(|(idx, (value, _))| match value {
            Some(v) => format!(r#"<div id="busy-{idx}" aria-busy="{v}"></div>"#),
            None => format!(r#"<div id="busy-{idx}"></div>"#),
        })
        .collect();
    let html = format!("<html><body><div id=\"absent\"></div>{body}</body></html>");

    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let doc = page(&html, incremental);
        let tree = doc.build_accessibility_tree();
        assert!(
            !find_node(&doc, &tree, "absent").is_busy(),
            "{mode}: absent"
        );
        for (idx, (_, expected)) in rows.iter().enumerate() {
            assert_eq!(
                find_node(&doc, &tree, &format!("busy-{idx}")).is_busy(),
                *expected,
                "{mode}: row {idx}"
            );
        }
        let debug = format!("{tree:?}");
        assert!(
            !debug.contains(UNRECOGNIZED) && !debug.contains(LONG_PART),
            "{mode}: untrusted aria-busy text must not appear in tree"
        );
    }
}

#[test]
fn spinbutton_and_range_roles_expose_finite_numeric_values_and_omit_invalid() {
    let long = LONG_PART.repeat(500);
    let html = format!(
        r#"<html><body>
            <div id="spin" role="spinbutton" aria-valuenow=" 42 " aria-valuemin="-10.5" aria-valuemax="1.5e2"></div>
            <div id="neg-zero" role="spinbutton" aria-valuenow="-0.0" aria-valuemin="-0" aria-valuemax="10"></div>
            <div id="partial" role="spinbutton" aria-valuenow="7.25"></div>
            <div id="slider" role="slider" aria-valuenow="50" aria-valuemin="0" aria-valuemax="100"></div>
            <div id="progress" role="progressbar" aria-valuenow="30" aria-valuemin="0" aria-valuemax="100"></div>
            <div id="scrollbar" role="scrollbar" aria-valuenow="12" aria-valuemin="0" aria-valuemax="200"></div>
            <meter id="meter" aria-valuenow="0.75" aria-valuemin="0" aria-valuemax="1"></meter>
            <div id="bad-nan" role="spinbutton" aria-valuenow="NaN" aria-valuemin="Infinity" aria-valuemax="-Infinity"></div>
            <div id="bad-overflow" role="spinbutton" aria-valuenow="1e309" aria-valuemin="-1e309" aria-valuemax="{UNRECOGNIZED}"></div>
            <div id="bad-long" role="spinbutton" aria-valuenow="{long}" aria-valuemin="" aria-valuemax="   "></div>
            <div id="mixed-valid" role="spinbutton" aria-valuenow="15" aria-valuemin="NaN" aria-valuemax="30"></div>
        </body></html>"#
    );

    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let doc = page(&html, incremental);
        let tree = doc.build_accessibility_tree();

        let spin = find_node(&doc, &tree, "spin");
        assert_eq!(spin.role(), Role::SpinButton, "{mode}");
        assert_eq!(spin.numeric_value(), Some(42.0), "{mode}");
        assert_eq!(spin.min_numeric_value(), Some(-10.5), "{mode}");
        assert_eq!(spin.max_numeric_value(), Some(150.0), "{mode}");

        let neg_zero = find_node(&doc, &tree, "neg-zero");
        let now = neg_zero.numeric_value().expect("neg-zero valuenow");
        let min = neg_zero.min_numeric_value().expect("neg-zero valuemin");
        assert!(now == 0.0 && now.is_sign_positive(), "{mode}: +0.0");
        assert!(min == 0.0 && min.is_sign_positive(), "{mode}: +0.0");
        assert_eq!(neg_zero.max_numeric_value(), Some(10.0), "{mode}");

        let partial = find_node(&doc, &tree, "partial");
        assert_eq!(partial.numeric_value(), Some(7.25), "{mode}");
        assert_eq!(partial.min_numeric_value(), None, "{mode}");
        assert_eq!(partial.max_numeric_value(), None, "{mode}");

        let expected_roles = [
            ("slider", Role::Slider, (50.0, 0.0, 100.0)),
            ("progress", Role::ProgressIndicator, (30.0, 0.0, 100.0)),
            ("scrollbar", Role::ScrollBar, (12.0, 0.0, 200.0)),
            ("meter", Role::Meter, (0.75, 0.0, 1.0)),
        ];
        for (id, role, (now, min, max)) in expected_roles {
            let node = find_node(&doc, &tree, id);
            assert_eq!(node.role(), role, "{mode}: #{id}");
            assert_eq!(node.numeric_value(), Some(now), "{mode}: #{id}");
            assert_eq!(node.min_numeric_value(), Some(min), "{mode}: #{id}");
            assert_eq!(node.max_numeric_value(), Some(max), "{mode}: #{id}");
        }

        for id in ["bad-nan", "bad-overflow", "bad-long"] {
            let node = find_node(&doc, &tree, id);
            assert_eq!(node.numeric_value(), None, "{mode}: #{id}");
            assert_eq!(node.min_numeric_value(), None, "{mode}: #{id}");
            assert_eq!(node.max_numeric_value(), None, "{mode}: #{id}");
        }

        let mixed = find_node(&doc, &tree, "mixed-valid");
        assert_eq!(mixed.numeric_value(), Some(15.0), "{mode}");
        assert_eq!(mixed.min_numeric_value(), None, "{mode}");
        assert_eq!(mixed.max_numeric_value(), Some(30.0), "{mode}");

        let debug = format!("{tree:?}");
        assert!(
            !debug.contains(UNRECOGNIZED) && !debug.contains(LONG_PART),
            "{mode}: untrusted range text must not appear in tree"
        );
    }
}

#[test]
fn non_range_roles_and_native_range_input_omit_accesskit_numeric_values() {
    let html = r#"<html><body>
        <div id="plain" aria-valuenow="5" aria-valuemin="0" aria-valuemax="10"></div>
        <button id="btn" aria-valuenow="5" aria-valuemin="0" aria-valuemax="10">Go</button>
        <div id="textbox" role="textbox" aria-valuenow="5" aria-valuemin="0" aria-valuemax="10"></div>
        <input id="native-range" type="range" min="0" max="10" value="4">
    </body></html>"#;

    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let doc = page(html, incremental);
        let tree = doc.build_accessibility_tree();

        for id in ["plain", "btn", "textbox"] {
            let node = find_node(&doc, &tree, id);
            assert_eq!(node.numeric_value(), None, "{mode}: #{id}");
            assert_eq!(node.min_numeric_value(), None, "{mode}: #{id}");
            assert_eq!(node.max_numeric_value(), None, "{mode}: #{id}");
        }

        let range = find_node(&doc, &tree, "native-range");
        assert_eq!(range.role(), Role::Slider, "{mode}: native range role");
        assert_eq!(range.numeric_value(), None, "{mode}: native range value");
        assert_eq!(range.min_numeric_value(), None, "{mode}: native range min");
        assert_eq!(range.max_numeric_value(), None, "{mode}: native range max");
    }
}

#[test]
fn aria_activedescendant_resolves_valid_descendant_and_external_controlled_targets() {
    let html = r#"<html><body>
        <div id="list" role="listbox" tabindex="0" aria-activedescendant="  opt-b  ">
            <div id="opt-a" role="option">Alpha</div>
            <div id="opt-b" role="option">Beta</div>
        </div>
        <input id="combo" role="combobox" aria-controls="popup" aria-activedescendant="ext-opt">
        <div id="popup" role="listbox">
            <div id="ext-opt" role="option">External</div>
        </div>
    </body></html>"#;

    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let mut doc = page(html, incremental);
        let list_id = doc.get_element_by_id("list").expect("listbox");
        let combo_id = doc.get_element_by_id("combo").expect("combobox");
        let opt_b = dom_tree_id(&doc, "opt-b");
        let ext_opt = dom_tree_id(&doc, "ext-opt");

        doc.set_focus_to(list_id);
        doc.resolve_at_frame_time();
        let tree = doc.build_accessibility_tree();
        assert_eq!(
            tree.focus,
            NodeId(list_id.as_u64()),
            "{mode}: focus stays on listbox"
        );
        assert_eq!(
            find_node(&doc, &tree, "list").active_descendant(),
            Some(opt_b),
            "{mode}: trimmed descendant target resolves"
        );
        assert_eq!(
            find_node(&doc, &tree, "combo").active_descendant(),
            Some(ext_opt),
            "{mode}: non-descendant controlled target resolves"
        );

        doc.set_focus_to(combo_id);
        doc.resolve_at_frame_time();
        let tree = doc.build_accessibility_tree();
        assert_eq!(
            tree.focus,
            NodeId(combo_id.as_u64()),
            "{mode}: focus stays on combobox"
        );
        assert_eq!(
            find_node(&doc, &tree, "combo").active_descendant(),
            Some(ext_opt),
            "{mode}: combobox active_descendant preserved under focus"
        );
    }
}

#[test]
fn aria_activedescendant_ignores_self_missing_invalid_and_excluded_targets() {
    let cases = [
        ("self-ref", "owner"),
        ("missing", "no-such-id"),
        ("empty", ""),
        ("whitespace", "   \t "),
        ("multi-token", "valid-opt other-opt"),
        ("display-none", "t-none"),
        ("display-none-child", "t-none-child"),
        ("hidden", "t-hidden"),
        ("hidden-child", "t-hidden-child"),
        ("vis-hidden", "t-vis-hidden"),
        ("vis-collapse", "t-vis-collapse"),
        ("inert", "t-inert"),
        ("inert-child", "t-inert-child"),
        ("aria-hidden", "t-aria-hidden"),
        ("aria-hidden-child", "t-aria-hidden-child"),
    ];

    for incremental in [false, true] {
        for (label, target) in cases {
            let mode = format!("incremental={incremental}, case={label}");
            let html = format!(
                r#"<html><body>
                    <div id="owner" role="listbox" tabindex="0" aria-activedescendant="{target}">
                        <div id="valid-opt" role="option">Valid</div>
                        <div id="other-opt" role="option">Other</div>
                        <div id="t-none" role="option" style="display: none;">
                            <div id="t-none-child" role="option">Child</div>
                        </div>
                        <div id="t-hidden" role="option" hidden>
                            <div id="t-hidden-child" role="option">Child</div>
                        </div>
                        <div id="t-vis-hidden" role="option" style="visibility: hidden;">VH</div>
                        <div id="t-vis-collapse" role="option" style="visibility: collapse;">VC</div>
                        <div id="t-inert" role="option" inert>
                            <div id="t-inert-child" role="option">Child</div>
                        </div>
                        <div id="t-aria-hidden" role="option" aria-hidden="true">
                            <div id="t-aria-hidden-child" role="option" aria-hidden="false">Child</div>
                        </div>
                    </div>
                </body></html>"#
            );
            let mut doc = page(&html, incremental);
            let owner = doc.get_element_by_id("owner").expect("owner");
            doc.set_focus_to(owner);
            doc.resolve_at_frame_time();

            let tree = doc.build_accessibility_tree();
            assert_eq!(
                tree.focus,
                NodeId(owner.as_u64()),
                "{mode}: focus remains on owner"
            );
            assert_eq!(
                find_node(&doc, &tree, "owner").active_descendant(),
                None,
                "{mode}: excluded/invalid target must be ignored"
            );
        }
    }
}

#[test]
fn aria_activedescendant_uses_dom_first_match_for_duplicate_ids() {
    let both_visible = r#"<html><body>
        <div id="list" role="listbox" aria-activedescendant="dup">
            <div id="dup" role="option" data-which="first">First</div>
            <div id="dup" role="option" data-which="second">Second</div>
        </div>
    </body></html>"#;

    let first_hidden = r#"<html><body>
        <div id="list" role="listbox" aria-activedescendant="dup">
            <div id="dup" role="option" hidden>First hidden</div>
            <div id="dup" role="option">Second visible</div>
        </div>
    </body></html>"#;

    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let doc = page(both_visible, incremental);
        let first = doc
            .query_selector(r#"[data-which="first"]"#)
            .ok()
            .flatten()
            .expect("first duplicate");
        let second = doc
            .query_selector(r#"[data-which="second"]"#)
            .ok()
            .flatten()
            .expect("second duplicate");
        assert_ne!(first, second);
        let tree = doc.build_accessibility_tree();
        assert_eq!(
            find_node(&doc, &tree, "list").active_descendant(),
            Some(NodeId(first.as_u64())),
            "{mode}: DOM first match resolves"
        );

        let doc_hidden = page(first_hidden, incremental);
        let tree_hidden = doc_hidden.build_accessibility_tree();
        assert_eq!(
            find_node(&doc_hidden, &tree_hidden, "list").active_descendant(),
            None,
            "{mode}: hidden first match returns None instead of falling through to second"
        );
    }
}

fn select_and_listbox_page() -> Element {
    rsx! {
        div { id: "fx-root",
            div {
                id: "fx-list",
                role: "listbox",
                tabindex: "0",
                "aria-activedescendant": "fx-opt-2",
                div { id: "fx-opt-1", role: "option", "One" }
                div { id: "fx-opt-2", role: "option", "Two" }
            }
            select {
                id: "fx-select",
                "aria-activedescendant": "fx-sel-b",
                option { id: "fx-sel-a", value: "a", selected: true, "Alpha" }
                option { id: "fx-sel-b", value: "b", "Beta" }
            }
        }
    }
}

#[test]
fn native_select_active_descendant_and_snapshot_highlighted_exclusivity() {
    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let mut harness = fixtures::boot(select_and_listbox_page, incremental);
        let list_id = harness.node("#fx-list");
        let opt2_id = harness.node("#fx-opt-2");
        let select_id = harness.node("#fx-select");
        let sel_a_id = harness.node("#fx-sel-a");

        assert_eq!(
            harness
                .base()
                .get_node(select_id)
                .and_then(|n| n.attr(local_name!("aria-activedescendant"))),
            Some("fx-sel-b"),
            "{mode}: select fixture carries author aria-activedescendant"
        );
        assert!(
            harness.base().open_select().is_none(),
            "{mode}: select starts closed"
        );

        let read_ad = |tree: &TreeUpdate, id: blitz_dom::NodeId| {
            tree.nodes
                .iter()
                .find(|(tree_id, _)| *tree_id == NodeId(id.as_u64()))
                .and_then(|(_, node)| node.active_descendant())
        };

        let closed_tree = {
            let doc: &dyn Document = &harness.doc;
            doc.accessibility_tree()
        };
        assert_eq!(
            read_ad(&closed_tree, list_id),
            Some(NodeId(opt2_id.as_u64())),
            "{mode}: listbox exposes active_descendant"
        );
        assert_eq!(
            read_ad(&closed_tree, select_id),
            None,
            "{mode}: closed native select ignores author aria-activedescendant"
        );
        let closed_snap = harness.doc.snapshot();
        assert!(
            closed_snap.nodes().all(|node| !node.state.highlighted),
            "{mode}: closed select highlights nothing in snapshot"
        );

        harness.click("#fx-select");
        assert_eq!(
            harness.base().open_select(),
            Some(select_id),
            "{mode}: click opens native select"
        );

        let open_tree = {
            let doc: &dyn Document = &harness.doc;
            doc.accessibility_tree()
        };
        assert_eq!(
            read_ad(&open_tree, list_id),
            Some(NodeId(opt2_id.as_u64())),
            "{mode}: listbox keeps its active_descendant"
        );
        assert_eq!(
            read_ad(&open_tree, select_id),
            Some(NodeId(sel_a_id.as_u64())),
            "{mode}: open native select uses engine current option, not author attribute"
        );
        let open_snap = harness.doc.snapshot();
        let highlighted: Vec<&str> = open_snap
            .nodes()
            .filter(|node| node.state.highlighted)
            .map(|node| node.id.as_str())
            .collect();
        assert_eq!(
            highlighted,
            vec!["fx-sel-a"],
            "{mode}: snapshot highlighted is exclusive to open select option"
        );
    }
}

#[test]
fn header_and_footer_map_to_banner_and_contentinfo_only_outside_scoping_ancestors() {
    let html = r#"<html><body>
        <header id="top-h">Top header</header>
        <footer id="top-f">Top footer</footer>
        <div>
            <header id="div-h">Wrapped header</header>
            <footer id="div-f">Wrapped footer</footer>
        </div>
        <main>
            <header id="in-main-h"></header>
            <div><footer id="in-main-f"></footer></div>
        </main>
        <article>
            <header id="in-article-h"></header>
            <footer id="in-article-f"></footer>
        </article>
        <aside>
            <header id="in-aside-h"></header>
            <footer id="in-aside-f"></footer>
        </aside>
        <nav>
            <header id="in-nav-h"></header>
            <footer id="in-nav-f"></footer>
        </nav>
        <section>
            <header id="in-unnamed-sec-h"></header>
            <footer id="in-unnamed-sec-f"></footer>
        </section>
        <section aria-label="Named">
            <header id="in-named-sec-h"></header>
            <footer id="in-named-sec-f"></footer>
        </section>
        <div role="main"><header id="in-rmain-h"></header><footer id="in-rmain-f"></footer></div>
        <div role="article"><div><header id="in-rarticle-h"></header><footer id="in-rarticle-f"></footer></div></div>
        <div role="complementary"><header id="in-rcomp-h"></header><footer id="in-rcomp-f"></footer></div>
        <div role="navigation"><header id="in-rnav-h"></header><footer id="in-rnav-f"></footer></div>
        <div role="region"><header id="in-rregion-h"></header><footer id="in-rregion-f"></footer></div>
    </body></html>"#;

    let expected = [
        ("top-h", Role::Banner),
        ("top-f", Role::ContentInfo),
        ("div-h", Role::Banner),
        ("div-f", Role::ContentInfo),
        ("in-main-h", Role::Header),
        ("in-main-f", Role::Footer),
        ("in-article-h", Role::Header),
        ("in-article-f", Role::Footer),
        ("in-aside-h", Role::Header),
        ("in-aside-f", Role::Footer),
        ("in-nav-h", Role::Header),
        ("in-nav-f", Role::Footer),
        ("in-unnamed-sec-h", Role::Header),
        ("in-unnamed-sec-f", Role::Footer),
        ("in-named-sec-h", Role::Header),
        ("in-named-sec-f", Role::Footer),
        ("in-rmain-h", Role::Header),
        ("in-rmain-f", Role::Footer),
        ("in-rarticle-h", Role::Header),
        ("in-rarticle-f", Role::Footer),
        ("in-rcomp-h", Role::Header),
        ("in-rcomp-f", Role::Footer),
        ("in-rnav-h", Role::Header),
        ("in-rnav-f", Role::Footer),
        ("in-rregion-h", Role::Header),
        ("in-rregion-f", Role::Footer),
    ];

    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let doc = page(html, incremental);
        let tree = doc.build_accessibility_tree();
        for (id, role) in expected {
            assert_eq!(find_node(&doc, &tree, id).role(), role, "{mode}: #{id}");
        }
    }
}

#[test]
fn section_promotes_to_region_only_with_author_supplied_accessible_name() {
    let html = r#"<html><body>
        <h2 id="lbl-vis">Visible title</h2>
        <span id="lbl-hid" hidden>Hidden title</span>
        <span id="lbl-empty">   </span>

        <section id="sec-labelledby" aria-labelledby="lbl-vis"><p>Body</p></section>
        <section id="sec-labelledby-hidden" aria-labelledby="lbl-hid"></section>
        <section id="sec-labelledby-dangling" aria-labelledby="no-such-label"><p>Body</p></section>
        <section id="sec-labelledby-empty" aria-labelledby="lbl-empty"><p>Body</p></section>
        <section id="sec-labelledby-fallback" aria-labelledby="lbl-empty" aria-label="Fallback"></section>
        <section id="sec-aria-label" aria-label="Overview"></section>
        <section id="sec-aria-label-blank" aria-label="   "></section>
        <section id="sec-title" title="SummaryText"></section>
        <section id="sec-title-blank" title="   "></section>
        <section id="sec-descendant-heading"><h2>Heading</h2><p>Paragraph</p></section>
        <section id="sec-direct-text">Direct text content</section>
    </body></html>"#;

    let expected = [
        ("sec-labelledby", Role::Region),
        ("sec-labelledby-hidden", Role::Region),
        ("sec-labelledby-dangling", Role::Section),
        ("sec-labelledby-empty", Role::Section),
        ("sec-labelledby-fallback", Role::Region),
        ("sec-aria-label", Role::Region),
        ("sec-aria-label-blank", Role::Section),
        ("sec-title", Role::Region),
        ("sec-title-blank", Role::Section),
        ("sec-descendant-heading", Role::Section),
        ("sec-direct-text", Role::Section),
    ];

    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let doc = page(html, incremental);
        let tree = doc.build_accessibility_tree();
        for (id, role) in expected {
            assert_eq!(find_node(&doc, &tree, id).role(), role, "{mode}: #{id}");
        }
        let titled = find_node(&doc, &tree, "sec-title");
        assert_eq!(
            titled.label(),
            None,
            "{mode}: title attribute promotes role without emitting title text onto label()"
        );
        let debug = format!("{tree:?}");
        assert!(
            !debug.contains("SummaryText"),
            "{mode}: title text must not leak into AccessKit tree"
        );
    }
}

#[test]
fn explicit_role_attribute_takes_precedence_over_landmark_and_section_mapping() {
    let html = r#"<html><body>
        <header id="h-group" role="group"></header>
        <footer id="f-nav" role="navigation"></footer>
        <main>
            <header id="nested-h-banner" role="banner"></header>
            <footer id="nested-f-info" role="contentinfo"></footer>
        </main>
        <section id="s-group" role="group" aria-label="Named"></section>
        <section id="s-region" role="region"></section>
        <section id="s-invalid-named" role="not-a-valid-role" aria-label="Named"></section>
    </body></html>"#;

    let expected = [
        ("h-group", Role::Group),
        ("f-nav", Role::Navigation),
        ("nested-h-banner", Role::Banner),
        ("nested-f-info", Role::ContentInfo),
        ("s-group", Role::Group),
        ("s-region", Role::Region),
        ("s-invalid-named", Role::Region),
    ];

    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let doc = page(html, incremental);
        let tree = doc.build_accessibility_tree();
        for (id, role) in expected {
            assert_eq!(find_node(&doc, &tree, id).role(), role, "{mode}: #{id}");
        }
    }
}

fn dioxus_landmark_and_key_page() -> Element {
    let mut key_log = use_signal(String::new);
    rsx! {
        style { {"#app-root { display: block; }"} }
        div {
            id: "app-root",
            onkeydown: move |e| key_log.write().push_str(&format!("down:{};", e.key())),
            onkeyup: move |e| key_log.write().push_str(&format!("up:{};", e.key())),
            header { id: "dx-top-header", "Top header" }
            main { id: "dx-app-main",
                header { id: "dx-nested-header", "Nested header" }
                footer { id: "dx-nested-footer", "Nested footer" }
                header { id: "dx-nested-banner", role: "banner", "Override banner" }
                footer { id: "dx-nested-contentinfo", role: "contentinfo", "Override contentinfo" }
                output { id: "dx-key-log", "{key_log}" }
            }
            header { id: "dx-top-group", role: "group", "Override group" }
            footer { id: "dx-top-nav", role: "navigation", "Override nav" }
            footer { id: "dx-top-footer", "Top footer" }
        }
    }
}

#[track_caller]
fn find_author_node<'a>(tree: &'a TreeUpdate, author_id: &str) -> &'a AccessKitNode {
    tree.nodes
        .iter()
        .find(|(_, node)| node.author_id() == Some(author_id))
        .map(|(_, node)| node)
        .unwrap_or_else(|| panic!("accessibility tree keeps author_id={author_id}"))
}

#[test]
fn dioxus_mount_root_generic_container_promotes_landmarks_and_preserves_unfocused_keys() {
    let expected = [
        ("main", Role::GenericContainer),
        ("dx-top-header", Role::Banner),
        ("dx-top-footer", Role::ContentInfo),
        ("dx-app-main", Role::Main),
        ("dx-nested-header", Role::Header),
        ("dx-nested-footer", Role::Footer),
        ("dx-nested-banner", Role::Banner),
        ("dx-nested-contentinfo", Role::ContentInfo),
        ("dx-top-group", Role::Group),
        ("dx-top-nav", Role::Navigation),
    ];

    let mut mode_outputs = Vec::new();
    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let mut harness = fixtures::boot(dioxus_landmark_and_key_page, incremental);
        let main_dom_id = harness.node("#main");
        let tree = harness.doc.accessibility_tree();

        let main_node = tree
            .nodes
            .iter()
            .find(|(tree_id, _)| *tree_id == NodeId(main_dom_id.as_u64()))
            .map(|(_, node)| node)
            .expect("accessibility tree keeps #main");
        assert_eq!(
            main_node.role(),
            Role::GenericContainer,
            "{mode}: #main role"
        );
        assert_eq!(
            main_node.author_id(),
            Some("main"),
            "{mode}: #main author_id"
        );

        for (id, role) in expected {
            assert_eq!(find_author_node(&tree, id).role(), role, "{mode}: #{id}");
        }

        let main_landmarks: Vec<Option<&str>> = tree
            .nodes
            .iter()
            .filter(|(_, node)| node.role() == Role::Main)
            .map(|(_, node)| node.author_id())
            .collect();
        assert_eq!(
            main_landmarks,
            vec![Some("dx-app-main")],
            "{mode}: app-authored <main> is the sole Role::Main landmark"
        );

        let boot_snapshot = harness.doc.snapshot().to_text();
        assert_eq!(
            harness.base().focused_node_id(),
            None,
            "{mode}: unfocused at boot"
        );
        harness.press(Key::Character("g".into()));
        assert_eq!(
            harness.text_content("#dx-key-log"),
            "down:g;up:g;",
            "{mode}: unfocused keydown/keyup reach app root under <div id=\"main\">"
        );
        let after_key_snapshot = harness.doc.snapshot().to_text();
        mode_outputs.push((boot_snapshot, after_key_snapshot));
    }

    assert_eq!(
        mode_outputs[0], mode_outputs[1],
        "incremental=false and incremental=true snapshots match byte-for-byte"
    );
}
