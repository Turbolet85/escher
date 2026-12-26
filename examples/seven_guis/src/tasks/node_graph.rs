use std::sync::{Arc, Mutex, PoisonError};

use anyrender::{AntiAliasing, PaintScene as _};
use blitz_dom::node::ComputedStyles;
use blitz_dom::{BoundingRect, VirtualNodeDeclaration, VirtualNodeRole};
use dioxus_native::prelude::*;
use dioxus_native::{CustomWidgetAttr, Widget};
use peniko::kurbo::{Affine, BezPath, Circle, Point, Rect, Stroke, Vec2};
use peniko::{Color, Fill};

use super::{use_graph_signal, writes};

/// Width of `.ng-canvas`'s border in CSS px; `element_coordinates()` is relative to the border box
/// while the custom widget paints in its content box.
const CANVAS_BORDER: f64 = 2.0;

/// Width of `.ng-canvas`'s content box in CSS px (`700px` border box minus `2px` border per side).
const CANVAS_WIDTH: f64 = 696.0;

/// Height of `.ng-canvas`'s content box in CSS px (`400px` border box minus `2px` border per side).
const CANVAS_HEIGHT: f64 = 396.0;

const NODE_WIDTH: f64 = 96.0;
const NODE_HEIGHT: f64 = 48.0;
const PORT_SIZE: f64 = 16.0;
const PORT_RADIUS: f64 = 6.5;

const MIN_ZOOM: f64 = 0.5;
const MAX_ZOOM: f64 = 2.0;
const ZOOM_STEP: f64 = 1.25;
const KEY_STEP_PX: f64 = 20.0;
const INITIAL_WIRE_COUNT: usize = 3;

const AUX_WIRE_FROM: &str = "port-src-out";
const AUX_WIRE_TO: &str = "port-merge-in-b";

const CANVAS_BG: Color = Color::from_rgb8(0xff, 0xff, 0xff);
const NODE_FILL: Color = Color::from_rgba8(58, 92, 229, 36);
const NODE_SELECTED_FILL: Color = Color::from_rgba8(58, 92, 229, 92);
const NODE_STROKE: Color = Color::from_rgb8(0x3a, 0x5c, 0xe5);
const PORT_IN_FILL: Color = Color::from_rgb8(0xff, 0xff, 0xff);
const PORT_OUT_FILL: Color = Color::from_rgb8(0x3a, 0x5c, 0xe5);
const PORT_STROKE: Color = Color::from_rgb8(0x3a, 0x5c, 0xe5);
const WIRE_STROKE: Color = Color::from_rgb8(0x2a, 0x4c, 0xd3);
const PREVIEW_WIRE_STROKE: Color = Color::from_rgba8(42, 76, 211, 160);
const LABEL_COLOR: Color = Color::from_rgb8(0x1a, 0x1a, 0x1a);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PortKind {
    Input,
    Output,
}

#[derive(Clone, Copy, Debug)]
struct PortSpec {
    key: &'static str,
    name: &'static str,
    node_idx: usize,
    kind: PortKind,
    offset_x: f64,
    offset_y: f64,
}

const PORTS: [PortSpec; 7] = [
    PortSpec {
        key: "port-src-out",
        name: "Source output port",
        node_idx: 0,
        kind: PortKind::Output,
        offset_x: NODE_WIDTH,
        offset_y: 16.0,
    },
    PortSpec {
        key: "port-filter-in",
        name: "Filter input port",
        node_idx: 1,
        kind: PortKind::Input,
        offset_x: -PORT_SIZE,
        offset_y: 16.0,
    },
    PortSpec {
        key: "port-filter-out",
        name: "Filter output port",
        node_idx: 1,
        kind: PortKind::Output,
        offset_x: NODE_WIDTH,
        offset_y: 16.0,
    },
    PortSpec {
        key: "port-merge-in-a",
        name: "Merge input A port",
        node_idx: 2,
        kind: PortKind::Input,
        offset_x: -PORT_SIZE,
        offset_y: 4.0,
    },
    PortSpec {
        key: "port-merge-in-b",
        name: "Merge input B port",
        node_idx: 2,
        kind: PortKind::Input,
        offset_x: -PORT_SIZE,
        offset_y: 28.0,
    },
    PortSpec {
        key: "port-merge-out",
        name: "Merge output port",
        node_idx: 2,
        kind: PortKind::Output,
        offset_x: NODE_WIDTH,
        offset_y: 16.0,
    },
    PortSpec {
        key: "port-out-in",
        name: "Output input port",
        node_idx: 3,
        kind: PortKind::Input,
        offset_x: -PORT_SIZE,
        offset_y: 16.0,
    },
];

#[derive(Clone, Debug)]
struct GraphNode {
    key: &'static str,
    title: &'static str,
    name: &'static str,
    x: f64,
    y: f64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Wire {
    from: &'static str,
    to: &'static str,
}

#[derive(Clone, Debug)]
enum DragMode {
    MoveNode {
        node_idx: usize,
        grab_offset_world: (f64, f64),
    },
    PullWire {
        from_port_key: &'static str,
        cursor_world: (f64, f64),
    },
    PanSurface {
        start_local: (f64, f64),
        start_pan: (f64, f64),
    },
}

#[derive(Clone, Debug)]
struct GraphState {
    nodes: [GraphNode; 4],
    wires: Vec<Wire>,
    pan_x: f64,
    pan_y: f64,
    zoom: f64,
    selected_node: usize,
    active_drag: Option<DragMode>,
    revision: u64,
}

impl GraphState {
    fn initial() -> Self {
        Self {
            nodes: [
                GraphNode {
                    key: "node-src",
                    title: "Source",
                    name: "Source node",
                    x: 24.0,
                    y: 48.0,
                },
                GraphNode {
                    key: "node-filter",
                    title: "Filter",
                    name: "Filter node",
                    x: 168.0,
                    y: 40.0,
                },
                GraphNode {
                    key: "node-merge",
                    title: "Merge",
                    name: "Merge node",
                    x: 220.0,
                    y: 224.0,
                },
                GraphNode {
                    key: "node-out",
                    title: "Output",
                    name: "Output node",
                    x: 392.0,
                    y: 128.0,
                },
            ],
            wires: vec![
                Wire {
                    from: "port-src-out",
                    to: "port-filter-in",
                },
                Wire {
                    from: "port-filter-out",
                    to: "port-merge-in-a",
                },
                Wire {
                    from: "port-merge-out",
                    to: "port-out-in",
                },
            ],
            pan_x: 0.0,
            pan_y: 0.0,
            zoom: 1.0,
            selected_node: 0,
            active_drag: None,
            revision: 0,
        }
    }

    fn world_to_canvas(&self, wx: f64, wy: f64) -> (f64, f64) {
        (wx * self.zoom + self.pan_x, wy * self.zoom + self.pan_y)
    }

    fn canvas_to_world(&self, cx: f64, cy: f64) -> (f64, f64) {
        ((cx - self.pan_x) / self.zoom, (cy - self.pan_y) / self.zoom)
    }

    fn node_world_rect(&self, node_idx: usize) -> BoundingRect {
        let node = &self.nodes[node_idx];
        BoundingRect {
            x: node.x,
            y: node.y,
            width: NODE_WIDTH,
            height: NODE_HEIGHT,
        }
    }

    fn port_world_rect(&self, port: &PortSpec) -> BoundingRect {
        let node = &self.nodes[port.node_idx];
        BoundingRect {
            x: node.x + port.offset_x,
            y: node.y + port.offset_y,
            width: PORT_SIZE,
            height: PORT_SIZE,
        }
    }

    fn port_world_centre(&self, key: &str) -> Option<(f64, f64)> {
        let port = PORTS.iter().find(|p| p.key == key)?;
        let rect = self.port_world_rect(port);
        Some((rect.x + rect.width / 2.0, rect.y + rect.height / 2.0))
    }

    fn world_rect_to_canvas(&self, rect: BoundingRect) -> BoundingRect {
        let (x, y) = self.world_to_canvas(rect.x, rect.y);
        BoundingRect {
            x,
            y,
            width: rect.width * self.zoom,
            height: rect.height * self.zoom,
        }
    }

    fn hit_port(&self, wx: f64, wy: f64) -> Option<&'static PortSpec> {
        PORTS.iter().rev().find(|port| {
            let r = self.port_world_rect(port);
            wx >= r.x && wx <= r.x + r.width && wy >= r.y && wy <= r.y + r.height
        })
    }

    fn hit_node(&self, wx: f64, wy: f64) -> Option<usize> {
        self.nodes.iter().enumerate().rev().find_map(|(idx, node)| {
            let inside = wx >= node.x
                && wx <= node.x + NODE_WIDTH
                && wy >= node.y
                && wy <= node.y + NODE_HEIGHT;
            inside.then_some(idx)
        })
    }

    fn toggle_aux_wire(&mut self) {
        if let Some(pos) = self
            .wires
            .iter()
            .position(|w| w.from == AUX_WIRE_FROM && w.to == AUX_WIRE_TO)
        {
            self.wires.remove(pos);
        } else {
            self.wires.push(Wire {
                from: AUX_WIRE_FROM,
                to: AUX_WIRE_TO,
            });
        }
    }

    fn bump(&mut self) -> u64 {
        self.revision = self.revision.saturating_add(1);
        self.revision
    }

    fn status_text(&self) -> String {
        let norm = |v: f64| if v.abs() < 0.005 { 0.0 } else { v };
        format!(
            "nodes={} wires={} selected={} pan=({:.0},{:.0}) zoom={:.2}",
            self.nodes.len(),
            self.wires.len(),
            self.nodes[self.selected_node].key,
            norm(self.pan_x),
            norm(self.pan_y),
            self.zoom,
        )
    }
}

fn clamp_to_canvas(rect: BoundingRect) -> Option<BoundingRect> {
    let left = rect.x.max(0.0);
    let top = rect.y.max(0.0);
    let right = (rect.x + rect.width).min(CANVAS_WIDTH);
    let bottom = (rect.y + rect.height).min(CANVAS_HEIGHT);
    (right > left && bottom > top).then_some(BoundingRect {
        x: left,
        y: top,
        width: right - left,
        height: bottom - top,
    })
}

fn wire_bezier(p0: (f64, f64), p1: (f64, f64), zoom: f64) -> BezPath {
    let dx = ((p1.0 - p0.0).abs() * 0.45).max(36.0 * zoom);
    let mut path = BezPath::new();
    path.move_to(Point::new(p0.0, p0.1));
    path.curve_to(
        Point::new(p0.0 + dx, p0.1),
        Point::new(p1.0 - dx, p1.1),
        Point::new(p1.0, p1.1),
    );
    path
}

type Fonts = Arc<Mutex<parley::FontContext>>;

struct NodeGraphCanvas {
    state: Arc<Mutex<GraphState>>,
    fonts: Option<Fonts>,
    layouts: parley::LayoutContext<()>,
}

impl NodeGraphCanvas {
    fn new(state: Arc<Mutex<GraphState>>) -> Self {
        Self {
            state,
            fonts: None,
            layouts: parley::LayoutContext::new(),
        }
    }

    /// Draws `text` centred at `centre` in canvas-local CSS px, snapping glyph origins to whole
    /// device pixels with `Affine::IDENTITY` for cross-OS determinism and skipping labels whose
    /// laid-out box would cross outside `[2..CANVAS_WIDTH - 2, 2..CANVAS_HEIGHT - 2]`.
    fn draw_label(
        &mut self,
        scene: &mut anyrender::Scene,
        fonts: &mut parley::FontContext,
        scale: f64,
        font_size: f32,
        centre: (f64, f64),
        text: &str,
    ) {
        let mut builder = self.layouts.ranged_builder(fonts, text, 1.0, true);
        builder.push_default(parley::StyleProperty::FontSize(font_size));
        builder.push_default(parley::GenericFamily::SansSerif);
        let mut layout = builder.build(text);
        layout.break_all_lines(None);
        let width = f64::from(layout.width());
        let height = f64::from(layout.height());
        let origin = (centre.0 - width / 2.0, centre.1 - height / 2.0);
        if origin.0 < 2.0
            || origin.0 + width > CANVAS_WIDTH - 2.0
            || origin.1 < 2.0
            || origin.1 + height > CANVAS_HEIGHT - 2.0
        {
            return;
        }
        for line in layout.lines() {
            for item in line.items() {
                if let parley::PositionedLayoutItem::GlyphRun(glyphs) = item {
                    let run = glyphs.run();
                    scene.draw_glyphs(
                        run.font(),
                        run.font_size() * scale as f32,
                        anyrender::GlyphPixelSnap::Hinted,
                        &[],
                        Vec2::default(),
                        Fill::NonZero,
                        &anyrender::Paint::from(LABEL_COLOR),
                        1.0,
                        Affine::IDENTITY,
                        None,
                        glyphs.positioned_glyphs().map(|g| anyrender::Glyph {
                            id: g.id as _,
                            x: (scale * (origin.0 + f64::from(g.x))).round() as f32,
                            y: (scale * (origin.1 + f64::from(g.y))).round() as f32,
                        }),
                        AntiAliasing::Enabled,
                    );
                }
            }
        }
    }
}

impl Widget for NodeGraphCanvas {
    fn fonts(&mut self, fonts: &Fonts) {
        self.fonts = Some(Arc::clone(fonts));
    }

    fn paint(
        &mut self,
        _ctx: &mut dyn anyrender::RenderContext,
        _styles: &ComputedStyles,
        width: u32,
        height: u32,
        scale: f64,
    ) -> anyrender::Scene {
        let snapshot = self
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();

        let mut scene = anyrender::Scene::new();
        let transform = Affine::scale(scale);
        scene.push_clip_layer(
            Fill::NonZero,
            Affine::IDENTITY,
            &Rect::new(0.0, 0.0, f64::from(width), f64::from(height)),
        );
        scene.fill(
            Fill::NonZero,
            transform,
            CANVAS_BG,
            None,
            &Rect::new(0.0, 0.0, CANVAS_WIDTH, CANVAS_HEIGHT),
            AntiAliasing::Enabled,
        );

        let wire_stroke = Stroke::new((2.25 * snapshot.zoom).clamp(1.25, 4.0));
        for wire in &snapshot.wires {
            if let (Some(w0), Some(w1)) = (
                snapshot.port_world_centre(wire.from),
                snapshot.port_world_centre(wire.to),
            ) {
                let p0 = snapshot.world_to_canvas(w0.0, w0.1);
                let p1 = snapshot.world_to_canvas(w1.0, w1.1);
                let path = wire_bezier(p0, p1, snapshot.zoom);
                scene.stroke(
                    &wire_stroke,
                    transform,
                    WIRE_STROKE,
                    None,
                    &path,
                    AntiAliasing::Enabled,
                );
            }
        }

        if let Some(DragMode::PullWire {
            from_port_key,
            cursor_world,
        }) = &snapshot.active_drag
            && let Some(w0) = snapshot.port_world_centre(from_port_key)
        {
            let p0 = snapshot.world_to_canvas(w0.0, w0.1);
            let p1 = snapshot.world_to_canvas(cursor_world.0, cursor_world.1);
            let path = wire_bezier(p0, p1, snapshot.zoom);
            scene.stroke(
                &wire_stroke,
                transform,
                PREVIEW_WIRE_STROKE,
                None,
                &path,
                AntiAliasing::Enabled,
            );
        }

        let border_stroke = Stroke::new((2.0 * snapshot.zoom).clamp(1.0, 3.5));
        for (idx, _node) in snapshot.nodes.iter().enumerate() {
            let r = snapshot.world_rect_to_canvas(snapshot.node_world_rect(idx));
            let rect = Rect::new(r.x, r.y, r.x + r.width, r.y + r.height);
            let fill = if idx == snapshot.selected_node {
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
                &border_stroke,
                transform,
                NODE_STROKE,
                None,
                &rect,
                AntiAliasing::Enabled,
            );
        }

        let port_stroke = Stroke::new((1.75 * snapshot.zoom).clamp(1.0, 3.0));
        for port in &PORTS {
            let r = snapshot.world_rect_to_canvas(snapshot.port_world_rect(port));
            let centre = (r.x + r.width / 2.0, r.y + r.height / 2.0);
            let disc = Circle::new(centre, PORT_RADIUS * snapshot.zoom);
            let fill = match port.kind {
                PortKind::Input => PORT_IN_FILL,
                PortKind::Output => PORT_OUT_FILL,
            };
            scene.fill(
                Fill::NonZero,
                transform,
                fill,
                None,
                &disc,
                AntiAliasing::Enabled,
            );
            scene.stroke(
                &port_stroke,
                transform,
                PORT_STROKE,
                None,
                &disc,
                AntiAliasing::Enabled,
            );
        }

        if let Some(fonts) = self.fonts.clone() {
            let mut fonts = fonts.lock().unwrap_or_else(PoisonError::into_inner);
            let font_size = (12.0 * snapshot.zoom as f32).clamp(8.0, 18.0);
            for (idx, node) in snapshot.nodes.iter().enumerate() {
                let r = snapshot.world_rect_to_canvas(snapshot.node_world_rect(idx));
                let centre = (r.x + r.width / 2.0, r.y + r.height / 2.0);
                self.draw_label(&mut scene, &mut fonts, scale, font_size, centre, node.title);
            }
        }

        scene.pop_layer();
        scene
    }

    fn virtual_nodes(&self) -> Vec<VirtualNodeDeclaration> {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let mut out = Vec::with_capacity(state.nodes.len() + PORTS.len());
        for (idx, node) in state.nodes.iter().enumerate() {
            let canvas_rect = state.world_rect_to_canvas(state.node_world_rect(idx));
            if let Some(region) = clamp_to_canvas(canvas_rect) {
                out.push(VirtualNodeDeclaration {
                    key: node.key.to_string(),
                    role: VirtualNodeRole::Button,
                    name: node.name.to_string(),
                    region,
                    disabled: false,
                    selected: Some(idx == state.selected_node),
                });
            }
        }
        for port in &PORTS {
            let canvas_rect = state.world_rect_to_canvas(state.port_world_rect(port));
            if let Some(region) = clamp_to_canvas(canvas_rect) {
                out.push(VirtualNodeDeclaration {
                    key: port.key.to_string(),
                    role: VirtualNodeRole::Button,
                    name: port.name.to_string(),
                    region,
                    disabled: false,
                    selected: None,
                });
            }
        }
        out
    }
}

const WRITERS: &[dioxus_native::DeclaredWrite] = &[
    writes("ng-canvas", "pointerdown"),
    writes("ng-canvas", "pointermove"),
    writes("ng-canvas", "pointerup"),
    writes("ng-canvas", "wheel"),
    writes("ng-canvas", "keydown"),
    writes("ng-select-next", "click"),
    writes("ng-wire-toggle", "click"),
    writes("ng-zoom-in", "click"),
    writes("ng-zoom-out", "click"),
    writes("ng-reset", "click"),
];

#[component]
pub fn NodeGraphPage() -> Element {
    let graph_state = use_hook(|| Arc::new(Mutex::new(GraphState::initial())));
    let canvas = use_hook(|| CustomWidgetAttr::new(NodeGraphCanvas::new(Arc::clone(&graph_state))));
    let mut revision: Signal<u64> = use_graph_signal("revision", WRITERS, || 0);

    let rev = revision();
    let status_text = graph_state
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .status_text();

    let state_select = Arc::clone(&graph_state);
    let state_wire = Arc::clone(&graph_state);
    let state_zoom_in = Arc::clone(&graph_state);
    let state_zoom_out = Arc::clone(&graph_state);
    let state_reset = Arc::clone(&graph_state);
    let state_down = Arc::clone(&graph_state);
    let state_move = Arc::clone(&graph_state);
    let state_up = Arc::clone(&graph_state);
    let state_wheel = Arc::clone(&graph_state);
    let state_key = Arc::clone(&graph_state);

    rsx! {
        div { class: "ng-root",
            style { {NG_CSS} }
            div { class: "ng-toolbar",
                button {
                    id: "ng-select-next",
                    class: "ng-btn",
                    onclick: move |_| {
                        let next_rev = {
                            let mut st = state_select
                                .lock()
                                .unwrap_or_else(PoisonError::into_inner);
                            st.selected_node = (st.selected_node + 1) % st.nodes.len();
                            st.bump()
                        };
                        revision.set(next_rev);
                    },
                    "Next Node"
                }
                button {
                    id: "ng-wire-toggle",
                    class: "ng-btn",
                    onclick: move |_| {
                        let next_rev = {
                            let mut st = state_wire
                                .lock()
                                .unwrap_or_else(PoisonError::into_inner);
                            st.toggle_aux_wire();
                            st.bump()
                        };
                        revision.set(next_rev);
                    },
                    "Toggle Wire"
                }
                button {
                    id: "ng-zoom-in",
                    class: "ng-btn",
                    onclick: move |_| {
                        let next_rev = {
                            let mut st = state_zoom_in
                                .lock()
                                .unwrap_or_else(PoisonError::into_inner);
                            st.zoom = (st.zoom * ZOOM_STEP).min(MAX_ZOOM);
                            st.bump()
                        };
                        revision.set(next_rev);
                    },
                    "Zoom +"
                }
                button {
                    id: "ng-zoom-out",
                    class: "ng-btn",
                    onclick: move |_| {
                        let next_rev = {
                            let mut st = state_zoom_out
                                .lock()
                                .unwrap_or_else(PoisonError::into_inner);
                            st.zoom = (st.zoom / ZOOM_STEP).max(MIN_ZOOM);
                            st.bump()
                        };
                        revision.set(next_rev);
                    },
                    "Zoom -"
                }
                button {
                    id: "ng-reset",
                    class: "ng-btn",
                    onclick: move |_| {
                        let next_rev = {
                            let mut st = state_reset
                                .lock()
                                .unwrap_or_else(PoisonError::into_inner);
                            let prev_rev = st.revision;
                            *st = GraphState::initial();
                            st.revision = prev_rev;
                            st.bump()
                        };
                        revision.set(next_rev);
                    },
                    "Reset"
                }
            }
            div { class: "ng-status-bar",
                span { id: "ng-status", class: "ng-status", "{status_text}" }
            }
            object {
                id: "ng-canvas",
                class: "ng-canvas",
                role: "group",
                aria_label: "Node graph canvas",
                tabindex: "0",
                "data": canvas,
                "data-rev": "{rev}",
                onpointerdown: move |evt: Event<PointerData>| {
                    let ec = evt.element_coordinates();
                    let local_x = ec.x - CANVAS_BORDER;
                    let local_y = ec.y - CANVAS_BORDER;
                    let next_rev = {
                        let mut st = state_down
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner);
                        let (wx, wy) = st.canvas_to_world(local_x, local_y);
                        if let Some(port) = st.hit_port(wx, wy) {
                            match port.kind {
                                PortKind::Output => {
                                    st.selected_node = port.node_idx;
                                    st.active_drag = Some(DragMode::PullWire {
                                        from_port_key: port.key,
                                        cursor_world: (wx, wy),
                                    });
                                }
                                PortKind::Input => {
                                    st.selected_node = port.node_idx;
                                    st.active_drag = None;
                                }
                            }
                        } else if let Some(node_idx) = st.hit_node(wx, wy) {
                            let node_x = st.nodes[node_idx].x;
                            let node_y = st.nodes[node_idx].y;
                            st.selected_node = node_idx;
                            st.active_drag = Some(DragMode::MoveNode {
                                node_idx,
                                grab_offset_world: (wx - node_x, wy - node_y),
                            });
                        } else {
                            let start_pan = (st.pan_x, st.pan_y);
                            st.active_drag = Some(DragMode::PanSurface {
                                start_local: (local_x, local_y),
                                start_pan,
                            });
                        }
                        st.bump()
                    };
                    revision.set(next_rev);
                },
                onpointermove: move |evt: Event<PointerData>| {
                    let ec = evt.element_coordinates();
                    let local_x = ec.x - CANVAS_BORDER;
                    let local_y = ec.y - CANVAS_BORDER;
                    let next_rev = {
                        let mut st = state_move
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner);
                        let (wx, wy) = st.canvas_to_world(local_x, local_y);
                        match st.active_drag.clone() {
                            Some(DragMode::MoveNode {
                                node_idx,
                                grab_offset_world,
                            }) => {
                                st.nodes[node_idx].x = wx - grab_offset_world.0;
                                st.nodes[node_idx].y = wy - grab_offset_world.1;
                                Some(st.bump())
                            }
                            Some(DragMode::PullWire { from_port_key, .. }) => {
                                st.active_drag = Some(DragMode::PullWire {
                                    from_port_key,
                                    cursor_world: (wx, wy),
                                });
                                Some(st.bump())
                            }
                            Some(DragMode::PanSurface {
                                start_local,
                                start_pan,
                            }) => {
                                st.pan_x = start_pan.0 + (local_x - start_local.0);
                                st.pan_y = start_pan.1 + (local_y - start_local.1);
                                Some(st.bump())
                            }
                            None => None,
                        }
                    };
                    if let Some(r) = next_rev {
                        revision.set(r);
                    }
                },
                onpointerup: move |evt: Event<PointerData>| {
                    let ec = evt.element_coordinates();
                    let local_x = ec.x - CANVAS_BORDER;
                    let local_y = ec.y - CANVAS_BORDER;
                    let next_rev = {
                        let mut st = state_up
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner);
                        let drag = st.active_drag.take();
                        if let Some(DragMode::PullWire { from_port_key, .. }) = drag {
                            let (wx, wy) = st.canvas_to_world(local_x, local_y);
                            let from_node = PORTS
                                .iter()
                                .find(|p| p.key == from_port_key)
                                .map(|p| p.node_idx);
                            if let Some(target) = st.hit_port(wx, wy)
                                && target.kind == PortKind::Input
                                && Some(target.node_idx) != from_node
                                && !st
                                    .wires
                                    .iter()
                                    .any(|w| w.from == from_port_key && w.to == target.key)
                            {
                                st.wires.push(Wire {
                                    from: from_port_key,
                                    to: target.key,
                                });
                            }
                        }
                        drag.map(|_| st.bump())
                    };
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
                    if dy == 0.0 {
                        return;
                    }
                    let next_rev = {
                        let mut st = state_wheel
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner);
                        if dy < 0.0 {
                            st.zoom = (st.zoom * ZOOM_STEP).min(MAX_ZOOM);
                        } else {
                            st.zoom = (st.zoom / ZOOM_STEP).max(MIN_ZOOM);
                        }
                        st.bump()
                    };
                    revision.set(next_rev);
                },
                onkeydown: move |evt: Event<KeyboardData>| {
                    let shift = evt.modifiers().shift();
                    let next_rev = {
                        let mut st = state_key
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner);
                        let mut changed = true;
                        match evt.key() {
                            Key::ArrowLeft if shift => st.pan_x -= KEY_STEP_PX,
                            Key::ArrowRight if shift => st.pan_x += KEY_STEP_PX,
                            Key::ArrowUp if shift => st.pan_y -= KEY_STEP_PX,
                            Key::ArrowDown if shift => st.pan_y += KEY_STEP_PX,
                            Key::ArrowLeft => {
                                let idx = st.selected_node;
                                st.nodes[idx].x -= KEY_STEP_PX;
                            }
                            Key::ArrowRight => {
                                let idx = st.selected_node;
                                st.nodes[idx].x += KEY_STEP_PX;
                            }
                            Key::ArrowUp => {
                                let idx = st.selected_node;
                                st.nodes[idx].y -= KEY_STEP_PX;
                            }
                            Key::ArrowDown => {
                                let idx = st.selected_node;
                                st.nodes[idx].y += KEY_STEP_PX;
                            }
                            Key::Home => {
                                let len = st.nodes.len();
                                st.selected_node = (st.selected_node + len - 1) % len;
                            }
                            Key::End => {
                                st.selected_node = (st.selected_node + 1) % st.nodes.len();
                            }
                            Key::Enter => {
                                st.toggle_aux_wire();
                            }
                            Key::Delete | Key::Backspace => {
                                if st.wires.len() > INITIAL_WIRE_COUNT {
                                    st.wires.pop();
                                } else {
                                    changed = false;
                                }
                            }
                            Key::Escape => {
                                if st.active_drag.take().is_none() {
                                    changed = false;
                                }
                            }
                            _ => changed = false,
                        }
                        changed.then(|| st.bump())
                    };
                    if let Some(r) = next_rev {
                        revision.set(r);
                    }
                },
            }
        }
    }
}

const NG_CSS: &str = r#"
.ng-root {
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

.ng-toolbar {
    display: flex;
    flex-direction: row;
    align-items: center;
    gap: 8px;
    width: 700px;
}

.ng-status-bar {
    display: flex;
    flex-direction: row;
    align-items: center;
    width: 700px;
}

.ng-btn {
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

.ng-btn:hover {
    background-color: #2a4cd3;
}

.ng-btn:active {
    background-color: #1f3fc1;
}

.ng-status {
    font-size: 12px;
    color: #1a1a1a;
    background-color: #ffffff;
    border: 1px solid #cccccc;
    border-radius: 4px;
    padding: 3px 8px;
    white-space: nowrap;
}

.ng-canvas {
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
