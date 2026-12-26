//! Pure GPU-less interaction and 2D camera helpers for [`WgpuViewportWidget`](crate::WgpuViewportWidget).
//!
//! Provides composable virtual-node declaration, event handling, attribute observation, redraw
//! signaling, and deterministic finite-guarded 2D camera transforms without requiring a GPU
//! device, display server, or process environment access.

use std::fmt;

use blitz_dom::{BoundingRect, VirtualNodeDeclaration};
use blitz_traits::events::UiEvent;

const DEFAULT_MIN_ZOOM: f64 = 0.25;
const DEFAULT_MAX_ZOOM: f64 = 8.0;
const WHEEL_DELTA_CLAMP: f64 = 1200.0;
const WHEEL_NOTCH_PX: f64 = 120.0;

/// Composable interaction behavior attached to a [`WgpuViewportWidget`](crate::WgpuViewportWidget).
///
/// Each method mirrors the corresponding hook on [`blitz_dom::Widget`] and defaults to an inert
/// implementation so callers override only the callbacks they need.
pub trait ViewportInteraction {
    /// Virtual nodes declared inside the viewport's content box (CSS pixels).
    fn virtual_nodes(&self) -> Vec<VirtualNodeDeclaration> {
        Vec::new()
    }

    /// Handles an input event routed to the viewport element in content-box coordinates.
    fn handle_event(&mut self, event: &UiEvent) {
        let _ = event;
    }

    /// Observes a DOM attribute mutation on the viewport `<object>` element.
    fn attribute_changed(&mut self, name: &str, old_value: Option<&str>, new_value: Option<&str>) {
        let _ = (name, old_value, new_value);
    }

    /// Reports whether the viewport currently needs continuous redraws (e.g. animation).
    fn requires_redraw(&self) -> bool {
        false
    }
}

type VirtualNodesFn = Box<dyn Fn() -> Vec<VirtualNodeDeclaration>>;
type EventFn = Box<dyn FnMut(&UiEvent)>;
type AttributeChangedFn = Box<dyn FnMut(&str, Option<&str>, Option<&str>)>;
type RequiresRedrawFn = Box<dyn Fn() -> bool>;

/// Closure-backed [`ViewportInteraction`] adapter with host-sterile [`fmt::Debug`] formatting.
#[derive(Default)]
pub struct ViewportInteractionCallbacks {
    virtual_nodes: Option<VirtualNodesFn>,
    on_event: Option<EventFn>,
    on_attribute_changed: Option<AttributeChangedFn>,
    requires_redraw: Option<RequiresRedrawFn>,
}

impl ViewportInteractionCallbacks {
    /// Creates an empty callback bundle whose hooks are all inert until configured.
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a closure supplying declared [`VirtualNodeDeclaration`] entries.
    pub fn on_virtual_nodes<F: Fn() -> Vec<VirtualNodeDeclaration> + 'static>(
        mut self,
        f: F,
    ) -> Self {
        self.virtual_nodes = Some(Box::new(f));
        self
    }

    /// Registers a closure handling forwarded [`UiEvent`] inputs.
    pub fn on_event<F: FnMut(&UiEvent) + 'static>(mut self, f: F) -> Self {
        self.on_event = Some(Box::new(f));
        self
    }

    /// Registers a closure observing `<object>` attribute changes.
    pub fn on_attribute_changed<F: FnMut(&str, Option<&str>, Option<&str>) + 'static>(
        mut self,
        f: F,
    ) -> Self {
        self.on_attribute_changed = Some(Box::new(f));
        self
    }

    /// Registers a closure reporting whether the viewport requires continuous redraws.
    pub fn on_requires_redraw<F: Fn() -> bool + 'static>(mut self, f: F) -> Self {
        self.requires_redraw = Some(Box::new(f));
        self
    }
}

impl fmt::Debug for ViewportInteractionCallbacks {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ViewportInteractionCallbacks")
            .field("has_virtual_nodes", &self.virtual_nodes.is_some())
            .field("has_event_handler", &self.on_event.is_some())
            .field(
                "has_attribute_handler",
                &self.on_attribute_changed.is_some(),
            )
            .field("has_redraw_probe", &self.requires_redraw.is_some())
            .finish()
    }
}

impl ViewportInteraction for ViewportInteractionCallbacks {
    fn virtual_nodes(&self) -> Vec<VirtualNodeDeclaration> {
        self.virtual_nodes
            .as_ref()
            .map_or_else(Vec::new, |callback| callback())
    }

    fn handle_event(&mut self, event: &UiEvent) {
        if let Some(callback) = self.on_event.as_mut() {
            callback(event);
        }
    }

    fn attribute_changed(&mut self, name: &str, old_value: Option<&str>, new_value: Option<&str>) {
        if let Some(callback) = self.on_attribute_changed.as_mut() {
            callback(name, old_value, new_value);
        }
    }

    fn requires_redraw(&self) -> bool {
        self.requires_redraw
            .as_ref()
            .is_some_and(|callback| callback())
    }
}

/// Deterministic, finite-guarded 2D camera mapping between world and viewport coordinates.
///
/// A world point `(wx, wy)` projects to viewport coordinates `(wx * zoom + pan_x, wy * zoom + pan_y)`.
/// All mutators ignore non-finite or out-of-domain inputs rather than introducing `NaN` or infinity.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewportCamera2d {
    pan_x: f64,
    pan_y: f64,
    zoom: f64,
    min_zoom: f64,
    max_zoom: f64,
}

impl Default for ViewportCamera2d {
    fn default() -> Self {
        Self::new()
    }
}

impl ViewportCamera2d {
    /// Creates a camera centered at pan `(0.0, 0.0)`, zoom `1.0`, and zoom bounds `[0.25, 8.0]`.
    pub const fn new() -> Self {
        Self {
            pan_x: 0.0,
            pan_y: 0.0,
            zoom: 1.0,
            min_zoom: DEFAULT_MIN_ZOOM,
            max_zoom: DEFAULT_MAX_ZOOM,
        }
    }

    /// Sets finite positive zoom bounds `[min_zoom, max_zoom]` and clamps the active zoom.
    ///
    /// Invalid bounds (non-finite, non-positive, or `min_zoom > max_zoom`) are ignored.
    pub fn with_zoom_bounds(mut self, min_zoom: f64, max_zoom: f64) -> Self {
        if is_valid_zoom_bounds(min_zoom, max_zoom) {
            self.min_zoom = min_zoom;
            self.max_zoom = max_zoom;
            self.zoom = self.zoom.clamp(min_zoom, max_zoom);
        }
        self
    }

    /// Returns the current viewport pan offset `(pan_x, pan_y)` in CSS pixels.
    pub const fn pan(&self) -> (f64, f64) {
        (self.pan_x, self.pan_y)
    }

    /// Returns the current positive zoom factor.
    pub const fn zoom(&self) -> f64 {
        self.zoom
    }

    /// Returns the active inclusive zoom bounds `(min_zoom, max_zoom)`.
    pub const fn zoom_bounds(&self) -> (f64, f64) {
        (self.min_zoom, self.max_zoom)
    }

    /// Translates the camera pan by `(dx, dy)` viewport CSS pixels.
    ///
    /// Non-finite deltas or deltas that would overflow pan to a non-finite value are ignored.
    pub fn pan_by(&mut self, dx: f64, dy: f64) {
        if !dx.is_finite() || !dy.is_finite() {
            return;
        }
        let next_x = self.pan_x + dx;
        let next_y = self.pan_y + dy;
        if next_x.is_finite() && next_y.is_finite() {
            self.pan_x = next_x;
            self.pan_y = next_y;
        }
    }

    /// Multiplies zoom by `factor`, clamped to `[min_zoom, max_zoom]`, while keeping the world
    /// point beneath `(viewport_x, viewport_y)` fixed in place.
    ///
    /// Non-finite inputs, `factor <= 0.0`, or non-finite resulting pan values are ignored.
    pub fn zoom_at(&mut self, viewport_x: f64, viewport_y: f64, factor: f64) {
        if !viewport_x.is_finite()
            || !viewport_y.is_finite()
            || !factor.is_finite()
            || factor <= 0.0
        {
            return;
        }
        let Some((world_x, world_y)) = self.viewport_to_world(viewport_x, viewport_y) else {
            return;
        };
        let scaled = self.zoom * factor;
        let next_zoom = if scaled.is_finite() {
            scaled.clamp(self.min_zoom, self.max_zoom)
        } else {
            self.max_zoom
        };
        if (next_zoom - self.zoom).abs() == 0.0 {
            return;
        }
        let next_pan_x = viewport_x - world_x * next_zoom;
        let next_pan_y = viewport_y - world_y * next_zoom;
        if next_pan_x.is_finite() && next_pan_y.is_finite() {
            self.zoom = next_zoom;
            self.pan_x = next_pan_x;
            self.pan_y = next_pan_y;
        }
    }

    /// Applies wheel zoom anchored at `(viewport_x, viewport_y)`.
    ///
    /// Negative `delta_y` zooms in; positive `delta_y` zooms out. Zero or non-finite deltas are
    /// ignored.
    pub fn zoom_by_wheel(&mut self, viewport_x: f64, viewport_y: f64, delta_y: f64) {
        if !delta_y.is_finite() || delta_y == 0.0 {
            return;
        }
        let clamped = delta_y.clamp(-WHEEL_DELTA_CLAMP, WHEEL_DELTA_CLAMP);
        let factor = 2.0_f64.powf(-clamped / WHEEL_NOTCH_PX);
        self.zoom_at(viewport_x, viewport_y, factor);
    }

    /// Resets pan to `(0.0, 0.0)` and zoom to `1.0` clamped within the configured zoom bounds.
    pub fn reset(&mut self) {
        self.pan_x = 0.0;
        self.pan_y = 0.0;
        self.zoom = 1.0_f64.clamp(self.min_zoom, self.max_zoom);
    }

    /// Projects a world-space point into viewport content-box coordinates.
    pub fn world_to_viewport(&self, world_x: f64, world_y: f64) -> Option<(f64, f64)> {
        if !self.has_valid_zoom() || !world_x.is_finite() || !world_y.is_finite() {
            return None;
        }
        let viewport_x = world_x * self.zoom + self.pan_x;
        let viewport_y = world_y * self.zoom + self.pan_y;
        finite_pair(viewport_x, viewport_y)
    }

    /// Unprojects a viewport content-box point into world-space coordinates.
    pub fn viewport_to_world(&self, viewport_x: f64, viewport_y: f64) -> Option<(f64, f64)> {
        if !self.has_valid_zoom() || !viewport_x.is_finite() || !viewport_y.is_finite() {
            return None;
        }
        let world_x = (viewport_x - self.pan_x) / self.zoom;
        let world_y = (viewport_y - self.pan_y) / self.zoom;
        finite_pair(world_x, world_y)
    }

    /// Projects a non-negative world-space [`BoundingRect`] into viewport content-box coordinates.
    pub fn world_rect_to_viewport(&self, world_rect: BoundingRect) -> Option<BoundingRect> {
        if !world_rect.width.is_finite()
            || !world_rect.height.is_finite()
            || world_rect.width < 0.0
            || world_rect.height < 0.0
        {
            return None;
        }
        let (x, y) = self.world_to_viewport(world_rect.x, world_rect.y)?;
        let width = world_rect.width * self.zoom;
        let height = world_rect.height * self.zoom;
        let (width, height) = finite_pair(width, height)?;
        Some(BoundingRect {
            x,
            y,
            width,
            height,
        })
    }

    const fn has_valid_zoom(&self) -> bool {
        self.zoom.is_finite() && self.zoom > 0.0
    }
}

const fn is_valid_zoom_bounds(min_zoom: f64, max_zoom: f64) -> bool {
    min_zoom.is_finite() && max_zoom.is_finite() && min_zoom > 0.0 && min_zoom <= max_zoom
}

const fn finite_pair(x: f64, y: f64) -> Option<(f64, f64)> {
    if x.is_finite() && y.is_finite() {
        Some((x, y))
    } else {
        None
    }
}

#[cfg(test)]
#[path = "wgpu_interaction_tests.rs"]
mod tests;
