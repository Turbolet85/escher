use anyrender::{AntiAliasing, PaintScene as _};
use blitz_dom::node::ComputedStyles;
use blitz_dom::{BoundingRect, VirtualNodeDeclaration, VirtualNodeRole};
use dioxus_native::prelude::*;
use dioxus_native::{CustomWidgetAttr, Widget};
use peniko::kurbo::{Affine, Rect, Stroke};
use peniko::{Color, Fill};

/// Default positioned DOM node count on the interactive pan/zoom stand surface.
pub const DEFAULT_NODE_COUNT: usize = 6;

const CANVAS_CONTENT_WIDTH: f64 = 220.0;
const CANVAS_CONTENT_HEIGHT: f64 = 90.0;

const NODE_V0_REGION: BoundingRect = BoundingRect {
    x: 10.0,
    y: 8.0,
    width: 60.0,
    height: 32.0,
};
const NODE_V1_REGION: BoundingRect = BoundingRect {
    x: 80.0,
    y: 8.0,
    width: 60.0,
    height: 32.0,
};
const NODE_VFAR_REGION: BoundingRect = BoundingRect {
    x: 156.0,
    y: 48.0,
    width: 52.0,
    height: 32.0,
};

const CANVAS_BG: Color = Color::from_rgb8(0xff, 0xff, 0xff);
const NODE_FILL: Color = Color::from_rgba8(58, 92, 229, 44);
const NODE_SELECTED_FILL: Color = Color::from_rgba8(58, 92, 229, 112);
const NODE_DISABLED_FILL: Color = Color::from_rgba8(140, 140, 140, 64);
const NODE_STROKE: Color = Color::from_rgb8(0x3a, 0x5c, 0xe5);

#[derive(Clone, Copy)]
struct VirtualSlot {
    key: &'static str,
    label: &'static str,
    region: BoundingRect,
}

const SLOTS: [VirtualSlot; 3] = [
    VirtualSlot {
        key: "v0",
        label: "Canvas v0",
        region: NODE_V0_REGION,
    },
    VirtualSlot {
        key: "v1",
        label: "Canvas v1",
        region: NODE_V1_REGION,
    },
    VirtualSlot {
        key: "v-far",
        label: "Canvas v-far",
        region: NODE_VFAR_REGION,
    },
];

/// Custom widget mounted inside `#pz-world` declaring virtual nodes (`v0`, `v1`, `v-far`)
/// and reacting to pointer events in its own content-box paint frame.
#[derive(Default)]
struct PanZoomCanvas {
    hits: [u32; 3],
    drags: [u32; 3],
    last_local: [Option<(i32, i32)>; 3],
    selected: Option<usize>,
    disable_v1: bool,
    hide_v1: bool,
    #[cfg(not(target_arch = "wasm32"))]
    drag_origin: Option<(usize, f64, f64)>,
}

impl PanZoomCanvas {
    #[cfg(not(target_arch = "wasm32"))]
    fn hit_slot(&self, x: f64, y: f64) -> Option<usize> {
        for (idx, slot) in SLOTS.iter().enumerate() {
            if idx == 1 && (self.hide_v1 || self.disable_v1) {
                continue;
            }
            let r = slot.region;
            if x >= r.x && x <= r.x + r.width && y >= r.y && y <= r.y + r.height {
                return Some(idx);
            }
        }
        None
    }

    fn slot_name(&self, idx: usize) -> String {
        let base = SLOTS[idx].label;
        match self.last_local[idx] {
            Some((lx, ly)) => format!(
                "{base} hits={} drags={} local={},{}",
                self.hits[idx], self.drags[idx], lx, ly
            ),
            None => base.to_string(),
        }
    }
}

impl Widget for PanZoomCanvas {
    fn attribute_changed(&mut self, name: &str, _old: Option<&str>, new_value: Option<&str>) {
        match name {
            "data-disable-v1" => self.disable_v1 = new_value == Some("1"),
            "data-hide-v1" => self.hide_v1 = new_value == Some("1"),
            "data-reset-seq" if new_value.is_some_and(|v| v != "0") => {
                self.hits = [0; 3];
                self.drags = [0; 3];
                self.last_local = [None; 3];
                self.selected = None;
                #[cfg(not(target_arch = "wasm32"))]
                {
                    self.drag_origin = None;
                }
            }
            _ => {}
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn handle_event(&mut self, event: &blitz_traits::events::UiEvent) {
        use blitz_traits::events::UiEventData;

        match &event.data {
            UiEventData::PointerDown(e) => {
                let x = f64::from(e.coords.page_x);
                let y = f64::from(e.coords.page_y);
                if let Some(idx) = self.hit_slot(x, y) {
                    self.hits[idx] = self.hits[idx].saturating_add(1);
                    self.selected = Some(idx);
                    self.last_local[idx] = Some((x.round() as i32, y.round() as i32));
                    self.drag_origin = Some((idx, x, y));
                }
            }
            UiEventData::PointerUp(e) => {
                if let Some((idx, sx, sy)) = self.drag_origin.take() {
                    let x = f64::from(e.coords.page_x);
                    let y = f64::from(e.coords.page_y);
                    if (x - sx).hypot(y - sy) >= 2.0 {
                        self.drags[idx] = self.drags[idx].saturating_add(1);
                        self.last_local[idx] = Some((x.round() as i32, y.round() as i32));
                    }
                }
            }
            UiEventData::PointerCancel(_) => {
                self.drag_origin = None;
            }
            _ => {}
        }
    }

    fn paint(
        &mut self,
        _ctx: &mut dyn anyrender::RenderContext,
        _styles: &ComputedStyles,
        width: u32,
        height: u32,
        scale: f64,
    ) -> anyrender::Scene {
        let mut scene = anyrender::Scene::new();
        let transform = Affine::scale(scale);
        let clip = Rect::new(0.0, 0.0, f64::from(width), f64::from(height));
        scene.push_clip_layer(Fill::NonZero, Affine::IDENTITY, &clip);
        scene.fill(
            Fill::NonZero,
            transform,
            CANVAS_BG,
            None,
            &Rect::new(0.0, 0.0, CANVAS_CONTENT_WIDTH, CANVAS_CONTENT_HEIGHT),
            AntiAliasing::Enabled,
        );
        for (idx, slot) in SLOTS.iter().enumerate() {
            if idx == 1 && self.hide_v1 {
                continue;
            }
            let r = slot.region;
            let rect = Rect::new(r.x, r.y, r.x + r.width, r.y + r.height);
            let fill = if idx == 1 && self.disable_v1 {
                NODE_DISABLED_FILL
            } else if self.selected == Some(idx) {
                NODE_SELECTED_FILL
            } else {
                NODE_FILL
            };
            scene.fill(
                Fill::NonZero,
                transform,
                fill,
                None,
                &rect,
                AntiAliasing::Enabled,
            );
            scene.stroke(
                &Stroke::new(2.0),
                transform,
                NODE_STROKE,
                None,
                &rect,
                AntiAliasing::Enabled,
            );
        }
        scene.pop_layer();
        scene
    }

    fn virtual_nodes(&self) -> Vec<VirtualNodeDeclaration> {
        SLOTS
            .iter()
            .enumerate()
            .filter(|&(idx, _)| !(idx == 1 && self.hide_v1))
            .map(|(idx, slot)| VirtualNodeDeclaration {
                key: slot.key.to_string(),
                role: VirtualNodeRole::Button,
                name: self.slot_name(idx),
                region: slot.region,
                disabled: idx == 1 && self.disable_v1,
                selected: Some(self.selected == Some(idx)),
            })
            .collect()
    }
}

/// Deterministic in-path per-node work executed inside `PanZoomPage`'s render loop when
/// `extra_work_per_node > 0` (zero cost when `0`, used exclusively by the release-mode
/// slowdown red-control test).
#[inline(never)]
fn per_node_render_work(index: usize, pan_x: f64, pan_y: f64, zoom: f64, work_iters: usize) -> u64 {
    if work_iters == 0 {
        return 0;
    }
    let mut acc = (index as u64).wrapping_add(pan_x.to_bits() ^ pan_y.to_bits() ^ zoom.to_bits());
    for step in 0..work_iters {
        acc = std::hint::black_box(
            acc.wrapping_mul(6364136223846793005)
                .wrapping_add((step as u64).wrapping_add(1)),
        );
    }
    acc
}

/// Positioned DOM node placement inside `#pz-world` keeping `#pz-viewport`'s geometric
/// centre `(350, 220)` strictly unobstructed for both interactive (6 nodes) and stress
/// (200 nodes) configurations.
fn node_layout_position(index: usize) -> (i32, i32, i32, i32) {
    if index < 6 {
        let col = (index % 3) as i32;
        let row = (index / 3) as i32;
        (20 + col * 88, 20 + row * 38, 76, 28)
    } else if index < 76 {
        let offset = index - 6;
        let col = (offset % 10) as i32;
        let row = (offset / 10) as i32;
        (400 + col * 28, 20 + row * 20, 24, 16)
    } else {
        let offset = index - 76;
        let col = (offset % 20) as i32;
        let row = (offset / 20) as i32;
        (20 + col * 32, 280 + row * 20, 28, 16)
    }
}

#[derive(Props, Clone, PartialEq)]
pub struct PanZoomProps {
    #[props(default = DEFAULT_NODE_COUNT)]
    pub node_count: usize,
    #[props(default = 0)]
    pub extra_work_per_node: usize,
}

#[component]
pub fn PanZoomPage(props: PanZoomProps) -> Element {
    let mut pan_x = use_signal(|| 0.0_f64);
    let mut pan_y = use_signal(|| 0.0_f64);
    let mut zoom = use_signal(|| 1.0_f64);
    let mut rot = use_signal(|| 0_i32);
    let mut hits = use_signal(|| 0_u32);
    let mut last_hit = use_signal(|| String::from("none"));
    let mut drag_start = use_signal(|| Option::<(f64, f64, f64, f64)>::None);
    let mut cover_v0 = use_signal(|| false);
    let mut disable_v1 = use_signal(|| false);
    let mut hide_v1 = use_signal(|| false);
    let mut reset_seq = use_signal(|| 0_u32);

    let canvas = use_hook(|| CustomWidgetAttr::new(PanZoomCanvas::default()));

    let mut work_checksum: u64 = 0;
    let nodes: Vec<(usize, i32, i32, i32, i32)> = (0..props.node_count)
        .map(|i| {
            work_checksum ^=
                per_node_render_work(i, pan_x(), pan_y(), zoom(), props.extra_work_per_node);
            let (x, y, w, h) = node_layout_position(i);
            (i, x, y, w, h)
        })
        .collect();
    if props.extra_work_per_node > 0 {
        std::hint::black_box(work_checksum);
    }

    let world_transform = format!(
        "translate({}px, {}px) scale({}) rotate({}deg)",
        pan_x(),
        pan_y(),
        zoom(),
        rot()
    );

    let status_text = format!(
        "pan=({:.0},{:.0}) zoom={:.2} rot={}deg",
        pan_x(),
        pan_y(),
        zoom(),
        rot()
    );
    let hits_text = format!("hits={} last={}", hits(), last_hit());

    let mut apply_zoom_in = move || {
        let next = (zoom() * 2.0).min(4.0);
        zoom.set(next);
    };
    let mut apply_zoom_out = move || {
        let next = (zoom() * 0.5).max(0.25);
        zoom.set(next);
    };
    let mut apply_reset = move || {
        pan_x.set(0.0);
        pan_y.set(0.0);
        zoom.set(1.0);
        rot.set(0);
        cover_v0.set(false);
        disable_v1.set(false);
        hide_v1.set(false);
        hits.set(0);
        last_hit.set(String::from("none"));
        reset_seq.set(reset_seq().wrapping_add(1));
    };

    rsx! {
        div { class: "pz-root",
            style { {PZ_CSS} }
            div { class: "pz-toolbar",
                button {
                    id: "pz-zoom-in",
                    class: "pz-btn",
                    onclick: move |_| apply_zoom_in(),
                    "Zoom +"
                }
                button {
                    id: "pz-zoom-out",
                    class: "pz-btn",
                    onclick: move |_| apply_zoom_out(),
                    "Zoom -"
                }
                button {
                    id: "pz-rotate",
                    class: "pz-btn",
                    onclick: move |_| {
                        let next_rot = (rot() + 90) % 360;
                        rot.set(next_rot);
                        match next_rot {
                            90 => {
                                pan_x.set(320.0);
                                pan_y.set(20.0);
                            }
                            180 => {
                                pan_x.set(320.0);
                                pan_y.set(320.0);
                            }
                            270 => {
                                pan_x.set(20.0);
                                pan_y.set(320.0);
                            }
                            _ => {
                                pan_x.set(0.0);
                                pan_y.set(0.0);
                            }
                        }
                    },
                    "Rotate"
                }
                button {
                    id: "pz-reset",
                    class: "pz-btn",
                    onclick: move |_| apply_reset(),
                    "Reset"
                }
                button {
                    id: "pz-toggle-cover",
                    class: "pz-btn",
                    onclick: move |_| cover_v0.set(!cover_v0()),
                    "Cover"
                }
                button {
                    id: "pz-toggle-disable",
                    class: "pz-btn",
                    onclick: move |_| disable_v1.set(!disable_v1()),
                    "Disable v1"
                }
                button {
                    id: "pz-toggle-hide",
                    class: "pz-btn",
                    onclick: move |_| hide_v1.set(!hide_v1()),
                    "Hide v1"
                }
            }
            div { class: "pz-status-bar",
                span { id: "pz-status", class: "pz-readout", "{status_text}" }
                span { id: "pz-hits", class: "pz-readout", "{hits_text}" }
            }
            div {
                id: "pz-viewport",
                class: "pz-viewport",
                role: "region",
                aria_label: "Pan and zoom viewport",
                tabindex: "0",
                onpointerdown: move |evt: Event<PointerData>| {
                    let coords = evt.client_coordinates();
                    drag_start.set(Some((coords.x, coords.y, pan_x(), pan_y())));
                },
                onpointermove: move |evt: Event<PointerData>| {
                    if let Some((sx, sy, ox, oy)) = drag_start() {
                        let coords = evt.client_coordinates();
                        pan_x.set(ox + (coords.x - sx));
                        pan_y.set(oy + (coords.y - sy));
                    }
                },
                onpointerup: move |_| {
                    drag_start.set(None);
                },
                onwheel: move |evt: Event<WheelData>| {
                    evt.prevent_default();
                    let dy = match evt.delta() {
                        dioxus_elements::geometry::WheelDelta::Pixels(d) => d.y,
                        dioxus_elements::geometry::WheelDelta::Lines(d) => d.y * 16.0,
                        dioxus_elements::geometry::WheelDelta::Pages(d) => d.y * 400.0,
                    };
                    if dy == 0.0 {
                        return;
                    }
                    let factor = if dy > 0.0 { 2.0 } else { 0.5 };
                    let old_zoom = zoom();
                    let new_zoom = (old_zoom * factor).clamp(0.25, 4.0);
                    if (new_zoom - old_zoom).abs() < f64::EPSILON {
                        return;
                    }
                    let cursor = evt.client_coordinates();
                    // Viewport sits horizontally centred inside 800px (`left = 50px`) and below
                    // the shell header + toolbar (`top ~ 96px`). Anchoring around viewport-local
                    // coordinates keeps the hovered world point stationary as zoom changes.
                    let vx = (cursor.x - 50.0).clamp(0.0, 700.0);
                    let vy = (cursor.y - 96.0).clamp(0.0, 440.0);
                    let wx = (vx - pan_x()) / old_zoom;
                    let wy = (vy - pan_y()) / old_zoom;
                    pan_x.set(vx - wx * new_zoom);
                    pan_y.set(vy - wy * new_zoom);
                    zoom.set(new_zoom);
                },
                onkeydown: move |evt: Event<KeyboardData>| {
                    match evt.key() {
                        Key::Character(ref ch) if ch == "+" || ch == "=" => apply_zoom_in(),
                        Key::Character(ref ch) if ch == "-" => apply_zoom_out(),
                        Key::Character(ref ch) if ch == "0" => apply_reset(),
                        _ => {}
                    }
                },
                div {
                    id: "pz-world",
                    class: "pz-world",
                    style: "transform-origin: 0 0; transform: {world_transform};",
                    for (i, x, y, w, h) in nodes {
                        button {
                            key: "{i}",
                            id: "pz-node-{i}",
                            class: if i < 6 { "pz-node" } else { "pz-node pz-node-compact" },
                            style: "left: {x}px; top: {y}px; width: {w}px; height: {h}px;",
                            onpointerdown: move |evt: Event<PointerData>| evt.stop_propagation(),
                            onclick: move |_| {
                                hits.set(hits() + 1);
                                last_hit.set(format!("pz-node-{i}"));
                            },
                            "N{i}"
                        }
                    }
                    object {
                        id: "pz-canvas",
                        class: "pz-canvas",
                        role: "group",
                        aria_label: "Pan and zoom canvas",
                        tabindex: "0",
                        "data": canvas,
                        "data-disable-v1": if disable_v1() { "1" } else { "0" },
                        "data-hide-v1": if hide_v1() { "1" } else { "0" },
                        "data-reset-seq": "{reset_seq()}",
                        onpointerdown: move |evt: Event<PointerData>| evt.stop_propagation(),
                        onpointermove: move |evt: Event<PointerData>| evt.stop_propagation(),
                        onpointerup: move |evt: Event<PointerData>| evt.stop_propagation(),
                    }
                    if cover_v0() {
                        div {
                            id: "pz-cover",
                            class: "pz-cover",
                            aria_hidden: "true",
                        }
                    }
                }
            }
        }
    }
}

const PZ_CSS: &str = r#"
.pz-root {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 4px;
    width: 100%;
    height: 100%;
    padding: 4px 16px;
    background-color: #f5f5f5;
    font-family: sans-serif;
}

.pz-toolbar {
    display: flex;
    flex-direction: row;
    align-items: center;
    gap: 6px;
    width: 700px;
}

.pz-status-bar {
    display: flex;
    flex-direction: row;
    align-items: center;
    gap: 8px;
    width: 700px;
}

.pz-btn {
    font-size: 12px;
    font-weight: 500;
    color: #ffffff;
    background-color: #3a5ce5;
    border: none;
    border-radius: 4px;
    padding: 4px 8px;
    cursor: pointer;
    white-space: nowrap;
}

.pz-btn:hover {
    background-color: #2a4cd3;
}

.pz-readout {
    font-size: 12px;
    color: #1a1a1a;
    background-color: #ffffff;
    border: 1px solid #cccccc;
    border-radius: 4px;
    padding: 3px 6px;
    white-space: nowrap;
}

.pz-viewport {
    position: relative;
    box-sizing: content-box;
    width: 700px;
    height: 440px;
    overflow: hidden;
    background-color: #ffffff;
    border: 2px solid #3a5ce5;
}

.pz-world {
    position: absolute;
    left: 0;
    top: 0;
    width: 700px;
    height: 440px;
}

.pz-node {
    position: absolute;
    font-size: 12px;
    font-weight: 600;
    color: #ffffff;
    background-color: #3a5ce5;
    border: none;
    border-radius: 4px;
    cursor: pointer;
}

.pz-node-compact {
    font-size: 9px;
    padding: 0;
}

.pz-canvas {
    position: absolute;
    left: 20px;
    top: 112px;
    display: block;
    box-sizing: content-box;
    width: 220px;
    height: 90px;
    padding: 4px;
    border: 2px solid #3a5ce5;
    background-color: #ffffff;
}

.pz-cover {
    position: absolute;
    left: 26px;
    top: 118px;
    width: 80px;
    height: 48px;
    z-index: 10;
    background-color: #1a1a1a;
}
"#;
