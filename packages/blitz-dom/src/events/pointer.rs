use blitz_traits::node_id::NodeId;
use std::collections::VecDeque;
use std::time::Duration;
use stylo_taffy::CopyStyleGetters;

use blitz_traits::{
    events::{
        BlitzInputEvent, BlitzPointerEvent, DomEventData, MouseEventButton, MouseEventButtons,
        PointerKind,
    },
    navigation::{NavigationOptions, NavigationTarget},
    time::Timestamp,
};
use keyboard_types::Modifiers;
use markup5ever::local_name;
use style::values::computed::{Overflow, TouchAction, UserSelect};
use style_dom::ElementState;
use taffy::AbsoluteAxis;

use crate::{
    BaseDocument,
    node::{
        ElementData, RangeMove, ScrollbarRef, SpecialElementData,
        select::{self, RowGesture},
    },
    scrolling::{FlingState, ScrollAnimationState},
};

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PanState {
    pub(crate) target: NodeId,
    pub(crate) last_x: f32,
    pub(crate) last_y: f32,
    /// Whether horizontal panning is permitted by the `touch-action` property.
    pub(crate) allow_x: bool,
    /// Whether vertical panning is permitted by the `touch-action` property.
    pub(crate) allow_y: bool,
    pub(crate) samples: VecDeque<PanSample>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PanSample {
    pub(crate) time: Timestamp,
    pub(crate) dx: f32,
    pub(crate) dy: f32,
}

/// Only pointer movement within this long before a touch is released contributes to the
/// velocity of the resulting fling.
const FLING_SAMPLE_WINDOW: Duration = Duration::from_millis(100);

/// Two clicks within this long of each other (and close enough together) count as a
/// double click.
const MULTI_CLICK_INTERVAL: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ScrollbarDragState {
    /// The thumb being dragged
    pub(crate) scrollbar: ScrollbarRef,
    /// Last pointer position along the drag axis, in page coordinates
    pub(crate) last_pos: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SelectListThumbDragState {
    pub(crate) select: NodeId,
    pub(crate) start_client_y: f64,
    pub(crate) start_scroll_y: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum DragMode {
    /// We are not currently dragging
    None,
    /// Waiting for selectstart's default action.
    PendingSelection { x: f32, y: f32 },
    /// We are currently dragging a selection (probably mouse)
    Selecting,
    /// Selectstart was canceled; this drag cannot select until release.
    SelectionCancelled,
    /// We are currently panning the document with a drag (probably touch)
    Panning(PanState),
    /// We are currently dragging a scrollbar thumb
    ScrollbarDrag(ScrollbarDragState),
    /// We are currently dragging an open select list's scroll thumb
    SelectListThumbDrag(SelectListThumbDragState),
}

impl DragMode {
    pub(crate) fn take(&mut self) -> DragMode {
        std::mem::replace(self, DragMode::None)
    }
}

impl PanState {
    fn update(&mut self, time: Timestamp, screen_x: f32, screen_y: f32) -> (f64, f64) {
        // Constrain panning to the axes permitted by the `touch-action` property. Positions are
        // still tracked on both axes so that deltas remain correct after a disallowed movement.
        let dx = if self.allow_x {
            (screen_x - self.last_x) as f64
        } else {
            0.0
        };
        let dy = if self.allow_y {
            (screen_y - self.last_y) as f64
        } else {
            0.0
        };
        self.last_x = screen_x;
        self.last_y = screen_y;

        self.samples.push_back(PanSample {
            time,
            // TODO: account for scroll delta not applied due to clamping
            dx: dx as f32,
            dy: dy as f32,
        });

        // Remove samples older than the fling window
        let is_stale = |sample: &PanSample| (time - sample.time) > FLING_SAMPLE_WINDOW;
        if self.samples.len() > 50 && is_stale(self.samples.front().unwrap()) {
            let idx = self.samples.partition_point(is_stale);
            // FIXME: use truncate_front once stable
            for _ in 0..idx {
                self.samples.pop_front();
            }
        }

        (dx, dy)
    }

    fn generate_fling(&self, time: Timestamp) -> Option<FlingState> {
        // Generate "fling"
        if let Some(last_sample) = self.samples.back()
            && time >= last_sample.time
            && (time - last_sample.time) < FLING_SAMPLE_WINDOW
        {
            let idx = self
                .samples
                .partition_point(|sample| (time - sample.time) > FLING_SAMPLE_WINDOW);

            // Compute pan_time (in ms). Will always be <= the fling window as we ignore
            // samples older than that.
            let pan_start_time = self.samples[idx].time;
            let pan_time = (time - pan_start_time).as_secs_f64() * 1000.0;

            // Avoid division by 0
            if pan_time > 0.0 {
                let (pan_x, pan_y) = self
                    .samples
                    .iter()
                    .skip(idx)
                    .fold((0.0, 0.0), |(dx, dy), sample| {
                        (dx + sample.dx as f64, dy + sample.dy as f64)
                    });

                let x_velocity = if pan_x.abs() > pan_y.abs() {
                    pan_x / pan_time
                } else {
                    0.0
                };

                let y_velocity = if pan_y.abs() > pan_x.abs() {
                    pan_y / pan_time
                } else {
                    0.0
                };

                return Some(FlingState {
                    target: self.target,
                    last_seen_time: time,
                    x_velocity: x_velocity * 2.0,
                    y_velocity: y_velocity * 2.0,
                });
            }
        }

        None
    }
}

/// Compute which axes a touch pan gesture starting on `node_id` is allowed to scroll, according to
/// the `touch-action` property.
///
/// Per the Pointer Events spec the effective behaviour is the intersection of the `touch-action`
/// values of the target and its ancestors up to and including the nearest ancestor that implements
/// the pan (the nearest scroll container which can actually scroll on that axis), so the walk stops
/// per-axis at that scroller: `touch-action` values on elements *above* it do not restrict pans it
/// handles. `touch-action: none` blocks panning entirely, `pan-x`/`pan-y` restrict it to a single
/// axis, and `auto` / `manipulation` permit both.
fn touch_action_pan_axes(doc: &BaseDocument, node_id: NodeId) -> (bool, bool) {
    let pan_x_flags = TouchAction::AUTO | TouchAction::MANIPULATION | TouchAction::PAN_X;
    let pan_y_flags = TouchAction::AUTO | TouchAction::MANIPULATION | TouchAction::PAN_Y;

    let mut allow_x = true;
    let mut allow_y = true;
    // Whether the nearest scroller for the axis has been reached (its own `touch-action` counts,
    // but its ancestors' do not).
    let mut done_x = false;
    let mut done_y = false;
    let mut current = Some(node_id);
    while let Some(id) = current {
        let node = &doc.nodes[id];
        if let Some(style) = node.primary_styles() {
            let touch_action = style.clone_touch_action();
            if !done_x {
                allow_x &= touch_action.intersects(pan_x_flags);
            }
            if !done_y {
                allow_y &= touch_action.intersects(pan_y_flags);
            }

            let scrolls_x = matches!(style.clone_overflow_x(), Overflow::Scroll | Overflow::Auto)
                && node.scroll_width() > node.client_width();
            let scrolls_y = matches!(style.clone_overflow_y(), Overflow::Scroll | Overflow::Auto)
                && node.scroll_height() > node.client_height();
            done_x |= scrolls_x;
            done_y |= scrolls_y;

            if (done_x || !allow_x) && (done_y || !allow_y) {
                break;
            }
        }
        current = node.parent;
    }

    (allow_x, allow_y)
}

pub(crate) fn handle_pointermove(
    doc: &mut BaseDocument,
    target: NodeId,
    event: &BlitzPointerEvent,
    timestamp: Timestamp,
) -> bool {
    if let DragMode::SelectListThumbDrag(state) = doc.drag_mode {
        if event.buttons == MouseEventButtons::None
            || !doc.drag_select_list_thumb(
                state.select,
                state.start_client_y,
                state.start_scroll_y,
                event.page_y(),
            )
        {
            doc.drag_mode = DragMode::None;
            return true;
        }
        return false;
    }

    let (x, y) = (event.client_x(), event.client_y());
    let buttons = event.buttons;

    let mut changed = doc.set_pointer_hover_to(event.id, x, y);
    changed |= hover_list_row(doc, x, y);

    // Check if we've moved enough to be considered a selection drag (2px threshold).
    // A captured pointer is being dragged by the application, so it doesn't select text.
    if buttons != MouseEventButtons::None
        && doc.drag_mode == DragMode::None
        && doc.pointer_capture_target(event.id).is_none()
        && !pressed_in_list(doc)
    {
        let dx = event.page_x() - doc.mousedown_position.x;
        let dy = event.page_y() - doc.mousedown_position.y;
        if dx.abs() > 2.0 || dy.abs() > 2.0 {
            match event.id.kind() {
                PointerKind::Mouse | PointerKind::Pen => {
                    let selection_target = doc.mousedown_node_id.filter(|&id| {
                        let node = &doc.nodes[id];
                        !node.element_data().is_some_and(|el| {
                            matches!(el.special_data, SpecialElementData::TextInput(_))
                        }) && node
                            .primary_styles()
                            .is_some_and(|style| style.clone_user_select() == UserSelect::Auto)
                            && node.parent.is_some_and(|parent| {
                                doc.nodes[parent].primary_styles().is_some_and(|style| {
                                    style.clone_user_select() != UserSelect::None
                                })
                            })
                    });
                    if let Some(target) = selection_target {
                        doc.drag_mode = DragMode::PendingSelection { x, y };
                        doc.queue_ua_event_front(target, DomEventData::SelectStart, timestamp);
                    }
                }
                PointerKind::Finger => {
                    let (allow_x, allow_y) = touch_action_pan_axes(doc, target);
                    // If `touch-action` forbids panning on both axes (e.g. `touch-action: none`)
                    // there is nothing to scroll, so don't enter the panning drag mode.
                    if allow_x || allow_y {
                        doc.drag_mode = DragMode::Panning(PanState {
                            target,
                            last_x: event.screen_x(),
                            last_y: event.screen_y(),
                            allow_x,
                            allow_y,
                            samples: VecDeque::with_capacity(200),
                        });
                    }
                }
            }
        }
    }

    if let DragMode::Panning(state) = &mut doc.drag_mode {
        let target = state.target;
        let (dx, dy) = state.update(timestamp, event.screen_x(), event.screen_y());

        let has_changed = doc.scroll_chain_by(Some(target), dx, dy, timestamp);
        return has_changed;
    }

    if let DragMode::ScrollbarDrag(state) = &mut doc.drag_mode {
        let ScrollbarRef { node_id, axis } = state.scrollbar;
        let pos = match axis {
            AbsoluteAxis::Horizontal => event.page_x(),
            AbsoluteAxis::Vertical => event.page_y(),
        };
        let delta_px = (pos - state.last_pos) as f64;
        state.last_pos = pos;

        // Thumb px -> content px. scroll_by uses wheel-delta semantics
        // (positive delta decreases the offset), so negate.
        let ratio = doc.nodes[node_id].scrollbar_drag_ratio(axis);
        let (dx, dy) = match axis {
            AbsoluteAxis::Horizontal => (-delta_px * ratio, 0.0),
            AbsoluteAxis::Vertical => (0.0, -delta_px * ratio),
        };
        let has_changed = doc.scroll_chain_by(Some(node_id), dx, dy, timestamp);
        return has_changed;
    }

    let Some(hit) = doc.hit(x, y) else {
        return changed;
    };

    if changed {
        doc.queue_ua_event(
            hit.node_id,
            DomEventData::MouseEnter(event.clone()),
            timestamp,
        );
    }

    // `target` is the event's canonicalized target (never a layout-generated
    // node), while the hit may be an anonymous block (e.g. bare text wrapped
    // in an anonymous box). Compare against the hit's canonical DOM ancestor
    // so selection drags keep working over anonymous blocks.
    if doc.nearest_non_anonymous_ancestor(hit.node_id) != Some(target) {
        return changed;
    }

    let node = &mut doc.nodes[target];
    let Some(el) = node.data.downcast_element_mut() else {
        // Handle text selection extension for non-element nodes
        if buttons != MouseEventButtons::None
            && doc.drag_mode == DragMode::Selecting
            && doc.extend_text_selection_to_point(x, y)
        {
            changed = true;
        }
        return changed;
    };

    if el.is_disabled() {
        return changed;
    }

    let final_layout = el.layout_data().final_layout;
    if let SpecialElementData::TextInput(ref mut text_input_data) = el.special_data {
        if buttons == MouseEventButtons::None {
            return changed;
        }

        let content_box_offset = taffy::Point {
            x: final_layout.padding.left + final_layout.border.left,
            y: final_layout.padding.top
                + final_layout.border.top
                + text_input_data.vertical_centering_offset(final_layout.content_box_height()),
        };

        let scroll_offset = text_input_data.scroll_offset;
        let (scroll_x, scroll_y) = if text_input_data.is_multiline {
            (0.0, scroll_offset)
        } else {
            (scroll_offset, 0.0)
        };

        let previous_selection = text_input_data.selection_endpoints();
        text_input_data.extend_selection_to_point(
            &mut doc.font_ctx.lock().unwrap(),
            &mut doc.layout_ctx,
            taffy::Point {
                x: hit.x - content_box_offset.x + scroll_x,
                y: hit.y - content_box_offset.y + scroll_y,
            },
        );
        let (selection_changed, selection) =
            text_input_data.selection_change_events(previous_selection, true);
        if let Some(selection) = selection {
            doc.queue_ua_event(target, DomEventData::Select(selection), timestamp);
        }
        if selection_changed {
            doc.queue_selectionchange(target, timestamp);
        }

        changed = true;
    } else if (event.is_mouse() || event.is_pen())
        && buttons != MouseEventButtons::None
        && doc.drag_mode == DragMode::Selecting
        && doc.extend_text_selection_to_point(x, y)
    {
        changed = true;
    }

    changed
}

/// Record that the pointer has pressed, for counting clicks and detecting drags, and stop
/// a scroll that is under way. Runs for every `pointerdown`, including one whose default
/// action was prevented.
pub(crate) fn record_pointerdown(
    doc: &mut BaseDocument,
    event: &BlitzPointerEvent,
    timestamp: Timestamp,
) {
    let (x, y) = (event.page_x(), event.page_y());
    // Compute click count using the previous mousedown position (before updating)
    // This handles both double-click detection and text input word/line selection
    // TODO: For text inputs, only increment click count if click maps to the same/similar caret position
    doc.click_count = if doc
        .last_mousedown_time
        .is_some_and(|last| timestamp >= last && (timestamp - last) < MULTI_CLICK_INTERVAL)
        && (doc.mousedown_position.x - x).abs() <= 2.0
        && (doc.mousedown_position.y - y).abs() <= 2.0
    {
        doc.click_count + 1
    } else {
        1
    };

    // Update mousedown tracking for next click and selection drag detection
    doc.last_mousedown_time = Some(timestamp);
    doc.mousedown_position = taffy::Point { x, y };
    doc.drag_mode = DragMode::None;
    doc.scroll_animation = ScrollAnimationState::None;
}

/// The default action of a `pointerdown`, which [`record_pointerdown`] has recorded.
pub(crate) fn handle_pointerdown(
    doc: &mut BaseDocument,
    target: NodeId,
    event: &BlitzPointerEvent,
    timestamp: Timestamp,
) {
    let (x, y) = (event.client_x(), event.client_y());
    let (button, mods) = (event.button, event.mods);

    // A finger only moves focus once it is lifted without panning (see `handle_pointerup`)
    let moves_focus = button == MouseEventButton::Main && !event.is_finger();

    // A press on the list's scroll thumb starts a thumb drag; any other press on the list
    // selects no text under it, and one outside closes the list.
    if button == MouseEventButton::Main
        && let Some((select, start_client_y, start_scroll_y)) = doc.select_list_thumb_hit(x, y)
    {
        doc.drag_mode = DragMode::SelectListThumbDrag(SelectListThumbDragState {
            select,
            start_client_y,
            start_scroll_y,
        });
        doc.shell_provider.request_redraw();
        return;
    }
    if doc.select_list_hit(x, y).is_some() {
        return;
    }
    close_list_outside(doc, x, y);

    let Some(hit) = doc.hit(x, y) else {
        // Clear text selection when clicking outside any element
        doc.clear_text_selection();
        if moves_focus {
            doc.clear_focus_at(timestamp);
        }
        return;
    };

    // Scrollbar thumb drags take precedence over content interactions and
    // are not dispatched to the page (matching native scrollbars). A
    // faded-out thumb doesn't capture: the click goes to the content.
    if button == MouseEventButton::Main {
        if let (_, Some(scrollbar)) = doc.hit_with_scrollbar(x, y)
            && doc.scrollbar_opacity(scrollbar.node_id) > 0.0
        {
            doc.drag_mode = DragMode::ScrollbarDrag(ScrollbarDragState {
                scrollbar,
                last_pos: match scrollbar.axis {
                    AbsoluteAxis::Horizontal => event.page_x(),
                    AbsoluteAxis::Vertical => event.page_y(),
                },
            });
            doc.shell_provider.request_redraw();
            return;
        }
    }

    // Use hit.node_id for determining the actual clicked element.
    // This may differ from `target` for anonymous blocks (which are layout children
    // but not DOM children), so we use the hit result for text selection.
    let actual_target = hit.node_id;

    // Check what kind of element we're dealing with and extract needed info
    enum ClickTarget {
        TextInput {
            content_box_offset: taffy::Point<f32>,
            /// Scroll offset of the input along each axis, in CSS pixels.
            scroll: taffy::Point<f32>,
        },
        Disabled,
        SelectableText,
        RangeInput {
            /// How far along the content box the point lies, from 0 at its left edge to 1 at its
            /// right.
            fraction: f32,
        },
    }

    let click_target = {
        let node = &doc.nodes[actual_target];
        match node.data.downcast_element() {
            Some(el) if el.is_disabled() || node.is_in_disabled_fieldset() => ClickTarget::Disabled,
            Some(el) if el.range_input_data().is_some() => ClickTarget::RangeInput {
                fraction: range_track_fraction(node.final_layout(), hit.x),
            },
            Some(el) => {
                if let SpecialElementData::TextInput(ref text_input_data) = el.special_data {
                    let content_box_offset = taffy::Point {
                        x: node.final_layout().padding.left + node.final_layout().border.left,
                        y: node.final_layout().padding.top
                            + node.final_layout().border.top
                            + node.text_input_v_centering_offset() as f32,
                    };
                    let scroll_offset = text_input_data.scroll_offset;
                    let scroll = if text_input_data.is_multiline {
                        taffy::Point {
                            x: 0.0,
                            y: scroll_offset,
                        }
                    } else {
                        taffy::Point {
                            x: scroll_offset,
                            y: 0.0,
                        }
                    };
                    ClickTarget::TextInput {
                        content_box_offset,
                        scroll,
                    }
                } else {
                    ClickTarget::SelectableText
                }
            }
            None => ClickTarget::SelectableText,
        }
    };

    match click_target {
        ClickTarget::Disabled => (),
        ClickTarget::RangeInput { fraction } => {
            press_range_input(doc, actual_target, button, fraction);
        }
        ClickTarget::SelectableText => {
            // Handle text selection for non-input elements
            if let Some((inline_root_id, byte_offset)) = doc.find_text_position(x, y) {
                doc.set_text_selection(inline_root_id, byte_offset, inline_root_id, byte_offset);
                doc.shell_provider.request_redraw();
            } else {
                doc.clear_text_selection();
            }

            if moves_focus {
                doc.focus_nearest_focussable_ancestor_at(target, timestamp);
            }
        }
        ClickTarget::TextInput {
            content_box_offset,
            scroll,
        } => {
            // Clear general text selection when focusing a text input
            doc.clear_text_selection();

            let point = taffy::Point {
                x: hit.x - content_box_offset.x + scroll.x,
                y: hit.y - content_box_offset.y + scroll.y,
            };

            // Now get mutable access to the text input
            let click_count = doc.click_count;
            let node = &mut doc.nodes[actual_target];
            let el = node.data.downcast_element_mut().unwrap();
            let (selection_changed, selection) =
                if let SpecialElementData::TextInput(ref mut text_input_data) = el.special_data {
                    let previous_selection = text_input_data.selection_endpoints();
                    text_input_data.click_at_point(
                        &mut doc.font_ctx.lock().unwrap(),
                        &mut doc.layout_ctx,
                        point,
                        click_count,
                        mods.shift(),
                    );
                    text_input_data.selection_change_events(previous_selection, true)
                } else {
                    (false, None)
                };

            doc.set_focus_to_at(hit.node_id, timestamp);
            if let Some(selection) = selection {
                doc.queue_ua_event(actual_target, DomEventData::Select(selection), timestamp);
            }
            if selection_changed {
                doc.queue_selectionchange(actual_target, timestamp);
            }
        }
    }
}

/// Moves an open list's highlight to the enabled row under the point; reads whether it moved. It
/// runs for a pointer that moved and not on every hover refresh, which would undo a key's move.
fn hover_list_row(doc: &mut BaseDocument, x: f32, y: f32) -> bool {
    let Some(hit) = doc.select_list_hit(x, y) else {
        return false;
    };
    let enabled_option = doc
        .get_node(hit.node_id)
        .is_some_and(|node| select::is_select_option(node) && !select::option_disabled(node));
    match doc.select_list.as_mut() {
        Some(list) if enabled_option && list.current != Some(hit.node_id) => {
            list.current = Some(hit.node_id);
            let select = list.select;
            doc.changed_nodes.insert(select);
            true
        }
        _ => false,
    }
}

/// Whether the pointer went down on an open list, where a drag selects no text.
fn pressed_in_list(doc: &BaseDocument) -> bool {
    let scroll = doc.viewport_scroll();
    doc.select_list_hit(
        doc.mousedown_position.x - scroll.x as f32,
        doc.mousedown_position.y - scroll.y as f32,
    )
    .is_some()
}

/// Closes an open list when the point lands outside it and outside its select, with no choice;
/// the press goes on to what it landed on.
fn close_list_outside(doc: &mut BaseDocument, x: f32, y: f32) {
    let Some(select) = doc.open_select() else {
        return;
    };
    let mut landed = doc.hit(x, y).map(|hit| hit.node_id);
    while let Some(node) = landed {
        if node == select {
            return;
        }
        landed = doc.get_node(node).and_then(|node| node.parent);
    }
    doc.close_select_list();
}

/// Whether the click at `event`'s point fell on `row` of an open list, and not on the select's own
/// box, which shows its chosen option's text.
fn click_lands_on_row(doc: &BaseDocument, row: NodeId, event: &BlitzPointerEvent) -> bool {
    doc.select_list_hit(event.client_x(), event.client_y())
        .is_some_and(|hit| hit.node_id == row)
}

/// A click on an option of an open list: a disabled row changes nothing and leaves the list open;
/// any other is chosen, and the list closes.
fn click_list_row(doc: &mut BaseDocument, select: NodeId, row: NodeId) {
    if doc.get_node(row).is_some_and(select::option_disabled) {
        return;
    }
    doc.close_select_list();
    doc.apply_select_choice(select, &[row]);
}

/// How far along a range input's track a point at `x` lies, from 0 at the content box's left edge
/// to 1 at its right: the track runs left to right across the content box, and a content box of
/// no width reads 0.
fn range_track_fraction(layout: &taffy::Layout, x: f32) -> f32 {
    let width = layout.content_box_width();
    let offset = x - (layout.padding.left + layout.border.left);
    if width > 0.0 {
        (offset / width).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// A main-button pointerdown on a range input sets its value from the fraction of its track.
fn press_range_input(
    doc: &mut BaseDocument,
    target: NodeId,
    button: MouseEventButton,
    fraction: f32,
) {
    if button == MouseEventButton::Main {
        doc.apply_range_move(target, RangeMove::Fraction(f64::from(fraction)));
    }
}

/// Runs for every `pointerup`, including one whose default action was prevented: the drag
/// under way still ends and the click is still dispatched, as neither is `pointerup`'s
/// default action.
pub(crate) fn handle_pointerup(
    doc: &mut BaseDocument,
    target: NodeId,
    event: &BlitzPointerEvent,
    default_prevented: bool,
    timestamp: Timestamp,
) {
    if doc.devtools().highlight_hover {
        let mut node = doc.get_node(target).unwrap();
        if event.button == MouseEventButton::Secondary {
            if let Some(parent_id) = node.layout_parent.get() {
                node = doc.get_node(parent_id).unwrap();
            }
        }
        doc.debug_log_node(node.id);
        doc.devtools_mut().highlight_hover = false;
        return;
    }

    // Reset Document's drag state to DragMode::None, storing the state
    // locally for use within this function
    let drag_mode = doc.drag_mode.take();

    // Don't dispatch click if we were doing a text selection drag or panning
    // the document with a touch. Nor for a prevented touch or pen: that may be a
    // prevented `touchend`, which does suppress the click.
    let do_click = drag_mode == DragMode::None && (!default_prevented || event.is_mouse());

    // Repaint so a dragged scrollbar thumb drops its active styling, and
    // restart its fade-out delay now that the drag no longer holds it shown
    if let DragMode::ScrollbarDrag(state) = &drag_mode {
        doc.show_scrollbars(state.scrollbar.node_id);
        doc.shell_provider.request_redraw();
    }
    if matches!(drag_mode, DragMode::SelectListThumbDrag(_)) {
        doc.shell_provider.request_redraw();
    }

    if let DragMode::Panning(state) = &drag_mode
        && !default_prevented
        && let Some(fling) = state.generate_fling(timestamp)
    {
        doc.scroll_animation = ScrollAnimationState::Fling(fling);
        doc.shell_provider.request_redraw();
    }

    if do_click {
        match event.button {
            MouseEventButton::Main => {
                if event.is_finger() {
                    doc.focus_nearest_focussable_ancestor_at(target, timestamp);
                }
                doc.queue_ua_event(target, DomEventData::Click(event.clone()), timestamp);
            }
            MouseEventButton::Secondary => {
                doc.queue_ua_event(target, DomEventData::AuxClick(event.clone()), timestamp);
                doc.queue_ua_event(target, DomEventData::ContextMenu(event.clone()), timestamp);
            }
            MouseEventButton::Auxiliary | MouseEventButton::Fourth | MouseEventButton::Fifth => {
                doc.queue_ua_event(target, DomEventData::AuxClick(event.clone()), timestamp);
            }
        }
    }
}

pub(crate) fn handle_click(
    doc: &mut BaseDocument,
    target: NodeId,
    event: &BlitzPointerEvent,
    timestamp: Timestamp,
) {
    let double_click_event = event.clone();

    click_walk(doc, target, event, timestamp);

    // Dispatch double-click event if this is the second click in quick succession
    // (click_count was already computed in handle_mousedown)
    if doc.click_count == 2 {
        doc.queue_ua_event(
            target,
            DomEventData::DoubleClick(double_click_event),
            timestamp,
        );
    }
}

/// The click a pointer press and release make on a custom widget's element, run after the
/// widget has heard them: the press is counted, the release queues `click` (or `contextmenu`),
/// and the second click in quick succession queues `dblclick`, as for any element
/// (<https://w3c.github.io/uievents/#event-type-click>,
/// <https://w3c.github.io/uievents/#event-type-dblclick>). The click runs no walk and clears no
/// focus, so the focus the widget's press set stands.
#[cfg(feature = "custom-widget")]
pub(crate) fn widget_click_synthesis(
    doc: &mut BaseDocument,
    target: NodeId,
    data: &DomEventData,
    timestamp: Timestamp,
) {
    match data {
        DomEventData::PointerDown(event) => {
            record_pointerdown(doc, event, timestamp);
        }
        DomEventData::PointerUp(event) => handle_pointerup(doc, target, event, false, timestamp),
        DomEventData::Click(event) if doc.click_count == 2 => {
            doc.queue_ua_event(target, DomEventData::DoubleClick(event.clone()), timestamp);
        }
        _ => {}
    }
}

/// The Tab a custom widget's element passes on, run after the widget has heard the key: focus
/// moves to the next or, with Shift, the previous focusable node, as from any element.
// The widget hears every key, yet Tab still moves focus on: a focusable widget that kept it
// would trap the keyboard (WCAG 2.1.2).
#[cfg(feature = "custom-widget")]
pub(crate) fn widget_tab_pass_through(
    doc: &mut BaseDocument,
    target: NodeId,
    data: &DomEventData,
    timestamp: Timestamp,
) {
    if let DomEventData::KeyDown(key) = data
        && key.key == keyboard_types::Key::Named(keyboard_types::NamedKey::Tab)
    {
        super::keyboard::handle_key_or_input_event(
            doc,
            target,
            super::keyboard::KeyboardOrTextInputEvent::KeyDown(key.clone()),
            timestamp,
        );
    }
}

/// The walk of a click from `target` up through its parents, until an element takes it.
/// An inert node, a disabled form control, and a text input take it and do nothing more.
fn click_walk(
    doc: &mut BaseDocument,
    target: NodeId,
    event: &BlitzPointerEvent,
    timestamp: Timestamp,
) {
    let mut maybe_node_id = Some(target);
    while let Some(node_id) = maybe_node_id {
        if doc.nodes[node_id].is_inert() {
            return;
        }
        let Some(el) = doc.nodes[node_id].data.downcast_element() else {
            maybe_node_id = doc.nodes[node_id].parent;
            continue;
        };

        if el.is_disabled() || doc.nodes[node_id].is_in_disabled_fieldset() {
            return;
        }

        if let SpecialElementData::TextInput(_) = el.special_data {
            return;
        }

        // A click focuses a range input; its value was set by the pointerdown, so a label's
        // synthetic click leaves it alone.
        if el.range_input_data().is_some() {
            doc.set_focus_to_at(node_id, timestamp);
            return;
        }

        if click_element(doc, node_id, event, timestamp) {
            return;
        }

        // No match. Recurse up to parent.
        maybe_node_id = doc.nodes[node_id].parent;
    }
}

/// The default action of a click on the element `node_id`, by its name; reads whether the
/// element took the click, which ends the walk.
fn click_element(
    doc: &mut BaseDocument,
    node_id: NodeId,
    event: &BlitzPointerEvent,
    timestamp: Timestamp,
) -> bool {
    let Some(el) = doc.nodes[node_id].element_data() else {
        return false;
    };
    match el.name.local {
        local_name!("input") if el.attr(local_name!("type")) == Some("checkbox") => {
            click_checkbox(doc, node_id, timestamp)
        }
        local_name!("input") if el.attr(local_name!("type")) == Some("radio") => {
            click_radio(doc, node_id, timestamp)
        }
        local_name!("summary") => click_summary(doc, node_id, timestamp),
        local_name!("select") => click_select(doc, node_id, timestamp),
        local_name!("option") => click_option(doc, node_id, event, timestamp),
        // A header of an open list chooses nothing and leaves it open.
        local_name!("optgroup") => click_lands_on_row(doc, node_id, event),
        local_name!("label") => click_label(doc, node_id, event, timestamp),
        local_name!("a") => click_link(doc, node_id),
        // A click focuses a button, as a pointerdown does in browsers, and a submit/reset
        // button submits/resets its form owner.
        local_name!("input") | local_name!("button")
            if el.name.local == local_name!("button")
                || el.is_reset_button()
                || el.is_submit_button()
                || el
                    .attr(local_name!("type"))
                    .is_some_and(|t| t.eq_ignore_ascii_case("button")) =>
        {
            let resets = el.is_reset_button();
            let submits = el.is_submit_button();
            click_button(doc, node_id, submits, resets, timestamp);
            true
        }
        #[cfg(feature = "file-input")]
        local_name!("input") if el.attr(local_name!("type")) == Some("file") => {
            click_file_input(doc, node_id);
            false
        }
        _ => false,
    }
}

/// A click on a checkbox flips it, fires `input` then `change`, and focuses it.
fn click_checkbox(doc: &mut BaseDocument, node_id: NodeId, timestamp: Timestamp) -> bool {
    let mut is_checked = false;
    doc.snapshot_node_and(node_id, ElementState::CHECKED, |node| {
        if let Some(el) = node.element_data_mut() {
            is_checked = BaseDocument::toggle_checkbox(el);
        }
        node.mark_ancestors_dirty();
    });
    let value = is_checked.to_string();
    doc.queue_ua_event(
        node_id,
        DomEventData::Input(BlitzInputEvent {
            value: value.clone(),
        }),
        timestamp,
    );
    doc.queue_ua_event(
        node_id,
        DomEventData::Change(BlitzInputEvent { value }),
        timestamp,
    );
    doc.set_focus_to_at(node_id, timestamp);
    true
}

/// A click on a radio checks it, fires `input` and `change` where it was not checked before,
/// and focuses it.
fn click_radio(doc: &mut BaseDocument, node_id: NodeId, timestamp: Timestamp) -> bool {
    let Some(el) = doc.nodes[node_id].element_data() else {
        return false;
    };
    let was_checked = el.checkbox_input_checked() == Some(true);
    if let Some(radio_set) = el.attr(local_name!("name")).map(str::to_string) {
        BaseDocument::toggle_radio(doc, radio_set, node_id);
    } else if el.checkbox_input_checked().is_some() {
        doc.snapshot_node_and(node_id, ElementState::CHECKED, |node| {
            if let Some(el) = node.element_data_mut() {
                el.set_checkbox_input_checked(true);
            }
            node.mark_ancestors_dirty();
        });
    }

    let is_checked = doc.nodes[node_id]
        .element_data()
        .and_then(|el| el.checkbox_input_checked())
        .unwrap_or(false);
    if !was_checked && is_checked {
        let value = String::from("true");
        doc.queue_ua_event(
            node_id,
            DomEventData::Input(BlitzInputEvent {
                value: value.clone(),
            }),
            timestamp,
        );
        doc.queue_ua_event(
            node_id,
            DomEventData::Change(BlitzInputEvent { value }),
            timestamp,
        );
    }

    doc.set_focus_to_at(node_id, timestamp);

    true
}

/// Activating the first <summary> of a <details> element toggles
/// the details' `open` attribute (expand/collapse).
fn click_summary(doc: &mut BaseDocument, node_id: NodeId, timestamp: Timestamp) -> bool {
    let Some(parent_id) = doc.nodes[node_id].parent else {
        return false;
    };
    let parent = &doc.nodes[parent_id];
    let is_first_summary = parent
        .data
        .is_element_with_tag_name(&local_name!("details"))
        && parent.children.iter().copied().find(|&child_id| {
            doc.nodes[child_id]
                .data
                .is_element_with_tag_name(&local_name!("summary"))
        }) == Some(node_id);

    if !is_first_summary {
        return false;
    }
    doc.toggle_details_open(parent_id);
    doc.set_focus_to_at(node_id, timestamp);
    true
}

/// A click focuses a select and starts its typed text afresh, and the text it hit
/// inside the select is not selected; on a drop-down select it opens the list, or
/// closes the one that stands, and on a list box it opens nothing.
fn click_select(doc: &mut BaseDocument, node_id: NodeId, timestamp: Timestamp) -> bool {
    let drop_down = doc.nodes[node_id]
        .element_data()
        .is_some_and(select::is_drop_down);
    let standing = doc.select_list_for(node_id).is_some();
    focus_select(doc, node_id, timestamp);
    if standing {
        doc.close_select_list();
    } else if drop_down {
        doc.open_select_list(node_id);
    }
    true
}

/// A list box's row takes a click, and so does a row of an open list; an option of a
/// closed drop-down select has no box to take one, and the walk goes on to its select.
fn click_option(
    doc: &mut BaseDocument,
    node_id: NodeId,
    event: &BlitzPointerEvent,
    timestamp: Timestamp,
) -> bool {
    let list_box = |doc: &BaseDocument, test: fn(&ElementData) -> bool| {
        doc.select_of(node_id).filter(|select| {
            doc.get_node(*select)
                .and_then(|node| node.element_data())
                .is_some_and(test)
        })
    };
    if let Some(select) = list_box(doc, select::is_multiple_select) {
        click_select_row(doc, select, node_id, event.mods, timestamp);
        return true;
    }
    if let Some(select) = list_box(doc, select::is_single_list_box) {
        click_list_box_row(doc, select, node_id, timestamp);
        return true;
    }
    if let Some(select) = doc.open_select()
        && click_lands_on_row(doc, node_id, event)
    {
        click_list_row(doc, select, node_id);
        return true;
    }
    false
}

/// Clicking labels triggers click, and possibly input event, of associated input
fn click_label(
    doc: &mut BaseDocument,
    node_id: NodeId,
    event: &BlitzPointerEvent,
    timestamp: Timestamp,
) -> bool {
    let Some(target_node_id) = doc.label_bound_input_element(node_id).map(|n| n.id) else {
        return false;
    };
    // A label focuses its single select and opens nothing.
    if doc
        .get_node(target_node_id)
        .and_then(|node| node.element_data())
        .is_some_and(|el| select::is_single_select(el) && !el.is_disabled())
    {
        focus_select(doc, target_node_id, timestamp);
        return true;
    }

    // Apply default click event action for target node
    let target_node = doc.get_node_mut(target_node_id).unwrap();
    let disabled = target_node.is_inert()
        || target_node
            .element_data()
            .is_some_and(ElementData::is_disabled)
        || target_node.is_in_disabled_fieldset();
    let syn_event = target_node.synthetic_click_event_data(event.mods);
    handle_click(doc, target_node_id, &syn_event, timestamp);
    if !disabled {
        doc.set_focus_to_at(target_node_id, timestamp);
    }
    true
}

/// A click on a link with an href navigates to it, or scrolls to its fragment in the same
/// document; one with no href takes no click.
fn click_link(doc: &mut BaseDocument, node_id: NodeId) -> bool {
    let Some(el) = doc.nodes[node_id].element_data() else {
        return false;
    };
    let Some(href) = el.attr(local_name!("href")).map(str::to_string) else {
        #[cfg(feature = "tracing")]
        tracing::info!("Clicked link without href: {:?}", el.attrs());
        return false;
    };
    let target = el
        .attr(local_name!("target"))
        .map(NavigationTarget::from_attr)
        .unwrap_or_default();
    if let Some(url) = doc.url.resolve_relative(&href) {
        // If the link only differs from the current document URL by its
        // fragment (this includes links whose href is just `#fragment`),
        // perform in-page fragment navigation (scrolling) instead of a
        // full navigation.
        if target == NavigationTarget::Self_
            && url.fragment().is_some()
            && doc.url.is_same_document(&url)
        {
            doc.scroll_to_fragment(url.fragment().unwrap_or_default());
        } else if blitz_traits::net::document_may_load(Some(&doc.url), &url) {
            doc.navigation_provider
                .navigate_to(NavigationOptions::new(url, None, doc.id()).with_target(target));
        }
    } else {
        #[cfg(feature = "tracing")]
        tracing::warn!(
            href = %href,
            url = ?*doc.url,
            "Clicked link's href is not parseable as a url"
        );
    }
    true
}

/// A click on a file input opens the shell's file dialog and shows what was chosen.
#[cfg(feature = "file-input")]
fn click_file_input(doc: &mut BaseDocument, node_id: NodeId) {
    use crate::qual_name;
    let Some(el) = doc.nodes[node_id].data.downcast_element_mut() else {
        return;
    };
    //TODO: Handle accept attribute https://developer.mozilla.org/en-US/docs/Web/HTML/Reference/Attributes/accept by passing an appropriate filter
    let multiple = el.attr(local_name!("multiple")).is_some();
    let files = doc.shell_provider.open_file_dialog(multiple, None);

    if let Some(file) = files.first() {
        el.attrs
            .set(qual_name!("value", html), &file.to_string_lossy());
    }
    let text_content = match files.len() {
        0 => crate::form::EMPTY_FILE_INPUT_LABEL.to_string(),
        1 => files
            .first()
            .unwrap()
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string(),
        x => format!("{x} Files Selected"),
    };

    if files.is_empty() {
        el.special_data = SpecialElementData::None;
    } else {
        el.special_data = SpecialElementData::FileInput(files.into())
    }
    let child_label_id = doc.nodes[node_id].children[1];
    let child_text_id = doc.nodes[child_label_id].children[0];
    let text_data = doc.nodes[child_text_id]
        .text_data_mut()
        .expect("Text data not found");
    text_data.content = text_content;
}

/// Focuses a clicked select and starts its typed text afresh, the document's text selection cleared.
fn focus_select(doc: &mut BaseDocument, select: NodeId, timestamp: Timestamp) {
    doc.select_typeahead = None;
    doc.text_selection.clear();
    doc.set_focus_to_at(select, timestamp);
}

/// A click on a row of a `multiple` select focuses the select and starts its typed text afresh;
/// plain it chooses the row alone, with Ctrl or Meta flips it and with Shift spans from the
/// anchor to it. A disabled select takes no click, and a disabled row changes nothing.
fn click_select_row(
    doc: &mut BaseDocument,
    select: NodeId,
    row: NodeId,
    mods: Modifiers,
    timestamp: Timestamp,
) {
    if doc
        .get_node(select)
        .and_then(|node| node.element_data())
        .is_some_and(|element| element.is_disabled())
    {
        return;
    }
    doc.select_typeahead = None;
    doc.text_selection.clear();
    doc.set_focus_to_at(select, timestamp);
    let options = select::options(doc, select);
    let Some(index) = options.iter().position(|option| *option == row) else {
        return;
    };
    let gesture = if mods.intersects(Modifiers::CONTROL | Modifiers::META) {
        RowGesture::Toggle(index)
    } else if mods.contains(Modifiers::SHIFT) {
        RowGesture::Span(index)
    } else {
        RowGesture::Alone(index)
    };
    let disabled = doc.get_node(row).is_some_and(select::option_disabled);
    if !disabled {
        doc.apply_row_gesture(select, &options, gesture);
    }
}

/// A click on a row of a list box without `multiple` focuses the select, starts its typed text
/// afresh and chooses the row alone, whatever modifier is held. A disabled select takes no click,
/// and a disabled row changes nothing.
fn click_list_box_row(doc: &mut BaseDocument, select: NodeId, row: NodeId, timestamp: Timestamp) {
    if doc
        .get_node(select)
        .and_then(|node| node.element_data())
        .is_some_and(|element| element.is_disabled())
    {
        return;
    }
    focus_select(doc, select, timestamp);
    if !doc.get_node(row).is_some_and(select::option_disabled) {
        doc.apply_select_choice(select, &[row]);
    }
}

/// Focuses a clicked button, then resets or submits its form owner when applicable.
fn click_button(
    doc: &mut BaseDocument,
    node_id: NodeId,
    submits: bool,
    resets: bool,
    timestamp: Timestamp,
) {
    doc.set_focus_to_at(node_id, timestamp);
    if resets {
        if let Some(form_owner) = doc.controls_to_form.get(&node_id).copied() {
            doc.queue_reset_form(form_owner, timestamp);
        }
    } else if submits && let Some(form_owner) = doc.controls_to_form.get(&node_id).copied() {
        doc.queue_submit_form(form_owner, Some(node_id), timestamp);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Attribute, DocumentConfig, qual_name};
    use blitz_traits::events::{BlitzPointerId, Point, PointerCoords, PointerDetails};
    use blitz_traits::shell::{ColorScheme, Viewport};
    use std::sync::Arc;

    fn attr(name: markup5ever::QualName, value: &str) -> Attribute {
        Attribute {
            name,
            value: value.to_string(),
        }
    }

    fn pointer_event(id: BlitzPointerId) -> BlitzPointerEvent {
        BlitzPointerEvent {
            id,
            is_primary: true,
            coords: PointerCoords {
                page_x: 10.0,
                page_y: 10.0,
                screen_x: 10.0,
                screen_y: 10.0,
                client_x: 10.0,
                client_y: 10.0,
            },
            button: MouseEventButton::Main,
            buttons: MouseEventButtons::None,
            mods: Modifiers::empty(),
            details: PointerDetails::default(),
            element: Point::default(),
            active_pointers: Arc::default(),
        }
    }

    fn base_doc() -> (BaseDocument, NodeId) {
        let mut doc = BaseDocument::new(DocumentConfig {
            viewport: Some(Viewport::new(800, 600, 1.0, ColorScheme::Light)),
            ..Default::default()
        });
        let root_id = doc.root_node().id;
        let mut mutator = doc.mutate();
        let html = mutator.create_element(qual_name!("html"), vec![]);
        let body = mutator.create_element(qual_name!("body"), vec![]);
        mutator.append_children(html, &[body]);
        mutator.append_children(root_id, &[html]);
        drop(mutator);
        (doc, body)
    }

    fn drain_events(doc: &mut BaseDocument) -> Vec<DomEventData> {
        let mut out = Vec::new();
        while let Some(ev) = doc.pop_pending_event() {
            out.push(ev.data);
        }
        out
    }

    #[cfg(feature = "custom-widget")]
    #[test]
    fn widget_click_synthesis_queues_click_on_non_mouse_pointerup() {
        let (mut doc, body) = base_doc();
        let mut mutator = doc.mutate();
        let div = mutator.create_element(qual_name!("div"), vec![]);
        mutator.append_children(body, &[div]);
        drop(mutator);
        doc.resolve_frame(Timestamp::ZERO);

        let finger_down = pointer_event(BlitzPointerId::finger(0));
        let finger_up = pointer_event(BlitzPointerId::finger(0));
        widget_click_synthesis(
            &mut doc,
            div,
            &DomEventData::PointerDown(finger_down),
            Timestamp::ZERO,
        );
        widget_click_synthesis(
            &mut doc,
            div,
            &DomEventData::PointerUp(finger_up),
            Timestamp::ZERO,
        );

        let events = drain_events(&mut doc);
        assert!(
            events
                .iter()
                .any(|data| matches!(data, DomEventData::Click(_))),
            "non-mouse pointerup on custom widget must synthesize Click"
        );
    }

    #[test]
    fn click_summary_toggles_details_only_for_first_summary_child() {
        let (mut doc, body) = base_doc();
        let mut mutator = doc.mutate();
        let details = mutator.create_element(qual_name!("details"), vec![]);
        let first_summary = mutator.create_element(qual_name!("summary"), vec![]);
        let second_summary = mutator.create_element(qual_name!("summary"), vec![]);
        let wrapper = mutator.create_element(qual_name!("div"), vec![]);
        let orphan_summary = mutator.create_element(qual_name!("summary"), vec![]);
        mutator.append_children(details, &[first_summary, second_summary]);
        mutator.append_children(wrapper, &[orphan_summary]);
        mutator.append_children(body, &[details, wrapper]);
        drop(mutator);
        doc.resolve_frame(Timestamp::ZERO);

        let ev = pointer_event(BlitzPointerId::MOUSE);
        assert!(doc.nodes[details].attr(local_name!("open")).is_none());

        assert!(click_element(&mut doc, first_summary, &ev, Timestamp::ZERO));
        assert!(doc.nodes[details].attr(local_name!("open")).is_some());
        assert_eq!(doc.get_focussed_node_id(), Some(first_summary));

        assert!(click_element(&mut doc, first_summary, &ev, Timestamp::ZERO));
        assert!(doc.nodes[details].attr(local_name!("open")).is_none());

        assert!(!click_element(
            &mut doc,
            second_summary,
            &ev,
            Timestamp::ZERO
        ));
        assert!(doc.nodes[details].attr(local_name!("open")).is_none());

        assert!(!click_element(
            &mut doc,
            orphan_summary,
            &ev,
            Timestamp::ZERO
        ));
    }

    #[test]
    fn click_element_distinguishes_button_and_input_button_types() {
        let (mut doc, body) = base_doc();
        let mut mutator = doc.mutate();
        let button = mutator.create_element(qual_name!("button"), vec![]);
        let input_reset =
            mutator.create_element(qual_name!("input"), vec![attr(qual_name!("type"), "reset")]);
        let input_submit = mutator.create_element(
            qual_name!("input"),
            vec![attr(qual_name!("type"), "submit")],
        );
        let input_button = mutator.create_element(
            qual_name!("input"),
            vec![attr(qual_name!("type"), "BUTTON")],
        );
        let input_text =
            mutator.create_element(qual_name!("input"), vec![attr(qual_name!("type"), "text")]);
        mutator.append_children(
            body,
            &[button, input_reset, input_submit, input_button, input_text],
        );
        drop(mutator);
        doc.resolve_frame(Timestamp::ZERO);

        let ev = pointer_event(BlitzPointerId::MOUSE);
        for target in [button, input_reset, input_submit, input_button] {
            doc.clear_focus_silently();
            assert!(click_element(&mut doc, target, &ev, Timestamp::ZERO));
            assert_eq!(doc.get_focussed_node_id(), Some(target));
        }
        doc.clear_focus_silently();
        assert!(!click_element(&mut doc, input_text, &ev, Timestamp::ZERO));
    }

    #[test]
    fn click_radio_queues_events_only_when_newly_checked() {
        let (mut doc, body) = base_doc();
        let mut mutator = doc.mutate();
        let radio = mutator.create_element(
            qual_name!("input"),
            vec![
                attr(qual_name!("type"), "radio"),
                attr(qual_name!("name"), "grp"),
            ],
        );
        let div = mutator.create_element(qual_name!("div"), vec![]);
        mutator.append_children(body, &[radio, div]);
        drop(mutator);
        doc.resolve_frame(Timestamp::ZERO);
        drain_events(&mut doc);

        assert!(click_radio(&mut doc, radio, Timestamp::ZERO));
        let first = drain_events(&mut doc);
        assert!(first.iter().any(|e| matches!(e, DomEventData::Input(_))));
        assert!(first.iter().any(|e| matches!(e, DomEventData::Change(_))));

        assert!(click_radio(&mut doc, radio, Timestamp::ZERO));
        let second = drain_events(&mut doc);
        assert!(!second.iter().any(|e| matches!(e, DomEventData::Input(_))));
        assert!(!second.iter().any(|e| matches!(e, DomEventData::Change(_))));

        assert!(click_radio(&mut doc, div, Timestamp::ZERO));
        let non_radio = drain_events(&mut doc);
        assert!(
            !non_radio
                .iter()
                .any(|e| matches!(e, DomEventData::Input(_) | DomEventData::Change(_)))
        );
    }

    #[cfg(feature = "file-input")]
    #[test]
    fn click_file_input_updates_label_and_special_data_for_zero_one_and_many_files() {
        use blitz_traits::shell::{FileDialogFilter, ShellProvider};
        use std::path::PathBuf;
        use std::sync::Mutex;

        struct StubShell(Mutex<Vec<PathBuf>>);
        impl ShellProvider for StubShell {
            fn open_file_dialog(
                &self,
                _multiple: bool,
                _filter: Option<FileDialogFilter>,
            ) -> Vec<PathBuf> {
                self.0.lock().unwrap().clone()
            }
        }

        let shell = Arc::new(StubShell(Mutex::new(Vec::new())));
        let mut doc = BaseDocument::new(DocumentConfig {
            viewport: Some(Viewport::new(800, 600, 1.0, ColorScheme::Light)),
            shell_provider: Some(shell.clone()),
            ..Default::default()
        });
        let root_id = doc.root_node().id;
        let mut mutator = doc.mutate();
        let html = mutator.create_element(qual_name!("html"), vec![]);
        let body = mutator.create_element(qual_name!("body"), vec![]);
        let file_input = mutator.create_element(
            qual_name!("input"),
            vec![
                attr(qual_name!("type"), "file"),
                attr(qual_name!("multiple"), ""),
            ],
        );
        mutator.append_children(body, &[file_input]);
        mutator.append_children(html, &[body]);
        mutator.append_children(root_id, &[html]);
        drop(mutator);
        doc.resolve_frame(Timestamp::ZERO);

        let read_label = |doc: &BaseDocument| -> String {
            let label_id = doc.nodes[file_input].children[1];
            let text_id = doc.nodes[label_id].children[0];
            doc.nodes[text_id].text_data().unwrap().content.clone()
        };

        *shell.0.lock().unwrap() = vec![PathBuf::from("report.txt")];
        click_file_input(&mut doc, file_input);
        assert_eq!(read_label(&doc), "report.txt");
        assert_eq!(
            doc.nodes[file_input].attr(local_name!("value")),
            Some("report.txt")
        );
        assert!(matches!(
            doc.nodes[file_input].element_data().unwrap().special_data,
            SpecialElementData::FileInput(_)
        ));

        *shell.0.lock().unwrap() = vec![PathBuf::from("a.txt"), PathBuf::from("b.txt")];
        click_file_input(&mut doc, file_input);
        assert_eq!(read_label(&doc), "2 Files Selected");
        assert!(matches!(
            doc.nodes[file_input].element_data().unwrap().special_data,
            SpecialElementData::FileInput(_)
        ));

        *shell.0.lock().unwrap() = vec![];
        click_file_input(&mut doc, file_input);
        assert_eq!(read_label(&doc), crate::form::EMPTY_FILE_INPUT_LABEL);
        assert!(matches!(
            doc.nodes[file_input].element_data().unwrap().special_data,
            SpecialElementData::None
        ));
    }
}
