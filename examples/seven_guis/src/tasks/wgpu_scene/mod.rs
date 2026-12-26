//! Interactive DOM-plus-WGPU stand app (`wgpu-scene`).
//!
//! Mounts a real offscreen WGSL viewport (`#ws-viewport`) alongside keyed toolbar controls and a
//! deterministic host-sterile status readout (`#ws-status`). Pointer clicks/drags, background
//! panning, wheel/toolbar/keyboard zoom, palette toggles, and keyboard controls share one
//! [`ViewportCamera2d`] state with three clamped virtual nodes (`item-beacon`, `item-prism`,
//! `item-gate`).

pub(crate) mod renderer;

use std::sync::{Arc, Mutex, PoisonError};

use blitz_dom::{BoundingRect, VirtualNodeDeclaration, VirtualNodeRole};
use blitz_test_harness::{
    AdapterPolicy, ViewportCamera2d, ViewportInteractionCallbacks, WgpuViewportOptions,
    WgpuViewportWidget,
};
use dioxus_native::CustomWidgetAttr;
use dioxus_native::prelude::*;

use self::renderer::{SceneItem, ScenePaletteMode, SceneRenderSnapshot, WgpuSceneSource};
use super::{use_graph_signal, writes};

/// Width of `.ws-viewport`'s border in CSS px; `element_coordinates()` is relative to the border
/// box while the widget paints and declares virtual nodes in its content box.
pub(crate) const VIEWPORT_BORDER: f64 = 2.0;

/// Width of `.ws-viewport`'s content box in CSS px (`700px` border box minus `2px` border/side).
pub(crate) const VIEWPORT_WIDTH: f64 = 696.0;

/// Height of `.ws-viewport`'s content box in CSS px (`400px` border box minus `2px` border/side).
pub(crate) const VIEWPORT_HEIGHT: f64 = 396.0;

pub(crate) const MIN_ZOOM: f64 = 0.5;
pub(crate) const MAX_ZOOM: f64 = 2.0;
pub(crate) const ZOOM_STEP: f64 = 1.25;
pub(crate) const KEY_STEP_PX: f64 = 20.0;

pub(crate) const STAGE_RECT: BoundingRect = BoundingRect {
    x: 24.0,
    y: 24.0,
    width: 648.0,
    height: 348.0,
};

const INITIAL_ITEMS: [SceneItem; 3] = [
    SceneItem {
        key: "item-beacon",
        name: "Beacon shape",
        x: 96.0,
        y: 76.0,
        width: 100.0,
        height: 56.0,
        rgba: [0.16, 0.56, 0.88, 1.0],
    },
    SceneItem {
        key: "item-prism",
        name: "Prism shape",
        x: 264.0,
        y: 64.0,
        width: 100.0,
        height: 56.0,
        rgba: [0.15, 0.68, 0.45, 1.0],
    },
    SceneItem {
        key: "item-gate",
        name: "Gate shape",
        x: 416.0,
        y: 224.0,
        width: 100.0,
        height: 56.0,
        rgba: [0.86, 0.42, 0.20, 1.0],
    },
];

#[derive(Clone, Debug)]
enum SceneDrag {
    MoveItem {
        item_idx: usize,
        grab_offset_world: (f64, f64),
    },
    PanViewport {
        last_local: (f64, f64),
    },
}

/// Shared state driving `#ws-viewport`, its three virtual nodes, and `#ws-status`.
#[derive(Clone, Debug)]
pub(crate) struct WgpuSceneState {
    pub(crate) camera: ViewportCamera2d,
    pub(crate) items: [SceneItem; 3],
    pub(crate) selected_idx: usize,
    pub(crate) palette: ScenePaletteMode,
    active_drag: Option<SceneDrag>,
    pub(crate) revision: u64,
}

impl WgpuSceneState {
    pub(crate) fn initial() -> Self {
        Self {
            camera: ViewportCamera2d::new().with_zoom_bounds(MIN_ZOOM, MAX_ZOOM),
            items: INITIAL_ITEMS,
            selected_idx: 0,
            palette: ScenePaletteMode::Day,
            active_drag: None,
            revision: 0,
        }
    }

    pub(crate) fn render_snapshot(&self) -> SceneRenderSnapshot {
        SceneRenderSnapshot {
            items: self.items,
            selected_idx: self.selected_idx,
            palette: self.palette,
            camera: self.camera,
        }
    }

    pub(crate) fn bump(&mut self) -> u64 {
        self.revision = self.revision.saturating_add(1);
        self.revision
    }

    pub(crate) fn select_next(&mut self) {
        self.selected_idx = (self.selected_idx + 1) % self.items.len();
    }

    pub(crate) fn select_prev(&mut self) {
        let len = self.items.len();
        self.selected_idx = (self.selected_idx + len - 1) % len;
    }

    pub(crate) fn toggle_palette(&mut self) {
        self.palette = self.palette.toggle();
    }

    pub(crate) fn zoom_in(&mut self) {
        self.camera.zoom_at(0.0, 0.0, ZOOM_STEP);
    }

    pub(crate) fn zoom_out(&mut self) {
        self.camera.zoom_at(0.0, 0.0, 1.0 / ZOOM_STEP);
    }

    pub(crate) fn zoom_at_pointer(&mut self, local_x: f64, local_y: f64, dy: f64) -> bool {
        if !dy.is_finite() || dy == 0.0 {
            return false;
        }
        let factor = if dy < 0.0 { ZOOM_STEP } else { 1.0 / ZOOM_STEP };
        let before = self.camera;
        self.camera.zoom_at(local_x, local_y, factor);
        self.camera != before
    }

    pub(crate) fn reset_preserving_rev(&mut self) {
        let prev_rev = self.revision;
        *self = Self::initial();
        self.revision = prev_rev;
    }

    pub(crate) fn nudge_selected(&mut self, dx: f64, dy: f64) {
        let item = &mut self.items[self.selected_idx];
        item.x += dx;
        item.y += dy;
    }

    pub(crate) fn hit_item(&self, wx: f64, wy: f64) -> Option<usize> {
        self.items.iter().enumerate().rev().find_map(|(idx, item)| {
            let inside = wx >= item.x
                && wx <= item.x + item.width
                && wy >= item.y
                && wy <= item.y + item.height;
            inside.then_some(idx)
        })
    }

    pub(crate) fn pointer_down(&mut self, local_x: f64, local_y: f64) -> u64 {
        if let Some((wx, wy)) = self.camera.viewport_to_world(local_x, local_y)
            && let Some(item_idx) = self.hit_item(wx, wy)
        {
            let item = self.items[item_idx];
            self.selected_idx = item_idx;
            self.active_drag = Some(SceneDrag::MoveItem {
                item_idx,
                grab_offset_world: (wx - item.x, wy - item.y),
            });
            return self.bump();
        }
        self.active_drag = Some(SceneDrag::PanViewport {
            last_local: (local_x, local_y),
        });
        self.bump()
    }

    pub(crate) fn pointer_move(&mut self, local_x: f64, local_y: f64) -> Option<u64> {
        match self.active_drag.clone() {
            Some(SceneDrag::MoveItem {
                item_idx,
                grab_offset_world,
            }) => {
                let (wx, wy) = self.camera.viewport_to_world(local_x, local_y)?;
                self.items[item_idx].x = wx - grab_offset_world.0;
                self.items[item_idx].y = wy - grab_offset_world.1;
                Some(self.bump())
            }
            Some(SceneDrag::PanViewport { last_local }) => {
                self.camera
                    .pan_by(local_x - last_local.0, local_y - last_local.1);
                self.active_drag = Some(SceneDrag::PanViewport {
                    last_local: (local_x, local_y),
                });
                Some(self.bump())
            }
            None => None,
        }
    }

    pub(crate) fn pointer_up(&mut self) -> Option<u64> {
        self.active_drag.take().map(|_| self.bump())
    }

    pub(crate) fn handle_key(&mut self, key: &Key, shift: bool) -> Option<u64> {
        let changed = match key {
            Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown => {
                self.apply_arrow_key(key, shift);
                true
            }
            Key::Home => {
                self.select_prev();
                true
            }
            Key::End => {
                self.select_next();
                true
            }
            Key::Enter => {
                self.toggle_palette();
                true
            }
            Key::Escape => self.active_drag.take().is_some(),
            Key::Character(text) => self.apply_char_key(text),
            _ => false,
        };
        changed.then(|| self.bump())
    }

    fn apply_arrow_key(&mut self, key: &Key, shift: bool) {
        let (dx, dy) = match key {
            Key::ArrowLeft => (-KEY_STEP_PX, 0.0),
            Key::ArrowRight => (KEY_STEP_PX, 0.0),
            Key::ArrowUp => (0.0, -KEY_STEP_PX),
            Key::ArrowDown => (0.0, KEY_STEP_PX),
            _ => (0.0, 0.0),
        };
        if shift {
            self.camera.pan_by(dx, dy);
        } else {
            self.nudge_selected(dx, dy);
        }
    }

    fn apply_char_key(&mut self, text: &str) -> bool {
        match text {
            " " => {
                self.toggle_palette();
                true
            }
            "=" | "+" => {
                self.zoom_in();
                true
            }
            "-" | "_" => {
                self.zoom_out();
                true
            }
            "0" => {
                self.reset_preserving_rev();
                true
            }
            _ => false,
        }
    }

    /// Host-sterile deterministic status readout rendered in `#ws-status`.
    pub(crate) fn status_text(&self) -> String {
        let (pan_x, pan_y) = self.camera.pan();
        let norm = |v: f64| if v.abs() < 0.005 { 0.0 } else { v };
        format!(
            "items={} selected={} mode={} pan=({:.0},{:.0}) zoom={:.2}",
            self.items.len(),
            self.items[self.selected_idx].key,
            self.palette.as_str(),
            norm(pan_x),
            norm(pan_y),
            self.camera.zoom(),
        )
    }

    /// Declares clamped virtual nodes for all visible interactive shapes in viewport coordinates.
    pub(crate) fn virtual_nodes(&self) -> Vec<VirtualNodeDeclaration> {
        let mut out = Vec::with_capacity(self.items.len());
        for (idx, item) in self.items.iter().enumerate() {
            if let Some(projected) = self.camera.world_rect_to_viewport(item.world_rect())
                && let Some(region) = clamp_to_viewport(projected)
            {
                out.push(VirtualNodeDeclaration {
                    key: item.key.to_string(),
                    role: VirtualNodeRole::Button,
                    name: item.name.to_string(),
                    region,
                    disabled: false,
                    selected: Some(idx == self.selected_idx),
                });
            }
        }
        out
    }
}

pub(crate) fn clamp_to_viewport(rect: BoundingRect) -> Option<BoundingRect> {
    let left = rect.x.max(0.0);
    let top = rect.y.max(0.0);
    let right = (rect.x + rect.width).min(VIEWPORT_WIDTH);
    let bottom = (rect.y + rect.height).min(VIEWPORT_HEIGHT);
    (right > left && bottom > top).then_some(BoundingRect {
        x: left,
        y: top,
        width: right - left,
        height: bottom - top,
    })
}

const WRITERS: &[dioxus_native::DeclaredWrite] = &[
    writes("ws-select-next", "click"),
    writes("ws-toggle-mode", "click"),
    writes("ws-zoom-in", "click"),
    writes("ws-zoom-out", "click"),
    writes("ws-reset", "click"),
    writes("ws-viewport", "pointerdown"),
    writes("ws-viewport", "pointermove"),
    writes("ws-viewport", "pointerup"),
    writes("ws-viewport", "wheel"),
    writes("ws-viewport", "keydown"),
];

fn lock_state(state: &Mutex<WgpuSceneState>) -> std::sync::MutexGuard<'_, WgpuSceneState> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

#[component]
pub fn WgpuScenePage(
    #[props(default = AdapterPolicy::PreferSoftware)] policy: AdapterPolicy,
) -> Element {
    let scene_state = use_hook(|| Arc::new(Mutex::new(WgpuSceneState::initial())));
    let vp_state = Arc::clone(&scene_state);
    let viewport = use_hook(move || {
        let nodes_state = Arc::clone(&vp_state);
        let interaction = ViewportInteractionCallbacks::new()
            .on_virtual_nodes(move || lock_state(&nodes_state).virtual_nodes());
        let source = WgpuSceneSource::new(policy, Arc::clone(&vp_state));
        CustomWidgetAttr::new(
            WgpuViewportWidget::new(source, WgpuViewportOptions::default())
                .with_interaction(interaction),
        )
    });
    let mut revision: Signal<u64> = use_graph_signal("revision", WRITERS, || 0u64);

    let rev = revision();
    let status_text = lock_state(&scene_state).status_text();

    let state_select = Arc::clone(&scene_state);
    let state_mode = Arc::clone(&scene_state);
    let state_zoom_in = Arc::clone(&scene_state);
    let state_zoom_out = Arc::clone(&scene_state);
    let state_reset = Arc::clone(&scene_state);
    let state_down = Arc::clone(&scene_state);
    let state_move = Arc::clone(&scene_state);
    let state_up = Arc::clone(&scene_state);
    let state_wheel = Arc::clone(&scene_state);
    let state_key = Arc::clone(&scene_state);

    rsx! {
        div { class: "ws-root",
            style { {WS_CSS} }
            div { class: "ws-toolbar",
                button {
                    id: "ws-select-next",
                    class: "ws-btn",
                    onclick: move |_| {
                        let next_rev = {
                            let mut st = lock_state(&state_select);
                            st.select_next();
                            st.bump()
                        };
                        revision.set(next_rev);
                    },
                    "Next Item"
                }
                button {
                    id: "ws-toggle-mode",
                    class: "ws-btn",
                    onclick: move |_| {
                        let next_rev = {
                            let mut st = lock_state(&state_mode);
                            st.toggle_palette();
                            st.bump()
                        };
                        revision.set(next_rev);
                    },
                    "Toggle Mode"
                }
                button {
                    id: "ws-zoom-in",
                    class: "ws-btn",
                    onclick: move |_| {
                        let next_rev = {
                            let mut st = lock_state(&state_zoom_in);
                            st.zoom_in();
                            st.bump()
                        };
                        revision.set(next_rev);
                    },
                    "Zoom +"
                }
                button {
                    id: "ws-zoom-out",
                    class: "ws-btn",
                    onclick: move |_| {
                        let next_rev = {
                            let mut st = lock_state(&state_zoom_out);
                            st.zoom_out();
                            st.bump()
                        };
                        revision.set(next_rev);
                    },
                    "Zoom -"
                }
                button {
                    id: "ws-reset",
                    class: "ws-btn",
                    onclick: move |_| {
                        let next_rev = {
                            let mut st = lock_state(&state_reset);
                            st.reset_preserving_rev();
                            st.bump()
                        };
                        revision.set(next_rev);
                    },
                    "Reset"
                }
            }
            div { class: "ws-status-bar",
                span { id: "ws-status", class: "ws-status", "{status_text}" }
            }
            object {
                id: "ws-viewport",
                class: "ws-viewport",
                role: "group",
                aria_label: "WGPU scene viewport",
                tabindex: "0",
                "data": viewport,
                "data-rev": "{rev}",
                onpointerdown: move |evt: Event<PointerData>| {
                    let ec = evt.element_coordinates();
                    let next_rev = lock_state(&state_down)
                        .pointer_down(ec.x - VIEWPORT_BORDER, ec.y - VIEWPORT_BORDER);
                    revision.set(next_rev);
                },
                onpointermove: move |evt: Event<PointerData>| {
                    let ec = evt.element_coordinates();
                    let next_rev = lock_state(&state_move)
                        .pointer_move(ec.x - VIEWPORT_BORDER, ec.y - VIEWPORT_BORDER);
                    if let Some(r) = next_rev {
                        revision.set(r);
                    }
                },
                onpointerup: move |_evt: Event<PointerData>| {
                    let next_rev = lock_state(&state_up).pointer_up();
                    if let Some(r) = next_rev {
                        revision.set(r);
                    }
                },
                onwheel: move |evt: Event<WheelData>| {
                    evt.prevent_default();
                    let dy = match evt.delta() {
                        dioxus_elements::geometry::WheelDelta::Pixels(d) => d.y,
                        dioxus_elements::geometry::WheelDelta::Lines(d) => d.y * 16.0,
                        dioxus_elements::geometry::WheelDelta::Pages(d) => d.y * 400.0,
                    };
                    let ec = evt.element_coordinates();
                    let next_rev = {
                        let mut st = lock_state(&state_wheel);
                        st.zoom_at_pointer(ec.x - VIEWPORT_BORDER, ec.y - VIEWPORT_BORDER, dy)
                            .then(|| st.bump())
                    };
                    if let Some(r) = next_rev {
                        revision.set(r);
                    }
                },
                onkeydown: move |evt: Event<KeyboardData>| {
                    let key = evt.key();
                    let shift = evt.modifiers().shift();
                    let next_rev = lock_state(&state_key).handle_key(&key, shift);
                    if let Some(r) = next_rev {
                        revision.set(r);
                    }
                },
            }
        }
    }
}

const WS_CSS: &str = r#"
.ws-root {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 8px;
    width: 100%;
    height: 100%;
    background-color: #f5f5f5;
    font-family: sans-serif;
    padding: 8px 16px;
    box-sizing: border-box;
}

.ws-toolbar {
    display: flex;
    flex-direction: row;
    align-items: center;
    gap: 8px;
    width: 700px;
}

.ws-status-bar {
    display: flex;
    flex-direction: row;
    align-items: center;
    width: 700px;
}

.ws-btn {
    font-size: 13px;
    font-weight: 500;
    color: #ffffff;
    background-color: #3a5ce5;
    border: none;
    border-radius: 6px;
    padding: 6px 14px;
    cursor: pointer;
    white-space: nowrap;
}

.ws-btn:hover {
    background-color: #2a4cd3;
}

.ws-btn:active {
    background-color: #1f3fc1;
}

.ws-status {
    font-size: 12px;
    color: #1a1a1a;
    background-color: #ffffff;
    border: 1px solid #cccccc;
    border-radius: 4px;
    padding: 3px 8px;
    white-space: nowrap;
}

.ws-viewport {
    display: block;
    flex-shrink: 0;
    position: relative;
    box-sizing: border-box;
    width: 700px;
    height: 400px;
    background-color: #ffffff;
    border: 2px solid #c0c0c0;
    border-radius: 4px;
    overflow: hidden;
    cursor: grab;
}
"#;

#[cfg(test)]
mod tests {
    use blitz_test_harness::{OffscreenReadbackError, ViewportFrameSource, WgpuViewportOptions};

    use super::*;

    #[test]
    fn wgpu_scene_state_projection_pan_zoom_palette_and_reset_are_deterministic() {
        let mut st = WgpuSceneState::initial();
        assert_eq!(
            st.status_text(),
            "items=3 selected=item-beacon mode=day pan=(0,0) zoom=1.00"
        );
        let nodes = st.virtual_nodes();
        assert_eq!(nodes.len(), 3);
        assert_eq!(nodes[0].key, "item-beacon");
        assert_eq!(nodes[0].name, "Beacon shape");
        assert!(!nodes[0].disabled);
        assert_eq!(nodes[0].selected, Some(true));
        assert_eq!(nodes[1].key, "item-prism");
        assert_eq!(nodes[1].selected, Some(false));
        assert_eq!(nodes[2].key, "item-gate");
        assert_eq!(nodes[2].selected, Some(false));

        st.select_next();
        st.toggle_palette();
        st.camera.pan_by(30.0, 20.0);
        st.zoom_in();
        assert_eq!(
            st.status_text(),
            "items=3 selected=item-prism mode=dusk pan=(38,25) zoom=1.25"
        );

        st.bump();
        st.reset_preserving_rev();
        assert_eq!(st.revision, 1);
        assert_eq!(
            st.status_text(),
            "items=3 selected=item-beacon mode=day pan=(0,0) zoom=1.00"
        );
    }

    fn br(x: f64, y: f64, width: f64, height: f64) -> BoundingRect {
        BoundingRect {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn wgpu_scene_virtual_nodes_clamp_to_viewport_bounds() {
        assert_eq!(
            clamp_to_viewport(br(-10.0, 380.0, 40.0, 40.0)),
            Some(br(0.0, 380.0, 30.0, 16.0))
        );
        assert_eq!(
            clamp_to_viewport(br(20.0, 30.0, 50.0, 40.0)),
            Some(br(20.0, 30.0, 50.0, 40.0))
        );
        assert!(clamp_to_viewport(br(VIEWPORT_WIDTH + 10.0, 10.0, 40.0, 40.0)).is_none());
    }

    #[test]
    fn wgpu_scene_unavailable_source_returns_gpu_internal_error() {
        let mut source = WgpuSceneSource::unavailable();
        let err = source.render_frame(696, 396, 1.0, &WgpuViewportOptions::default());
        assert_eq!(err, Err(OffscreenReadbackError::GpuInternalError));
        assert_eq!(source.target_allocations(), 0);
        assert_eq!(source.last_pass_stats().passes, 0);
        assert_eq!(source.last_pass_stats().draws, 0);
    }

    #[test]
    fn wgpu_scene_keyboard_nudges_pans_selects_toggles_and_escapes() {
        let mut st = WgpuSceneState::initial();
        let (x0, y0) = (st.items[0].x, st.items[0].y);
        assert!(st.handle_key(&Key::ArrowLeft, false).is_some());
        assert_eq!(st.items[0].x, x0 - KEY_STEP_PX);
        assert!(st.handle_key(&Key::ArrowRight, false).is_some());
        assert_eq!(st.items[0].x, x0);
        assert!(st.handle_key(&Key::ArrowUp, false).is_some());
        assert_eq!(st.items[0].y, y0 - KEY_STEP_PX);
        assert!(st.handle_key(&Key::ArrowDown, false).is_some());
        assert_eq!(st.items[0].y, y0);

        assert!(st.handle_key(&Key::ArrowLeft, true).is_some());
        assert_eq!(st.camera.pan(), (-KEY_STEP_PX, 0.0));
        assert!(st.handle_key(&Key::ArrowUp, true).is_some());
        assert_eq!(st.camera.pan(), (-KEY_STEP_PX, -KEY_STEP_PX));
        assert!(st.handle_key(&Key::ArrowRight, true).is_some());
        assert!(st.handle_key(&Key::ArrowDown, true).is_some());
        assert_eq!(st.camera.pan(), (0.0, 0.0));

        assert!(st.handle_key(&Key::Home, false).is_some());
        assert_eq!(st.selected_idx, 2);
        assert!(st.handle_key(&Key::End, false).is_some());
        assert_eq!(st.selected_idx, 0);
        assert!(st.handle_key(&Key::Enter, false).is_some());
        assert_eq!(st.palette, ScenePaletteMode::Dusk);

        assert_eq!(st.handle_key(&Key::Escape, false), None);
        st.pointer_down(10.0, 10.0);
        assert!(st.handle_key(&Key::Escape, false).is_some());
        assert_eq!(st.pointer_move(20.0, 20.0), None);

        assert!(st.handle_key(&Key::Character(" ".into()), false).is_some());
        assert_eq!(st.palette, ScenePaletteMode::Day);
        assert!(st.handle_key(&Key::Character("=".into()), false).is_some());
        assert!(st.camera.zoom() > 1.0);
        let z1 = st.camera.zoom();
        assert!(st.handle_key(&Key::Character("+".into()), false).is_some());
        assert!(st.camera.zoom() > z1);
        assert!(st.handle_key(&Key::Character("-".into()), false).is_some());
        assert!(st.handle_key(&Key::Character("_".into()), false).is_some());
        assert!((st.camera.zoom() - 1.0).abs() <= 1e-9);
        assert_eq!(st.handle_key(&Key::Character("x".into()), false), None);
        assert_eq!(st.handle_key(&Key::Tab, false), None);

        let rev_before = st.revision;
        st.select_next();
        assert_eq!(
            st.handle_key(&Key::Character("0".into()), false),
            Some(rev_before + 1)
        );
        assert_eq!(st.selected_idx, 0);
    }

    #[test]
    fn wgpu_scene_wheel_hit_test_and_pointer_drag_pan() {
        let mut st = WgpuSceneState::initial();
        for bad_dy in [0.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(!st.zoom_at_pointer(100.0, 100.0, bad_dy));
        }
        assert!(st.zoom_at_pointer(100.0, 100.0, -10.0));
        assert!(st.camera.zoom() > 1.0);
        assert!(st.zoom_at_pointer(100.0, 100.0, 10.0));
        for _ in 0..8 {
            st.zoom_in();
        }
        assert!(!st.zoom_at_pointer(100.0, 100.0, -10.0));
        for _ in 0..16 {
            st.zoom_out();
        }
        assert!(!st.zoom_at_pointer(100.0, 100.0, 10.0));

        let mut st = WgpuSceneState::initial();
        for (wx, wy) in [(96.0, 76.0), (196.0, 76.0), (96.0, 132.0), (196.0, 132.0)] {
            assert_eq!(st.hit_item(wx, wy), Some(0));
        }
        for (wx, wy) in [
            (95.999, 100.0),
            (196.001, 100.0),
            (140.0, 75.999),
            (140.0, 132.001),
        ] {
            assert_eq!(st.hit_item(wx, wy), None);
        }
        let mut overlap = st.clone();
        overlap.items[2].x = overlap.items[0].x;
        overlap.items[2].y = overlap.items[0].y;
        assert_eq!(overlap.hit_item(96.0, 76.0), Some(2));

        assert_eq!(st.pointer_move(50.0, 50.0), None);
        assert_eq!(st.pointer_up(), None);
        assert_eq!(st.pointer_down(280.0, 80.0), 1);
        assert_eq!(st.selected_idx, 1);
        assert_eq!(st.pointer_move(300.0, 95.0), Some(2));
        assert_eq!((st.items[1].x, st.items[1].y), (284.0, 79.0));
        assert_eq!(st.pointer_up(), Some(3));
        assert_eq!(st.pointer_move(310.0, 100.0), None);

        assert_eq!(st.pointer_down(10.0, 10.0), 4);
        assert_eq!(st.pointer_move(35.0, 25.0), Some(5));
        assert_eq!(st.camera.pan(), (25.0, 15.0));
        assert_eq!(st.pointer_move(40.0, 20.0), Some(6));
        assert_eq!(st.camera.pan(), (30.0, 10.0));
        assert_eq!(st.pointer_up(), Some(7));
    }

    #[test]
    fn wgpu_scene_status_pan_norm_and_clamp_boundaries() {
        let mut st = WgpuSceneState::initial();
        st.camera.pan_by(-0.004, 0.004);
        assert!(st.status_text().contains("pan=(0,0)"));
        st.camera.pan_by(-0.001, 0.0);
        assert!(st.status_text().contains("pan=(-0,0)"));
        st.camera.pan_by(-0.595, 0.596);
        assert!(st.status_text().contains("pan=(-1,1)"));

        let full = br(-5.0, -5.0, VIEWPORT_WIDTH + 10.0, VIEWPORT_HEIGHT + 10.0);
        assert_eq!(
            clamp_to_viewport(full),
            Some(br(0.0, 0.0, VIEWPORT_WIDTH, VIEWPORT_HEIGHT))
        );
        for (x, y, w, h) in [
            (10.0, 10.0, 0.0, 20.0),
            (10.0, 10.0, 20.0, 0.0),
            (-10.0, 10.0, 10.0, 20.0),
            (10.0, -10.0, 20.0, 10.0),
            (VIEWPORT_WIDTH, 10.0, 10.0, 20.0),
            (10.0, VIEWPORT_HEIGHT, 20.0, 10.0),
            (-50.0, 10.0, 20.0, 20.0),
            (VIEWPORT_WIDTH + 10.0, 10.0, 20.0, 20.0),
            (10.0, -50.0, 20.0, 20.0),
            (10.0, VIEWPORT_HEIGHT + 10.0, 20.0, 20.0),
        ] {
            assert_eq!(clamp_to_viewport(br(x, y, w, h)), None);
        }
    }
}
