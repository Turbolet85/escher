//! The one statement of the tables and helpers the stand checks share: each lean task's
//! controls, Tab sequence, input names and rendered ids, the stand's boot, the focus read-back
//! and the lookups over a snapshot, an accessibility tree and a text input's editor. A check declares `mod common;` and reads what
//! it needs. This module holds no test.

#![allow(dead_code)]

use std::collections::HashMap;

use accesskit::{Node, NodeId as TreeNodeId, Role, TreeUpdate};
use blitz_dom::Document;
use blitz_test_harness::Harness;
use dioxus_native_dom::{DioxusDocument, Snapshot, SnapshotNode};
use seven_guis::stand::{self, LeanTask};

/// Each task's interactive controls with their HTML-AAM role, the shell's `back-btn` first.
pub fn controls(task: LeanTask) -> &'static [(&'static str, Role)] {
    match task {
        LeanTask::Counter => &[
            ("back-btn", Role::Button),
            ("counter-increment", Role::Button),
        ],
        LeanTask::FlightBooker => &[
            ("back-btn", Role::Button),
            ("flight-type", Role::ComboBox),
            ("flight-start", Role::TextInput),
            ("flight-return-date", Role::TextInput),
            ("flight-book", Role::Button),
        ],
        LeanTask::Timer => &[
            ("back-btn", Role::Button),
            ("timer-duration", Role::Slider),
            ("timer-reset", Role::Button),
        ],
        LeanTask::Crud => &[
            ("back-btn", Role::Button),
            ("crud-filter", Role::TextInput),
            ("crud-name", Role::TextInput),
            ("crud-surname", Role::TextInput),
            ("crud-create", Role::Button),
            ("crud-update", Role::Button),
            ("crud-delete", Role::Button),
        ],
    }
}

/// Each task's focus sequence from the root element, measured on the markup before the
/// accessible-name attributes were added; CRUD's list takes focus since it handles the arrows.
pub fn tab_order(task: LeanTask) -> &'static [&'static str] {
    match task {
        LeanTask::Counter => &["back-btn", "counter-increment"],
        LeanTask::FlightBooker => &["back-btn", "flight-type", "flight-start", "flight-book"],
        LeanTask::Timer => &["back-btn", "timer-duration", "timer-reset"],
        LeanTask::Crud => &[
            "back-btn",
            "crud-filter",
            "crud-list",
            "crud-name",
            "crud-surname",
            "crud-create",
        ],
    }
}

/// The focus sequence of the two tasks whose controls disabled at boot are enabled by input:
/// the flight booker once its `flight-type` select chooses return, CRUD once a row is selected.
pub const ENABLED_TAB_ORDER: [(LeanTask, &[&str]); 2] = [
    (
        LeanTask::FlightBooker,
        &[
            "back-btn",
            "flight-type",
            "flight-start",
            "flight-return-date",
            "flight-book",
        ],
    ),
    (
        LeanTask::Crud,
        &[
            "back-btn",
            "crud-filter",
            "crud-list",
            "crud-name",
            "crud-surname",
            "crud-create",
            "crud-update",
            "crud-delete",
        ],
    ),
];

/// Each served screen's actionable nodes at boot, by its session label, as the `actions` verb
/// lists them, measured.
pub const ACTIONABLE_AT_BOOT: [(&str, usize); 7] = [
    ("counter", 2),
    ("flight-booker", 7),
    ("timer", 3),
    ("crud", 11),
    ("cells", 678),
    ("load", 2),
    ("order", 4),
];

/// The focus sequence of the load page the stand serves beside the lean tasks.
pub const LOAD_TAB_ORDER: [&str; 2] = ["back-btn", "load-fetch"];

/// The focus sequence of the order page the stand serves beside the lean tasks, Submit standing
/// while no failure shows.
pub const ORDER_TAB_ORDER: [&str; 4] =
    ["back-btn", "order-quantity", "order-submit", "order-export"];

/// The focus sequence of Cells, whose grid is one stop that moves among its cells by its keys.
pub const CELLS_TAB_ORDER: [&str; 2] = ["back-btn", "cells-grid"];

/// The focus sequence of Circle Drawer at boot, Undo and Redo disabled with no circle: its
/// canvas is one stop whose keys move the selection among its circles.
pub const CIRCLE_DRAWER_TAB_ORDER: [&str; 2] = ["back-btn", "circle-canvas"];

/// The focus sequence of Node Graph: the shell's Back button, its five toolbar buttons and its
/// one canvas stop.
pub const NODE_GRAPH_TAB_ORDER: [&str; 7] = [
    "back-btn",
    "ng-select-next",
    "ng-wire-toggle",
    "ng-zoom-in",
    "ng-zoom-out",
    "ng-reset",
    "ng-canvas",
];

/// The focus sequence of WGPU Scene: the shell's Back button, its five toolbar buttons and its
/// single named viewport stop.
pub const WGPU_SCENE_TAB_ORDER: [&str; 7] = [
    "back-btn",
    "ws-select-next",
    "ws-toggle-mode",
    "ws-zoom-in",
    "ws-zoom-out",
    "ws-reset",
    "ws-viewport",
];

/// The ids of the snapshot nodes reading focused, asserted to be the element the
/// accessibility tree reports as its focus: none when that is the `Window`.
#[track_caller]
pub fn focused(harness: &Harness<DioxusDocument>) -> Vec<String> {
    let snapshot = harness.doc.snapshot();
    let focused: Vec<String> = snapshot
        .nodes()
        .filter(|node| node.state.focused)
        .map(|node| node.id.clone())
        .collect();
    let tree = harness.doc.accessibility_tree();
    let tree_focus: Vec<String> = tree
        .nodes
        .iter()
        .filter(|(id, _)| *id == tree.focus)
        .filter_map(|(_, node)| node.author_id())
        .map(str::to_string)
        .collect();
    assert_eq!(focused, tree_focus, "the accessibility tree's focus");
    focused
}

/// The accessible names the markup gives the stand's inputs, trimmed.
pub const INPUT_NAMES: [(&str, &str); 6] = [
    ("flight-start", "Departure date"),
    ("flight-return-date", "Return date"),
    ("timer-duration", "Duration:"),
    ("crud-filter", "Filter prefix:"),
    ("crud-name", "Name:"),
    ("crud-surname", "Surname:"),
];

/// The stand's named regions: an element that is no control but takes focus, with the
/// accessible name its markup gives it.
pub const REGION_NAMES: [(&str, &str); 1] = [("crud-list", "People")];

/// Each task's author-id controls and value displays rendered at boot with a box of their
/// own. `flight-booked` renders only after a booking, and `timer-progress` is 0 wide until
/// a tick is delivered.
pub fn rendered(task: LeanTask) -> &'static [&'static str] {
    match task {
        LeanTask::Counter => &[
            "back-btn",
            "task-title",
            "counter-value",
            "counter-increment",
        ],
        LeanTask::FlightBooker => &[
            "back-btn",
            "task-title",
            "flight-type",
            "flight-start",
            "flight-return-date",
            "flight-book",
        ],
        LeanTask::Timer => &[
            "back-btn",
            "task-title",
            "timer-elapsed",
            "timer-duration",
            "timer-duration-value",
            "timer-reset",
        ],
        LeanTask::Crud => &[
            "back-btn",
            "task-title",
            "crud-filter",
            "crud-list",
            "crud-name",
            "crud-surname",
            "crud-create",
            "crud-update",
            "crud-delete",
        ],
    }
}

pub fn boot(task: LeanTask, incremental: bool) -> Harness<DioxusDocument> {
    stand::boot(task, stand::options(incremental))
}

/// What an element `element_ids` names reads on the three readers the library's actionable
/// check uses: focusability, its accessibility node's role and the listener mark.
pub struct ElementMark {
    pub focusable: bool,
    pub role: Option<Role>,
    pub listener: bool,
}

/// Each element `element_ids` names, with its [`ElementMark`], in `element_ids`' order.
pub fn element_marks(harness: &Harness<DioxusDocument>) -> Vec<ElementMark> {
    let roles: HashMap<u64, Role> = harness
        .doc
        .accessibility_tree()
        .nodes
        .iter()
        .map(|(id, node)| (id.0, node.role()))
        .collect();
    let doc = harness.base();
    harness
        .doc
        .element_ids()
        .into_iter()
        .map(|(node_id, _)| {
            let node = doc.get_node(node_id).expect("an element id names a node");
            let listener = node.element_data().is_some_and(|element| {
                element
                    .attrs
                    .iter()
                    .any(|attr| *attr.name.local == *"data-dioxus-id")
            });
            ElementMark {
                focusable: node.is_focussable(),
                role: roles.get(&node_id.as_u64()).copied(),
                listener,
            }
        })
        .collect()
}

/// The node `id` names, asserted present.
#[track_caller]
pub fn node<'s>(snapshot: &'s Snapshot, id: &str) -> &'s SnapshotNode {
    snapshot
        .get(id)
        .unwrap_or_else(|| panic!("{id:?} is a snapshot node"))
}

/// The tree's nodes by id.
pub fn by_id(tree: &TreeUpdate) -> HashMap<TreeNodeId, &Node> {
    tree.nodes.iter().map(|(id, node)| (*id, node)).collect()
}

/// The tree node carrying `author_id`.
#[track_caller]
pub fn tree_node<'t>(tree: &'t TreeUpdate, author_id: &str) -> (TreeNodeId, &'t Node) {
    let found: Vec<_> = tree
        .nodes
        .iter()
        .filter(|(_, node)| node.author_id() == Some(author_id))
        .collect();
    assert_eq!(found.len(), 1, "one tree node carries {author_id:?}");
    (found[0].0, &found[0].1)
}

/// A node's accessible name: its `label`, else the joined names of the nodes labelling it,
/// where a `TextRun`'s name is its value.
pub fn name(nodes: &HashMap<TreeNodeId, &Node>, node: &Node) -> String {
    if let Some(label) = node.label().filter(|label| !label.is_empty()) {
        return label.to_string();
    }
    if node.role() == Role::TextRun {
        return node.value().unwrap_or_default().to_string();
    }
    node.labelled_by()
        .iter()
        .filter_map(|id| nodes.get(id))
        .map(|labelling| name(nodes, labelling))
        .collect()
}

/// The text the engine's editor holds for the text input `id`.
#[track_caller]
pub fn editor_text(harness: &Harness<DioxusDocument>, id: &str) -> String {
    let element = harness.node(&format!("#{id}"));
    harness
        .base()
        .get_node(element)
        .and_then(|node| node.element_data())
        .and_then(|element| element.text_input_data())
        .map(|data| data.editor.text().to_string())
        .unwrap_or_else(|| panic!("{id:?} is a text input"))
}

/// One driver step of [`GRAPH_DRIVES`]: a verb and its arguments.
#[derive(Clone, Copy, Debug)]
pub enum Drive {
    Click(&'static str),
    Type(&'static str, &'static str),
    Press(&'static str),
    Advance(i64),
}

/// Per stand task, by its title, the driver steps that run each handler of its code that writes
/// a registered state, every write its declaration names made by at least one run — a
/// conditional write by a run that takes it: a Cells cell's click commits an editor open in
/// another cell, so two cells are clicked in turn, and the grid's editor is left once by Enter and
/// once by Tab. Circle Drawer's first click adds a circle; its two later clicks on one point
/// select it and open its dialog; its Close, below the view while the canvas keeps its size, is
/// reached by Tab from the diameter and pressed by Enter, which returns focus to the canvas so
/// its keys move the selection and open the dialog again.
pub const GRAPH_DRIVES: [(&str, &[Drive]); 8] = [
    ("Counter", &[Drive::Click("counter-increment")]),
    (
        "Flight Booker",
        &[
            Drive::Type("flight-start", "02.01.2026"),
            Drive::Type("flight-type", "r"),
            Drive::Type("flight-return-date", "03.01.2026"),
            Drive::Click("flight-book"),
        ],
    ),
    (
        "Timer",
        &[
            Drive::Click("timer-duration"),
            Drive::Press("arrow-right"),
            Drive::Advance(300),
            Drive::Click("timer-reset"),
        ],
    ),
    (
        "CRUD",
        &[
            Drive::Press("tab"),
            Drive::Press("tab"),
            Drive::Press("tab"),
            Drive::Press("arrow-down"),
            Drive::Type("crud-filter", "M"),
            Drive::Type("crud-filter", ""),
            Drive::Click("crud-person-0"),
            Drive::Type("crud-name", "Ada"),
            Drive::Type("crud-surname", "Byron"),
            Drive::Click("crud-create"),
            Drive::Click("crud-person-1"),
            Drive::Click("crud-update"),
            Drive::Click("crud-delete"),
        ],
    ),
    (
        "Temperature Converter",
        &[
            Drive::Type("temp-celsius", "10"),
            Drive::Type("temp-fahrenheit", "50"),
        ],
    ),
    (
        "Circle Drawer",
        &[
            Drive::Click("circle-canvas"),
            Drive::Advance(600),
            Drive::Click("circle-undo"),
            Drive::Click("circle-redo"),
            Drive::Advance(600),
            Drive::Click("circle-canvas"),
            Drive::Click("circle-canvas"),
            Drive::Click("circle-diameter"),
            Drive::Press("tab"),
            Drive::Press("enter"),
            Drive::Press("arrow-right"),
            Drive::Press("enter"),
        ],
    ),
    (
        "Cells",
        &[
            Drive::Press("tab"),
            Drive::Press("tab"),
            Drive::Press("arrow-right"),
            Drive::Press("enter"),
            Drive::Press("space"),
            Drive::Press("enter"),
            Drive::Press("enter"),
            Drive::Press("tab"),
            Drive::Click("cell-A0"),
            Drive::Click("cell-C0"),
            Drive::Click("cell-A0"),
        ],
    ),
    (
        "Order",
        &[
            Drive::Type("order-quantity", "12"),
            Drive::Click("order-submit"),
        ],
    ),
];

/// Per served task, by its slug, the handlers its boot screen shows, each as (id, event),
/// `mounted` left out, in the UI graph's pre-order. Cells' grid then shows each of its cells'
/// `click` ([`grid_cells`]) after the rows stated here.
pub const HANDLERS_AT_BOOT: [(&str, &[(&str, &str)]); 7] = [
    (
        "counter",
        &[("back-btn", "click"), ("counter-increment", "click")],
    ),
    (
        "flight-booker",
        &[
            ("back-btn", "click"),
            ("flight-type", "input"),
            ("flight-start", "input"),
            ("flight-return-date", "input"),
            ("flight-book", "click"),
        ],
    ),
    (
        "timer",
        &[
            ("back-btn", "click"),
            ("timer-duration", "input"),
            ("timer-reset", "click"),
        ],
    ),
    (
        "crud",
        &[
            ("back-btn", "click"),
            ("crud-filter", "input"),
            ("crud-list", "keydown"),
            ("crud-person-0", "click"),
            ("crud-person-1", "click"),
            ("crud-person-2", "click"),
            ("crud-name", "input"),
            ("crud-surname", "input"),
            ("crud-create", "click"),
            ("crud-update", "click"),
            ("crud-delete", "click"),
        ],
    ),
    ("cells", &[("back-btn", "click"), ("cells-grid", "keydown")]),
    ("load", &[("back-btn", "click"), ("load-fetch", "click")]),
    (
        "order",
        &[
            ("back-btn", "click"),
            ("order-quantity", "input"),
            ("order-submit", "click"),
            ("order-export", "click"),
        ],
    ),
];

/// Per stand task with a [`GRAPH_DRIVES`] row, by its title, the handlers a check of exactly
/// those drives leaves unexercised, each as (id, event), in the order first seen. CRUD's Create
/// adds the row `crud-person-3`, which no drive clicks; Circle Drawer's canvas click is already
/// exercised at the owning canvas element. Cells' grid then leaves each of its cells'
/// `click` but [`CELLS_CLICKED_BY_DRIVES`] after the rows stated here.
pub const UNEXERCISED_AFTER_DRIVES: [(&str, &[(&str, &str)]); 8] = [
    ("Counter", &[("back-btn", "click")]),
    ("Flight Booker", &[("back-btn", "click")]),
    ("Timer", &[("back-btn", "click")]),
    (
        "CRUD",
        &[
            ("back-btn", "click"),
            ("crud-person-2", "click"),
            ("crud-person-3", "click"),
        ],
    ),
    ("Temperature Converter", &[("back-btn", "click")]),
    ("Circle Drawer", &[("back-btn", "click")]),
    ("Cells", &[("back-btn", "click")]),
    ("Order", &[("back-btn", "click"), ("order-export", "click")]),
];

/// The grid cells Cells' [`GRAPH_DRIVES`] row clicks.
pub const CELLS_CLICKED_BY_DRIVES: [&str; 2] = ["cell-A0", "cell-C0"];

/// Cells' grid cells, each `cell-{column}{row}`, row by row from `cell-A0` to `cell-Z25`: the
/// order the graph reads them in.
pub fn grid_cells() -> Vec<String> {
    (0..26)
        .flat_map(|row| ('A'..='Z').map(move |column| format!("cell-{column}{row}")))
        .collect()
}

/// Of the 100 circles of the fixed sequence on Circle Drawer's 696 × 396 content box, each one
/// whose bounding square spills the box: its id and its cut region (x, y, width, height), as the
/// sequence measures them.
pub const CIRCLE_SPILLS: [(u64, (f64, f64, f64, f64)); 7] = [
    (19, (89.0, 341.0, 62.0, 55.0)),
    (23, (125.0, 0.0, 70.0, 56.0)),
    (24, (652.0, 189.0, 44.0, 46.0)),
    (26, (0.0, 279.5, 68.5, 77.0)),
    (46, (634.5, 19.5, 61.5, 65.0)),
    (48, (107.0, 0.0, 72.0, 65.0)),
    (85, (0.0, 28.5, 50.5, 55.0)),
];

/// The causes `actions` lists for a Circle Drawer circle's node, per target verb in the table's
/// order: `click`, `type`, `scroll`, `screenshot`, `layout`, `canvas`, `drag`.
pub const CIRCLE_NODE_CAUSES: [Option<escher_driver::Cause>; 7] = {
    const N: Option<escher_driver::Cause> = Some(escher_driver::Cause::NotFound);
    [None, N, N, N, None, N, None]
};

/// Shared fixture HTML for viewport resize and device-change coalescing tests.
pub const VIEWPORT_DOC_HTML: &str = r#"<!DOCTYPE html>
<html><head><style>
    body { margin: 0; }
    #static { width: 100px; height: 20px; }
    #vw { width: 50vw; height: 10vh; }
    #mq { width: 10px; }
    @media (min-width: 850px) {
        #mq { width: 30px; }
    }
</style></head>
<body><div id="static"></div><div id="vw"></div><div id="mq"></div></body></html>
"#;

/// Builds a light-mode 1x HTML document at `(width, height)` with `HtmlProvider`.
pub fn make_viewport_doc(html: &str, width: u32, height: u32) -> blitz_html::HtmlDocument {
    blitz_html::HtmlDocument::from_html(
        html,
        blitz_dom::DocumentConfig {
            viewport: Some(blitz_traits::shell::Viewport::new(
                width,
                height,
                1.0,
                blitz_traits::shell::ColorScheme::Light,
            )),
            html_parser_provider: Some(std::sync::Arc::new(blitz_html::HtmlProvider) as _),
            ..Default::default()
        },
    )
}

/// Reads the final laid-out width of the first element matching `selector`.
pub fn used_width(doc: &blitz_html::HtmlDocument, selector: &str) -> f32 {
    let id = doc.query_selector(selector).unwrap().unwrap();
    doc.get_node(id).unwrap().final_layout().size.width
}

/// Returns the pointer identity of the primary computed styles of the element matching `selector`.
pub fn style_ptr(doc: &blitz_html::HtmlDocument, selector: &str) -> *const () {
    let id = doc.query_selector(selector).unwrap().unwrap();
    let node = doc.get_node(id).unwrap();
    let styles = node.primary_styles().unwrap();
    std::ptr::from_ref(&**styles).cast()
}
