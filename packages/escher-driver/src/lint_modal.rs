//! Active modal overlay subtree root resolution for visual lint overlap exemption.

use blitz_test_harness::Harness;
use dioxus_native_dom::{DioxusDocument, NodeId, is_dialog_role};

use super::Entry;

/// Strict ARIA `aria-modal` true token check: ASCII-trimmed exact lowercase `"true"` only.
fn is_aria_modal_true(value: Option<&str>) -> bool {
    value.map(str::trim_ascii) == Some("true")
}

/// Whether `element` or any ancestor along its DOM parent chain carries `hidden`, `inert`, or
/// ASCII-trimmed `aria-hidden="true"`, or fails to resolve.
fn is_hidden_or_inert(harness: &Harness<DioxusDocument>, element: NodeId) -> bool {
    let doc = harness.base();
    let mut current = Some(element);
    while let Some(id) = current {
        let Some(node) = doc.get_node(id) else {
            return true;
        };
        if let Some(el) = node.element_data()
            && (el.attr_str("hidden").is_some()
                || el.attr_str("inert").is_some()
                || el.attr_str("aria-hidden").map(str::trim_ascii) == Some("true"))
        {
            return true;
        }
        current = node.parent;
    }
    false
}

/// Whether `entry` is an active, visible, non-hidden, non-inert modal dialog element.
fn is_active_modal_dialog(harness: &Harness<DioxusDocument>, entry: &Entry) -> bool {
    if entry.visible.is_none() || !is_dialog_role(entry.node) {
        return false;
    }
    let Some(el) = entry.element else {
        return false;
    };
    let has_modal_attr = {
        let doc = harness.base();
        doc.get_node(el)
            .and_then(|node| node.element_data())
            .is_some_and(|data| is_aria_modal_true(data.attr_str("aria-modal")))
    };
    has_modal_attr && !is_hidden_or_inert(harness, el)
}

/// Returns `entry`'s DOM node when it is a dedicated single-child, visible, non-hidden, non-inert
/// wrapper element (excluding `html` and `body`) eligible for backdrop scrim promotion.
fn scrim_wrapper_element(harness: &Harness<DioxusDocument>, entry: &Entry) -> Option<NodeId> {
    if entry.visible.is_none() || entry.node.children.len() != 1 {
        return None;
    }
    let el = entry.element?;
    let is_wrapper = {
        let doc = harness.base();
        doc.get_node(el)
            .and_then(|node| node.element_data())
            .is_some_and(|data| !matches!(&*data.name.local, "html" | "body"))
    };
    (is_wrapper && !is_hidden_or_inert(harness, el)).then_some(el)
}

/// Resolves the root index of an active modal dialog's overlay subtree: the highest dedicated
/// single-child `position: fixed` backdrop scrim ancestor wrapping the dialog, or `dialog_index`.
fn backdrop_scrim_root(
    harness: &Harness<DioxusDocument>,
    entries: &[Entry],
    dialog_index: usize,
) -> usize {
    let mut scrim = None;
    let mut cursor = entries.get(dialog_index).and_then(|entry| entry.parent);
    while let Some(idx) = cursor {
        let Some(parent_el) = entries
            .get(idx)
            .and_then(|entry| scrim_wrapper_element(harness, entry))
        else {
            break;
        };
        if harness.base().resolved_style_value(parent_el, "position") == "fixed" {
            scrim = Some(idx);
        }
        cursor = entries.get(idx).and_then(|entry| entry.parent);
    }
    scrim.unwrap_or(dialog_index)
}

/// Maps each pre-order lint entry to the index of its innermost active modal overlay subtree root,
/// or `None` for entries outside any active modal overlay.
pub(super) fn modal_roots(
    harness: &Harness<DioxusDocument>,
    entries: &[Entry],
) -> Vec<Option<usize>> {
    let mut is_modal_root = vec![false; entries.len()];
    for (index, entry) in entries.iter().enumerate() {
        if is_active_modal_dialog(harness, entry) {
            let root = backdrop_scrim_root(harness, entries, index);
            if let Some(slot) = is_modal_root.get_mut(root) {
                *slot = true;
            }
        }
    }
    let mut root_of = Vec::with_capacity(entries.len());
    for (index, entry) in entries.iter().enumerate() {
        let root = if is_modal_root.get(index).copied().unwrap_or(false) {
            Some(index)
        } else {
            entry
                .parent
                .and_then(|parent| root_of.get(parent).copied().flatten())
        };
        root_of.push(root);
    }
    root_of
}

#[cfg(test)]
mod tests {
    use super::is_aria_modal_true;

    #[test]
    fn aria_modal_true_accepts_exact_lowercase_with_ascii_whitespace_only() {
        let rows = [
            (Some("true"), true),
            (Some(" true "), true),
            (Some("\t\r\ntrue\n"), true),
            (Some("TRUE"), false),
            (Some("True"), false),
            (Some("tRuE"), false),
            (Some("false"), false),
            (Some(""), false),
            (Some("   "), false),
            (None, false),
            (Some("\u{00A0}true"), false),
            (Some("true\u{2003}"), false),
            (Some("\u{3000}true\u{3000}"), false),
            (Some("true false"), false),
        ];
        for (row, (input, expected)) in rows.into_iter().enumerate() {
            assert_eq!(is_aria_modal_true(input), expected, "row {row}");
        }
    }

    #[test]
    fn aria_modal_true_handles_large_untrusted_strings_without_panic() {
        let padded_true = format!("{}true{}", " ".repeat(4096), "\t".repeat(4096));
        let trailing_junk = format!("true{}", "x".repeat(8192));
        let pure_junk = "a".repeat(16384);
        assert!(is_aria_modal_true(Some(&padded_true)));
        assert!(!is_aria_modal_true(Some(&trailing_junk)));
        assert!(!is_aria_modal_true(Some(&pure_junk)));
    }
}
