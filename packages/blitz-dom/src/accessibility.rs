use crate::{
    BaseDocument, ElementData, Node as BlitzDomNode, NodeData, NodeId as BlitzDomNodeId,
    local_name, node::select,
};
use accesskit::{
    Invalid, Node as AccessKitNode, NodeId, Role, Toggled, TreeId, TreeInfo, TreeUpdate,
};
use style::properties::longhands::visibility;
use stylo_taffy::CopyStyleGetters;

impl BaseDocument {
    pub fn build_accessibility_tree(&self) -> TreeUpdate {
        #[cfg(feature = "custom-widget")]
        {
            self.build_accessibility_tree_with_virtual().0
        }
        #[cfg(not(feature = "custom-widget"))]
        {
            let (nodes, window, _canvases) = self.build_accessibility_dom_nodes();
            let focus = self.accessibility_focus_id(&nodes);
            let mut tree_nodes: Vec<_> = nodes.into_values().collect();
            tree_nodes.push((NodeId(u64::MAX), window));
            build_tree_update(tree_nodes, focus)
        }
    }

    #[cfg(feature = "custom-widget")]
    pub fn build_accessibility_tree_with_virtual(
        &self,
    ) -> (TreeUpdate, Vec<crate::MergedVirtualNode>) {
        let (mut nodes, window, canvases) = self.build_accessibility_dom_nodes();
        let focus = self.accessibility_focus_id(&nodes);
        let (virtual_nodes, merged) = self.merge_virtual_nodes(&canvases, &mut nodes);
        let mut tree_nodes: Vec<_> = nodes.into_values().collect();
        tree_nodes.extend(virtual_nodes);
        tree_nodes.push((NodeId(u64::MAX), window));
        (build_tree_update(tree_nodes, focus), merged)
    }

    fn build_accessibility_dom_nodes(
        &self,
    ) -> (
        std::collections::HashMap<BlitzDomNodeId, (NodeId, AccessKitNode)>,
        AccessKitNode,
        Vec<BlitzDomNodeId>,
    ) {
        let mut nodes = std::collections::HashMap::new();
        let mut window = AccessKitNode::new(Role::Window);
        let mut hidden_nodes = std::collections::HashSet::new();
        let mut labels = Vec::new();
        let mut labelled_by_nodes = Vec::new();
        let mut described_by_nodes = Vec::new();
        let mut unroled_sections = Vec::new();
        let mut active_descendant_nodes = Vec::new();
        #[cfg_attr(not(feature = "custom-widget"), allow(unused_mut))]
        let mut canvases = Vec::new();

        self.visit(|node_id, node| {
            if node.is_hidden_from_accessibility_tree()
                || node
                    .parent
                    .map(|p| hidden_nodes.contains(&p))
                    .unwrap_or(false)
            {
                hidden_nodes.insert(node_id);
                return;
            }
            let parent = node
                .parent
                .and_then(|parent_id| nodes.get_mut(&parent_id))
                .map(|(_, parent)| parent)
                .unwrap_or(&mut window);
            let (id, builder) = self.build_accessibility_node(node, parent);

            if node
                .element_data()
                .is_some_and(|el| el.name.local == local_name!("label"))
            {
                labels.push(node_id);
            }
            if node.attr(local_name!("aria-labelledby")).is_some() {
                labelled_by_nodes.push(node_id);
            }
            if node.attr(local_name!("aria-describedby")).is_some() {
                described_by_nodes.push(node_id);
            }
            if is_unroled_section(node) {
                unroled_sections.push(node_id);
            }
            if node.attr(local_name!("aria-activedescendant")).is_some() {
                active_descendant_nodes.push(node_id);
            }
            #[cfg(feature = "custom-widget")]
            if node
                .element_data()
                .is_some_and(|el| el.custom_widget_data().is_some())
            {
                canvases.push(node_id);
            }
            nodes.insert(node_id, (id, builder));
        });

        self.apply_bound_labels(&labels, &mut nodes);
        self.apply_aria_labelled_by(&labelled_by_nodes, &mut nodes);
        self.promote_named_sections(&unroled_sections, &mut nodes);
        self.resolve_active_descendants(&active_descendant_nodes, &mut nodes);
        self.apply_aria_described_by(&described_by_nodes, &mut nodes);

        (nodes, window, canvases)
    }

    // A label may precede or follow its input, so association waits for every node.
    // https://www.w3.org/TR/html-aam-1.0/#accessible-name-computations-by-html-element
    fn apply_bound_labels(
        &self,
        labels: &[BlitzDomNodeId],
        nodes: &mut std::collections::HashMap<BlitzDomNodeId, (NodeId, AccessKitNode)>,
    ) {
        for &label_id in labels {
            let Some(input_id) = self.label_bound_input_element(label_id).map(|n| n.id) else {
                continue;
            };
            if let Some((_, input)) = nodes.get_mut(&input_id) {
                input.push_labelled_by(NodeId(label_id.as_u64()));
            }
        }
    }

    fn apply_aria_labelled_by(
        &self,
        labelled_by_nodes: &[BlitzDomNodeId],
        nodes: &mut std::collections::HashMap<BlitzDomNodeId, (NodeId, AccessKitNode)>,
    ) {
        let mut label = FlatText::default();
        for &node_id in labelled_by_nodes {
            let Some(id_refs) = self.nodes[node_id].attr(local_name!("aria-labelledby")) else {
                continue;
            };
            let Some((id, mut builder)) = nodes.remove(&node_id) else {
                continue;
            };
            let mut has_target = false;
            label.clear();
            for target in self.referenced_dom_ids_to_node_ids(id_refs) {
                if !has_target {
                    builder.clear_labelled_by();
                    has_target = true;
                }
                if target == node_id || nodes.contains_key(&target) {
                    builder.push_labelled_by(NodeId(target.as_u64()));
                }
                self.nodes[target].write_text_alternative(&mut label);
                label.break_word();
            }
            if !label.text.is_empty() {
                builder.set_label(label.text.as_str());
            }
            nodes.insert(node_id, (id, builder));
        }
    }

    fn apply_aria_described_by(
        &self,
        described_by_nodes: &[BlitzDomNodeId],
        nodes: &mut std::collections::HashMap<BlitzDomNodeId, (NodeId, AccessKitNode)>,
    ) {
        for &node_id in described_by_nodes {
            let Some(id_refs) = self.nodes[node_id].attr(local_name!("aria-describedby")) else {
                continue;
            };
            let Some((id, mut builder)) = nodes.remove(&node_id) else {
                continue;
            };
            for target in self.referenced_dom_ids_to_node_ids(id_refs) {
                if target == node_id || nodes.contains_key(&target) {
                    builder.push_described_by(NodeId(target.as_u64()));
                }
            }
            nodes.insert(node_id, (id, builder));
        }
    }

    // AccessKit's consumer panics on a focus its node list does not hold, and a focused node
    // left out of the tree has no node to name. Computed before virtual nodes are merged so
    // TreeUpdate::focus can never name a virtual node.
    fn accessibility_focus_id(
        &self,
        nodes: &std::collections::HashMap<BlitzDomNodeId, (NodeId, AccessKitNode)>,
    ) -> NodeId {
        let focus = self
            .focus_node_id
            .filter(|id| nodes.contains_key(id))
            .map_or(u64::MAX, |id| id.as_u64());
        NodeId(focus)
    }

    fn referenced_dom_ids_to_node_ids<'a>(
        &'a self,
        nodes_reference: &'a str,
    ) -> impl Iterator<Item = BlitzDomNodeId> + 'a {
        nodes_reference
            .split_ascii_whitespace()
            .filter_map(|dom_id| self.nodes_to_id.get(dom_id)?.first().copied())
    }

    fn build_accessibility_node(
        &self,
        node: &BlitzDomNode,
        parent: &mut AccessKitNode,
    ) -> (NodeId, AccessKitNode) {
        let id = NodeId(node.id.as_u64());

        let mut builder = AccessKitNode::default();
        if node.parent.is_none() {
            builder.set_role(Role::Window)
        } else if let Some(element_data) = node.element_data() {
            let name = element_data.name.local.to_string();
            let role_attr = element_data.attr(local_name!("role"));

            // TODO: The roles of elements with strong native semantics cannot be overridden; see
            // https://www.w3.org/TR/wai-aria-1.2/#host_general_conflict.
            let role = role_attr
                .and_then(role_from_name)
                .or_else(|| {
                    role_from_element_data(element_data)
                        .map(|base| self.resolve_escher_landmark_role(node, base))
                })
                .unwrap_or(Role::Unknown);

            builder.set_role(role);
            self.write_escher_states(node, element_data, role, &mut builder);
            self.write_escher_bounds(node, &mut builder);

            // https://www.w3.org/TR/wai-aria-1.2/#tree_exclusion
            if element_data.attr(local_name!("aria-hidden")) == Some("true") {
                builder.set_hidden();
            }

            if element_data.attr(local_name!("aria-disabled")) == Some("true") {
                builder.set_disabled();
            }

            if let Some(aria_description) = element_data.attr(local_name!("aria-description")) {
                builder.set_description(aria_description);
            }
            if let Some(aria_level) = element_data.attr(local_name!("aria-level"))
                && let Ok(aria_level) = aria_level.parse::<usize>()
                // Accesskit levels are 0-based, while ARIA levels are 1-based
                // See https://docs.rs/accesskit/latest/accesskit/struct.Node.html#method.level
                && let Some(aria_level) = aria_level.checked_sub(1)
            {
                builder.set_level(aria_level);
            } else if let Some(default_level) = default_level_for_tag(&name) {
                builder.set_level(default_level);
            } else if let Some(default_level) = default_level_for_role(role) {
                builder.set_level(default_level);
            }

            builder.set_html_tag(name);
        } else if node.is_text_node() {
            builder.set_role(Role::TextRun);
            builder.set_value(node.text_content());
            parent.push_labelled_by(id)
        }

        parent.push_child(id);

        (id, builder)
    }

    /// Writes the states escher reads beside upstream's: the name, a `multiple` select's
    /// multiselectable flag, the selection, the toggle per role, the error state and a select's
    /// open state. Each attribute is read here or in `build_accessibility_node`, never in both.
    fn write_escher_states(
        &self,
        node: &BlitzDomNode,
        element_data: &ElementData,
        role: Role,
        builder: &mut AccessKitNode,
    ) {
        write_name(node, element_data, builder);

        // https://www.w3.org/TR/html-aam-1.0/#att-multiple
        if select::is_multiple_select(element_data) {
            builder.set_multiselectable();
        }

        write_selected(node, element_data, builder);
        write_toggled(element_data, role, builder);
        write_invalid(element_data, builder);
        crate::accessibility_escher::write_escher_aria_states(element_data, role, builder);
        self.write_expanded(node, element_data, builder);
    }

    /// A drop-down select states whether its list is open and reads no author attribute
    /// (<https://www.w3.org/TR/html-aam-1.0/#el-select-combobox>); a single list box states
    /// neither (<https://www.w3.org/TR/html-aam-1.0/#el-select-listbox>).
    fn write_expanded(
        &self,
        node: &BlitzDomNode,
        element_data: &ElementData,
        builder: &mut AccessKitNode,
    ) {
        if select::is_drop_down(element_data) {
            let list = self.select_list_for(node.id);
            builder.set_expanded(list.is_some());
            // While its list is open the select keeps focus and names the highlighted option
            // as its active descendant, which the engine writes itself and never reads from a
            // page's `aria-activedescendant`
            // (https://www.w3.org/TR/html-aam-1.0/#el-select-combobox,
            // https://www.w3.org/TR/wai-aria-1.2/#aria-activedescendant).
            if let Some(current) = list.and_then(|list| list.current) {
                builder.set_active_descendant(NodeId(current.as_u64()));
            }
        } else if !select::is_single_select(element_data)
            && let Some(aria_expanded) = element_data.attr(local_name!("aria-expanded"))
            && let Ok(aria_expanded) = aria_expanded.parse()
        {
            builder.set_expanded(aria_expanded);
        }
    }
}

fn is_unroled_section(node: &BlitzDomNode) -> bool {
    node.element_data().is_some_and(|el| {
        el.name.local == local_name!("section")
            && el
                .attr(local_name!("role"))
                .and_then(role_from_name)
                .is_none()
    })
}

fn build_tree_update(nodes: Vec<(NodeId, AccessKitNode)>, focus: NodeId) -> TreeUpdate {
    let tree = TreeInfo::new(NodeId(u64::MAX));
    TreeUpdate {
        tree_id: TreeId::ROOT,
        nodes,
        tree: Some(tree),
        focus,
    }
}

/// <https://www.w3.org/TR/accname-1.2/#step2C>
fn write_name(node: &BlitzDomNode, element_data: &ElementData, builder: &mut AccessKitNode) {
    if let Some(label) = element_data
        .attr(local_name!("aria-label"))
        .filter(|label| !label.trim().is_empty())
    {
        builder.set_label(label);
    } else if (select::is_select_option(node) || element_data.name.local == local_name!("optgroup"))
        && let Some(label) = element_data
            .attr(local_name!("label"))
            .filter(|label| !label.is_empty())
    {
        builder.set_label(label);
    }
}

/// <https://www.w3.org/TR/wai-aria-1.2/#aria-selected>
/// A select's option holds its own selectedness, and reads no `aria-selected`
/// (<https://www.w3.org/TR/html-aam-1.0/#el-option>).
fn write_selected(node: &BlitzDomNode, element_data: &ElementData, builder: &mut AccessKitNode) {
    if select::is_select_option(node) {
        builder.set_selected(select::is_chosen(node));
    } else {
        let selected = element_data.attr(local_name!("aria-selected"));
        match selected.map(str::trim_ascii) {
            Some("true") => builder.set_selected(true),
            Some("false") => builder.set_selected(false),
            _ => {}
        }
    }
}

/// AccessKit holds a checkable role's `aria-checked` and every other role's `aria-pressed` as
/// the one `toggled` property, so each element reads one of the two. A native checkbox or radio
/// reads neither author attribute and writes its own checkedness where its role is checkable;
/// under another role it writes nothing, so it never reads pressed
/// (<https://www.w3.org/TR/html-aria/#docconformance>,
/// <https://www.w3.org/TR/html-aam-1.0/#att-checked>).
/// <https://www.w3.org/TR/wai-aria-1.2/#aria-checked>
/// <https://www.w3.org/TR/wai-aria-1.2/#aria-pressed>
fn write_toggled(element_data: &ElementData, role: Role, builder: &mut AccessKitNode) {
    if is_native_checkable(element_data) {
        if is_checkable(role) {
            match element_data.checkbox_input_checked() {
                Some(true) => builder.set_toggled(Toggled::True),
                Some(false) => builder.set_toggled(Toggled::False),
                None => {}
            }
        }
    } else {
        let toggled = if is_checkable(role) {
            element_data.attr(local_name!("aria-checked"))
        } else {
            element_data.attr(local_name!("aria-pressed"))
        };
        match toggled.map(str::trim_ascii) {
            Some("true") => builder.set_toggled(Toggled::True),
            Some("false") => builder.set_toggled(Toggled::False),
            Some("mixed") => builder.set_toggled(Toggled::Mixed),
            _ => {}
        }
    }
}

/// <https://www.w3.org/TR/wai-aria-1.2/#aria-invalid>
/// "Any value not recognized in the list of allowed values MUST be treated by user agents as if
/// the value true had been provided."
fn write_invalid(element_data: &ElementData, builder: &mut AccessKitNode) {
    let invalid = element_data.attr(local_name!("aria-invalid"));
    match invalid.map(str::trim_ascii) {
        None | Some("" | "false") => {}
        Some("grammar") => builder.set_invalid(Invalid::Grammar),
        Some("spelling") => builder.set_invalid(Invalid::Spelling),
        Some(_) => builder.set_invalid(Invalid::True),
    }
}

impl BlitzDomNode {
    // https://www.w3.org/TR/wai-aria-1.2/#tree_exclusion
    // https://html.spec.whatwg.org/multipage/interaction.html#the-inert-attribute
    // A select's options compute `display: none` but its one shown, and are its children in the
    // tree all the same (https://www.w3.org/TR/html-aam-1.0/#el-option); `hidden` still hides one.
    fn is_hidden_from_accessibility_tree(&self) -> bool {
        let is_select_option = select::is_select_option(self);
        self.element_data().is_some_and(|element| {
            element.has_attr(local_name!("inert"))
                || (is_select_option && element.has_attr(local_name!("hidden")))
        }) || self
            .try_stylo_element_data()
            .as_ref()
            .and_then(|s| s.get())
            .and_then(|s| {
                let style = s.styles.get_primary()?;
                Some(
                    (style.get_box().get_display().is_none() && !is_select_option)
                        || style.clone_visibility() != visibility::computed_value::T::Visible,
                )
            })
            .unwrap_or(false)
    }

    fn write_text_alternative(&self, out: &mut FlatText) {
        match self
            .attr(local_name!("aria-label"))
            .filter(|aria_label| !aria_label.trim_ascii().is_empty())
        {
            Some(aria_label) => out.push(aria_label),
            None => self.write_flat_text_content(out),
        }
    }

    fn write_flat_text_content(&self, out: &mut FlatText) {
        match &self.data {
            NodeData::Text(data) => out.push(&data.content),
            NodeData::Element(..) | NodeData::AnonymousBlock(..) => {
                for &child_id in &self.children {
                    self.with(child_id).write_flat_text_content(out);
                }
            }
            _ => {}
        }
    }
}

#[derive(Default)]
struct FlatText {
    text: String,
    pending_space: bool,
}

impl FlatText {
    fn push(&mut self, text: &str) {
        for (i, word) in text.split(|c: char| c.is_ascii_whitespace()).enumerate() {
            self.pending_space |= i > 0;
            if word.is_empty() {
                continue;
            }
            if self.pending_space && !self.text.is_empty() {
                self.text.push(' ');
            }
            self.pending_space = false;
            self.text.push_str(word);
        }
    }

    fn break_word(&mut self) {
        self.pending_space = true;
    }

    fn clear(&mut self) {
        self.text.clear();
        self.pending_space = false;
    }
}

fn role_from_name(name: &str) -> Option<Role> {
    match name {
        "alert" => Some(Role::Alert),
        "alertdialog" => Some(Role::AlertDialog),
        "button" => Some(Role::Button),
        "checkbox" => Some(Role::CheckBox),
        "dialog" => Some(Role::Dialog),
        "gridcell" => Some(Role::GridCell),
        "link" => Some(Role::Link),
        "log" => Some(Role::Log),
        "marquee" => Some(Role::Marquee),
        "menuitem" => Some(Role::MenuItem),
        "menuitemcheckbox" => Some(Role::MenuItemCheckBox),
        "menuitemradio" => Some(Role::MenuItemRadio),
        "option" => Some(Role::ListBoxOption),
        "progressbar" => Some(Role::ProgressIndicator),
        "radio" => Some(Role::RadioButton),
        "switch" => Some(Role::Switch),
        "scrollbar" => Some(Role::ScrollBar),
        "slider" => Some(Role::Slider),
        "spinbutton" => Some(Role::SpinButton),
        "status" => Some(Role::Status),
        "tab" => Some(Role::Tab),
        "tabpanel" => Some(Role::TabPanel),
        "textbox" => Some(Role::TextInput),
        "timer" => Some(Role::Timer),
        "tooltip" => Some(Role::Tooltip),
        "treeitem" => Some(Role::TreeItem),
        "combobox" => Some(Role::ComboBox),
        "grid" => Some(Role::Grid),
        "listbox" => Some(Role::ListBox),
        "menu" => Some(Role::Menu),
        "menubar" => Some(Role::MenuBar),
        "radiogroup" => Some(Role::RadioGroup),
        "tablist" => Some(Role::TabList),
        "tree" => Some(Role::Tree),
        "treegrid" => Some(Role::TreeGrid),
        "article" => Some(Role::Article),
        "columnheader" => Some(Role::ColumnHeader),
        "definition" => Some(Role::Definition),
        "document" => Some(Role::Document),
        "group" => Some(Role::Group),
        "heading" => Some(Role::Heading),
        "img" => Some(Role::Image),
        "list" => Some(Role::List),
        "listitem" => Some(Role::ListItem),
        "math" => Some(Role::Math),
        "note" => Some(Role::Note),
        "region" => Some(Role::Region),
        "row" => Some(Role::Row),
        "rowgroup" => Some(Role::RowGroup),
        "rowheader" => Some(Role::RowHeader),
        "toolbar" => Some(Role::Toolbar),
        "application" => Some(Role::Application),
        "banner" => Some(Role::Banner),
        "complementary" => Some(Role::Complementary),
        "contentinfo" => Some(Role::ContentInfo),
        "form" => Some(Role::Form),
        "main" => Some(Role::Main),
        "navigation" => Some(Role::Navigation),
        "search" => Some(Role::Search),
        _ => None,
    }
}

/// Whether `role` states its toggle by `aria-checked` rather than `aria-pressed`.
fn is_checkable(role: Role) -> bool {
    matches!(
        role,
        Role::CheckBox
            | Role::Switch
            | Role::RadioButton
            | Role::MenuItemCheckBox
            | Role::MenuItemRadio
    )
}

/// Whether `element` is an `input` whose `type` is `checkbox` or `radio`, which holds a native
/// checkedness of its own.
fn is_native_checkable(element: &ElementData) -> bool {
    element.name.local == local_name!("input")
        && matches!(
            element.attr(local_name!("type")),
            Some("checkbox" | "radio")
        )
}

fn default_level_for_tag(name: &str) -> Option<usize> {
    // Accesskit levels are 0-based, while ARIA levels are 1-based
    // See https://docs.rs/accesskit/latest/accesskit/struct.Node.html#method.level
    match name {
        "h1" => Some(0),
        "h2" => Some(1),
        "h3" => Some(2),
        "h4" => Some(3),
        "h5" => Some(4),
        "h6" => Some(5),
        _ => None,
    }
}

fn default_level_for_role(role: Role) -> Option<usize> {
    match role {
        // ARIA specifies an implicit level of 2 for the heading role. Accesskit levels are 0-based,
        // so this turns into level 1
        Role::Heading => Some(1),
        _ => None,
    }
}

fn role_from_element_data(element_data: &ElementData) -> Option<Role> {
    // <https://www.w3.org/TR/html-aam-1.0/>
    match &*element_data.name.local {
        // Document structure
        "article" => Some(Role::Article),
        "aside" => Some(Role::Complementary),
        "footer" => Some(Role::Footer),
        "header" => Some(Role::Header),
        "main" => Some(Role::Main),
        "nav" => Some(Role::Navigation),
        "search" => Some(Role::Search),
        "section" => Some(Role::Section),
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => Some(Role::Heading),
        "p" => Some(Role::Paragraph),
        "blockquote" => Some(Role::Blockquote),
        "figure" => Some(Role::Figure),
        "figcaption" | "caption" => Some(Role::Caption),
        "hr" => Some(Role::Splitter),

        // Grouping
        "ul" | "ol" | "menu" => Some(Role::List),
        "li" => Some(Role::ListItem),
        "dl" => Some(Role::DescriptionList),
        "dt" => Some(Role::Term),
        "dd" => Some(Role::Definition),
        "dialog" => Some(Role::Dialog),
        "fieldset" => Some(Role::Group),
        "form" => Some(Role::Form),
        "div" => Some(Role::GenericContainer),

        // Tables
        "table" => Some(Role::Table),
        "thead" | "tbody" | "tfoot" => Some(Role::RowGroup),
        "tr" => Some(Role::Row),
        "td" => Some(Role::Cell),
        "th" => match element_data.attr(local_name!("scope")) {
            Some("row") | Some("rowgroup") => Some(Role::RowHeader),
            _ => Some(Role::ColumnHeader),
        },

        // Interactive
        // An <a> is only a link when it has an href.
        "a" => match element_data.attr(local_name!("href")) {
            Some(_) => Some(Role::Link),
            None => Some(Role::GenericContainer),
        },
        "button" => Some(Role::Button),
        "label" => Some(Role::Label),
        "legend" => Some(Role::Label),
        // https://www.w3.org/TR/html-aam-1.0/#el-select-listbox: a list box, `multiple` or of a
        // display size above 1, else a combo box.
        "select" if select::is_list_box(element_data) => Some(Role::ListBox),
        "select" => Some(Role::ComboBox),
        "option" => Some(Role::ListBoxOption),
        "optgroup" => Some(Role::Group),
        "textarea" => Some(Role::MultilineTextInput),
        "progress" => Some(Role::ProgressIndicator),
        "meter" => Some(Role::Meter),
        "output" => Some(Role::Status),
        "summary" => Some(Role::DisclosureTriangle),

        // Inline semantics
        "code" => Some(Role::Code),
        "em" => Some(Role::Emphasis),
        "strong" => Some(Role::Strong),
        "mark" => Some(Role::Mark),
        "time" => Some(Role::Time),
        // An empty `alt` marks an image as decorative: it's presentational,
        // as `role="none"` is (https://www.w3.org/TR/html-aam-1.0/#el-img-empty-alt).
        "img" => match element_data.attr(local_name!("alt")) {
            Some("") => Some(Role::GenericContainer),
            _ => Some(Role::Image),
        },
        "iframe" => Some(Role::Iframe),

        "input" => {
            let ty = element_data.attr(local_name!("type")).unwrap_or("text");
            match ty {
                "button" | "submit" | "reset" | "image" => Some(Role::Button),
                "checkbox" => Some(Role::CheckBox),
                "color" => Some(Role::ColorWell),
                "date" => Some(Role::DateInput),
                "datetime-local" => Some(Role::DateTimeInput),
                "email" => Some(Role::EmailInput),
                "number" => Some(Role::NumberInput),
                "password" => Some(Role::PasswordInput),
                "radio" => Some(Role::RadioButton),
                "range" => Some(Role::Slider),
                "search" => Some(Role::SearchInput),
                "tel" => Some(Role::PhoneNumberInput),
                "time" => Some(Role::TimeInput),
                _ => Some(Role::TextInput),
            }
        }
        _ => None,
    }
}
