mod driver;
mod ime;
mod keyboard;
mod pointer;
mod queue;
mod wheel;

use crate::util::Point;
use blitz_traits::events::{BlitzDragOperation, DomEvent, DomEventData, PointerCoords, UiEvent};
pub use driver::{EventDriver, EventHandler, NoopEventHandler};
pub(crate) use ime::handle_ime_event;
use keyboard::{KeyboardOrTextInputEvent, handle_key_or_input_event, handle_key_up};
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
    coords.page_x -= offset.x - viewport_scroll.x as f32;
    coords.page_y -= offset.y - viewport_scroll.y as f32;
    coords.client_x -= offset.x;
    coords.client_y -= offset.y;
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
) -> WidgetEventMapping {
    match data.clone() {
        DomEventData::PointerMove(mut event) => {
            if map_widget_coords(doc, target_node_id, &mut event.coords) {
                WidgetEventMapping::Forward(UiEvent::PointerMove(event))
            } else {
                WidgetEventMapping::Suppressed
            }
        }
        DomEventData::PointerDown(mut event) => {
            if map_widget_coords(doc, target_node_id, &mut event.coords) {
                WidgetEventMapping::Forward(UiEvent::PointerDown(event))
            } else {
                WidgetEventMapping::Suppressed
            }
        }
        DomEventData::PointerUp(mut event) => {
            if map_widget_coords(doc, target_node_id, &mut event.coords) {
                WidgetEventMapping::Forward(UiEvent::PointerUp(event))
            } else {
                WidgetEventMapping::Suppressed
            }
        }
        DomEventData::PointerCancel(mut event) => {
            if map_widget_coords(doc, target_node_id, &mut event.coords) {
                WidgetEventMapping::Forward(UiEvent::PointerCancel(event))
            } else {
                WidgetEventMapping::Suppressed
            }
        }
        DomEventData::PointerLeave(mut event) => {
            if map_widget_coords(doc, target_node_id, &mut event.coords) {
                WidgetEventMapping::Forward(UiEvent::PointerLeave(event))
            } else {
                WidgetEventMapping::Suppressed
            }
        }
        DomEventData::Wheel(mut event) => {
            if map_widget_coords(doc, target_node_id, &mut event.coords) {
                WidgetEventMapping::Forward(UiEvent::Wheel(event))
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
                WidgetEventMapping::Forward(UiEvent::DragOver(event))
            } else {
                WidgetEventMapping::Suppressed
            }
        }
        DomEventData::DragLeave(mut event) => {
            if map_widget_coords(doc, target_node_id, &mut event.coords) {
                WidgetEventMapping::Forward(UiEvent::DragLeave(event))
            } else {
                WidgetEventMapping::Suppressed
            }
        }
        DomEventData::Drop(mut event) => {
            if map_widget_coords(doc, target_node_id, &mut event.coords) {
                WidgetEventMapping::Forward(UiEvent::Drop(event))
            } else {
                WidgetEventMapping::Suppressed
            }
        }
        DomEventData::KeyDown(data) => WidgetEventMapping::Forward(UiEvent::KeyDown(data)),
        DomEventData::KeyUp(data) => WidgetEventMapping::Forward(UiEvent::KeyUp(data)),
        DomEventData::Ime(data) => WidgetEventMapping::Forward(UiEvent::Ime(data)),
        DomEventData::AppleStandardKeybinding(data) => {
            WidgetEventMapping::Forward(UiEvent::AppleStandardKeybinding(data))
        }
        _ => WidgetEventMapping::NotForwarded,
    }
}

fn map_dom_event_to_ui_event(
    event: &mut DomEvent,
    node_offset: Point<f32>,
    viewport_scroll: Point<f64>,
) -> Option<UiEvent> {
    // TODO: eliminate clone
    match event.data.clone() {
        DomEventData::PointerMove(mut event) => {
            adjust_coords_for_subdocument(&mut event.coords, node_offset, viewport_scroll);
            Some(UiEvent::PointerMove(event))
        }
        DomEventData::PointerDown(mut event) => {
            adjust_coords_for_subdocument(&mut event.coords, node_offset, viewport_scroll);
            Some(UiEvent::PointerDown(event))
        }
        DomEventData::PointerUp(mut event) => {
            adjust_coords_for_subdocument(&mut event.coords, node_offset, viewport_scroll);
            Some(UiEvent::PointerUp(event))
        }
        DomEventData::PointerCancel(mut event) => {
            adjust_coords_for_subdocument(&mut event.coords, node_offset, viewport_scroll);
            Some(UiEvent::PointerCancel(event))
        }

        // The sub-document receives no further move events once the pointer
        // has left it, so the leave must be forwarded for it to end its hover
        DomEventData::PointerLeave(mut event) => {
            adjust_coords_for_subdocument(&mut event.coords, node_offset, viewport_scroll);
            Some(UiEvent::PointerLeave(event))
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

        DomEventData::KeyDown(data) => Some(UiEvent::KeyDown(data)),
        DomEventData::KeyUp(data) => Some(UiEvent::KeyUp(data)),
        DomEventData::Ime(data) => Some(UiEvent::Ime(data)),
        DomEventData::AppleStandardKeybinding(data) => Some(UiEvent::AppleStandardKeybinding(data)),

        DomEventData::KeyPress(_) => None,
        DomEventData::Click(_) => None,
        DomEventData::ContextMenu(_) => None,
        DomEventData::DoubleClick(_) => None,
        DomEventData::Input(_) => None,
        DomEventData::Change(_) => None,
        DomEventData::Wheel(data) => Some(UiEvent::Wheel(data)),
        DomEventData::Scroll(_) => None,
        DomEventData::ScrollEnd(_) => None,
        DomEventData::Resize(_) => None,
        DomEventData::Focus(_) => None,
        DomEventData::Blur(_) => None,
        DomEventData::FocusIn(_) => None,
        DomEventData::FocusOut(_) => None,

        // `dragenter` will be recreated by the sub-document's event driver from
        // `DragOver` events
        DomEventData::DragEnter(_) => None,
        DomEventData::DragOver(mut event) => {
            adjust_coords_for_subdocument(&mut event.coords, node_offset, viewport_scroll);
            Some(UiEvent::DragOver(event))
        }
        // The sub-document receives no further drag events once the drag has left it,
        // so the leave must be forwarded for it to end the drag
        DomEventData::DragLeave(mut event) => {
            adjust_coords_for_subdocument(&mut event.coords, node_offset, viewport_scroll);
            Some(UiEvent::DragLeave(event))
        }
        DomEventData::Drop(mut event) => {
            adjust_coords_for_subdocument(&mut event.coords, node_offset, viewport_scroll);
            Some(UiEvent::Drop(event))
        }
    }
}

fn handle_select_list_thumb_drag_event(
    doc: &mut BaseDocument,
    target: blitz_traits::node_id::NodeId,
    data: &DomEventData,
) -> bool {
    if !matches!(doc.drag_mode, DragMode::SelectListThumbDrag(_)) {
        return false;
    }
    match data {
        DomEventData::PointerMove(event) => {
            if handle_pointermove(doc, target, event) {
                doc.shell_provider.request_redraw();
            }
            true
        }
        DomEventData::PointerUp(event) => {
            handle_pointerup(doc, target, event, false);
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
                doc.wheel_gesture.track(data);
            }
            // The pointer has pressed or lifted whether or not the page wanted the default
            // action.
            DomEventData::PointerDown(data) => {
                record_pointerdown(doc, data.page_x(), data.page_y());
            }
            DomEventData::PointerUp(data) => {
                handle_pointerup(doc, event.target, data, true);
            }
            DomEventData::PointerCancel(_)
                if matches!(doc.drag_mode, DragMode::SelectListThumbDrag(_)) =>
            {
                doc.drag_mode = DragMode::None;
                doc.shell_provider.request_redraw();
            }
            // Cancelling `dragover` accepts the drop, with the `dropEffect` the event
            // was left with if that is an operation the source allows
            DomEventData::DragOver(data) => {
                let mut data_transfer = data.data_transfer_mut();
                let drop_effect = data_transfer.allowed_drop_effect();
                data_transfer.set_drop_effect(drop_effect);
            }
            _ => {}
        }
        return;
    }

    let target_node_id = event.target;
    if handle_select_list_thumb_drag_event(doc, target_node_id, &event.data) {
        return;
    }
    let node = &mut doc.nodes[target_node_id];
    let pos = node.absolute_position(0.0, 0.0);

    // Whether this event can move the caret/selection (or change the text) of a text input,
    // in which case we need to update the input's scroll offset afterwards.
    let may_move_text_input_caret = match &event.data {
        DomEventData::KeyDown(_)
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
            doc.set_focus_to(target_node_id);
        }

        return;
    }

    // Handle event forwarding for custom widget
    #[cfg(feature = "custom-widget")]
    if doc.nodes[target_node_id]
        .element_data()
        .and_then(|el| el.custom_widget_data())
        .is_some()
    {
        let mapped = map_dom_event_to_widget_ui_event(doc, target_node_id, &event.data);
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
        if let Some(UiEvent::DragOver(event)) = &ui_event {
            event
                .data_transfer_mut()
                .set_drop_effect(BlitzDragOperation::None);
        }

        if let Some(ui_event) = &ui_event
            && let Some(widget_data) = doc.nodes[target_node_id]
                .element_data_mut()
                .and_then(|el| el.custom_widget_data_mut())
        {
            widget_data.widget.handle_event(ui_event);
        }

        if let Some(UiEvent::DragOver(event)) = &ui_event {
            let mut data_transfer = event.data_transfer_mut();
            let drop_effect = data_transfer.allowed_drop_effect();
            data_transfer.set_drop_effect(drop_effect);
        }

        if set_focus {
            doc.set_focus_to(target_node_id);
        }

        pointer::widget_click_synthesis(doc, target_node_id, &event.data);
        pointer::widget_tab_pass_through(doc, target_node_id, &event.data);

        return;
    }

    match &event.data {
        DomEventData::PointerMove(event) => {
            let changed = handle_pointermove(doc, target_node_id, event);
            if changed {
                doc.shell_provider.request_redraw();
            }
        }
        DomEventData::MouseMove(_) => {
            // Do nothing (handled in PointerMove)
        }
        DomEventData::PointerDown(event) => {
            record_pointerdown(doc, event.page_x(), event.page_y());
            handle_pointerdown(doc, target_node_id, event);
        }
        DomEventData::MouseDown(_) => {
            // Do nothing (handled in PointerDown)
        }
        DomEventData::PointerUp(event) => {
            handle_pointerup(doc, target_node_id, event, false);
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
            handle_click(doc, target_node_id, event);
        }
        DomEventData::KeyDown(event) => {
            handle_key_or_input_event(
                doc,
                target_node_id,
                KeyboardOrTextInputEvent::KeyPress(event.clone()),
            );
        }
        DomEventData::KeyPress(_) => {
            // Do nothing (no default action)
        }
        DomEventData::KeyUp(event) => {
            handle_key_up(doc, target_node_id, event);
        }
        DomEventData::AppleStandardKeybinding(event) => {
            handle_key_or_input_event(
                doc,
                target_node_id,
                KeyboardOrTextInputEvent::AppleStandardKeyBinding(event.clone()),
            );
        }
        DomEventData::Ime(event) => {
            handle_ime_event(doc, event.clone());
        }
        DomEventData::Input(_) => {
            // Do nothing (no default action)
        }
        DomEventData::Change(_) => {
            // Do nothing (no default action)
        }
        DomEventData::ContextMenu(_) => {
            // TODO: Open context menu
        }
        DomEventData::DoubleClick(_) => {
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
        DomEventData::Resize(_) => {
            // Do nothing (no default action)
        }
        DomEventData::Wheel(event) => {
            handle_wheel(doc, target_node_id, event.clone());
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
