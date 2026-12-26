use blitz_traits::node_id::NodeId;
use std::{range, sync::Arc};
use style::logical_geometry::WritingMode;
use style::properties::ComputedValues;
use stylo_taffy::CopyStyleGetters;

use atomic_refcell::AtomicRefCell;
use markup5ever::local_name;
use style::properties::style_structs::Border;
use style::servo_arc::Arc as ServoArc;
use style::typed_om::NumericBaseType;
use style::values::computed::calc::CalcPercentageLeaf;
use style::values::computed::length_percentage::{
    CalcLengthPercentage, CalcNode, ComputedLeaf, Unpacked as UnpackedLengthPercentage,
};
use style::values::computed::{Length, LengthPercentage};
use style::values::generics::Optional;
use style::values::specified::box_::DisplayInside;
use style::{
    Atom, computed_values::border_collapse::T as BorderCollapse,
    computed_values::table_layout::T as TableLayout, values::computed::BorderStyle,
};
use style_traits::values::specified::AllowedNumericType;
use taffy::{
    CalcHandle, DetailedGridInfo, LayoutPartialTree as _, ResolveOrZero, TrackSizingFunction,
    style_helpers,
};

use crate::BaseDocument;
use crate::layout::LayoutPassState;
use crate::node::SpecialElementData;

use super::damage::{CONSTRUCT_BOX, CONSTRUCT_DESCENDENT, CONSTRUCT_FC};
use super::resolve_calc_value;

pub struct TableTreeWrapper<'a, 'doc> {
    pub(crate) doc: &'a mut LayoutPassState<'doc>,
    pub(crate) ctx: Arc<TableContext>,
}

// Deliberately not `Clone`: `style` may hold raw pointers into `calc_values`.
#[derive(Debug)]
pub struct TableContext {
    pub style: taffy::Style<Atom>,
    pub cells: Vec<TableCell>,
    /// Absolutely positioned descendants of the table's row groups and rows (and of the
    /// table itself). They take no part in the table grid.
    pub oof_children: Vec<(NodeId, taffy::Position)>,
    pub rows: Vec<TableRow>,
    pub row_groups: Vec<TableRowGroup>,
    pub columns: Vec<TableColumn>,
    pub computed_grid_info: AtomicRefCell<Option<DetailedGridInfo<Atom>>>,
    pub border_style: Option<ServoArc<Border>>,
    pub border_collapse: BorderCollapse,
    /// Backing storage for `calc()` track sizes synthesised by the table layout code.
    /// Taffy stores calc values as raw pointers, so these must outlive the `style`.
    #[allow(dead_code)]
    calc_values: Vec<LengthPercentage>,
}

impl TableContext {
    pub(crate) fn structural_node_ids(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.row_groups
            .iter()
            .map(|group| group.node_id)
            .chain(self.rows.iter().map(|row| row.node_id))
    }
}

// #[derive(Debug, Clone, Eq, PartialEq)]
// pub enum TableItemKind {
//     Row,
//     Cell,
// }

#[derive(Debug, Clone)]
pub struct TableCell {
    // kind: TableItemKind,
    pub node_id: NodeId,
    /// Index (into `TableContext::rows`) of the row the cell originates in
    pub row: u16,
    /// Number of rows spanned by the cell (clamped to `>= 1`)
    pub rowspan: u16,
    /// Index of the column the cell originates in
    pub column: u16,
    style: taffy::Style<Atom>,
}

/// Tracks the current column position while walking the table's cells, so that
/// cells are assigned the same columns Taffy's dense auto-placement will give them
/// (skipping columns still occupied by rowspan cells from earlier rows).
#[derive(Debug, Default)]
struct ColumnCursor {
    /// The column the next cell in the current row will be placed in
    col: u16,
    /// The total number of columns seen so far
    num_columns: u16,
    /// For each column, the number of further rows it is occupied by a rowspan cell
    rowspans: Vec<u16>,
}

impl ColumnCursor {
    fn start_row(&mut self) {
        self.col = 0;
        for remaining in self.rowspans.iter_mut() {
            *remaining = remaining.saturating_sub(1);
        }
    }

    /// Advance past occupied columns, returning the column of the next cell
    fn next_free(&mut self) -> u16 {
        while self.rowspans.get(self.col as usize).is_some_and(|r| *r > 0) {
            self.col += 1;
        }
        self.col
    }

    fn place(&mut self, colspan: u16, rowspan: u16) {
        let end = self.col + colspan;
        if self.rowspans.len() < end as usize {
            self.rowspans.resize(end as usize, 0);
        }
        for remaining in &mut self.rowspans[self.col as usize..end as usize] {
            *remaining = rowspan - 1;
        }
        self.col = end;
        self.num_columns = self.num_columns.max(end);
    }
}

#[derive(Debug, Clone)]
pub struct TableColumn {
    pub node_id: NodeId,
    /// The column group (if any) that contains the column
    pub group: Option<NodeId>,
}

#[derive(Debug, Clone, Copy)]
pub struct TableRowGroup {
    pub node_id: NodeId,
    pub row_start: usize,
    pub row_end: usize,
}

#[derive(Debug, Clone)]
pub struct TableRow {
    // kind: TableItemKind,
    pub node_id: NodeId,
    /// The row group (if any) that contains the row
    pub group: Option<NodeId>,
    /// The row's specified `height`, if it is a length
    pub height: Option<f32>,
    /// Whether the row or any cell originating in it (and spanning only this row) has a
    /// specified length `height`. Such rows do not receive excess table height when there
    /// are unconstrained rows to receive it instead.
    pub is_constrained: bool,
}

/// The used width of one border side: border widths are not adjusted for
/// border-style in computed styles, so a border with `none`/`hidden` style
/// must be treated as zero-width.
/// The writing mode the table's grid runs in (the table's own)
#[cfg_attr(not(feature = "writing-mode"), allow(unused_variables))]
fn table_wm(doc: &BaseDocument, table_root_node_id: NodeId) -> WritingMode {
    #[cfg(feature = "writing-mode")]
    {
        if doc.try_root_element().map(|root| root.id) == Some(table_root_node_id) {
            doc.root_layout_wm(table_root_node_id)
        } else {
            doc.nodes[table_root_node_id].writing_mode()
        }
    }
    #[cfg(not(feature = "writing-mode"))]
    {
        WritingMode::empty()
    }
}

/// Convert a table part's style into the table's writing mode
fn table_taffy_style(style: &ComputedValues, table_wm: WritingMode) -> taffy::Style<Atom> {
    stylo_taffy::to_taffy_style_in(style, table_wm)
}

fn side_width(width: app_units::Au, style: BorderStyle) -> f32 {
    if style.none_or_hidden() {
        0.0
    } else {
        width.to_f32_px()
    }
}

/// Build a `calc(<percent> + <length>)` track sizing function. The calc value is
/// boxed and stored in `calc_values` so that the raw pointer Taffy holds stays valid.
fn percent_plus_length(
    calc_values: &mut Vec<LengthPercentage>,
    percent: f32,
    length: f32,
) -> TrackSizingFunction {
    let node = CalcNode::Sum(
        vec![
            CalcNode::Leaf(ComputedLeaf::Percentage(CalcPercentageLeaf::new(
                percent,
                Optional::Some(NumericBaseType::Length),
            ))),
            CalcNode::Leaf(ComputedLeaf::Length(Length::new(length))),
        ]
        .into(),
    );
    let value = LengthPercentage::new_calc(node, AllowedNumericType::NonNegative);
    let dim = match value.unpack() {
        UnpackedLengthPercentage::Calc(calc) => {
            let ptr = calc as *const CalcLengthPercentage as *const ();
            // SAFETY: the pointer targets the heap allocation owned by `value`, which
            // is kept alive by `calc_values` for as long as the TableContext exists.
            unsafe {
                taffy::Dimension::from_raw(taffy::CompactLength::calc(CalcHandle::from_ptr(ptr)))
            }
        }
        UnpackedLengthPercentage::Length(len) => style_helpers::length(len.px()),
        UnpackedLengthPercentage::Percentage(p) => style_helpers::percent(p.0),
    };
    calc_values.push(value);
    dim.into()
}

pub(crate) fn build_table_context(
    doc: &mut BaseDocument,
    table_root_node_id: NodeId,
) -> (TableContext, Vec<NodeId>) {
    let mut cells: Vec<TableCell> = Vec::new();
    let mut oof_children: Vec<(NodeId, taffy::Position)> = Vec::new();
    let mut rows: Vec<TableRow> = Vec::new();
    let mut row_groups: Vec<TableRowGroup> = Vec::new();
    let mut row = 0u16;
    let mut cursor = ColumnCursor::default();

    let wm = table_wm(doc, table_root_node_id);
    let root_node = &mut doc.nodes[table_root_node_id];

    let children = std::mem::take(&mut root_node.children);

    let Some(stylo_styles) = root_node.primary_styles() else {
        panic!("Ignoring table because it has no styles");
    };

    let mut style = table_taffy_style(&stylo_styles, wm);
    style.item_is_table = true;
    // Use `dense` row-flow so that each cell scans the row from its
    // leftmost column for the first free track. Without `dense`,
    // `place_definite_secondary_axis_item` keeps a per-item secondary
    // cursor across rows, which means cells in later rows do not
    // backfill columns freed up by rowspan cells from earlier rows.
    style.grid_auto_flow = taffy::GridAutoFlow::RowDense;
    style.grid_auto_columns = Vec::new();
    style.grid_auto_rows = Vec::new();

    // The fixed table layout algorithm only applies when the table has a non-auto width
    let is_fixed = match stylo_styles.clone_table_layout() {
        TableLayout::Fixed => !style.size.width.is_auto(),
        TableLayout::Auto => false,
    };

    let border_collapse = stylo_styles.clone_border_collapse();
    let border_spacing = stylo_styles.clone_border_spacing().0;

    drop(stylo_styles);

    let mut columns: Vec<TableColumn> = Vec::new();
    let mut column_sizes: Vec<taffy::TrackSizingFunction> = Vec::new();
    for child_id in children.iter().copied() {
        collect_columns(doc, child_id, wm, &mut columns, &mut column_sizes);
    }
    // Percentage column widths only take effect in the fixed table layout algorithm
    if !is_fixed {
        for column in column_sizes.iter_mut() {
            if column.max.into_raw().tag() == taffy::CompactLength::PERCENT_TAG {
                *column = style_helpers::auto();
            }
        }
    }
    let mut first_cell_border: Option<ServoArc<Border>> = None;
    // Percentage widths set on first-row cells: (column index, percentage, padding + border)
    let mut percent_columns: Vec<(u16, f32, f32)> = Vec::new();
    let mut calc_values: Vec<LengthPercentage> = Vec::new();
    // Header row groups are laid out before other rows, and footer row groups after
    let row_group_order = |doc: &BaseDocument, child_id: NodeId| -> u8 {
        let display = doc.nodes[child_id]
            .primary_styles()
            .map(|s| s.clone_display());
        match display.map(|d| d.inside()) {
            Some(DisplayInside::TableHeaderGroup) => 0,
            Some(DisplayInside::TableFooterGroup) => 2,
            _ => 1,
        }
    };
    for order in 0..3 {
        for child_id in children.iter().copied() {
            if row_group_order(doc, child_id) != order {
                continue;
            }
            collect_table_cells(
                doc,
                child_id,
                wm,
                is_fixed,
                border_collapse,
                &mut row,
                &mut cursor,
                &mut cells,
                &mut oof_children,
                &mut rows,
                &mut row_groups,
                &mut column_sizes,
                &mut first_cell_border,
                &mut percent_columns,
            );
        }
    }
    let remaining_column = if is_fixed {
        style_helpers::minmax(style_helpers::length(0.0), style_helpers::fr(1.0))
    } else {
        style_helpers::auto()
    };
    // Trailing `<col>` columns which contain no cells and have no definite width
    // (i.e. would be zero-width) are dropped, so they don't add border-spacing.
    while column_sizes.len() > cursor.num_columns as usize
        && column_sizes
            .last()
            .is_some_and(|c| c.min.into_raw().tag() == taffy::CompactLength::AUTO_TAG)
    {
        column_sizes.pop();
        columns.pop();
    }
    let num_columns = cursor.num_columns.max(column_sizes.len() as u16);
    column_sizes.resize(num_columns as usize, remaining_column);
    if is_fixed {
        // In the fixed table layout algorithm, percentage column widths resolve against
        // the table's content width minus the horizontal border-spacing between columns,
        // whereas Taffy resolves percentage tracks against the container's inner width
        // (from which only the outer border-spacing has been removed via padding). Fold
        // the inner border-spacing into the percentage using `calc(N% - N * spacing)`.
        let spacing_x = match border_collapse {
            BorderCollapse::Separate => border_spacing.width.px(),
            BorderCollapse::Collapse => 0.0,
        };
        let inner_spacing = spacing_x * num_columns.saturating_sub(1) as f32;
        let mut percent_track = |percent: f32, extra: f32| -> TrackSizingFunction {
            let extra = extra - percent * inner_spacing;
            if extra == 0.0 {
                style_helpers::percent(percent)
            } else {
                percent_plus_length(&mut calc_values, percent, extra)
            }
        };

        for column in column_sizes.iter_mut() {
            if column.max.is_auto() {
                *column = remaining_column;
            } else if column.max.into_raw().tag() == taffy::CompactLength::PERCENT_TAG {
                *column = percent_track(column.max.into_raw().value(), 0.0);
            }
        }

        // Percentage widths on cells apply to the cell's content box, so the
        // cell's horizontal padding and border must be added to the column width.
        for (col_idx, percent, extra) in percent_columns {
            if let Some(column) = column_sizes.get_mut(col_idx as usize) {
                *column = percent_track(percent, extra);
            }
        }
    }

    style.grid_template_columns = column_sizes.into_iter().map(|dim| dim.into()).collect();
    // A row's `height` is a minimum: the row grows to fit the content of its cells.
    // Excess table height is distributed to unconstrained rows (via the stretching of
    // `auto` tracks) if there are any, and to all rows otherwise. So constrained rows
    // use a `max-content` (rather than `auto`) maximum when there are unconstrained rows.
    let has_unconstrained_rows = rows.iter().any(|row| !row.is_constrained);
    style.grid_template_rows = rows
        .iter()
        .map(|row| {
            let min = match row.height {
                Some(height) => style_helpers::length(height),
                None => style_helpers::auto(),
            };
            let max = if row.is_constrained && has_unconstrained_rows {
                style_helpers::max_content()
            } else {
                style_helpers::auto()
            };
            style_helpers::minmax(min, max)
        })
        .collect();

    style.gap = match border_collapse {
        BorderCollapse::Separate => {
            // In the separated borders model, `border-spacing` also applies between
            // the table border and the outermost cells, in addition to between cells.
            let spacing_x = border_spacing.width.px();
            let spacing_y = border_spacing.height.px();
            let padding = style.padding.resolve_or_zero(None, resolve_calc_value);
            style.padding = taffy::Rect {
                left: style_helpers::length(padding.left + spacing_x),
                right: style_helpers::length(padding.right + spacing_x),
                top: style_helpers::length(padding.top + spacing_y),
                bottom: style_helpers::length(padding.bottom + spacing_y),
            };
            taffy::Size {
                width: style_helpers::length(spacing_x),
                height: style_helpers::length(spacing_y),
            }
        }
        BorderCollapse::Collapse => first_cell_border
            .as_ref()
            .map(|border| {
                let x = side_width(border.border_left_width.0, border.border_left_style).max(
                    side_width(border.border_right_width.0, border.border_right_style),
                );
                let y = side_width(border.border_top_width.0, border.border_top_style).max(
                    side_width(border.border_bottom_width.0, border.border_bottom_style),
                );
                taffy::Size {
                    width: style_helpers::length(x),
                    height: style_helpers::length(y),
                }
            })
            .unwrap_or(taffy::Size::ZERO.map(style_helpers::length)),
    };

    if border_collapse == BorderCollapse::Collapse {
        style.border = taffy::Rect {
            left: style.gap.width,
            right: style.gap.width,
            top: style.gap.height,
            bottom: style.gap.height,
        };
    }

    let layout_children = cells
        .iter()
        .map(|cell| cell.node_id)
        .chain(oof_children.iter().map(|(node_id, _)| *node_id))
        .collect();
    let root_node = &mut doc.nodes[table_root_node_id];
    root_node.children = children;

    for row in &rows {
        if doc.nodes.contains_key(row.node_id) {
            doc.nodes[row.node_id]
                .layout_parent
                .set(Some(table_root_node_id));
        }
    }
    for group in &row_groups {
        if doc.nodes.contains_key(group.node_id) {
            doc.nodes[group.node_id]
                .layout_parent
                .set(Some(table_root_node_id));
        }
    }

    (
        TableContext {
            style,
            cells,
            oof_children,
            rows,
            row_groups,
            columns,
            computed_grid_info: AtomicRefCell::new(None),
            border_collapse,
            border_style: first_cell_border,
            calc_values,
        },
        layout_children,
    )
}

/// Collect `<col>` elements (and `display: table-column` elements) along with their
/// widths, which take precedence over cell widths in the fixed table layout algorithm.
/// Columns without a specified width are recorded as `auto`.
fn collect_columns(
    doc: &mut BaseDocument,
    node_id: NodeId,
    wm: WritingMode,
    columns: &mut Vec<TableColumn>,
    column_sizes: &mut Vec<TrackSizingFunction>,
) {
    let node = &doc.nodes[node_id];
    if !node.is_element() {
        return;
    }
    let Some(display) = node.display_style() else {
        return;
    };

    match display.inside() {
        DisplayInside::TableColumnGroup => {
            let first_column = columns.len();
            let children = std::mem::take(&mut doc.nodes[node_id].children);
            for child_id in children.iter().copied() {
                collect_columns(doc, child_id, wm, columns, column_sizes);
            }
            doc.nodes[node_id].children = children;
            for column in &mut columns[first_column..] {
                column.group.get_or_insert(node_id);
            }
        }
        DisplayInside::TableColumn => {
            let style = table_taffy_style(&node.primary_styles().unwrap(), wm);
            let span: u16 = node
                .attr(local_name!("span"))
                .and_then(|val| val.parse::<u16>().ok())
                .map(|v| v.max(1))
                .unwrap_or(1);
            let column: TrackSizingFunction = match style.size.width.tag() {
                taffy::CompactLength::LENGTH_TAG => {
                    // A definite `max-width` clamps the column width; a zero width is treated as auto
                    let mut width = style.size.width.value();
                    if style.max_size.width.into_raw().tag() == taffy::CompactLength::LENGTH_TAG {
                        width = width.min(style.max_size.width.into_raw().value());
                    }
                    if width > 0.0 {
                        style_helpers::length(width)
                    } else {
                        style_helpers::auto()
                    }
                }
                taffy::CompactLength::PERCENT_TAG => {
                    style_helpers::percent(style.size.width.value())
                }
                // Browsers treat calc() widths on columns as auto
                _ => style_helpers::auto(),
            };
            // A definite `min-width` on a column acts as a floor on its width
            let column = match style.min_size.width.into_raw().tag() {
                taffy::CompactLength::LENGTH_TAG if column.max.is_auto() => style_helpers::minmax(
                    style_helpers::length(style.min_size.width.into_raw().value()),
                    style_helpers::auto(),
                ),
                _ => column,
            };
            for _ in 0..span {
                columns.push(TableColumn {
                    node_id,
                    group: None,
                });
                column_sizes.push(column);
            }
        }
        _ => {}
    }
}

#[allow(clippy::too_many_arguments)]
fn collect_table_cells(
    doc: &mut BaseDocument,
    node_id: NodeId,
    wm: WritingMode,
    is_fixed: bool,
    border_collapse: BorderCollapse,
    row: &mut u16,
    cursor: &mut ColumnCursor,
    cells: &mut Vec<TableCell>,
    oof_children: &mut Vec<(NodeId, taffy::Position)>,
    rows: &mut Vec<TableRow>,
    row_groups: &mut Vec<TableRowGroup>,
    columns: &mut Vec<TrackSizingFunction>,
    first_cell_border: &mut Option<ServoArc<Border>>,
    percent_columns: &mut Vec<(u16, f32, f32)>,
) {
    let node = &mut doc.nodes[node_id];

    if !node.is_element() {
        return;
    }

    let Some(display) = node.display_style() else {
        #[cfg(feature = "tracing")]
        tracing::info!("Ignoring table descendent because it has no styles");
        return;
    };

    if display.is_none() {
        node.remove_damage(CONSTRUCT_DESCENDENT | CONSTRUCT_FC | CONSTRUCT_BOX);
        return;
    }

    // Absolutely positioned boxes are out-of-flow: they are laid out by their containing
    // block rather than as part of the table grid.
    let position = node.primary_styles().unwrap().clone_position();
    if position.is_absolutely_positioned() {
        oof_children.push((node_id, stylo_taffy::convert::position(position)));
        return;
    }

    match display.inside() {
        DisplayInside::TableRowGroup
        | DisplayInside::TableHeaderGroup
        | DisplayInside::TableFooterGroup
        | DisplayInside::Contents => {
            node.remove_damage(CONSTRUCT_DESCENDENT | CONSTRUCT_FC | CONSTRUCT_BOX);
            let first_row = rows.len();
            let children = std::mem::take(&mut doc.nodes[node_id].children);
            for child_id in children.iter().copied() {
                doc.nodes[child_id]
                    .remove_damage(CONSTRUCT_DESCENDENT | CONSTRUCT_FC | CONSTRUCT_BOX);
                collect_table_cells(
                    doc,
                    child_id,
                    wm,
                    is_fixed,
                    border_collapse,
                    row,
                    cursor,
                    cells,
                    oof_children,
                    rows,
                    row_groups,
                    columns,
                    first_cell_border,
                    percent_columns,
                );
            }
            doc.nodes[node_id].children = children;
            if display.inside() != DisplayInside::Contents {
                for row in &mut rows[first_row..] {
                    row.group.get_or_insert(node_id);
                }
                row_groups.push(TableRowGroup {
                    node_id,
                    row_start: first_row,
                    row_end: rows.len(),
                });
            }
        }
        DisplayInside::TableRow => {
            node.remove_damage(CONSTRUCT_DESCENDENT | CONSTRUCT_FC | CONSTRUCT_BOX);
            *row += 1;
            cursor.start_row();

            let height = node.primary_styles().and_then(|style| {
                let height = stylo_taffy::convert::dimension(style.get_height());
                (height.tag() == taffy::CompactLength::LENGTH_TAG).then(|| height.value())
            });
            rows.push(TableRow {
                node_id,
                group: None,
                height,
                is_constrained: height.is_some(),
            });

            let children = std::mem::take(&mut doc.nodes[node_id].children);
            for child_id in children.iter().copied() {
                collect_table_cells(
                    doc,
                    child_id,
                    wm,
                    is_fixed,
                    border_collapse,
                    row,
                    cursor,
                    cells,
                    oof_children,
                    rows,
                    row_groups,
                    columns,
                    first_cell_border,
                    percent_columns,
                );
            }
            doc.nodes[node_id].children = children;
        }
        DisplayInside::TableCell => {
            // node.remove_damage(CONSTRUCT_DESCENDENT | CONSTRUCT_FC | CONSTRUCT_BOX);
            let stylo_style = &node.primary_styles().unwrap();
            let colspan: u16 = node
                .attr(local_name!("colspan"))
                .and_then(|val| val.parse().ok())
                .unwrap_or(1);
            let rowspan: u16 = node
                .attr(local_name!("rowspan"))
                .and_then(|val| val.parse::<u16>().ok())
                .map(|v| v.clamp(1, 65534))
                .unwrap_or(1);
            let mut style = table_taffy_style(stylo_style, wm);
            let col = cursor.next_free();

            // In the collapsed borders model the borders are laid out as gutters between
            // the cells (see the table's `gap`) rather than as part of the cells
            if border_collapse == BorderCollapse::Collapse {
                style.border = taffy::Rect::ZERO.map(style_helpers::length);
            }

            if first_cell_border.is_none() {
                *first_cell_border = Some(stylo_style.clone_border());
            }

            // In the fixed table layout algorithm the widths of columns are not
            // affected by cell contents, so cells must not impose a min-content
            // floor on their tracks.
            if is_fixed {
                style.min_size.width = style_helpers::length(0.0);
            }

            // Column widths from `<col>` elements take precedence over cell widths
            let col_needs_width =
                (col as usize) >= columns.len() || columns[col as usize].max.is_auto();
            if *row == 1 && col_needs_width {
                let column: TrackSizingFunction = match style.size.width.tag() {
                    taffy::CompactLength::LENGTH_TAG => {
                        let len = style.size.width.value();
                        let padding = style.padding.resolve_or_zero(None, resolve_calc_value);
                        let border = style.border.resolve_or_zero(None, resolve_calc_value);
                        match style.box_sizing {
                            taffy::BoxSizing::ContentBox => style_helpers::length(
                                len + padding.left + padding.right + border.left + border.right,
                            ),
                            taffy::BoxSizing::BorderBox => style_helpers::length(len),
                        }
                    }
                    taffy::CompactLength::PERCENT_TAG => {
                        if is_fixed {
                            let extra = match style.box_sizing {
                                taffy::BoxSizing::ContentBox => {
                                    let padding =
                                        style.padding.resolve_or_zero(None, resolve_calc_value);
                                    let border =
                                        style.border.resolve_or_zero(None, resolve_calc_value);
                                    padding.left + padding.right + border.left + border.right
                                }
                                taffy::BoxSizing::BorderBox => 0.0,
                            };
                            // Resolved in `build_table_context` once the column count is known
                            percent_columns.push((col, style.size.width.value(), extra));
                            style_helpers::percent(style.size.width.value())
                        } else {
                            style_helpers::auto()
                        }
                    }
                    taffy::CompactLength::AUTO_TAG => style_helpers::auto(),
                    // Dimension values are always length, percentage, auto or calc(),
                    // so any other tag is a calc() value. Pass it through so that
                    // Taffy resolves it against the table's inner width.
                    _ => style.size.width.into(),
                };
                if (col as usize) < columns.len() {
                    if !column.max.is_auto() {
                        columns[col as usize] = column;
                    }
                } else {
                    columns.resize(col as usize, style_helpers::auto());
                    columns.push(column);
                }
            }

            // The margin properties do not apply to table-internal elements
            style.margin = taffy::Rect::ZERO.map(style_helpers::length);

            // Let Taffy auto-place the column. Combined with
            // `grid_auto_flow: RowDense` set on the table root, each cell
            // scans from the first track in its row for a free position,
            // which makes cells automatically skip columns occupied by
            // rowspan cells from earlier rows.
            style.grid_column = taffy::Line {
                start: style_helpers::auto(),
                end: style_helpers::span(colspan),
            };
            style.grid_row = taffy::Line {
                start: style_helpers::line(*row as i16),
                end: style_helpers::span(rowspan),
            };
            if rowspan == 1 && style.size.height.tag() == taffy::CompactLength::LENGTH_TAG {
                if let Some(row) = rows.last_mut() {
                    row.is_constrained = true;
                }
            }

            style.size.width = style_helpers::auto();
            cells.push(TableCell {
                node_id,
                row: row.saturating_sub(1),
                rowspan,
                column: col,
                style,
            });

            cursor.place(colspan, rowspan);
        }
        DisplayInside::Flow
        | DisplayInside::FlowRoot
        | DisplayInside::Flex
        | DisplayInside::Grid
        | DisplayInside::GridLanes
        | DisplayInside::Ruby
        | DisplayInside::RubyBase
        | DisplayInside::RubyBaseContainer
        | DisplayInside::RubyText
        | DisplayInside::RubyTextContainer
        | DisplayInside::WebkitBox => {
            node.remove_damage(CONSTRUCT_DESCENDENT | CONSTRUCT_FC | CONSTRUCT_BOX);
            // Probably a table caption: ignore
            // println!(
            //     "Warning: ignoring non-table typed descendent of table ({:?})",
            //     display.inside()
            // );
        }
        DisplayInside::TableColumnGroup | DisplayInside::TableColumn | DisplayInside::Table => {
            node.remove_damage(CONSTRUCT_DESCENDENT | CONSTRUCT_FC | CONSTRUCT_BOX);
            //Ignore
        }
        DisplayInside::Math => {
            node.remove_damage(CONSTRUCT_DESCENDENT | CONSTRUCT_FC | CONSTRUCT_BOX);
            // Ignore unsupported MathML layout.
        }
        DisplayInside::None => {
            node.remove_damage(CONSTRUCT_DESCENDENT | CONSTRUCT_FC | CONSTRUCT_BOX);
            // Ignore
        }
    }
}

pub struct RangeIter(range::RangeIter<usize>);

impl Iterator for RangeIter {
    type Item = taffy::NodeId;

    fn next(&mut self) -> Option<Self::Item> {
        self.0.next().map(taffy::NodeId::from)
    }
}

impl taffy::TraversePartialTree for TableTreeWrapper<'_, '_> {
    type ChildIter<'a>
        = RangeIter
    where
        Self: 'a;

    #[inline(always)]
    fn child_ids(&self, _node_id: taffy::NodeId) -> Self::ChildIter<'_> {
        RangeIter(range::Range::from(0..self.ctx.cells.len()).into_iter())
    }

    #[inline(always)]
    fn child_count(&self, _node_id: taffy::NodeId) -> usize {
        self.ctx.cells.len()
    }

    #[inline(always)]
    fn get_child_id(&self, _node_id: taffy::NodeId, index: usize) -> taffy::NodeId {
        index.into()
    }
}
impl taffy::TraverseTree for TableTreeWrapper<'_, '_> {}

impl taffy::LayoutPartialTree for TableTreeWrapper<'_, '_> {
    type CoreContainerStyle<'a>
        = &'a taffy::Style<Atom>
    where
        Self: 'a;

    type CustomIdent = Atom;

    fn get_core_container_style(&self, _node_id: taffy::NodeId) -> &taffy::Style<Atom> {
        &self.ctx.style
    }

    fn resolve_calc_value(&self, calc: CalcHandle, parent_size: f32) -> f32 {
        resolve_calc_value(calc, parent_size)
    }

    fn set_unrounded_layout(&mut self, node_id: taffy::NodeId, layout: &taffy::Layout) {
        let node_id = crate::taffy_node_id(self.ctx.cells[usize::from(node_id)].node_id);
        self.doc.set_unrounded_layout(node_id, layout)
    }

    fn compute_child_layout(
        &mut self,
        node_id: taffy::NodeId,
        inputs: taffy::tree::LayoutInput,
    ) -> taffy::LayoutOutput {
        let cell = &self.ctx.cells[usize::from(node_id)];
        let node_id = crate::taffy_node_id(cell.node_id);
        self.doc.compute_child_layout(node_id, inputs)
    }
}

impl taffy::LayoutGridContainer for TableTreeWrapper<'_, '_> {
    type GridContainerStyle<'a>
        = &'a taffy::Style<Atom>
    where
        Self: 'a;

    type GridItemStyle<'a>
        = &'a taffy::Style<Atom>
    where
        Self: 'a;

    fn get_grid_container_style(&self, node_id: taffy::NodeId) -> Self::GridContainerStyle<'_> {
        self.get_core_container_style(node_id)
    }

    fn get_grid_child_style(&self, child_node_id: taffy::NodeId) -> Self::GridItemStyle<'_> {
        &self.ctx.cells[usize::from(child_node_id)].style
    }

    fn set_detailed_grid_info(
        &mut self,
        _node_id: taffy::NodeId,
        detailed_grid_info: DetailedGridInfo<Atom>,
    ) {
        *self.ctx.computed_grid_info.borrow_mut() = Some(detailed_grid_info);
    }
}

fn finite_track_span(tracks: &[taffy::Line<f32>]) -> Option<(f32, f32)> {
    let mut min_start = f32::INFINITY;
    let mut max_end = f32::NEG_INFINITY;
    let mut any = false;
    for line in tracks {
        if !line.start.is_finite() || !line.end.is_finite() {
            return None;
        }
        min_start = min_start.min(line.start.min(line.end));
        max_end = max_end.max(line.start.max(line.end));
        any = true;
    }
    if !any || !min_start.is_finite() || !max_end.is_finite() {
        return None;
    }
    Some((min_start, max_end))
}

fn track_box_layout(
    col_extent: Option<(f32, f32)>,
    row_extent: Option<(f32, f32)>,
) -> taffy::Layout {
    let (Some((col_start, col_end)), Some((row_start, row_end))) = (col_extent, row_extent) else {
        return taffy::Layout::new();
    };
    let width = (col_end - col_start).max(0.0);
    let height = (row_end - row_start).max(0.0);
    if !(col_start.is_finite() && row_start.is_finite() && width.is_finite() && height.is_finite())
    {
        return taffy::Layout::new();
    }
    taffy::Layout {
        location: taffy::Point {
            x: col_start,
            y: row_start,
        },
        size: taffy::Size { width, height },
        ..taffy::Layout::new()
    }
}

pub(crate) fn propagate_table_section_and_row_layouts(doc: &mut BaseDocument, ctx: &TableContext) {
    let grid_info_ref = ctx.computed_grid_info.borrow();
    let col_extent = grid_info_ref
        .as_ref()
        .and_then(|info| finite_track_span(&info.columns.positions));

    for (row_idx, row) in ctx.rows.iter().enumerate() {
        if !doc.nodes.contains_key(row.node_id) {
            continue;
        }
        let row_extent = grid_info_ref
            .as_ref()
            .and_then(|info| info.rows.positions.get(row_idx))
            .and_then(|line| finite_track_span(std::slice::from_ref(line)));
        let layout = track_box_layout(col_extent, row_extent);
        *doc.nodes[row.node_id].unrounded_layout_mut() = layout;
    }

    for group in &ctx.row_groups {
        if !doc.nodes.contains_key(group.node_id) {
            continue;
        }
        let row_extent = grid_info_ref.as_ref().and_then(|info| {
            let end = group.row_end.min(info.rows.positions.len());
            if group.row_start < end {
                info.rows
                    .positions
                    .get(group.row_start..end)
                    .and_then(finite_track_span)
            } else {
                None
            }
        });
        let layout = track_box_layout(col_extent, row_extent);
        *doc.nodes[group.node_id].unrounded_layout_mut() = layout;
    }
}

fn cell_spans_structural(ctx: &TableContext, cell_id: NodeId, structural_id: NodeId) -> bool {
    let Some(cell) = ctx.cells.iter().find(|cell| cell.node_id == cell_id) else {
        return false;
    };
    if cell.rowspan <= 1 {
        return false;
    }
    let start = usize::from(cell.row);
    let end = start
        .saturating_add(usize::from(cell.rowspan))
        .min(ctx.rows.len());
    if start >= end {
        return false;
    }
    if ctx
        .rows
        .get(start..end)
        .is_some_and(|rows| rows.iter().any(|row| row.node_id == structural_id))
    {
        return true;
    }
    ctx.row_groups.iter().any(|group| {
        group.node_id == structural_id
            && group.row_start < group.row_end
            && group.row_start < end
            && start < group.row_end
    })
}

impl BaseDocument {
    pub(crate) fn table_context_for(&self, node_id: NodeId) -> Option<Arc<TableContext>> {
        let node = self.nodes.get(node_id)?;
        if !node.flags.is_table_root() {
            return None;
        }
        match &node.element_data()?.special_data {
            SpecialElementData::TableRoot(ctx) => Some(Arc::clone(ctx)),
            _ => None,
        }
    }

    /// Returns whether `a` and `b` belong to the same table and one is an in-flow cell
    /// with `rowspan > 1` spanning the other's row or row group.
    pub fn table_cell_spans_row_or_section(&self, a: NodeId, b: NodeId) -> bool {
        if a == b {
            return false;
        }
        let (Some(node_a), Some(node_b)) = (self.nodes.get(a), self.nodes.get(b)) else {
            return false;
        };
        let (Some(table_a), Some(table_b)) = (node_a.containing_block(), node_b.containing_block())
        else {
            return false;
        };
        if table_a != table_b {
            return false;
        }
        let Some(ctx) = self.table_context_for(table_a) else {
            return false;
        };
        cell_spans_structural(&ctx, a, b) || cell_spans_structural(&ctx, b, a)
    }
}

#[cfg(test)]
mod tests {
    use blitz_traits::shell::{ColorScheme, Viewport};

    use crate::{Attribute, BaseDocument, DocumentConfig, QualName, qual_name};

    fn attr(name: &str, value: &str) -> Attribute {
        Attribute {
            name: QualName::new(None, markup5ever::ns!(), name.into()),
            value: value.to_string(),
        }
    }

    #[test]
    fn table_row_and_section_bounds() {
        let mut doc = BaseDocument::new(DocumentConfig {
            viewport: Some(Viewport::new(800, 600, 1.0, ColorScheme::Light)),
            ..Default::default()
        });
        let root_id = doc.root_node().id;

        let (
            table,
            thead,
            tr_head,
            th_a,
            tbody_main,
            tr_1,
            td_span,
            td_single,
            tr_2,
            td_r2,
            tbody_empty,
            tbody_hidden,
            tr_hidden,
            tbody_contents,
            tr_contents,
            tr_empty,
            tfoot,
            tr_foot,
            stale_id,
        ) = {
            let mut m = doc.mutate();
            let html = m.create_element(
                qual_name!("html", html),
                vec![attr("style", "display: block")],
            );
            let body = m.create_element(
                qual_name!("body", html),
                vec![attr("style", "display: block; margin: 0")],
            );
            let table = m.create_element(
                qual_name!("table", html),
                vec![attr(
                    "style",
                    "display: table; border-collapse: separate; border-spacing: 0",
                )],
            );

            let thead = m.create_element(
                qual_name!("thead", html),
                vec![attr("style", "display: table-header-group")],
            );
            let tr_head = m.create_element(
                qual_name!("tr", html),
                vec![attr("style", "display: table-row")],
            );
            let th_a = m.create_element(
                qual_name!("th", html),
                vec![attr(
                    "style",
                    "display: table-cell; width: 60px; height: 24px",
                )],
            );
            let th_b = m.create_element(
                qual_name!("th", html),
                vec![attr(
                    "style",
                    "display: table-cell; width: 80px; height: 24px",
                )],
            );
            m.append_children(tr_head, &[th_a, th_b]);
            m.append_children(thead, &[tr_head]);

            let tbody_main = m.create_element(
                qual_name!("tbody", html),
                vec![attr("style", "display: table-row-group")],
            );
            let tr_1 = m.create_element(
                qual_name!("tr", html),
                vec![attr("style", "display: table-row")],
            );
            let td_span = m.create_element(
                qual_name!("td", html),
                vec![
                    attr("rowspan", "2"),
                    attr("style", "display: table-cell; width: 60px; height: 20px"),
                ],
            );
            let td_single = m.create_element(
                qual_name!("td", html),
                vec![attr(
                    "style",
                    "display: table-cell; width: 80px; height: 20px",
                )],
            );
            m.append_children(tr_1, &[td_span, td_single]);

            let tr_2 = m.create_element(
                qual_name!("tr", html),
                vec![attr("style", "display: table-row")],
            );
            let td_r2 = m.create_element(
                qual_name!("td", html),
                vec![attr(
                    "style",
                    "display: table-cell; width: 80px; height: 30px",
                )],
            );
            m.append_children(tr_2, &[td_r2]);
            m.append_children(tbody_main, &[tr_1, tr_2]);

            let tbody_empty = m.create_element(
                qual_name!("tbody", html),
                vec![attr("style", "display: table-row-group")],
            );

            let tbody_hidden = m.create_element(
                qual_name!("tbody", html),
                vec![attr("style", "display: none")],
            );
            let tr_hidden = m.create_element(
                qual_name!("tr", html),
                vec![attr("style", "display: table-row")],
            );
            let td_hidden = m.create_element(
                qual_name!("td", html),
                vec![attr(
                    "style",
                    "display: table-cell; width: 60px; height: 15px",
                )],
            );
            m.append_children(tr_hidden, &[td_hidden]);
            m.append_children(tbody_hidden, &[tr_hidden]);

            let tbody_contents = m.create_element(
                qual_name!("tbody", html),
                vec![attr("style", "display: contents")],
            );
            let tr_contents = m.create_element(
                qual_name!("tr", html),
                vec![attr("style", "display: table-row")],
            );
            let td_contents = m.create_element(
                qual_name!("td", html),
                vec![attr(
                    "style",
                    "display: table-cell; width: 60px; height: 18px",
                )],
            );
            m.append_children(tr_contents, &[td_contents]);
            let tr_empty = m.create_element(
                qual_name!("tr", html),
                vec![attr("style", "display: table-row")],
            );
            m.append_children(tbody_contents, &[tr_contents, tr_empty]);

            let tfoot = m.create_element(
                qual_name!("tfoot", html),
                vec![attr("style", "display: table-footer-group")],
            );
            let tr_foot = m.create_element(
                qual_name!("tr", html),
                vec![attr("style", "display: table-row")],
            );
            let td_foot = m.create_element(
                qual_name!("td", html),
                vec![
                    attr("colspan", "2"),
                    attr("style", "display: table-cell; height: 22px"),
                ],
            );
            m.append_children(tr_foot, &[td_foot]);
            m.append_children(tfoot, &[tr_foot]);

            // Place tfoot before tbody in DOM order to verify visual ordering.
            m.append_children(
                table,
                &[
                    tfoot,
                    thead,
                    tbody_main,
                    tbody_empty,
                    tbody_hidden,
                    tbody_contents,
                ],
            );

            let doomed = m.create_element(
                qual_name!("div", html),
                vec![attr("style", "display: block")],
            );
            m.append_children(body, &[table, doomed]);
            m.remove_node(doomed);

            m.append_children(html, &[body]);
            m.append_children(root_id, &[html]);

            (
                table,
                thead,
                tr_head,
                th_a,
                tbody_main,
                tr_1,
                td_span,
                td_single,
                tr_2,
                td_r2,
                tbody_empty,
                tbody_hidden,
                tr_hidden,
                tbody_contents,
                tr_contents,
                tr_empty,
                tfoot,
                tr_foot,
                doomed,
            )
        };

        doc.resolve_at_time_origin();

        let ctx = doc
            .table_context_for(table)
            .expect("table root should have TableContext");
        assert!(
            !ctx.row_groups
                .iter()
                .any(|g| g.node_id == tbody_hidden || g.node_id == tbody_contents),
            "display:none and display:contents row groups must be excluded from row_groups"
        );
        assert!(
            !ctx.rows.iter().any(|r| r.node_id == tr_hidden),
            "rows inside display:none row group must be excluded"
        );
        assert!(
            ctx.rows.iter().any(|r| r.node_id == tr_contents),
            "rows inside display:contents row group remain collected"
        );

        let thead_l = *doc.nodes[thead].final_layout();
        let tr_head_l = *doc.nodes[tr_head].final_layout();
        let tbody_l = *doc.nodes[tbody_main].final_layout();
        let tr_1_l = *doc.nodes[tr_1].final_layout();
        let tr_2_l = *doc.nodes[tr_2].final_layout();
        let tfoot_l = *doc.nodes[tfoot].final_layout();
        let tr_foot_l = *doc.nodes[tr_foot].final_layout();

        for (name, layout) in [
            ("thead", thead_l),
            ("tr_head", tr_head_l),
            ("tbody_main", tbody_l),
            ("tr_1", tr_1_l),
            ("tr_2", tr_2_l),
            ("tfoot", tfoot_l),
            ("tr_foot", tr_foot_l),
        ] {
            assert!(
                layout.location.x.is_finite()
                    && layout.location.y.is_finite()
                    && layout.size.width.is_finite()
                    && layout.size.height.is_finite()
                    && layout.size.width > 0.0
                    && layout.size.height > 0.0,
                "{name} must have finite non-zero bounds, got {layout:?}"
            );
        }

        // Visual order: thead -> tbody_main (tr_1, tr_2) -> tr_contents -> tfoot.
        assert_eq!(thead_l.location.y, tr_head_l.location.y);
        assert_eq!(thead_l.size.height, tr_head_l.size.height);
        assert_eq!(tbody_l.location.y, tr_1_l.location.y);
        assert!(
            (tbody_l.location.y + tbody_l.size.height - (tr_2_l.location.y + tr_2_l.size.height))
                .abs()
                <= 0.01
        );
        assert!(tfoot_l.location.y >= tbody_l.location.y + tbody_l.size.height);
        assert_eq!(tfoot_l.location.y, tr_foot_l.location.y);
        assert_eq!(tfoot_l.size.height, tr_foot_l.size.height);

        // Empty row group and empty row fall back safely to zero height.
        let empty_group_l = *doc.nodes[tbody_empty].final_layout();
        assert_eq!(empty_group_l.size.width, 0.0);
        assert_eq!(empty_group_l.size.height, 0.0);
        let empty_row_l = *doc.nodes[tr_empty].final_layout();
        assert_eq!(empty_row_l.size.height, 0.0);

        // table_cell_spans_row_or_section exact positive/negative boundaries.
        assert!(doc.table_cell_spans_row_or_section(td_span, tr_1));
        assert!(doc.table_cell_spans_row_or_section(tr_1, td_span));
        assert!(doc.table_cell_spans_row_or_section(td_span, tr_2));
        assert!(doc.table_cell_spans_row_or_section(tr_2, td_span));
        assert!(doc.table_cell_spans_row_or_section(td_span, tbody_main));
        assert!(doc.table_cell_spans_row_or_section(tbody_main, td_span));

        // Out-of-range rows and sections, rowspan == 1, cell-vs-cell, row-vs-row, stale NodeId.
        assert!(!doc.table_cell_spans_row_or_section(td_span, tr_head));
        assert!(!doc.table_cell_spans_row_or_section(td_span, tr_foot));
        assert!(!doc.table_cell_spans_row_or_section(td_span, thead));
        assert!(!doc.table_cell_spans_row_or_section(td_span, tfoot));
        assert!(!doc.table_cell_spans_row_or_section(td_span, tbody_empty));
        assert!(!doc.table_cell_spans_row_or_section(td_single, tr_1));
        assert!(!doc.table_cell_spans_row_or_section(td_single, tr_2));
        assert!(!doc.table_cell_spans_row_or_section(td_single, tbody_main));
        assert!(!doc.table_cell_spans_row_or_section(td_span, td_single));
        assert!(!doc.table_cell_spans_row_or_section(td_span, td_r2));
        assert!(!doc.table_cell_spans_row_or_section(tr_1, tr_2));
        assert!(!doc.table_cell_spans_row_or_section(th_a, tr_head));
        assert!(!doc.table_cell_spans_row_or_section(td_span, stale_id));
        assert!(!doc.table_cell_spans_row_or_section(stale_id, tr_2));
        assert!(!doc.table_cell_spans_row_or_section(td_span, td_span));
    }

    #[test]
    fn table_padded_width_and_thead_rowspan_section_boundaries() {
        // Fixture A: table with left padding and border so col_start > 0; row and section widths
        // must equal col_end - col_start (140px), not col_end + col_start.
        {
            let mut doc = BaseDocument::new(DocumentConfig {
                viewport: Some(Viewport::new(800, 600, 1.0, ColorScheme::Light)),
                ..Default::default()
            });
            let root_id = doc.root_node().id;

            let (thead, tr_head, tbody, tr_body) = {
                let mut m = doc.mutate();
                let html = m.create_element(
                    qual_name!("html", html),
                    vec![attr("style", "display: block")],
                );
                let body = m.create_element(
                    qual_name!("body", html),
                    vec![attr("style", "display: block; margin: 0")],
                );
                let table = m.create_element(
                    qual_name!("table", html),
                    vec![attr(
                        "style",
                        "display: table; border-collapse: separate; border-spacing: 0; padding-left: 12px; border-left: 4px solid #222222",
                    )],
                );

                let thead = m.create_element(
                    qual_name!("thead", html),
                    vec![attr("style", "display: table-header-group")],
                );
                let tr_head = m.create_element(
                    qual_name!("tr", html),
                    vec![attr("style", "display: table-row")],
                );
                let th_a = m.create_element(
                    qual_name!("th", html),
                    vec![attr(
                        "style",
                        "display: table-cell; width: 60px; height: 24px; padding: 0; border: 0",
                    )],
                );
                let th_b = m.create_element(
                    qual_name!("th", html),
                    vec![attr(
                        "style",
                        "display: table-cell; width: 80px; height: 24px; padding: 0; border: 0",
                    )],
                );
                m.append_children(tr_head, &[th_a, th_b]);
                m.append_children(thead, &[tr_head]);

                let tbody = m.create_element(
                    qual_name!("tbody", html),
                    vec![attr("style", "display: table-row-group")],
                );
                let tr_body = m.create_element(
                    qual_name!("tr", html),
                    vec![attr("style", "display: table-row")],
                );
                let td_a = m.create_element(
                    qual_name!("td", html),
                    vec![attr(
                        "style",
                        "display: table-cell; width: 60px; height: 24px; padding: 0; border: 0",
                    )],
                );
                let td_b = m.create_element(
                    qual_name!("td", html),
                    vec![attr(
                        "style",
                        "display: table-cell; width: 80px; height: 24px; padding: 0; border: 0",
                    )],
                );
                m.append_children(tr_body, &[td_a, td_b]);
                m.append_children(tbody, &[tr_body]);

                m.append_children(table, &[thead, tbody]);
                m.append_children(body, &[table]);
                m.append_children(html, &[body]);
                m.append_children(root_id, &[html]);

                (thead, tr_head, tbody, tr_body)
            };

            doc.resolve_at_time_origin();

            let thead_l = *doc.nodes[thead].final_layout();
            let tr_head_l = *doc.nodes[tr_head].final_layout();
            let tbody_l = *doc.nodes[tbody].final_layout();
            let tr_body_l = *doc.nodes[tr_body].final_layout();

            assert!(
                thead_l.location.x >= 16.0 - 0.01 && tr_head_l.location.x > 0.0,
                "expected non-zero left inset col_start >= 16.0, got thead={thead_l:?} tr_head={tr_head_l:?}"
            );
            assert!(
                tbody_l.location.x > 0.0 && tr_body_l.location.x > 0.0,
                "expected non-zero left inset for tbody/tr_body, got tbody={tbody_l:?} tr_body={tr_body_l:?}"
            );
            assert!(
                (thead_l.size.width - 140.0).abs() <= 0.01,
                "thead width must equal col_end - col_start (140.0), got {thead_l:?}"
            );
            assert!(
                (tr_head_l.size.width - 140.0).abs() <= 0.01,
                "tr_head width must equal col_end - col_start (140.0), got {tr_head_l:?}"
            );
            assert!(
                (tbody_l.size.width - 140.0).abs() <= 0.01,
                "tbody width must equal col_end - col_start (140.0), got {tbody_l:?}"
            );
            assert!(
                (tr_body_l.size.width - 140.0).abs() <= 0.01,
                "tr_body width must equal col_end - col_start (140.0), got {tr_body_l:?}"
            );
        }

        // Fixture B: 2-row thead with rowspan="2" cell followed immediately by tbody_adj whose
        // row_start == end (2); the cell must not span the adjacent tbody.
        {
            let mut doc = BaseDocument::new(DocumentConfig {
                viewport: Some(Viewport::new(800, 600, 1.0, ColorScheme::Light)),
                ..Default::default()
            });
            let root_id = doc.root_node().id;

            let (thead, th_span, tr_h2, tbody_adj) = {
                let mut m = doc.mutate();
                let html = m.create_element(
                    qual_name!("html", html),
                    vec![attr("style", "display: block")],
                );
                let body = m.create_element(
                    qual_name!("body", html),
                    vec![attr("style", "display: block; margin: 0")],
                );
                let table = m.create_element(
                    qual_name!("table", html),
                    vec![attr(
                        "style",
                        "display: table; border-collapse: separate; border-spacing: 0",
                    )],
                );

                let thead = m.create_element(
                    qual_name!("thead", html),
                    vec![attr("style", "display: table-header-group")],
                );
                let tr_h1 = m.create_element(
                    qual_name!("tr", html),
                    vec![attr("style", "display: table-row")],
                );
                let th_span = m.create_element(
                    qual_name!("th", html),
                    vec![
                        attr("rowspan", "2"),
                        attr("style", "display: table-cell; width: 60px; height: 20px"),
                    ],
                );
                let th_1b = m.create_element(
                    qual_name!("th", html),
                    vec![attr(
                        "style",
                        "display: table-cell; width: 80px; height: 20px",
                    )],
                );
                m.append_children(tr_h1, &[th_span, th_1b]);

                let tr_h2 = m.create_element(
                    qual_name!("tr", html),
                    vec![attr("style", "display: table-row")],
                );
                let th_2b = m.create_element(
                    qual_name!("th", html),
                    vec![attr(
                        "style",
                        "display: table-cell; width: 80px; height: 20px",
                    )],
                );
                m.append_children(tr_h2, &[th_2b]);
                m.append_children(thead, &[tr_h1, tr_h2]);

                let tbody_adj = m.create_element(
                    qual_name!("tbody", html),
                    vec![attr("style", "display: table-row-group")],
                );
                let tr_b1 = m.create_element(
                    qual_name!("tr", html),
                    vec![attr("style", "display: table-row")],
                );
                let td_b1 = m.create_element(
                    qual_name!("td", html),
                    vec![attr(
                        "style",
                        "display: table-cell; width: 60px; height: 20px",
                    )],
                );
                let td_b2 = m.create_element(
                    qual_name!("td", html),
                    vec![attr(
                        "style",
                        "display: table-cell; width: 80px; height: 20px",
                    )],
                );
                m.append_children(tr_b1, &[td_b1, td_b2]);
                m.append_children(tbody_adj, &[tr_b1]);

                m.append_children(table, &[thead, tbody_adj]);
                m.append_children(body, &[table]);
                m.append_children(html, &[body]);
                m.append_children(root_id, &[html]);

                (thead, th_span, tr_h2, tbody_adj)
            };

            doc.resolve_at_time_origin();

            assert!(doc.table_cell_spans_row_or_section(th_span, thead));
            assert!(doc.table_cell_spans_row_or_section(th_span, tr_h2));
            assert!(!doc.table_cell_spans_row_or_section(th_span, tbody_adj));
            assert!(!doc.table_cell_spans_row_or_section(tbody_adj, th_span));
        }

        // Fixture C: 1-row thead with rowspan="2" cell followed by an empty tbody_empty
        // (row_start == row_end == 1) and tbody_after (row 1..2); empty tbody must not match.
        {
            let mut doc = BaseDocument::new(DocumentConfig {
                viewport: Some(Viewport::new(800, 600, 1.0, ColorScheme::Light)),
                ..Default::default()
            });
            let root_id = doc.root_node().id;

            let (thead, th_span, tbody_empty) = {
                let mut m = doc.mutate();
                let html = m.create_element(
                    qual_name!("html", html),
                    vec![attr("style", "display: block")],
                );
                let body = m.create_element(
                    qual_name!("body", html),
                    vec![attr("style", "display: block; margin: 0")],
                );
                let table = m.create_element(
                    qual_name!("table", html),
                    vec![attr(
                        "style",
                        "display: table; border-collapse: separate; border-spacing: 0",
                    )],
                );

                let thead = m.create_element(
                    qual_name!("thead", html),
                    vec![attr("style", "display: table-header-group")],
                );
                let tr_h1 = m.create_element(
                    qual_name!("tr", html),
                    vec![attr("style", "display: table-row")],
                );
                let th_span = m.create_element(
                    qual_name!("th", html),
                    vec![
                        attr("rowspan", "2"),
                        attr("style", "display: table-cell; width: 60px; height: 20px"),
                    ],
                );
                let th_1b = m.create_element(
                    qual_name!("th", html),
                    vec![attr(
                        "style",
                        "display: table-cell; width: 80px; height: 20px",
                    )],
                );
                m.append_children(tr_h1, &[th_span, th_1b]);
                m.append_children(thead, &[tr_h1]);

                let tbody_empty = m.create_element(
                    qual_name!("tbody", html),
                    vec![attr("style", "display: table-row-group")],
                );

                let tbody_after = m.create_element(
                    qual_name!("tbody", html),
                    vec![attr("style", "display: table-row-group")],
                );
                let tr_b1 = m.create_element(
                    qual_name!("tr", html),
                    vec![attr("style", "display: table-row")],
                );
                let td_b1 = m.create_element(
                    qual_name!("td", html),
                    vec![attr(
                        "style",
                        "display: table-cell; width: 80px; height: 20px",
                    )],
                );
                m.append_children(tr_b1, &[td_b1]);
                m.append_children(tbody_after, &[tr_b1]);

                m.append_children(table, &[thead, tbody_empty, tbody_after]);
                m.append_children(body, &[table]);
                m.append_children(html, &[body]);
                m.append_children(root_id, &[html]);

                (thead, th_span, tbody_empty)
            };

            doc.resolve_at_time_origin();

            assert!(doc.table_cell_spans_row_or_section(th_span, thead));
            assert!(!doc.table_cell_spans_row_or_section(th_span, tbody_empty));
            assert!(!doc.table_cell_spans_row_or_section(tbody_empty, th_span));
        }
    }
}
