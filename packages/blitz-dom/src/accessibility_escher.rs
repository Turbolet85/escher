#[cfg(feature = "custom-widget")]
use crate::VirtualNodeDeclaration;
use crate::{
    BaseDocument, BoundingRect, ElementData, Node as BlitzDomNode, NodeId as BlitzDomNodeId,
    local_name,
};
use accesskit::{Live, Node as AccessKitNode, NodeId as AccessKitNodeId, Role};
#[cfg(feature = "custom-widget")]
use std::cell::RefCell;
use std::collections::HashMap;
#[cfg(feature = "custom-widget")]
use std::collections::HashSet;
use stylo_taffy::CopyStyleGetters;

/// Converts a viewport-relative [`BoundingRect`] into an [`accesskit::Rect`] strictly when all
/// coordinates and extents are finite and non-negative.
pub fn finite_accesskit_rect(rect: BoundingRect) -> Option<accesskit::Rect> {
    if !(rect.x.is_finite()
        && rect.y.is_finite()
        && rect.width.is_finite()
        && rect.height.is_finite()
        && rect.width >= 0.0
        && rect.height >= 0.0)
    {
        return None;
    }
    let x1 = rect.x + rect.width;
    let y1 = rect.y + rect.height;
    if !(x1.is_finite() && y1.is_finite()) {
        return None;
    }
    Some(accesskit::Rect {
        x0: rect.x,
        y0: rect.y,
        x1,
        y1,
    })
}

fn is_element_rendered_box(node: &BlitzDomNode) -> bool {
    node.flags.is_in_document()
        && !node.under_display_none()
        && !node
            .primary_styles()
            .is_some_and(|s| s.clone_display().is_contents())
}

impl BaseDocument {
    /// Populates finite logical-viewport screen-space bounds on an element's AccessKit node.
    pub(crate) fn write_escher_bounds(&self, node: &BlitzDomNode, builder: &mut AccessKitNode) {
        if let Some(rect) = self.accessibility_element_bounds(node) {
            builder.set_bounds(rect);
        }
    }

    fn accessibility_element_bounds(&self, node: &BlitzDomNode) -> Option<accesskit::Rect> {
        if let Some(bounds) = self.select_list_bounds(node.id) {
            return finite_accesskit_rect(bounds);
        }
        if let Some(select) = self.closed_select_of(node.id) {
            return self.closed_select_bounds(select);
        }
        if !is_element_rendered_box(node) {
            return None;
        }
        if node.is_non_atomic_inline() {
            let _ = node.inline_fragment_boxes()?;
        } else if node.try_layout_data().is_none() {
            return None;
        }
        self.get_client_bounding_rect(node.id)
            .and_then(finite_accesskit_rect)
    }

    fn closed_select_of(&self, node: BlitzDomNodeId) -> Option<BlitzDomNodeId> {
        let select = self.select_of(node)?;
        (!self.is_list_box(select) && self.open_select() != Some(select)).then_some(select)
    }

    fn closed_select_bounds(&self, select: BlitzDomNodeId) -> Option<accesskit::Rect> {
        let select_node = self.get_node(select)?;
        if !is_element_rendered_box(select_node) || select_node.try_layout_data().is_none() {
            return None;
        }
        self.get_client_bounding_rect(select)
            .and_then(finite_accesskit_rect)
    }

    /// Resolves HTML-AAM 1.0 contextual landmark roles for native `<header>` and `<footer>`
    /// elements: `Banner` / `ContentInfo` when not scoped by `<main>`, HTML sectioning content,
    /// or an equivalent ARIA landmark, else `Header` / `Footer`.
    /// <https://www.w3.org/TR/html-aam-1.0/#el-header>
    /// <https://www.w3.org/TR/html-aam-1.0/#el-footer>
    pub(crate) fn resolve_escher_landmark_role(
        &self,
        node: &BlitzDomNode,
        base_role: Role,
    ) -> Role {
        match base_role {
            Role::Header if !self.has_landmark_scoping_ancestor(node) => Role::Banner,
            Role::Footer if !self.has_landmark_scoping_ancestor(node) => Role::ContentInfo,
            _ => base_role,
        }
    }

    fn has_landmark_scoping_ancestor(&self, node: &BlitzDomNode) -> bool {
        let mut current = node.parent;
        while let Some(ancestor_id) = current {
            let Some(ancestor) = self.get_node(ancestor_id) else {
                break;
            };
            if ancestor
                .element_data()
                .is_some_and(is_landmark_scoping_element)
            {
                return true;
            }
            current = ancestor.parent;
        }
        false
    }

    /// Promotes native `<section>` elements carrying an author-supplied accessible name
    /// (`aria-labelledby` resolving to non-empty text, non-empty trimmed `aria-label`, or
    /// non-empty trimmed `title`) to `Role::Region` per HTML-AAM 1.0, without copying `title`
    /// text onto the AccessKit node.
    /// <https://www.w3.org/TR/html-aam-1.0/#el-section>
    pub(crate) fn promote_named_sections(
        &self,
        unroled_sections: &[BlitzDomNodeId],
        nodes: &mut HashMap<BlitzDomNodeId, (AccessKitNodeId, AccessKitNode)>,
    ) {
        for &section_id in unroled_sections {
            let Some((_, builder)) = nodes.get_mut(&section_id) else {
                continue;
            };
            let has_title = self
                .get_node(section_id)
                .and_then(|node| node.attr(local_name!("title")))
                .is_some_and(|title| !title.trim().is_empty());
            if builder.label().is_some() || has_title {
                builder.set_role(Role::Region);
            }
        }
    }

    /// Resolves `aria-activedescendant` references after all DOM accessibility nodes are built,
    /// leaving native `<select>` elements under engine-managed active-descendant control.
    /// <https://www.w3.org/TR/wai-aria-1.2/#aria-activedescendant>
    pub(crate) fn resolve_active_descendants(
        &self,
        candidates: &[BlitzDomNodeId],
        nodes: &mut HashMap<BlitzDomNodeId, (AccessKitNodeId, AccessKitNode)>,
    ) {
        for &owner_id in candidates {
            let Some(raw_attr) = self
                .get_node(owner_id)
                .and_then(|node| node.element_data())
                .filter(|el| el.name.local != local_name!("select"))
                .and_then(|el| el.attr(local_name!("aria-activedescendant")))
            else {
                continue;
            };
            let Some(target_id) = self.resolve_valid_active_descendant(owner_id, raw_attr, nodes)
            else {
                continue;
            };
            if let Some((_, builder)) = nodes.get_mut(&owner_id) {
                builder.set_active_descendant(target_id);
            }
        }
    }

    fn resolve_valid_active_descendant(
        &self,
        owner: BlitzDomNodeId,
        raw_attr: &str,
        nodes: &HashMap<BlitzDomNodeId, (AccessKitNodeId, AccessKitNode)>,
    ) -> Option<AccessKitNodeId> {
        let id = raw_attr.trim_ascii();
        if id.is_empty() || id.bytes().any(|b| b.is_ascii_whitespace()) {
            return None;
        }
        let target = self.get_element_by_id(id)?;
        if target == owner
            || !nodes.contains_key(&target)
            || self.is_active_descendant_target_excluded(target)
        {
            return None;
        }
        Some(AccessKitNodeId(target.as_u64()))
    }

    fn is_active_descendant_target_excluded(&self, target: BlitzDomNodeId) -> bool {
        let mut current = Some(target);
        while let Some(node_id) = current {
            let Some(node) = self.get_node(node_id) else {
                return true;
            };
            if node
                .element_data()
                .is_some_and(is_excluded_active_target_element)
            {
                return true;
            }
            current = node.parent;
        }
        false
    }
}

/// Writes ARIA live-region, busy, and finite numeric range properties onto an element's
/// AccessKit node without panicking or emitting untrusted attribute text.
pub(crate) fn write_escher_aria_states(
    element_data: &ElementData,
    role: Role,
    builder: &mut AccessKitNode,
) {
    write_live(element_data, builder);
    write_busy(element_data, builder);
    write_numeric_range(element_data, role, builder);
}

/// <https://www.w3.org/TR/wai-aria-1.2/#aria-live>
fn write_live(element_data: &ElementData, builder: &mut AccessKitNode) {
    match element_data
        .attr(local_name!("aria-live"))
        .map(str::trim_ascii)
    {
        Some("off") => builder.set_live(Live::Off),
        Some("polite") => builder.set_live(Live::Polite),
        Some("assertive") => builder.set_live(Live::Assertive),
        _ => {}
    }
}

/// <https://www.w3.org/TR/wai-aria-1.2/#aria-busy>
fn write_busy(element_data: &ElementData, builder: &mut AccessKitNode) {
    if element_data
        .attr(local_name!("aria-busy"))
        .map(str::trim_ascii)
        == Some("true")
    {
        builder.set_busy();
    }
}

fn is_range_role(role: Role) -> bool {
    matches!(
        role,
        Role::SpinButton | Role::Slider | Role::ProgressIndicator | Role::ScrollBar | Role::Meter
    )
}

fn parse_finite_aria_number(raw: &str) -> Option<f64> {
    let trimmed = raw.trim_ascii();
    if trimmed.is_empty() {
        return None;
    }
    let value = trimmed.parse::<f64>().ok()?;
    if !value.is_finite() {
        return None;
    }
    Some(if value == 0.0 { 0.0 } else { value })
}

/// Writes finite numeric `aria-valuenow`, `aria-valuemin`, and `aria-valuemax` on ARIA range
/// roles without reading native HTML `value`/`min`/`max` attributes.
/// <https://www.w3.org/TR/wai-aria-1.2/#spinbutton>
/// <https://www.w3.org/TR/wai-aria-1.2/#aria-valuenow>
/// <https://www.w3.org/TR/wai-aria-1.2/#aria-valuemin>
/// <https://www.w3.org/TR/wai-aria-1.2/#aria-valuemax>
fn write_numeric_range(element_data: &ElementData, role: Role, builder: &mut AccessKitNode) {
    if !is_range_role(role) {
        return;
    }
    if let Some(now) = element_data
        .attr(local_name!("aria-valuenow"))
        .and_then(parse_finite_aria_number)
    {
        builder.set_numeric_value(now);
    }
    if let Some(min) = element_data
        .attr(local_name!("aria-valuemin"))
        .and_then(parse_finite_aria_number)
    {
        builder.set_min_numeric_value(min);
    }
    if let Some(max) = element_data
        .attr(local_name!("aria-valuemax"))
        .and_then(parse_finite_aria_number)
    {
        builder.set_max_numeric_value(max);
    }
}

fn is_landmark_scoping_element(element_data: &ElementData) -> bool {
    matches!(
        &*element_data.name.local,
        "article" | "aside" | "main" | "nav" | "section"
    ) || matches!(
        element_data.attr(local_name!("role")).map(str::trim_ascii),
        Some("article" | "complementary" | "main" | "navigation" | "region")
    )
}

fn is_excluded_active_target_element(element_data: &ElementData) -> bool {
    element_data.has_attr(local_name!("hidden"))
        || element_data.has_attr(local_name!("inert"))
        || element_data
            .attr(local_name!("aria-hidden"))
            .map(str::trim_ascii)
            == Some("true")
}

/// Why a custom-widget virtual-node declaration was not taken. The first rule that applies, in
/// this order, decides.
#[cfg(feature = "custom-widget")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VirtualNodeRefusal {
    /// The key is empty.
    EmptyKey,
    /// The key holds `/`.
    KeyHoldsSlash,
    /// An earlier declaration of the canvas already claimed the key.
    DuplicateKey,
    /// The name is empty.
    EmptyName,
    /// The region does not lie wholly inside the canvas's content box, or is empty.
    RegionOutside,
}

/// A custom-widget declaration refused during validation: its position in the widget's list and
/// the refusal reason. It holds nothing the app wrote.
#[cfg(feature = "custom-widget")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RefusedDeclaration {
    /// The declaration's position in the list the widget answered.
    pub index: usize,
    /// Why it was not taken.
    pub refusal: VirtualNodeRefusal,
}

/// The result of validating a canvas's virtual-node declarations against its content box.
#[cfg(feature = "custom-widget")]
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ValidatedVirtualNodes {
    /// The declarations taken, in declaration order.
    pub nodes: Vec<VirtualNodeDeclaration>,
    /// The declarations refused, in declaration order.
    pub refused: Vec<RefusedDeclaration>,
}

/// Why a node's virtual-node declarations cannot be read.
#[cfg(feature = "custom-widget")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VirtualNodesUnread {
    /// The node is stale, no element, holds no widget, or reads no stable id.
    NoCanvas,
    /// The canvas has not been laid out yet, so it has no content box.
    NotLaidOut,
}

/// Timing and node-count statistics recorded for virtual-node validation and merging inside an
/// active [`capture_virtual_sync_stats`] scope.
#[cfg(feature = "custom-widget")]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct VirtualSyncStats {
    /// Cumulative wall time spent validating, overlaying, and merging virtual nodes.
    pub duration: web_time::Duration,
    /// Whether at least one virtual-sync phase ran inside this capture scope.
    pub synced: bool,
    /// Active virtual-node count reported by the latest full-tree pass inside this scope.
    pub merged_nodes: usize,
}

#[cfg(feature = "custom-widget")]
thread_local! {
    static VIRTUAL_SYNC_STACK: RefCell<Vec<VirtualSyncStats>> = const { RefCell::new(Vec::new()) };
}

#[cfg(feature = "custom-widget")]
struct VirtualSyncScopeGuard {
    depth: usize,
}

#[cfg(feature = "custom-widget")]
impl VirtualSyncScopeGuard {
    fn push() -> Self {
        let depth = VIRTUAL_SYNC_STACK.with(|stack| {
            let mut stack = stack.borrow_mut();
            stack.push(VirtualSyncStats::default());
            stack.len()
        });
        Self { depth }
    }

    fn finish(self) -> VirtualSyncStats {
        let captured = VIRTUAL_SYNC_STACK.with(|stack| {
            let mut stack = stack.borrow_mut();
            stack.truncate(self.depth);
            stack.pop().unwrap_or_default()
        });
        std::mem::forget(self);
        captured
    }
}

#[cfg(feature = "custom-widget")]
impl Drop for VirtualSyncScopeGuard {
    fn drop(&mut self) {
        let _ = VIRTUAL_SYNC_STACK.try_with(|stack| {
            if let Ok(mut stack) = stack.try_borrow_mut() {
                stack.truncate(self.depth.saturating_sub(1));
            }
        });
    }
}

/// Runs `f` inside an unwind-safe thread-local virtual-sync timing scope and returns its value
/// alongside the accumulated [`VirtualSyncStats`].
#[cfg(feature = "custom-widget")]
pub fn capture_virtual_sync_stats<T>(f: impl FnOnce() -> T) -> (T, VirtualSyncStats) {
    let guard = VirtualSyncScopeGuard::push();
    let value = f();
    (value, guard.finish())
}

/// Returns `true` when a [`capture_virtual_sync_stats`] scope is active on the current thread.
#[cfg(feature = "custom-widget")]
pub fn is_virtual_sync_timing_active() -> bool {
    let mut active = false;
    let _ = VIRTUAL_SYNC_STACK.try_with(|stack| {
        if let Ok(stack) = stack.try_borrow() {
            active = !stack.is_empty();
        }
    });
    active
}

/// Records `duration` (and optionally the latest full-tree `merged_nodes` count) into the
/// innermost active [`capture_virtual_sync_stats`] scope on the current thread, if any.
#[cfg(feature = "custom-widget")]
pub fn record_virtual_sync_phase(duration: web_time::Duration, merged_nodes: Option<usize>) {
    let _ = VIRTUAL_SYNC_STACK.try_with(|stack| {
        if let Ok(mut stack) = stack.try_borrow_mut()
            && let Some(frame) = stack.last_mut()
        {
            frame.duration = frame.duration.saturating_add(duration);
            frame.synced = true;
            if let Some(count) = merged_nodes {
                frame.merged_nodes = count;
            }
        }
    });
}

/// Metadata recorded for one custom-widget virtual node merged into an accessibility tree.
#[cfg(feature = "custom-widget")]
#[derive(Debug, Clone, PartialEq)]
pub struct MergedVirtualNode {
    /// The AccessKit node id assigned to the merged virtual node.
    pub tree_id: accesskit::NodeId,
    /// The owning canvas element's DOM node id.
    pub owner: BlitzDomNodeId,
    /// The virtual node's validated author key.
    pub key: String,
    /// Logical-viewport bounding rect of the virtual node's region.
    pub bounds: BoundingRect,
}

/// Validates each declaration in order against a content box of `width` × `height`.
///
/// The first applicable rule refuses a declaration: empty key, key holding `/`, duplicate key
/// (the first claimant keeps the key even if later refused), empty name, or region outside the
/// content box (including non-finite or non-positive extents).
#[cfg(feature = "custom-widget")]
pub fn validate_virtual_declarations(
    width: f64,
    height: f64,
    declarations: &[VirtualNodeDeclaration],
) -> ValidatedVirtualNodes {
    let mut validated = ValidatedVirtualNodes::default();
    let mut claimed: HashSet<&str> = HashSet::new();
    for (index, declaration) in declarations.iter().enumerate() {
        match check_virtual_declaration(width, height, declaration, &mut claimed) {
            Ok(()) => validated.nodes.push(declaration.clone()),
            Err(refusal) => validated
                .refused
                .push(RefusedDeclaration { index, refusal }),
        }
    }
    validated
}

#[cfg(feature = "custom-widget")]
fn check_virtual_declaration<'a>(
    width: f64,
    height: f64,
    declaration: &'a VirtualNodeDeclaration,
    claimed: &mut HashSet<&'a str>,
) -> Result<(), VirtualNodeRefusal> {
    let key = declaration.key.as_str();
    if key.is_empty() {
        return Err(VirtualNodeRefusal::EmptyKey);
    }
    if key.contains('/') {
        return Err(VirtualNodeRefusal::KeyHoldsSlash);
    }
    if !claimed.insert(key) {
        return Err(VirtualNodeRefusal::DuplicateKey);
    }
    if declaration.name.is_empty() {
        return Err(VirtualNodeRefusal::EmptyName);
    }
    if !region_inside(&declaration.region, width, height) {
        return Err(VirtualNodeRefusal::RegionOutside);
    }
    Ok(())
}

#[cfg(feature = "custom-widget")]
fn region_inside(region: &BoundingRect, width: f64, height: f64) -> bool {
    width.is_finite()
        && height.is_finite()
        && region.x >= 0.0
        && region.y >= 0.0
        && region.width > 0.0
        && region.height > 0.0
        && region.x + region.width <= width
        && region.y + region.height <= height
}

/// The accessibility tree id of the `n`th taken virtual node of `canvas`: the canvas's slot index
/// in the low 32 bits and `2 * (n + 1)` in the high 32. Its high half is always even and non-zero,
/// so it collides with neither any DOM node id (whose version is odd) nor the window's `u64::MAX`.
/// Returns `None` past `2^31 - 1` nodes on one canvas.
#[cfg(feature = "custom-widget")]
pub fn virtual_node_tree_id(canvas: BlitzDomNodeId, n: usize) -> Option<accesskit::NodeId> {
    let high = u32::try_from(n.checked_add(1)?.checked_mul(2)?).ok()?;
    let index = canvas.as_u64() & u64::from(u32::MAX);
    Some(accesskit::NodeId((u64::from(high) << 32) | index))
}

#[cfg(feature = "custom-widget")]
fn build_virtual_accesskit_node(
    declaration: &VirtualNodeDeclaration,
    rect: accesskit::Rect,
) -> AccessKitNode {
    let mut node = AccessKitNode::new(declaration.role);
    node.set_label(declaration.name.clone());
    node.set_bounds(rect);
    if declaration.disabled {
        node.set_disabled();
    }
    if let Some(selected) = declaration.selected {
        node.set_selected(selected);
    }
    node
}

#[cfg(feature = "custom-widget")]
impl BaseDocument {
    /// Reads and validates the virtual-node declarations of `canvas` against its laid-out content
    /// box. Returns [`VirtualNodesUnread::NoCanvas`] for a stale, non-element, or non-widget node,
    /// and [`VirtualNodesUnread::NotLaidOut`] before the canvas's first layout.
    pub fn validate_canvas_virtual_nodes(
        &self,
        canvas: BlitzDomNodeId,
    ) -> Result<ValidatedVirtualNodes, VirtualNodesUnread> {
        let node = self.get_node(canvas).ok_or(VirtualNodesUnread::NoCanvas)?;
        let widget = &node
            .element_data()
            .and_then(|element| element.custom_widget_data())
            .ok_or(VirtualNodesUnread::NoCanvas)?
            .widget;
        let layout = &node
            .try_layout_data()
            .ok_or(VirtualNodesUnread::NotLaidOut)?
            .final_layout;
        let width = layout.size.width
            - layout.border.left
            - layout.border.right
            - layout.padding.left
            - layout.padding.right;
        let height = layout.size.height
            - layout.border.top
            - layout.border.bottom
            - layout.padding.top
            - layout.padding.bottom;
        Ok(validate_virtual_declarations(
            f64::from(width.max(0.0)),
            f64::from(height.max(0.0)),
            &widget.virtual_nodes(),
        ))
    }

    pub(crate) fn merge_virtual_nodes(
        &self,
        canvases: &[BlitzDomNodeId],
        dom_nodes: &mut HashMap<BlitzDomNodeId, (accesskit::NodeId, AccessKitNode)>,
    ) -> (
        Vec<(accesskit::NodeId, AccessKitNode)>,
        Vec<MergedVirtualNode>,
    ) {
        let start = is_virtual_sync_timing_active().then(web_time::Instant::now);
        let mut added = Vec::new();
        let mut merged = Vec::new();
        for &canvas in canvases {
            let Ok(validated) = self.validate_canvas_virtual_nodes(canvas) else {
                continue;
            };
            self.append_canvas_virtual_nodes(
                canvas,
                validated.nodes,
                dom_nodes,
                &mut added,
                &mut merged,
            );
        }
        if let Some(start) = start {
            record_virtual_sync_phase(start.elapsed(), Some(merged.len()));
        }
        (added, merged)
    }

    fn append_canvas_virtual_nodes(
        &self,
        canvas: BlitzDomNodeId,
        declarations: Vec<VirtualNodeDeclaration>,
        dom_nodes: &mut HashMap<BlitzDomNodeId, (accesskit::NodeId, AccessKitNode)>,
        added: &mut Vec<(accesskit::NodeId, AccessKitNode)>,
        merged: &mut Vec<MergedVirtualNode>,
    ) {
        let Some((_, parent)) = dom_nodes.get_mut(&canvas) else {
            return;
        };
        for (n, declaration) in declarations.into_iter().enumerate() {
            let Some(tree_id) = virtual_node_tree_id(canvas, n) else {
                break;
            };
            let Some(bounds) =
                self.get_content_rect_client_bounding_rect(canvas, declaration.region)
            else {
                continue;
            };
            let Some(rect) = finite_accesskit_rect(bounds) else {
                continue;
            };
            let node = build_virtual_accesskit_node(&declaration, rect);
            parent.push_child(tree_id);
            added.push((tree_id, node));
            merged.push(MergedVirtualNode {
                tree_id,
                owner: canvas,
                key: declaration.key,
                bounds,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{finite_accesskit_rect, parse_finite_aria_number, write_escher_aria_states};
    use crate::{
        Attribute, BaseDocument, BoundingRect, DocumentConfig, ElementData, QualName, qual_name,
    };
    use accesskit::{Live, Node as AccessKitNode, NodeId as AccessKitNodeId, Role};
    use blitz_traits::shell::{ColorScheme, Viewport};

    fn attr(name: &str, value: &str) -> Attribute {
        Attribute {
            name: QualName::new(None, markup5ever::ns!(), name.into()),
            value: value.to_string(),
        }
    }

    #[test]
    fn parse_finite_aria_number_accepts_finite_and_rejects_non_finite_and_garbage() {
        assert_eq!(parse_finite_aria_number("0"), Some(0.0));
        assert_eq!(parse_finite_aria_number("42"), Some(42.0));
        assert_eq!(parse_finite_aria_number(" -12.5 "), Some(-12.5));
        assert_eq!(parse_finite_aria_number("\t1.5e2\n"), Some(150.0));

        let neg_zero = parse_finite_aria_number("-0.0").expect("-0.0 parses");
        assert_eq!(neg_zero, 0.0);
        assert!(neg_zero.is_sign_positive(), "-0.0 normalizes to +0.0");
        let neg_zero_int = parse_finite_aria_number(" -0 ").expect("-0 parses");
        assert!(neg_zero_int.is_sign_positive());

        let long = "9".repeat(5_500);
        for raw in [
            "",
            "   \t\n",
            "NaN",
            "nan",
            "-NaN",
            "inf",
            "Infinity",
            "-inf",
            "-Infinity",
            "+Infinity",
            "1e309",
            "-1e309",
            "abc",
            "12px",
            "1 2",
            long.as_str(),
        ] {
            assert_eq!(parse_finite_aria_number(raw), None, "raw={raw:?}");
        }
    }

    #[test]
    fn write_escher_aria_states_enforces_closed_sets_and_range_role_gating() {
        let long = "long-untrusted-".repeat(400);
        let live_cases = [
            (Some("off"), Some(Live::Off)),
            (Some("polite"), Some(Live::Polite)),
            (Some("assertive"), Some(Live::Assertive)),
            (Some(" polite "), Some(Live::Polite)),
            (Some("POLITE"), None),
            (Some(""), None),
            (Some("invalid"), None),
            (Some(long.as_str()), None),
            (None, None),
        ];
        for (value, expected) in live_cases {
            let attrs = value
                .map(|v| vec![attr("aria-live", v)])
                .unwrap_or_default();
            let el = ElementData::new(qual_name!("div", html), attrs);
            let mut node = AccessKitNode::new(Role::GenericContainer);
            write_escher_aria_states(&el, Role::GenericContainer, &mut node);
            assert_eq!(node.live(), expected, "aria-live={value:?}");
        }

        let busy_cases = [
            (Some("true"), true),
            (Some(" true "), true),
            (Some("false"), false),
            (Some("TRUE"), false),
            (Some(""), false),
            (Some(long.as_str()), false),
            (None, false),
        ];
        for (value, expected) in busy_cases {
            let attrs = value
                .map(|v| vec![attr("aria-busy", v)])
                .unwrap_or_default();
            let el = ElementData::new(qual_name!("div", html), attrs);
            let mut node = AccessKitNode::new(Role::GenericContainer);
            write_escher_aria_states(&el, Role::GenericContainer, &mut node);
            assert_eq!(node.is_busy(), expected, "aria-busy={value:?}");
        }

        let range_attrs = vec![
            attr("aria-valuenow", "5"),
            attr("aria-valuemin", "0"),
            attr("aria-valuemax", "10"),
        ];
        let el = ElementData::new(qual_name!("div", html), range_attrs);
        for role in [
            Role::SpinButton,
            Role::Slider,
            Role::ProgressIndicator,
            Role::ScrollBar,
            Role::Meter,
        ] {
            let mut node = AccessKitNode::new(role);
            write_escher_aria_states(&el, role, &mut node);
            assert_eq!(node.numeric_value(), Some(5.0), "{role:?}");
            assert_eq!(node.min_numeric_value(), Some(0.0), "{role:?}");
            assert_eq!(node.max_numeric_value(), Some(10.0), "{role:?}");
        }
        for role in [Role::GenericContainer, Role::Button, Role::TextInput] {
            let mut node = AccessKitNode::new(role);
            write_escher_aria_states(&el, role, &mut node);
            assert_eq!(node.numeric_value(), None, "{role:?}");
            assert_eq!(node.min_numeric_value(), None, "{role:?}");
            assert_eq!(node.max_numeric_value(), None, "{role:?}");
        }
    }

    #[test]
    fn active_descendant_resolves_duplicate_id_by_dom_tree_order_after_dynamic_insertion() {
        let mut doc = BaseDocument::new(DocumentConfig::default());
        let root = doc.root_node().id;
        let mut mutr = doc.mutate();
        let html = mutr.create_element(qual_name!("html", html), vec![]);
        let body = mutr.create_element(qual_name!("body", html), vec![]);
        let list = mutr.create_element(
            qual_name!("div", html),
            vec![
                attr("id", "list"),
                attr("role", "listbox"),
                attr("aria-activedescendant", "dup"),
            ],
        );
        let second = mutr.create_element(
            qual_name!("div", html),
            vec![attr("id", "dup"), attr("role", "option")],
        );
        mutr.append_children(root, &[html]);
        mutr.append_children(html, &[body]);
        mutr.append_children(body, &[list]);
        mutr.append_children(list, &[second]);

        // Dynamically insert a second element with the same id BEFORE `second` so
        // `nodes_to_id` insertion order disagrees with DOM tree order.
        let first = mutr.create_element(
            qual_name!("div", html),
            vec![attr("id", "dup"), attr("role", "option")],
        );
        mutr.insert_nodes_before(second, &[first]);
        drop(mutr);

        let tree = doc.build_accessibility_tree();
        let list_node = tree
            .nodes
            .iter()
            .find(|(id, _)| *id == AccessKitNodeId(list.as_u64()))
            .map(|(_, node)| node)
            .expect("listbox built");
        assert_eq!(
            list_node.active_descendant(),
            Some(AccessKitNodeId(first.as_u64())),
            "DOM first-match must win over insertion order"
        );

        // Hiding the first match must yield None rather than falling through to `second`.
        let mut mutr = doc.mutate();
        mutr.set_attribute(
            first,
            QualName::new(None, markup5ever::ns!(), "hidden".into()),
            "",
        );
        drop(mutr);

        let tree = doc.build_accessibility_tree();
        let list_node = tree
            .nodes
            .iter()
            .find(|(id, _)| *id == AccessKitNodeId(list.as_u64()))
            .map(|(_, node)| node)
            .expect("listbox built");
        assert_eq!(
            list_node.active_descendant(),
            None,
            "excluded first duplicate must not fall through to second match"
        );
    }

    #[test]
    fn active_descendant_excludes_self_hidden_aria_hidden_and_inert_in_bare_document() {
        let mut doc = BaseDocument::new(DocumentConfig::default());
        let root = doc.root_node().id;
        let mut mutr = doc.mutate();
        let html = mutr.create_element(qual_name!("html", html), vec![]);
        let body = mutr.create_element(qual_name!("body", html), vec![]);
        let list = mutr.create_element(
            qual_name!("div", html),
            vec![attr("id", "list"), attr("role", "listbox")],
        );
        let ok = mutr.create_element(
            qual_name!("div", html),
            vec![attr("id", "ok"), attr("role", "option")],
        );
        let hidden_el = mutr.create_element(
            qual_name!("div", html),
            vec![
                attr("id", "hid"),
                attr("hidden", ""),
                attr("role", "option"),
            ],
        );
        let hidden_wrap = mutr.create_element(qual_name!("div", html), vec![attr("hidden", "")]);
        let hidden_child = mutr.create_element(
            qual_name!("div", html),
            vec![attr("id", "hid-child"), attr("role", "option")],
        );
        let aria_hid = mutr.create_element(
            qual_name!("div", html),
            vec![
                attr("id", "aria-hid"),
                attr("aria-hidden", "true"),
                attr("role", "option"),
            ],
        );
        let aria_hid_wrap =
            mutr.create_element(qual_name!("div", html), vec![attr("aria-hidden", "true")]);
        let aria_hid_child = mutr.create_element(
            qual_name!("div", html),
            vec![
                attr("id", "aria-hid-child"),
                attr("aria-hidden", "false"),
                attr("role", "option"),
            ],
        );
        let inert_wrap = mutr.create_element(qual_name!("div", html), vec![attr("inert", "")]);
        let inert_child = mutr.create_element(
            qual_name!("div", html),
            vec![attr("id", "inert-child"), attr("role", "option")],
        );
        mutr.append_children(root, &[html]);
        mutr.append_children(html, &[body]);
        mutr.append_children(body, &[list]);
        mutr.append_children(
            list,
            &[
                ok,
                hidden_el,
                hidden_wrap,
                aria_hid,
                aria_hid_wrap,
                inert_wrap,
            ],
        );
        mutr.append_children(hidden_wrap, &[hidden_child]);
        mutr.append_children(aria_hid_wrap, &[aria_hid_child]);
        mutr.append_children(inert_wrap, &[inert_child]);
        drop(mutr);

        let ad_attr = QualName::new(None, markup5ever::ns!(), "aria-activedescendant".into());
        let read_ad = |doc: &BaseDocument| {
            let tree = doc.build_accessibility_tree();
            tree.nodes
                .iter()
                .find(|(id, _)| *id == AccessKitNodeId(list.as_u64()))
                .and_then(|(_, node)| node.active_descendant())
        };

        for (raw, expected) in [
            ("ok", Some(AccessKitNodeId(ok.as_u64()))),
            ("  ok  ", Some(AccessKitNodeId(ok.as_u64()))),
            ("list", None),
            ("", None),
            ("   ", None),
            ("ok hid", None),
            ("missing", None),
            ("hid", None),
            ("hid-child", None),
            ("aria-hid", None),
            ("aria-hid-child", None),
            ("inert-child", None),
        ] {
            let mut mutr = doc.mutate();
            mutr.set_attribute(list, ad_attr.clone(), raw);
            drop(mutr);
            assert_eq!(read_ad(&doc), expected, "aria-activedescendant={raw:?}");
        }
    }

    #[test]
    fn finite_accesskit_rect_rejects_non_finite_negative_and_overflow() {
        let valid = finite_accesskit_rect(BoundingRect {
            x: 10.5,
            y: -4.0,
            width: 20.0,
            height: 15.25,
        });
        assert_eq!(
            valid,
            Some(accesskit::Rect {
                x0: 10.5,
                y0: -4.0,
                x1: 30.5,
                y1: 11.25,
            })
        );

        let zero = finite_accesskit_rect(BoundingRect {
            x: 5.0,
            y: 6.0,
            width: 0.0,
            height: 0.0,
        });
        assert_eq!(
            zero,
            Some(accesskit::Rect {
                x0: 5.0,
                y0: 6.0,
                x1: 5.0,
                y1: 6.0,
            })
        );

        let rejected = [
            BoundingRect {
                x: f64::NAN,
                y: 0.0,
                width: 10.0,
                height: 10.0,
            },
            BoundingRect {
                x: 0.0,
                y: f64::INFINITY,
                width: 10.0,
                height: 10.0,
            },
            BoundingRect {
                x: 0.0,
                y: 0.0,
                width: f64::NEG_INFINITY,
                height: 10.0,
            },
            BoundingRect {
                x: 0.0,
                y: 0.0,
                width: -0.1,
                height: 10.0,
            },
            BoundingRect {
                x: 0.0,
                y: 0.0,
                width: 10.0,
                height: -1.0,
            },
            BoundingRect {
                x: f64::MAX,
                y: 0.0,
                width: f64::MAX,
                height: 10.0,
            },
            BoundingRect {
                x: 0.0,
                y: f64::MAX,
                width: 10.0,
                height: f64::MAX,
            },
        ];
        for (row, rect) in rejected.into_iter().enumerate() {
            assert_eq!(finite_accesskit_rect(rect), None, "row {row}");
        }
    }

    #[test]
    fn pre_layout_and_display_contents_elements_omit_bounds() {
        let mut doc = BaseDocument::new(DocumentConfig {
            viewport: Some(Viewport::new(400, 300, 1.0, ColorScheme::Light)),
            ..Default::default()
        });
        let root = doc.root_node().id;
        let mut mutr = doc.mutate();
        let html = mutr.create_element(qual_name!("html", html), vec![]);
        let body = mutr.create_element(
            qual_name!("body", html),
            vec![attr("style", "display: block; margin: 0;")],
        );
        let wrapper = mutr.create_element(
            qual_name!("div", html),
            vec![attr("style", "display: contents;")],
        );
        let child = mutr.create_element(
            qual_name!("div", html),
            vec![attr("style", "display: block; width: 120px; height: 40px;")],
        );
        mutr.append_children(root, &[html]);
        mutr.append_children(html, &[body]);
        mutr.append_children(body, &[wrapper]);
        mutr.append_children(wrapper, &[child]);
        drop(mutr);

        // Before layout, no element carries bounds.
        let pre_tree = doc.build_accessibility_tree();
        for (id, node) in &pre_tree.nodes {
            if *id == accesskit::NodeId(wrapper.as_u64())
                || *id == accesskit::NodeId(child.as_u64())
            {
                assert!(
                    node.bounds().is_none(),
                    "pre-layout element must omit bounds"
                );
            }
        }

        // After layout, display: contents still omits bounds while its laid-out child carries them.
        doc.resolve_at_time_origin();
        let post_tree = doc.build_accessibility_tree();
        let find = |dom_id: crate::NodeId| {
            post_tree
                .nodes
                .iter()
                .find(|(id, _)| *id == accesskit::NodeId(dom_id.as_u64()))
                .map(|(_, node)| node)
                .expect("element in accessibility tree")
        };
        assert!(
            find(wrapper).bounds().is_none(),
            "display: contents omits bounds"
        );
        let child_bounds = find(child).bounds().expect("laid-out child carries bounds");
        assert!((child_bounds.width() - 120.0).abs() < 1e-3);
        assert!((child_bounds.height() - 40.0).abs() < 1e-3);
    }

    #[test]
    fn active_descendant_excludes_select_whitespace_literal_ids_and_dropped_nodes() {
        let mut doc = BaseDocument::new(DocumentConfig {
            viewport: Some(Viewport::new(400, 300, 1.0, ColorScheme::Light)),
            ..Default::default()
        });
        let root = doc.root_node().id;
        let mut mutr = doc.mutate();
        let html = mutr.create_element(qual_name!("html", html), vec![]);
        let body = mutr.create_element(qual_name!("body", html), vec![]);
        let select = mutr.create_element(
            qual_name!("select", html),
            vec![attr("aria-activedescendant", "opt-1")],
        );
        let opt1 = mutr.create_element(qual_name!("option", html), vec![attr("id", "opt-1")]);
        let listbox = mutr.create_element(
            qual_name!("div", html),
            vec![
                attr("role", "listbox"),
                attr("aria-activedescendant", "opt-2"),
            ],
        );
        let opt2 = mutr.create_element(
            qual_name!("div", html),
            vec![attr("role", "option"), attr("id", "opt-2")],
        );
        let space_owner = mutr.create_element(
            qual_name!("div", html),
            vec![
                attr("role", "listbox"),
                attr("aria-activedescendant", "a b"),
            ],
        );
        let space_target = mutr.create_element(
            qual_name!("div", html),
            vec![attr("role", "option"), attr("id", "a b")],
        );
        let empty_owner = mutr.create_element(
            qual_name!("div", html),
            vec![attr("role", "listbox"), attr("aria-activedescendant", "")],
        );
        let empty_target = mutr.create_element(
            qual_name!("div", html),
            vec![attr("role", "option"), attr("id", "")],
        );
        let dropped = mutr.create_element(qual_name!("div", html), vec![]);
        mutr.append_children(root, &[html]);
        mutr.append_children(html, &[body]);
        mutr.append_children(select, &[opt1]);
        mutr.append_children(listbox, &[opt2]);
        mutr.append_children(space_owner, &[space_target]);
        mutr.append_children(empty_owner, &[empty_target]);
        mutr.append_children(body, &[select, listbox, space_owner, empty_owner, dropped]);
        mutr.remove_and_drop_node(dropped);
        drop(mutr);
        doc.resolve_at_time_origin();

        let tree = doc.build_accessibility_tree();
        let active_of = |dom_id: crate::NodeId| {
            tree.nodes
                .iter()
                .find(|(id, _)| *id == AccessKitNodeId(dom_id.as_u64()))
                .and_then(|(_, node)| node.active_descendant())
        };

        assert_eq!(active_of(select), None);
        assert_eq!(active_of(listbox), Some(AccessKitNodeId(opt2.as_u64())));
        assert_eq!(active_of(space_owner), None);
        assert_eq!(active_of(empty_owner), None);
        assert!(doc.is_active_descendant_target_excluded(dropped));
        assert!(!doc.is_active_descendant_target_excluded(opt2));
    }

    #[test]
    fn closed_select_bounds_require_rendered_and_laid_out_select() {
        let mut doc = BaseDocument::new(DocumentConfig {
            viewport: Some(Viewport::new(400, 300, 1.0, ColorScheme::Light)),
            ..Default::default()
        });
        let root = doc.root_node().id;
        let mut mutr = doc.mutate();
        let html = mutr.create_element(qual_name!("html", html), vec![]);
        let body = mutr.create_element(qual_name!("body", html), vec![]);
        let select = mutr.create_element(
            qual_name!("select", html),
            vec![attr("style", "display: block; width: 120px; height: 30px;")],
        );
        let option = mutr.create_element(qual_name!("option", html), vec![]);
        mutr.append_children(root, &[html]);
        mutr.append_children(html, &[body]);
        mutr.append_children(select, &[option]);
        mutr.append_children(body, &[select]);
        drop(mutr);

        // Pre-layout: select is rendered in doc but has no layout data yet.
        assert!(doc.closed_select_bounds(select).is_none());

        doc.resolve_at_time_origin();
        assert!(doc.closed_select_bounds(select).is_some());

        // Detached select retains prior layout data but is no longer rendered in document.
        doc.mutate().remove_node(select);
        assert!(doc.closed_select_bounds(select).is_none());
    }

    #[cfg(feature = "custom-widget")]
    mod custom_widget_tests {
        use super::*;
        use crate::accessibility_escher::region_inside;
        use crate::{
            RefusedDeclaration, VirtualNodeDeclaration, VirtualNodeRefusal, VirtualNodesUnread,
            Widget, validate_virtual_declarations, virtual_node_tree_id,
        };

        fn decl(
            key: &str,
            name: &str,
            x: f64,
            y: f64,
            width: f64,
            height: f64,
        ) -> VirtualNodeDeclaration {
            VirtualNodeDeclaration {
                key: key.to_string(),
                role: accesskit::Role::Button,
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

        #[test]
        fn validate_virtual_declarations_enforces_all_five_rules_in_order() {
            let declarations = [
                decl("", "", -1.0, 0.0, 0.0, 0.0),
                decl("a/b", "", -1.0, 0.0, 0.0, 0.0),
                decl("k", "First", 10.0, 10.0, 20.0, 20.0),
                decl("k", "", -1.0, 0.0, 0.0, 0.0),
                decl("claim", "", 10.0, 10.0, 20.0, 20.0),
                decl("claim", "Second claimant", 10.0, 10.0, 20.0, 20.0),
                decl("outside", "Out", 90.0, 10.0, 20.0, 20.0),
                decl("nan", "NaN", f64::NAN, 10.0, 20.0, 20.0),
                decl("zero", "Zero", 10.0, 10.0, 0.0, 20.0),
                decl("edge", "Touching", 0.0, 0.0, 100.0, 60.0),
            ];
            let validated = validate_virtual_declarations(100.0, 60.0, &declarations);
            let taken_keys: Vec<&str> = validated.nodes.iter().map(|d| d.key.as_str()).collect();
            assert_eq!(taken_keys, ["k", "edge"]);
            assert_eq!(
                validated.refused,
                [
                    RefusedDeclaration {
                        index: 0,
                        refusal: VirtualNodeRefusal::EmptyKey,
                    },
                    RefusedDeclaration {
                        index: 1,
                        refusal: VirtualNodeRefusal::KeyHoldsSlash,
                    },
                    RefusedDeclaration {
                        index: 3,
                        refusal: VirtualNodeRefusal::DuplicateKey,
                    },
                    RefusedDeclaration {
                        index: 4,
                        refusal: VirtualNodeRefusal::EmptyName,
                    },
                    RefusedDeclaration {
                        index: 5,
                        refusal: VirtualNodeRefusal::DuplicateKey,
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
                ]
            );
        }

        #[test]
        fn virtual_node_tree_id_uses_even_high_half_and_checks_overflow() {
            let mut doc = BaseDocument::new(DocumentConfig::default());
            let root = doc.root_node().id;
            let mut mutr = doc.mutate();
            let canvas = mutr.create_element(qual_name!("object", html), vec![]);
            mutr.append_children(root, &[canvas]);
            drop(mutr);

            let id0 = virtual_node_tree_id(canvas, 0).expect("index 0 fits");
            let id1 = virtual_node_tree_id(canvas, 1).expect("index 1 fits");
            assert_eq!(id0.0 >> 32, 2);
            assert_eq!(id1.0 >> 32, 4);
            assert_eq!(
                id0.0 & u64::from(u32::MAX),
                canvas.as_u64() & u64::from(u32::MAX)
            );
            assert_ne!(id0.0, canvas.as_u64());
            assert_ne!(id0.0, u64::MAX);

            let max_valid = (u32::MAX as usize / 2) - 1;
            assert!(virtual_node_tree_id(canvas, max_valid).is_some());
            assert_eq!(virtual_node_tree_id(canvas, max_valid + 1), None);
            assert_eq!(virtual_node_tree_id(canvas, usize::MAX), None);
        }

        struct StubWidget;

        impl Widget for StubWidget {
            fn virtual_nodes(&self) -> Vec<VirtualNodeDeclaration> {
                vec![decl("v1", "Item 1", 0.0, 0.0, 20.0, 20.0)]
            }
        }

        #[test]
        fn stale_canvas_node_id_is_refused_without_panicking() {
            let mut doc = BaseDocument::new(DocumentConfig {
                viewport: Some(Viewport::new(400, 300, 1.0, ColorScheme::Light)),
                ..Default::default()
            });
            let root = doc.root_node().id;
            let mut mutr = doc.mutate();
            let html = mutr.create_element(qual_name!("html", html), vec![]);
            let body = mutr.create_element(
                qual_name!("body", html),
                vec![attr("style", "display: block; margin: 0;")],
            );
            let canvas = mutr.create_element(
                qual_name!("object", html),
                vec![attr("style", "display: block; width: 100px; height: 60px;")],
            );
            mutr.set_custom_widget(canvas, Box::new(StubWidget));
            mutr.append_children(root, &[html]);
            mutr.append_children(html, &[body]);
            mutr.append_children(body, &[canvas]);
            drop(mutr);

            assert_eq!(
                doc.validate_canvas_virtual_nodes(canvas),
                Err(VirtualNodesUnread::NotLaidOut)
            );

            doc.resolve_at_time_origin();
            let ok = doc
                .validate_canvas_virtual_nodes(canvas)
                .expect("laid-out canvas reads declarations");
            assert_eq!(ok.nodes.len(), 1);

            let mut mutr = doc.mutate();
            mutr.remove_and_drop_node(canvas);
            drop(mutr);

            assert!(doc.get_node(canvas).is_none());
            assert_eq!(
                doc.validate_canvas_virtual_nodes(canvas),
                Err(VirtualNodesUnread::NoCanvas)
            );
        }

        #[test]
        fn virtual_sync_timing_scope_handles_inactive_active_nested_and_unwind() {
            use crate::{
                VirtualSyncStats, capture_virtual_sync_stats, is_virtual_sync_timing_active,
                record_virtual_sync_phase,
            };

            assert!(!is_virtual_sync_timing_active());
            record_virtual_sync_phase(web_time::Duration::from_millis(5), Some(9));
            assert!(!is_virtual_sync_timing_active());

            let ((), outer) = capture_virtual_sync_stats(|| {
                assert!(is_virtual_sync_timing_active());
                record_virtual_sync_phase(web_time::Duration::from_millis(2), Some(3));

                let ((), inner) = capture_virtual_sync_stats(|| {
                    assert!(is_virtual_sync_timing_active());
                    record_virtual_sync_phase(web_time::Duration::from_millis(4), Some(1));
                    record_virtual_sync_phase(web_time::Duration::from_millis(1), None);
                });
                assert_eq!(
                    inner,
                    VirtualSyncStats {
                        duration: web_time::Duration::from_millis(5),
                        synced: true,
                        merged_nodes: 1,
                    }
                );
                assert!(is_virtual_sync_timing_active());

                let unwound = std::panic::catch_unwind(|| {
                    capture_virtual_sync_stats(|| {
                        record_virtual_sync_phase(web_time::Duration::from_millis(7), Some(99));
                        panic!("intentional unwind inside nested virtual sync scope");
                    })
                });
                assert!(unwound.is_err());
                assert!(is_virtual_sync_timing_active());
            });
            assert!(!is_virtual_sync_timing_active());
            assert_eq!(
                outer,
                VirtualSyncStats {
                    duration: web_time::Duration::from_millis(2),
                    synced: true,
                    merged_nodes: 3,
                }
            );

            let top_unwound = std::panic::catch_unwind(|| {
                capture_virtual_sync_stats(|| {
                    assert!(is_virtual_sync_timing_active());
                    panic!("intentional unwind inside top-level virtual sync scope");
                })
            });
            assert!(top_unwound.is_err());
            assert!(!is_virtual_sync_timing_active());
        }

        #[test]
        fn build_accessibility_tree_with_virtual_records_sync_stats_when_active() {
            use crate::{capture_virtual_sync_stats, is_virtual_sync_timing_active};

            let mut doc = BaseDocument::new(DocumentConfig {
                viewport: Some(Viewport::new(400, 300, 1.0, ColorScheme::Light)),
                ..Default::default()
            });
            let root = doc.root_node().id;
            let mut mutr = doc.mutate();
            let html = mutr.create_element(qual_name!("html", html), vec![]);
            let body = mutr.create_element(
                qual_name!("body", html),
                vec![attr("style", "display: block; margin: 0;")],
            );
            let canvas = mutr.create_element(
                qual_name!("object", html),
                vec![attr("style", "display: block; width: 100px; height: 60px;")],
            );
            mutr.set_custom_widget(canvas, Box::new(StubWidget));
            mutr.append_children(root, &[html]);
            mutr.append_children(html, &[body]);
            mutr.append_children(body, &[canvas]);
            drop(mutr);
            doc.resolve_at_time_origin();

            // Inactive path leaves scope inactive and builds the exact same merged node count.
            assert!(!is_virtual_sync_timing_active());
            let (_, merged_inactive) = doc.build_accessibility_tree_with_virtual();
            assert_eq!(merged_inactive.len(), 1);
            assert!(!is_virtual_sync_timing_active());

            let ((_, merged_active), stats) =
                capture_virtual_sync_stats(|| doc.build_accessibility_tree_with_virtual());
            assert_eq!(merged_active.len(), 1);
            assert!(stats.synced);
            assert_eq!(stats.merged_nodes, 1);
        }

        #[test]
        fn region_inside_rejects_non_finite_zero_size_and_overflow_bounds() {
            let ok = BoundingRect {
                x: 0.0,
                y: 0.0,
                width: 100.0,
                height: 50.0,
            };
            assert!(region_inside(&ok, 100.0, 50.0));
            assert!(!region_inside(&ok, f64::NAN, 50.0));
            assert!(!region_inside(&ok, 100.0, f64::INFINITY));
            assert!(!region_inside(
                &BoundingRect {
                    x: -0.1,
                    y: 0.0,
                    width: 10.0,
                    height: 10.0,
                },
                100.0,
                50.0
            ));
            assert!(!region_inside(
                &BoundingRect {
                    x: 0.0,
                    y: -0.1,
                    width: 10.0,
                    height: 10.0,
                },
                100.0,
                50.0
            ));
            assert!(!region_inside(
                &BoundingRect {
                    x: 0.0,
                    y: 0.0,
                    width: 0.0,
                    height: 10.0,
                },
                100.0,
                50.0
            ));
            assert!(!region_inside(
                &BoundingRect {
                    x: 0.0,
                    y: 0.0,
                    width: 10.0,
                    height: 0.0,
                },
                100.0,
                50.0
            ));
            assert!(!region_inside(
                &BoundingRect {
                    x: 90.0,
                    y: 0.0,
                    width: 11.0,
                    height: 10.0,
                },
                100.0,
                50.0
            ));
            assert!(!region_inside(
                &BoundingRect {
                    x: 0.0,
                    y: 40.0,
                    width: 10.0,
                    height: 11.0,
                },
                100.0,
                50.0
            ));
        }

        #[test]
        fn validate_canvas_virtual_nodes_subtracts_asymmetric_border_and_padding() {
            struct BoxProbingWidget;
            impl Widget for BoxProbingWidget {
                fn virtual_nodes(&self) -> Vec<VirtualNodeDeclaration> {
                    vec![
                        decl("exact", "Exact", 0.0, 0.0, 160.0, 92.0),
                        decl("over-w", "Over W", 0.0, 0.0, 161.0, 92.0),
                        decl("over-h", "Over H", 0.0, 0.0, 160.0, 93.0),
                    ]
                }
            }

            let mut doc = BaseDocument::new(DocumentConfig {
                viewport: Some(Viewport::new(400, 300, 1.0, ColorScheme::Light)),
                ..Default::default()
            });
            let root = doc.root_node().id;
            let mut mutr = doc.mutate();
            let html = mutr.create_element(qual_name!("html", html), vec![]);
            let body = mutr.create_element(
                qual_name!("body", html),
                vec![attr("style", "display: block; margin: 0;")],
            );
            let canvas = mutr.create_element(
                qual_name!("object", html),
                vec![attr(
                    "style",
                    "display: block; box-sizing: border-box; width: 200px; height: 150px; \
                     border-left: 3px solid black; border-right: 7px solid black; \
                     border-top: 5px solid black; border-bottom: 11px solid black; \
                     padding-left: 13px; padding-right: 17px; \
                     padding-top: 19px; padding-bottom: 23px;",
                )],
            );
            mutr.set_custom_widget(canvas, Box::new(BoxProbingWidget));
            mutr.append_children(root, &[html]);
            mutr.append_children(html, &[body]);
            mutr.append_children(body, &[canvas]);
            drop(mutr);
            doc.resolve_at_time_origin();

            let validated = doc
                .validate_canvas_virtual_nodes(canvas)
                .expect("canvas laid out");
            assert_eq!(validated.nodes.len(), 1);
            assert_eq!(validated.nodes[0].key, "exact");
            assert_eq!(
                validated.refused,
                [
                    RefusedDeclaration {
                        index: 1,
                        refusal: VirtualNodeRefusal::RegionOutside,
                    },
                    RefusedDeclaration {
                        index: 2,
                        refusal: VirtualNodeRefusal::RegionOutside,
                    },
                ]
            );
        }
    }
}
