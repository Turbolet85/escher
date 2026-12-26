mod driver;
mod ime;
mod keyboard;
mod pointer;
mod queue;
mod wheel;

use crate::util::Point;
use blitz_traits::events::{
    BlitzDragOperation, DomEvent, DomEventData, PointerCoords, UiEvent, UiEventData,
};
#[cfg(feature = "custom-widget")]
use blitz_traits::events::{MouseEventButton, MouseEventButtons};
pub use driver::{EventDriver, EventHandler, NoopEventHandler};
pub(crate) use ime::ImeComposition;
use keyboard::{
    KeyboardOrTextInputEvent, handle_before_input_event, handle_key_or_input_event, handle_key_up,
};
pub(crate) use pointer::DragMode;
use pointer::{
    handle_click, handle_pointerdown, handle_pointermove, handle_pointerup, record_pointerdown,
};
pub(crate) use queue::EventQueue;
pub(crate) use wheel::WheelGesture;

use wheel::handle_wheel;

use crate::BaseDocument;

fn adjust_coords_for_subdocument(
    coords: &mut PointerCoords,
    offset: Point<f32>,
    viewport_scroll: Point<f64>,
) {
    coords.client_x = coords.page_x - offset.x;
    coords.client_y = coords.page_y - offset.y;
    coords.page_x = coords.client_x + viewport_scroll.x as f32;
    coords.page_y = coords.client_y + viewport_scroll.y as f32;
}

/// Mapping outcome for an event dispatched to a custom widget.
#[cfg(feature = "custom-widget")]
enum WidgetEventMapping {
    Forward(UiEvent),
    NotForwarded,
    /// A coordinate-bearing event whose target sits under a non-invertible transform
    /// (e.g. `scale(0)`): suppress widget forwarding, focus, and click synthesis.
    Suppressed,
}

/// Maps page-space `coords` into `target_node_id`'s content-box paint frame by
/// inverse-transforming along the containing-block chain and subtracting border + padding.
/// Returns `false` if the transform chain is non-invertible or non-finite.
#[cfg(feature = "custom-widget")]
fn map_widget_coords(
    doc: &BaseDocument,
    target_node_id: blitz_traits::node_id::NodeId,
    coords: &mut PointerCoords,
) -> bool {
    let Some(local_border) = doc.map_page_point_to_local(
        target_node_id,
        Point {
            x: coords.page_x,
            y: coords.page_y,
        },
    ) else {
        return false;
    };
    let layout = doc.nodes[target_node_id].final_layout();
    let local_x = local_border.x - (layout.border.left + layout.padding.left);
    let local_y = local_border.y - (layout.border.top + layout.padding.top);
    coords.page_x = local_x;
    coords.page_y = local_y;
    coords.client_x = local_x;
    coords.client_y = local_y;
    true
}

#[cfg(feature = "custom-widget")]
fn map_dom_event_to_widget_ui_event(
    doc: &BaseDocument,
    target_node_id: blitz_traits::node_id::NodeId,
    data: &DomEventData,
    timestamp: blitz_traits::time::Timestamp,
) -> WidgetEventMapping {
    match data.clone() {
        DomEventData::PointerMove(mut event) => {
            if map_widget_coords(doc, target_node_id, &mut event.coords) {
                WidgetEventMapping::Forward(UiEvent::new(
                    UiEventData::PointerMove(event),
                    timestamp,
                ))
            } else {
                WidgetEventMapping::Suppressed
            }
        }
        DomEventData::PointerDown(mut event) => {
            if map_widget_coords(doc, target_node_id, &mut event.coords) {
                WidgetEventMapping::Forward(UiEvent::new(
                    UiEventData::PointerDown(event),
                    timestamp,
                ))
            } else {
                WidgetEventMapping::Suppressed
            }
        }
        DomEventData::PointerUp(mut event) => {
            if map_widget_coords(doc, target_node_id, &mut event.coords) {
                WidgetEventMapping::Forward(UiEvent::new(UiEventData::PointerUp(event), timestamp))
            } else {
                WidgetEventMapping::Suppressed
            }
        }
        DomEventData::PointerCancel(mut event) => {
            if map_widget_coords(doc, target_node_id, &mut event.coords) {
                WidgetEventMapping::Forward(UiEvent::new(
                    UiEventData::PointerCancel(event),
                    timestamp,
                ))
            } else {
                WidgetEventMapping::Suppressed
            }
        }
        DomEventData::PointerLeave(mut event) => {
            if map_widget_coords(doc, target_node_id, &mut event.coords) {
                WidgetEventMapping::Forward(UiEvent::new(
                    UiEventData::PointerLeave(event),
                    timestamp,
                ))
            } else {
                WidgetEventMapping::Suppressed
            }
        }
        DomEventData::Wheel(mut event) => {
            if map_widget_coords(doc, target_node_id, &mut event.coords) {
                WidgetEventMapping::Forward(UiEvent::new(UiEventData::Wheel(event), timestamp))
            } else {
                WidgetEventMapping::Suppressed
            }
        }
        DomEventData::DragEnter(mut event) => {
            if map_widget_coords(doc, target_node_id, &mut event.coords) {
                WidgetEventMapping::NotForwarded
            } else {
                WidgetEventMapping::Suppressed
            }
        }
        DomEventData::DragOver(mut event) => {
            if map_widget_coords(doc, target_node_id, &mut event.coords) {
                WidgetEventMapping::Forward(UiEvent::new(UiEventData::DragOver(event), timestamp))
            } else {
                WidgetEventMapping::Suppressed
            }
        }
        DomEventData::DragLeave(mut event) => {
            if map_widget_coords(doc, target_node_id, &mut event.coords) {
                WidgetEventMapping::Forward(UiEvent::new(UiEventData::DragLeave(event), timestamp))
            } else {
                WidgetEventMapping::Suppressed
            }
        }
        DomEventData::Drop(mut event) => {
            if map_widget_coords(doc, target_node_id, &mut event.coords) {
                WidgetEventMapping::Forward(UiEvent::new(UiEventData::Drop(event), timestamp))
            } else {
                WidgetEventMapping::Suppressed
            }
        }
        DomEventData::KeyDown(data) => {
            WidgetEventMapping::Forward(UiEvent::new(UiEventData::KeyDown(data), timestamp))
        }
        DomEventData::KeyUp(data) => {
            WidgetEventMapping::Forward(UiEvent::new(UiEventData::KeyUp(data), timestamp))
        }
        DomEventData::Ime(data) => {
            WidgetEventMapping::Forward(UiEvent::new(UiEventData::Ime(data), timestamp))
        }
        DomEventData::AppleStandardKeybinding(data) => WidgetEventMapping::Forward(UiEvent::new(
            UiEventData::AppleStandardKeybinding(data),
            timestamp,
        )),
        _ => WidgetEventMapping::NotForwarded,
    }
}

fn map_dom_event_to_ui_event(
    event: &mut DomEvent,
    node_offset: Point<f32>,
    viewport_scroll: Point<f64>,
) -> Option<UiEvent> {
    // TODO: eliminate clone
    let data = match event.data.clone() {
        DomEventData::PointerMove(mut event) => {
            adjust_coords_for_subdocument(&mut event.coords, node_offset, viewport_scroll);
            Some(UiEventData::PointerMove(event))
        }
        DomEventData::PointerDown(mut event) => {
            adjust_coords_for_subdocument(&mut event.coords, node_offset, viewport_scroll);
            Some(UiEventData::PointerDown(event))
        }
        DomEventData::PointerUp(mut event) => {
            adjust_coords_for_subdocument(&mut event.coords, node_offset, viewport_scroll);
            Some(UiEventData::PointerUp(event))
        }
        DomEventData::PointerCancel(mut event) => {
            adjust_coords_for_subdocument(&mut event.coords, node_offset, viewport_scroll);
            Some(UiEventData::PointerCancel(event))
        }

        // The sub-document receives no further move events once the pointer
        // has left it, so the leave must be forwarded for it to end its hover
        DomEventData::PointerLeave(mut event) => {
            adjust_coords_for_subdocument(&mut event.coords, node_offset, viewport_scroll);
            Some(UiEventData::PointerLeave(event))
        }

        // Enter/over/out events will be recreated by sub-document's event driver
        // based move events
        DomEventData::PointerEnter(_) => None,
        DomEventData::GotPointerCapture(_) => None,
        DomEventData::LostPointerCapture(_) => None,
        DomEventData::PointerOver(_) => None,
        DomEventData::PointerOut(_) => None,

        // Mouse events will be recreated by sub-document's event driver
        // based pointer events
        DomEventData::MouseMove(_) => None,
        DomEventData::MouseDown(_) => None,
        DomEventData::MouseUp(_) => None,
        DomEventData::MouseEnter(_) => None,
        DomEventData::MouseLeave(_) => None,
        DomEventData::MouseOver(_) => None,
        DomEventData::MouseOut(_) => None,

        // Touch events will be recreated by sub-document's event driver
        // based pointer events
        DomEventData::TouchStart(_) => None,
        DomEventData::TouchMove(_) => None,
        DomEventData::TouchEnd(_) => None,
        DomEventData::TouchCancel(_) => None,

        DomEventData::KeyDown(data) => Some(UiEventData::KeyDown(data)),
        DomEventData::KeyUp(data) => Some(UiEventData::KeyUp(data)),
        DomEventData::Ime(data) => Some(UiEventData::Ime(data)),
        DomEventData::AppleStandardKeybinding(data) => {
            Some(UiEventData::AppleStandardKeybinding(data))
        }

        DomEventData::KeyPress(_) => None,
        DomEventData::Click(_) => None,
        DomEventData::AuxClick(_) => None,
        DomEventData::ContextMenu(_) => None,
        DomEventData::DoubleClick(_) => None,
        DomEventData::BeforeInput(_) => None,
        DomEventData::Copy(_) | DomEventData::Cut(_) | DomEventData::Paste(_) => None,
        DomEventData::Input(_)
        | DomEventData::Change(_)
        | DomEventData::Select(_)
        | DomEventData::SelectionChange
        | DomEventData::SelectStart => None,
        DomEventData::CompositionStart(_)
        | DomEventData::CompositionUpdate(_)
        | DomEventData::CompositionEnd(_) => None,
        DomEventData::Wheel(data) => Some(UiEventData::Wheel(data)),
        DomEventData::Scroll(_) => None,
        DomEventData::ScrollEnd(_) => None,
        DomEventData::AnimationStart(_) => None,
        DomEventData::AnimationIteration(_) => None,
        DomEventData::AnimationEnd(_) => None,
        DomEventData::AnimationCancel(_) => None,
        DomEventData::TransitionRun(_) => None,
        DomEventData::TransitionStart(_) => None,
        DomEventData::TransitionEnd(_) => None,
        DomEventData::TransitionCancel(_) => None,
        DomEventData::Resize(_)
        | DomEventData::WindowResize(_)
        | DomEventData::WindowFocus
        | DomEventData::WindowBlur => None,
        DomEventData::Focus(_) => None,
        DomEventData::Blur(_) => None,
        DomEventData::FocusIn(_) => None,
        DomEventData::FocusOut(_) => None,
        DomEventData::Submit(_) | DomEventData::Reset(_) => None,
        DomEventData::Load | DomEventData::Error => None,

        // `dragenter` will be recreated by the sub-document's event driver from
        // `DragOver` events
        DomEventData::DragEnter(_) => None,
        DomEventData::DragOver(mut event) => {
            adjust_coords_for_subdocument(&mut event.coords, node_offset, viewport_scroll);
            Some(UiEventData::DragOver(event))
        }
        // The sub-document receives no further drag events once the drag has left it,
        // so the leave must be forwarded for it to end the drag
        DomEventData::DragLeave(mut event) => {
            adjust_coords_for_subdocument(&mut event.coords, node_offset, viewport_scroll);
            Some(UiEventData::DragLeave(event))
        }
        DomEventData::Drop(mut event) => {
            adjust_coords_for_subdocument(&mut event.coords, node_offset, viewport_scroll);
            Some(UiEventData::Drop(event))
        }
    }?;
    Some(UiEvent::new(data, event.timestamp))
}

fn handle_select_list_thumb_drag_event(
    doc: &mut BaseDocument,
    target: blitz_traits::node_id::NodeId,
    data: &DomEventData,
    timestamp: blitz_traits::time::Timestamp,
) -> bool {
    if !matches!(doc.drag_mode, DragMode::SelectListThumbDrag(_)) {
        return false;
    }
    match data {
        DomEventData::PointerMove(event) => {
            if handle_pointermove(doc, target, event, timestamp) {
                doc.shell_provider.request_redraw();
            }
            true
        }
        DomEventData::PointerUp(event) => {
            handle_pointerup(doc, target, event, false, timestamp);
            true
        }
        DomEventData::PointerCancel(_) => {
            doc.drag_mode = DragMode::None;
            doc.shell_provider.request_redraw();
            true
        }
        _ => false,
    }
}

/// Whether an open `<select>` popup or an overlay scrollbar (active drag or visible thumb)
/// claims `data` before custom-widget forwarding so the widget neither hears nor redraws for it.
#[cfg(feature = "custom-widget")]
fn is_intercepted_before_custom_widget(doc: &BaseDocument, data: &DomEventData) -> bool {
    let visible_scrollbar_at = |x: f32, y: f32| {
        doc.hit_with_scrollbar(x, y)
            .1
            .is_some_and(|scrollbar| doc.scrollbar_opacity(scrollbar.node_id) > 0.0)
    };
    match data {
        DomEventData::PointerDown(event) => {
            let (x, y) = (event.client_x(), event.client_y());
            doc.select_list_hit(x, y).is_some()
                || (event.button == MouseEventButton::Main
                    && (doc.select_list_thumb_hit(x, y).is_some() || visible_scrollbar_at(x, y)))
        }
        DomEventData::PointerMove(event) => {
            let (x, y) = (event.client_x(), event.client_y());
            matches!(
                doc.drag_mode,
                DragMode::ScrollbarDrag(_) | DragMode::SelectListThumbDrag(_)
            ) || doc.select_list_hit(x, y).is_some()
                || (event.buttons == MouseEventButtons::None
                    && doc.pointer_capture_target(event.id).is_none()
                    && visible_scrollbar_at(x, y))
        }
        DomEventData::PointerUp(event) => {
            matches!(
                doc.drag_mode,
                DragMode::ScrollbarDrag(_) | DragMode::SelectListThumbDrag(_)
            ) || doc
                .select_list_hit(event.client_x(), event.client_y())
                .is_some()
        }
        DomEventData::PointerCancel(_) | DomEventData::PointerLeave(_) => matches!(
            doc.drag_mode,
            DragMode::ScrollbarDrag(_) | DragMode::SelectListThumbDrag(_)
        ),
        DomEventData::Wheel(event) => doc
            .select_list_hit(event.client_x(), event.client_y())
            .is_some(),
        _ => false,
    }
}

pub(crate) fn handle_dom_event(
    doc: &mut BaseDocument,
    event: &mut DomEvent,
    default_prevented: bool,
) {
    // `dragleave` can't be cancelled
    let default_prevented = default_prevented && !matches!(event.data, DomEventData::DragLeave(_));

    if default_prevented {
        // What the document still has to do with an event whose default action was
        // prevented: follow the input, without applying its effects.
        match &event.data {
            // A scroll gesture has to see each of its events to know where it starts and ends.
            DomEventData::Wheel(data) => {
                doc.wheel_gesture.track(data, event.timestamp);
            }
            // The pointer has pressed or lifted whether or not the page wanted the default
            // action.
            DomEventData::PointerDown(data) => {
                record_pointerdown(doc, data, event.timestamp);
            }
            DomEventData::PointerUp(data) => {
                handle_pointerup(doc, event.target, data, true, event.timestamp);
            }
            DomEventData::PointerCancel(_)
                if matches!(doc.drag_mode, DragMode::SelectListThumbDrag(_)) =>
            {
                doc.drag_mode = DragMode::None;
                doc.shell_provider.request_redraw();
            }
            DomEventData::SelectStart
                if event.is_trusted()
                    && matches!(doc.drag_mode, DragMode::PendingSelection { .. })
                    && doc.mousedown_node_id == Some(event.target) =>
            {
                doc.drag_mode = DragMode::SelectionCancelled;
            }
            // Cancelling `dragover` accepts the drop, with the `dropEffect` the event
            // was left with if that is an operation the source allows
            DomEventData::DragOver(data) => {
                let mut data_transfer = data.data_transfer_mut();
                let drop_effect = data_transfer.allowed_drop_effect();
                data_transfer.set_drop_effect(drop_effect);
            }
            DomEventData::Copy(_) | DomEventData::Cut(_) => {
                doc.handle_clipboard_event(event, true);
            }
            DomEventData::BeforeInput(data) if event.is_trusted() => {
                handle_before_input_event(doc, event.target, data, event.timestamp, true);
            }
            _ => {}
        }
        return;
    }

    let target_node_id = event.target;
    if handle_select_list_thumb_drag_event(doc, target_node_id, &event.data, event.timestamp) {
        return;
    }
    let node = &mut doc.nodes[target_node_id];
    let pos = node.absolute_position(0.0, 0.0);

    // Whether this event can move the caret/selection (or change the text) of a text input,
    // in which case we need to update the input's scroll offset afterwards.
    let may_move_text_input_caret = match &event.data {
        DomEventData::KeyDown(_)
        | DomEventData::KeyPress(_)
        | DomEventData::BeforeInput(_)
        | DomEventData::AppleStandardKeybinding(_)
        | DomEventData::Ime(_)
        | DomEventData::Click(_) => true,
        DomEventData::PointerDown(event) | DomEventData::PointerMove(event) => {
            !event.buttons.is_empty()
        }
        _ => false,
    };

    // Handle event forwarding for sub-document
    if let Some(sub_doc) = node.subdoc_mut() {
        let viewport_scroll = sub_doc.inner().viewport_scroll();

        let set_focus = matches!(
            &event.data,
            DomEventData::PointerDown(_) | DomEventData::PointerUp(_)
        );
        let ui_event = map_dom_event_to_ui_event(event, pos, viewport_scroll);

        if let Some(ui_event) = ui_event {
            sub_doc.handle_ui_event(ui_event);
        }

        if set_focus {
            doc.set_focus_to_at(target_node_id, event.timestamp);
        }

        return;
    }

    // Handle event forwarding for custom widget
    #[cfg(feature = "custom-widget")]
    if !is_intercepted_before_custom_widget(doc, &event.data)
        && doc.nodes[target_node_id]
            .element_data()
            .and_then(|el| el.custom_widget_data())
            .is_some()
    {
        let mapped =
            map_dom_event_to_widget_ui_event(doc, target_node_id, &event.data, event.timestamp);
        if matches!(mapped, WidgetEventMapping::Suppressed) {
            return;
        }
        let ui_event = match mapped {
            WidgetEventMapping::Forward(ui_event) => Some(ui_event),
            WidgetEventMapping::NotForwarded | WidgetEventMapping::Suppressed => None,
        };
        let set_focus = matches!(
            &event.data,
            DomEventData::PointerDown(_) | DomEventData::PointerUp(_)
        );

        // A widget accepts a drop by setting the `dropEffect` of a `DragOver` event
        if let Some(UiEventData::DragOver(event)) = ui_event.as_ref().map(|event| &event.data) {
            event
                .data_transfer_mut()
                .set_drop_effect(BlitzDragOperation::None);
        }

        let mut forwarded = false;
        if let Some(ui_event) = &ui_event
            && let Some(widget_data) = doc.nodes[target_node_id]
                .element_data_mut()
                .and_then(|el| el.custom_widget_data_mut())
        {
            widget_data.widget.handle_event(ui_event);
            forwarded = true;
        }
        if forwarded {
            doc.shell_provider.request_redraw();
        }

        if let Some(UiEventData::DragOver(event)) = ui_event.as_ref().map(|event| &event.data) {
            let mut data_transfer = event.data_transfer_mut();
            let drop_effect = data_transfer.allowed_drop_effect();
            data_transfer.set_drop_effect(drop_effect);
        }

        if set_focus {
            doc.set_focus_to_at(target_node_id, event.timestamp);
        }

        pointer::widget_click_synthesis(doc, target_node_id, &event.data, event.timestamp);
        pointer::widget_tab_pass_through(doc, target_node_id, &event.data, event.timestamp);

        return;
    }

    let timestamp = event.timestamp;
    match &event.data {
        DomEventData::PointerMove(event) => {
            let changed = handle_pointermove(doc, target_node_id, event, timestamp);
            if changed {
                doc.shell_provider.request_redraw();
            }
        }
        DomEventData::MouseMove(_) => {
            // Do nothing (handled in PointerMove)
        }
        DomEventData::PointerDown(event) => {
            record_pointerdown(doc, event, timestamp);
            handle_pointerdown(doc, target_node_id, event, timestamp);
        }
        DomEventData::MouseDown(_) => {
            // Do nothing (handled in PointerDown)
        }
        DomEventData::PointerUp(event) => {
            handle_pointerup(doc, target_node_id, event, false, timestamp);
        }
        DomEventData::MouseUp(_) => {
            // Do nothing (handled in PointerUp)
        }
        DomEventData::PointerCancel(_) => {
            if matches!(doc.drag_mode, DragMode::SelectListThumbDrag(_)) {
                doc.drag_mode = DragMode::None;
                doc.shell_provider.request_redraw();
            }
        }
        DomEventData::Click(event) => {
            handle_click(doc, target_node_id, event, timestamp);
        }
        DomEventData::KeyDown(event) => {
            handle_key_or_input_event(
                doc,
                target_node_id,
                KeyboardOrTextInputEvent::KeyDown(event.clone()),
                timestamp,
            );
        }
        DomEventData::KeyPress(event) => {
            handle_key_or_input_event(
                doc,
                target_node_id,
                KeyboardOrTextInputEvent::KeyPress(event.clone()),
                timestamp,
            );
        }
        DomEventData::KeyUp(event) => {
            handle_key_up(doc, target_node_id, event, timestamp);
        }
        DomEventData::AppleStandardKeybinding(event) => {
            handle_key_or_input_event(
                doc,
                target_node_id,
                KeyboardOrTextInputEvent::AppleStandardKeyBinding(event.clone()),
                timestamp,
            );
        }
        DomEventData::Ime(event) => {
            doc.handle_ime_event(event.clone(), timestamp);
        }
        DomEventData::BeforeInput(before_input) => {
            if event.is_trusted() {
                handle_before_input_event(doc, target_node_id, before_input, timestamp, false);
            }
        }
        DomEventData::Copy(_) | DomEventData::Cut(_) | DomEventData::Paste(_) => {
            doc.handle_clipboard_event(event, false);
        }
        DomEventData::Input(_)
        | DomEventData::Change(_)
        | DomEventData::Select(_)
        | DomEventData::SelectionChange
        | DomEventData::Load
        | DomEventData::Error
        | DomEventData::CompositionStart(_)
        | DomEventData::CompositionUpdate(_)
        | DomEventData::CompositionEnd(_) => {
            // Do nothing (no default action)
        }
        DomEventData::ContextMenu(_) => {
            // TODO: Open context menu
        }
        DomEventData::AuxClick(_) | DomEventData::DoubleClick(_) => {
            // Do nothing (no default action)
        }
        DomEventData::GotPointerCapture(_) | DomEventData::LostPointerCapture(_) => {
            // Do nothing
        }
        DomEventData::PointerEnter(_) => {
            // Do nothing (no default action)
        }
        DomEventData::PointerLeave(_) => {
            // Do nothing (no default action)
        }
        DomEventData::PointerOver(_) => {
            // Do nothing (no default action)
        }
        DomEventData::PointerOut(_) => {
            // Do nothing (no default action)
        }
        DomEventData::MouseEnter(_) => {
            // Do nothing (no default action)
        }
        DomEventData::MouseLeave(_) => {
            // Do nothing (no default action)
        }
        DomEventData::MouseOver(_) => {
            // Do nothing (no default action)
        }
        DomEventData::MouseOut(_) => {
            // Do nothing (no default action)
        }
        DomEventData::TouchStart(_) => {
            // Do nothing (default action handled via PointerDown)
        }
        DomEventData::TouchMove(_) => {
            // Do nothing (default action handled via PointerMove)
        }
        DomEventData::TouchEnd(_) => {
            // Do nothing (default action handled via PointerUp)
        }
        DomEventData::TouchCancel(_) => {
            // Do nothing (default action handled via PointerCancel)
        }
        DomEventData::Scroll(_) | DomEventData::ScrollEnd(_) => {
            // Handled elsewhere
        }
        DomEventData::Resize(_)
        | DomEventData::WindowResize(_)
        | DomEventData::WindowFocus
        | DomEventData::WindowBlur => {
            // Do nothing (no default action)
        }
        DomEventData::AnimationStart(_)
        | DomEventData::AnimationIteration(_)
        | DomEventData::AnimationEnd(_)
        | DomEventData::AnimationCancel(_)
        | DomEventData::TransitionRun(_)
        | DomEventData::TransitionStart(_)
        | DomEventData::TransitionEnd(_)
        | DomEventData::TransitionCancel(_) => {
            // Do nothing (no default action)
        }
        DomEventData::Wheel(event) => {
            handle_wheel(doc, target_node_id, event.clone(), timestamp);
        }
        DomEventData::Focus(_) => {
            // Do nothing (no default action)
        }
        DomEventData::Blur(_) => {
            // Do nothing (no default action)
        }
        DomEventData::FocusIn(_) => {
            // Do nothing (no default action)
        }
        DomEventData::FocusOut(_) => {
            // Do nothing (no default action)
        }
        DomEventData::Submit(data) => {
            doc.submit_form(target_node_id, data.submitter.unwrap_or(target_node_id));
        }
        DomEventData::SelectStart => {
            if event.is_trusted()
                && let DragMode::PendingSelection { x, y } = doc.drag_mode
                && doc.mousedown_node_id == Some(target_node_id)
            {
                doc.drag_mode = DragMode::Selecting;
                doc.extend_text_selection_to_point(x, y);
            }
        }
        DomEventData::Reset(_) => {
            doc.reset_form(target_node_id);
        }
        DomEventData::DragEnter(_) => {
            // Do nothing (no default action)
        }
        DomEventData::DragLeave(_) => {
            // Do nothing (no default action)
        }
        // A `dragover` or `drop` that no handler cancelled rejects the drop
        // TODO: accept text dropped on a text input
        DomEventData::DragOver(event) | DomEventData::Drop(event) => {
            event
                .data_transfer_mut()
                .set_drop_effect(BlitzDragOperation::None);
        }
    }

    // Keep the focused text input scrolled so that its caret stays visible. Keyboard/IME events
    // target the focused input, and pointer events that hit a text input focus it, so the
    // focused node is the input whose caret may have moved.
    if may_move_text_input_caret {
        if let Some(focus_id) = doc.focus_node_id {
            doc.clamp_text_input_scroll(focus_id);
        }
    }
}

#[cfg(all(test, feature = "custom-widget"))]
mod tests {
    use super::*;
    use crate::events::pointer::ScrollbarDragState;
    use crate::node::{ScrollbarRef, Widget};
    use crate::{Attribute, Clock, DocumentConfig, ScrollBehavior, VirtualClock, qual_name};
    use blitz_traits::events::{
        BlitzDataTransfer, BlitzDragEvent, BlitzImeEvent, BlitzKeyEvent, BlitzPointerEvent,
        BlitzPointerId, BlitzWheelDelta, BlitzWheelEvent, EventDispatchSource, KeyState,
        PointerDetails,
    };
    use blitz_traits::node_id::NodeId;
    use blitz_traits::shell::{ColorScheme, ShellProvider, Viewport};
    use blitz_traits::time::Timestamp;
    use keyboard_types::{Code, Key, Location, Modifiers};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;
    use taffy::AbsoluteAxis;

    #[derive(Default)]
    struct CountingShell {
        redraws: AtomicUsize,
    }

    impl ShellProvider for CountingShell {
        fn request_redraw(&self) {
            self.redraws.fetch_add(1, Ordering::Relaxed);
        }
    }

    impl CountingShell {
        fn take_redraws(&self) -> usize {
            self.redraws.swap(0, Ordering::Relaxed)
        }
    }

    type EventLog = Arc<Mutex<Vec<&'static str>>>;

    struct RecordingWidget {
        seen: EventLog,
    }

    impl Widget for RecordingWidget {
        fn handle_event(&mut self, event: &UiEvent) {
            let label = match &event.data {
                UiEventData::PointerMove(_) => "pointermove",
                UiEventData::PointerUp(_) => "pointerup",
                UiEventData::PointerDown(_) => "pointerdown",
                UiEventData::PointerCancel(_) => "pointercancel",
                UiEventData::PointerLeave(_) => "pointerleave",
                UiEventData::Wheel(_) => "wheel",
                UiEventData::KeyUp(_) => "keyup",
                UiEventData::KeyDown(_) => "keydown",
                UiEventData::Ime(_) => "ime",
                UiEventData::AppleStandardKeybinding(_) => "apple_keybinding",
                UiEventData::DragOver(_) => "dragover",
                UiEventData::DragLeave(_) => "dragleave",
                UiEventData::Drop(_) => "drop",
                _ => "other",
            };
            self.seen.lock().unwrap().push(label);
        }
    }

    fn attr(name: markup5ever::QualName, value: &str) -> Attribute {
        Attribute {
            name,
            value: value.to_string(),
        }
    }

    fn pointer_at(
        x: f32,
        y: f32,
        button: MouseEventButton,
        buttons: MouseEventButtons,
    ) -> BlitzPointerEvent {
        BlitzPointerEvent {
            id: BlitzPointerId::MOUSE,
            is_primary: true,
            coords: PointerCoords {
                page_x: x,
                page_y: y,
                screen_x: x,
                screen_y: y,
                client_x: x,
                client_y: y,
            },
            button,
            buttons,
            mods: Modifiers::empty(),
            details: PointerDetails::default(),
            element: blitz_traits::events::Point::default(),
            active_pointers: Arc::default(),
        }
    }

    fn wheel_at(x: f32, y: f32) -> BlitzWheelEvent {
        BlitzWheelEvent {
            delta: BlitzWheelDelta::Pixels(0.0, -24.0),
            phase: Default::default(),
            source: Default::default(),
            coords: PointerCoords {
                page_x: x,
                page_y: y,
                screen_x: x,
                screen_y: y,
                client_x: x,
                client_y: y,
            },
            buttons: MouseEventButtons::None,
            mods: Modifiers::empty(),
            element: blitz_traits::events::Point::default(),
        }
    }

    fn drag_at(x: f32, y: f32) -> BlitzDragEvent {
        BlitzDragEvent::new(
            PointerCoords {
                page_x: x,
                page_y: y,
                screen_x: x,
                screen_y: y,
                client_x: x,
                client_y: y,
            },
            BlitzDataTransfer::default(),
        )
    }

    fn key_event(state: KeyState) -> BlitzKeyEvent {
        BlitzKeyEvent {
            key: Key::Character("a".to_string()),
            code: Code::KeyA,
            modifiers: Modifiers::empty(),
            location: Location::Standard,
            is_auto_repeating: false,
            is_composing: false,
            state,
            text: (state == KeyState::Pressed).then(|| "a".into()),
        }
    }

    struct WidgetFixture {
        doc: BaseDocument,
        widget_node: NodeId,
        shell: Arc<CountingShell>,
        clock: VirtualClock,
        seen: EventLog,
    }

    fn widget_doc(widget_style: &str) -> WidgetFixture {
        let shell = Arc::new(CountingShell::default());
        let clock = VirtualClock::new();
        let seen: EventLog = Arc::new(Mutex::new(Vec::new()));
        let mut doc = BaseDocument::new(DocumentConfig {
            viewport: Some(Viewport::new(800, 600, 1.0, ColorScheme::Light)),
            shell_provider: Some(shell.clone()),
            clock: Some(Arc::new(clock.clone())),
            ..Default::default()
        });
        let root_id = doc.root_node().id;
        let mut mutator = doc.mutate();
        let html = mutator.create_element(
            qual_name!("html"),
            vec![attr(qual_name!("style"), "display: block; margin: 0;")],
        );
        let body = mutator.create_element(
            qual_name!("body"),
            vec![attr(qual_name!("style"), "display: block; margin: 0;")],
        );
        let widget_node = mutator.create_element(
            qual_name!("object"),
            vec![
                attr(qual_name!("tabindex"), "0"),
                attr(qual_name!("style"), widget_style),
            ],
        );
        mutator.set_custom_widget(
            widget_node,
            Box::new(RecordingWidget {
                seen: Arc::clone(&seen),
            }),
        );
        mutator.append_children(body, &[widget_node]);
        mutator.append_children(html, &[body]);
        mutator.append_children(root_id, &[html]);
        drop(mutator);
        doc.resolve_frame(Timestamp::ZERO);
        WidgetFixture {
            doc,
            widget_node,
            shell,
            clock,
            seen,
        }
    }

    fn dispatch(doc: &mut BaseDocument, target: NodeId, data: DomEventData, prevented: bool) {
        let mut event = DomEvent::new(target, data, EventDispatchSource::Input, Timestamp::ZERO);
        handle_dom_event(doc, &mut event, prevented);
    }

    #[test]
    fn custom_widget_forwarded_events_request_redraw() {
        let WidgetFixture {
            mut doc,
            widget_node,
            shell,
            clock,
            seen,
        } = widget_doc("display: block; width: 200px; height: 120px;");

        assert!(doc.set_focus_to(widget_node));
        shell.take_redraws();
        doc.take_changed_nodes();

        let cases: [(&'static str, DomEventData); 13] = [
            (
                "pointerdown",
                DomEventData::PointerDown(pointer_at(
                    40.0,
                    40.0,
                    MouseEventButton::Main,
                    MouseEventButtons::Primary,
                )),
            ),
            (
                "pointermove",
                DomEventData::PointerMove(pointer_at(
                    50.0,
                    45.0,
                    MouseEventButton::Main,
                    MouseEventButtons::Primary,
                )),
            ),
            (
                "pointerup",
                DomEventData::PointerUp(pointer_at(
                    50.0,
                    45.0,
                    MouseEventButton::Main,
                    MouseEventButtons::None,
                )),
            ),
            (
                "pointercancel",
                DomEventData::PointerCancel(pointer_at(
                    50.0,
                    45.0,
                    MouseEventButton::Main,
                    MouseEventButtons::None,
                )),
            ),
            (
                "pointerleave",
                DomEventData::PointerLeave(pointer_at(
                    50.0,
                    45.0,
                    MouseEventButton::Main,
                    MouseEventButtons::None,
                )),
            ),
            ("wheel", DomEventData::Wheel(wheel_at(50.0, 45.0))),
            (
                "keydown",
                DomEventData::KeyDown(key_event(KeyState::Pressed)),
            ),
            ("keyup", DomEventData::KeyUp(key_event(KeyState::Released))),
            (
                "ime",
                DomEventData::Ime(BlitzImeEvent::Commit("x".to_string())),
            ),
            (
                "apple_keybinding",
                DomEventData::AppleStandardKeybinding("moveRight:".into()),
            ),
            ("dragover", DomEventData::DragOver(drag_at(50.0, 45.0))),
            ("dragleave", DomEventData::DragLeave(drag_at(50.0, 45.0))),
            ("drop", DomEventData::Drop(drag_at(50.0, 45.0))),
        ];

        for (expected, data) in cases {
            seen.lock().unwrap().clear();
            shell.take_redraws();
            dispatch(&mut doc, widget_node, data, false);

            assert_eq!(
                seen.lock().unwrap().as_slice(),
                &[expected],
                "expected widget to receive {expected}"
            );
            assert!(
                shell.take_redraws() >= 1,
                "expected redraw request for {expected}"
            );
            assert_eq!(clock.now(), Duration::ZERO, "clock must not advance");
            assert!(!doc.is_animating(), "widget input must not mark animating");
            assert!(
                doc.take_changed_nodes().is_empty(),
                "non-mutating input on focused widget must not dirty changed_nodes ({expected})"
            );
        }
    }

    #[test]
    fn custom_widget_non_forwarded_prevented_and_suppressed_events_skip_redraw() {
        let WidgetFixture {
            mut doc,
            widget_node,
            shell,
            seen,
            ..
        } = widget_doc("display: block; width: 200px; height: 120px;");
        assert!(doc.set_focus_to(widget_node));
        shell.take_redraws();

        // Non-forwarded variants
        for data in [
            DomEventData::Click(pointer_at(
                40.0,
                40.0,
                MouseEventButton::Main,
                MouseEventButtons::None,
            )),
            DomEventData::MouseMove(pointer_at(
                40.0,
                40.0,
                MouseEventButton::Main,
                MouseEventButtons::None,
            )),
            DomEventData::DragEnter(drag_at(40.0, 40.0)),
        ] {
            dispatch(&mut doc, widget_node, data, false);
        }
        assert!(seen.lock().unwrap().is_empty());
        assert_eq!(shell.take_redraws(), 0);

        // default_prevented = true skips widget forwarding and widget redraws
        for data in [
            DomEventData::PointerDown(pointer_at(
                40.0,
                40.0,
                MouseEventButton::Main,
                MouseEventButtons::Primary,
            )),
            DomEventData::PointerMove(pointer_at(
                45.0,
                45.0,
                MouseEventButton::Main,
                MouseEventButtons::Primary,
            )),
            DomEventData::PointerUp(pointer_at(
                45.0,
                45.0,
                MouseEventButton::Main,
                MouseEventButtons::None,
            )),
            DomEventData::Wheel(wheel_at(45.0, 45.0)),
            DomEventData::KeyDown(key_event(KeyState::Pressed)),
        ] {
            dispatch(&mut doc, widget_node, data, true);
        }
        assert!(seen.lock().unwrap().is_empty());
        assert_eq!(shell.take_redraws(), 0);

        // Non-invertible transform (`scale(0)`) suppresses coordinate events and redraws
        let WidgetFixture {
            doc: mut flat_doc,
            widget_node: flat_widget,
            shell: flat_shell,
            seen: flat_seen,
            ..
        } = widget_doc("display: block; width: 200px; height: 120px; transform: scale(0);");
        flat_shell.take_redraws();
        for data in [
            DomEventData::PointerDown(pointer_at(
                10.0,
                10.0,
                MouseEventButton::Main,
                MouseEventButtons::Primary,
            )),
            DomEventData::PointerMove(pointer_at(
                12.0,
                12.0,
                MouseEventButton::Main,
                MouseEventButtons::Primary,
            )),
            DomEventData::PointerUp(pointer_at(
                12.0,
                12.0,
                MouseEventButton::Main,
                MouseEventButtons::None,
            )),
            DomEventData::PointerCancel(pointer_at(
                12.0,
                12.0,
                MouseEventButton::Main,
                MouseEventButtons::None,
            )),
            DomEventData::PointerLeave(pointer_at(
                12.0,
                12.0,
                MouseEventButton::Main,
                MouseEventButtons::None,
            )),
            DomEventData::Wheel(wheel_at(12.0, 12.0)),
            DomEventData::DragOver(drag_at(12.0, 12.0)),
            DomEventData::DragLeave(drag_at(12.0, 12.0)),
            DomEventData::Drop(drag_at(12.0, 12.0)),
        ] {
            dispatch(&mut flat_doc, flat_widget, data, false);
        }
        assert!(flat_seen.lock().unwrap().is_empty());
        assert_eq!(flat_shell.take_redraws(), 0);
    }

    #[test]
    fn custom_widget_intercepted_by_scrollbar_and_select_popup_skips_widget_forwarding() {
        let shell = Arc::new(CountingShell::default());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let mut doc = BaseDocument::new(DocumentConfig {
            viewport: Some(Viewport::new(200, 200, 1.0, ColorScheme::Light)),
            shell_provider: Some(shell.clone()),
            ..Default::default()
        });
        let root_id = doc.root_node().id;
        let mut mutator = doc.mutate();
        let html = mutator.create_element(
            qual_name!("html"),
            vec![attr(qual_name!("style"), "display: block; margin: 0;")],
        );
        let body = mutator.create_element(
            qual_name!("body"),
            vec![attr(qual_name!("style"), "display: block; margin: 0;")],
        );
        let scroller = mutator.create_element(
            qual_name!("div"),
            vec![attr(
                qual_name!("style"),
                "display: block; width: 100px; height: 100px; overflow-y: auto;",
            )],
        );
        let select_el = mutator.create_element(
            qual_name!("select"),
            vec![attr(
                qual_name!("style"),
                "display: block; width: 100px; height: 24px;",
            )],
        );
        let opt1 =
            mutator.create_element(qual_name!("option"), vec![attr(qual_name!("value"), "1")]);
        let opt1_text = mutator.create_text_node("One");
        let opt2 =
            mutator.create_element(qual_name!("option"), vec![attr(qual_name!("value"), "2")]);
        let opt2_text = mutator.create_text_node("Two");
        mutator.append_children(opt1, &[opt1_text]);
        mutator.append_children(opt2, &[opt2_text]);
        mutator.append_children(select_el, &[opt1, opt2]);

        let widget_node = mutator.create_element(
            qual_name!("object"),
            vec![
                attr(qual_name!("tabindex"), "0"),
                attr(
                    qual_name!("style"),
                    "display: block; width: 100px; height: 1000px;",
                ),
            ],
        );
        mutator.set_custom_widget(
            widget_node,
            Box::new(RecordingWidget {
                seen: Arc::clone(&seen),
            }),
        );
        mutator.append_children(scroller, &[widget_node]);
        mutator.append_children(body, &[select_el, scroller]);
        mutator.append_children(html, &[body]);
        mutator.append_children(root_id, &[html]);
        drop(mutator);
        doc.resolve_frame(Timestamp::ZERO);

        // Active DragMode::ScrollbarDrag bypasses custom widget on move/up/cancel
        doc.drag_mode = DragMode::ScrollbarDrag(ScrollbarDragState {
            scrollbar: ScrollbarRef {
                node_id: scroller,
                axis: AbsoluteAxis::Vertical,
            },
            last_pos: 50.0,
        });
        dispatch(
            &mut doc,
            widget_node,
            DomEventData::PointerMove(pointer_at(
                50.0,
                70.0,
                MouseEventButton::Main,
                MouseEventButtons::Primary,
            )),
            false,
        );
        dispatch(
            &mut doc,
            widget_node,
            DomEventData::PointerCancel(pointer_at(
                50.0,
                70.0,
                MouseEventButton::Main,
                MouseEventButtons::None,
            )),
            false,
        );
        dispatch(
            &mut doc,
            widget_node,
            DomEventData::PointerLeave(pointer_at(
                50.0,
                140.0,
                MouseEventButton::Main,
                MouseEventButtons::Primary,
            )),
            false,
        );
        dispatch(
            &mut doc,
            widget_node,
            DomEventData::PointerUp(pointer_at(
                50.0,
                70.0,
                MouseEventButton::Main,
                MouseEventButtons::None,
            )),
            false,
        );
        assert!(seen.lock().unwrap().is_empty());
        assert_eq!(doc.drag_mode, DragMode::None);

        // Open <select> popup overlapping the widget intercepts pointer/wheel events
        assert!(doc.set_focus_to(select_el));
        doc.open_select_list(select_el);
        let popup_bounds = doc
            .select_list_view()
            .expect("open select list has geometry")
            .bounds;
        let popup_x = (popup_bounds.x + popup_bounds.width / 2.0) as f32;
        let popup_y = (popup_bounds.y + popup_bounds.height / 2.0) as f32;
        assert!(doc.select_list_hit(popup_x, popup_y).is_some());
        for data in [
            DomEventData::PointerDown(pointer_at(
                popup_x,
                popup_y,
                MouseEventButton::Main,
                MouseEventButtons::Primary,
            )),
            DomEventData::PointerMove(pointer_at(
                popup_x,
                popup_y,
                MouseEventButton::Main,
                MouseEventButtons::None,
            )),
            DomEventData::PointerUp(pointer_at(
                popup_x,
                popup_y,
                MouseEventButton::Main,
                MouseEventButtons::None,
            )),
            DomEventData::Wheel(wheel_at(popup_x, popup_y)),
        ] {
            dispatch(&mut doc, widget_node, data, false);
        }
        assert!(seen.lock().unwrap().is_empty());
        doc.close_select_list();

        // Scrollbar thumb interception when overlay scrollbars are compiled in
        if cfg!(feature = "scrollbars") {
            doc.scroll_by(scroller, 0.0, 450.0, ScrollBehavior::Instant);
            doc.resolve_frame(Timestamp::ZERO);
            let scroller_rect = doc
                .get_client_bounding_rect(scroller)
                .expect("scroller has client rect");
            let thumb = doc.nodes[scroller]
                .scrollbar_thumb(AbsoluteAxis::Vertical)
                .expect("scrolled container has vertical thumb");
            let thumb_x = (scroller_rect.x + (thumb.x0 + thumb.x1) / 2.0) as f32;
            let thumb_y = (scroller_rect.y + (thumb.y0 + thumb.y1) / 2.0) as f32;
            assert!(
                doc.hit_with_scrollbar(thumb_x, thumb_y)
                    .1
                    .is_some_and(|sb| doc.scrollbar_opacity(sb.node_id) > 0.0),
                "precondition: visible scrollbar thumb at ({thumb_x}, {thumb_y})"
            );

            // PointerDown(Main) on visible thumb enters ScrollbarDrag and skips widget
            dispatch(
                &mut doc,
                widget_node,
                DomEventData::PointerDown(pointer_at(
                    thumb_x,
                    thumb_y,
                    MouseEventButton::Main,
                    MouseEventButtons::Primary,
                )),
                false,
            );
            assert!(matches!(doc.drag_mode, DragMode::ScrollbarDrag(_)));
            assert!(seen.lock().unwrap().is_empty());
            doc.drag_mode = DragMode::None;

            // Uncaptured hover PointerMove over visible thumb skips widget
            dispatch(
                &mut doc,
                widget_node,
                DomEventData::PointerMove(pointer_at(
                    thumb_x,
                    thumb_y,
                    MouseEventButton::Main,
                    MouseEventButtons::None,
                )),
                false,
            );
            assert!(seen.lock().unwrap().is_empty());

            // Active non-scrollbar drag (buttons != None) over visible thumb still forwards
            shell.take_redraws();
            dispatch(
                &mut doc,
                widget_node,
                DomEventData::PointerMove(pointer_at(
                    thumb_x,
                    thumb_y,
                    MouseEventButton::Main,
                    MouseEventButtons::Primary,
                )),
                false,
            );
            assert_eq!(seen.lock().unwrap().as_slice(), &["pointermove"]);
            assert!(shell.take_redraws() >= 1);

            // Faded-out scrollbar (opacity == 0.0) forwards to widget and requests redraw
            seen.lock().unwrap().clear();
            doc.scrollbar_activity.clear();
            doc.hovered_scrollbar = None;
            assert_eq!(doc.scrollbar_opacity(scroller), 0.0);
            shell.take_redraws();
            dispatch(
                &mut doc,
                widget_node,
                DomEventData::PointerDown(pointer_at(
                    thumb_x,
                    thumb_y,
                    MouseEventButton::Main,
                    MouseEventButtons::Primary,
                )),
                false,
            );
            assert_eq!(seen.lock().unwrap().as_slice(), &["pointerdown"]);
            assert!(shell.take_redraws() >= 1);
        }
    }
}
