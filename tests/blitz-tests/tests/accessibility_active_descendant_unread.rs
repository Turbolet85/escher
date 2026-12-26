//! A focused `role="listbox"` stating `aria-activedescendant` keeps `TreeUpdate::focus` on the
//! listbox in both layout modes: invalid, self, missing, empty, `hidden`, `display: none`,
//! `aria-hidden="true"`, and `inert` targets leave `active_descendant()` unset (`None`), while a
//! valid built non-inert target resolves to that option's node id.
//!
//! <https://www.w3.org/TR/wai-aria-1.2/#aria-activedescendant>

use accesskit::NodeId;
use blitz_dom::DocumentConfig;
use blitz_html::{HtmlDocument, HtmlProvider};
use blitz_traits::shell::{ColorScheme, Viewport};
use std::sync::Arc;

const LIST: &str = r#"<html><body>
    <div id="list" role="listbox" aria-label="People" tabindex="0" aria-activedescendant="second">
        <div id="first" role="option" aria-selected="false">First</div>
        <div id="second" role="option" aria-selected="true">Second</div>
    </div>
</body></html>"#;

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

#[test]
fn a_focused_listbox_reads_focus_and_no_active_descendant() {
    let excluded_targets = [
        "missing",
        "",
        "list",
        "opt-hidden",
        "opt-none",
        "opt-aria-hidden",
        "opt-inert",
    ];
    for incremental in [false, true] {
        for target in excluded_targets {
            let mode = format!("incremental={incremental}, target={target:?}");
            let html = format!(
                r#"<html><body>
                    <div id="list" role="listbox" aria-label="People" tabindex="0" aria-activedescendant="{target}">
                        <div id="first" role="option" aria-selected="false">First</div>
                        <div id="opt-hidden" role="option" hidden>Hidden</div>
                        <div id="opt-none" role="option" style="display: none;">None</div>
                        <div id="opt-aria-hidden" role="option" aria-hidden="true">AriaHidden</div>
                        <div id="opt-inert" role="option" inert>Inert</div>
                    </div>
                </body></html>"#
            );
            let mut doc = page(&html, incremental);
            let list = doc
                .get_element_by_id("list")
                .unwrap_or_else(|| panic!("{mode}: the page holds list"));
            assert!(
                doc.get_node(list)
                    .and_then(|node| node.attr(blitz_dom::local_name!("aria-activedescendant")))
                    == Some(target),
                "{mode}: the listbox carries the attribute"
            );
            assert!(
                doc.get_node(list).is_some_and(|node| node.is_focussable()),
                "{mode}: the listbox takes focus"
            );
            doc.set_focus_to(list);
            doc.resolve_at_frame_time();

            let tree = doc.build_accessibility_tree();
            assert_eq!(
                tree.focus,
                NodeId(list.as_u64()),
                "{mode}: the tree's focus is the listbox"
            );
            let node = tree
                .nodes
                .iter()
                .find(|(id, _)| *id == NodeId(list.as_u64()))
                .map(|(_, node)| node)
                .unwrap_or_else(|| panic!("{mode}: the tree keeps the listbox"));
            assert!(
                node.active_descendant().is_none(),
                "{mode}: excluded target leaves active_descendant unset"
            );
        }
    }
}

#[test]
fn a_focused_listbox_reads_focus_and_valid_active_descendant() {
    for incremental in [false, true] {
        let mode = format!("incremental={incremental}");
        let mut doc = page(LIST, incremental);
        let [list, second] = ["list", "second"].map(|id| {
            doc.get_element_by_id(id)
                .unwrap_or_else(|| panic!("{mode}: the page holds {id:?}"))
        });
        assert!(
            doc.get_node(list)
                .and_then(|node| node.attr(blitz_dom::local_name!("aria-activedescendant")))
                == Some("second"),
            "{mode}: the listbox states its active descendant"
        );
        assert!(
            doc.get_node(list).is_some_and(|node| node.is_focussable()),
            "{mode}: the listbox takes focus"
        );
        doc.set_focus_to(list);
        doc.resolve_at_frame_time();

        let tree = doc.build_accessibility_tree();
        assert_eq!(
            tree.focus,
            NodeId(list.as_u64()),
            "{mode}: the tree's focus stays on the listbox"
        );
        let node = tree
            .nodes
            .iter()
            .find(|(id, _)| *id == NodeId(list.as_u64()))
            .map(|(_, node)| node)
            .unwrap_or_else(|| panic!("{mode}: the tree keeps the listbox"));
        assert!(
            node.children().contains(&NodeId(second.as_u64())),
            "{mode}: the option is a child of the listbox in the tree"
        );
        assert_eq!(
            node.active_descendant(),
            Some(NodeId(second.as_u64())),
            "{mode}: valid option resolves as active_descendant"
        );
    }
}
