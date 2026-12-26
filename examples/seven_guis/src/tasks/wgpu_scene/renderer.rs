//! Offscreen WGSL renderer for the interactive WGPU scene stand task.
//!
//! Renders six quads (backdrop, stage frame, selection halo, and three interactive shapes) in a
//! single tracked render pass (`passes == 1`, `draws == 6`, `OffscreenFormat::Rgba8Unorm`). On
//! adapter-less hosts, [`WgpuSceneSource::Unavailable`] returns
//! [`OffscreenReadbackError::GpuInternalError`] so `canvas` and `screenshot` refuse cleanly as
//! `Cause::RenderFailed`.

use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

use blitz_dom::BoundingRect;
use blitz_test_harness::{
    AdapterClass, AdapterPolicy, AdapterSummary, BackendKind, HeadlessWgpuContext,
    HeadlessWgpuOptions, OffscreenFormat, OffscreenReadbackError, Raster, RenderPassStats,
    TrackedCommandEncoder, TrackedOffscreenWgpuSource, ViewportCamera2d, ViewportFrameSource,
    WgpuViewportOptions, wgpu,
};

use super::{STAGE_RECT, WgpuSceneState};

const QUAD_COUNT: u32 = 6;
const VERTS_PER_QUAD: u32 = 6;
const VERTEX_STRIDE: u64 = 24;
const VERTEX_BUFFER_BYTES: usize = (QUAD_COUNT * VERTS_PER_QUAD) as usize * VERTEX_STRIDE as usize;
const HALO_PAD: f64 = 6.0;

const SCENE_WGSL: &str = r#"
struct VertexIn { @location(0) pos: vec2<f32>, @location(1) color: vec4<f32> };
struct VertexOut { @builtin(position) pos: vec4<f32>, @location(0) color: vec4<f32> };
@vertex fn vs_main(i: VertexIn) -> VertexOut { return VertexOut(vec4<f32>(i.pos, 0.0, 1.0), i.color); }
@fragment fn fs_main(i: VertexOut) -> @location(0) vec4<f32> { return i.color; }
"#;

/// Shader palette mode toggled by the toolbar button or keyboard activation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScenePaletteMode {
    Day,
    Dusk,
}

impl ScenePaletteMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Day => "day",
            Self::Dusk => "dusk",
        }
    }

    pub const fn toggle(self) -> Self {
        match self {
            Self::Day => Self::Dusk,
            Self::Dusk => Self::Day,
        }
    }
}

/// Interactive shape item rendered inside the WGPU scene and exposed as a virtual node.
#[derive(Clone, Copy, Debug)]
pub struct SceneItem {
    pub key: &'static str,
    pub name: &'static str,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub rgba: [f32; 4],
}

impl SceneItem {
    pub const fn world_rect(&self) -> BoundingRect {
        BoundingRect {
            x: self.x,
            y: self.y,
            width: self.width,
            height: self.height,
        }
    }
}

/// Immutable snapshot of scene state read by the offscreen WGSL draw closure.
#[derive(Clone, Debug)]
pub struct SceneRenderSnapshot {
    pub items: [SceneItem; 3],
    pub selected_idx: usize,
    pub palette: ScenePaletteMode,
    pub camera: ViewportCamera2d,
}

struct PaletteColors {
    backdrop: [f32; 4],
    stage: [f32; 4],
    halo: [f32; 4],
    tint: f32,
}

const fn palette_colors(mode: ScenePaletteMode) -> PaletteColors {
    match mode {
        ScenePaletteMode::Day => PaletteColors {
            backdrop: [0.92, 0.94, 0.98, 1.0],
            stage: [1.0, 1.0, 1.0, 1.0],
            halo: [0.23, 0.36, 0.90, 1.0],
            tint: 1.0,
        },
        ScenePaletteMode::Dusk => PaletteColors {
            backdrop: [0.09, 0.12, 0.20, 1.0],
            stage: [0.16, 0.20, 0.31, 1.0],
            halo: [0.96, 0.72, 0.24, 1.0],
            tint: 1.12,
        },
    }
}

fn tinted(rgba: [f32; 4], factor: f32) -> [f32; 4] {
    [
        (rgba[0] * factor).clamp(0.0, 1.0),
        (rgba[1] * factor).clamp(0.0, 1.0),
        (rgba[2] * factor).clamp(0.0, 1.0),
        rgba[3],
    ]
}

fn push_ndc_quad(bytes: &mut Vec<u8>, bounds: [f32; 4], color: [f32; 4]) {
    let [l, t, r, b] = bounds;
    for (x, y) in [(l, b), (r, b), (r, t), (l, b), (r, t), (l, t)] {
        for value in [x, y, color[0], color[1], color[2], color[3]] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
    }
}

fn rect_to_ndc(rect: Option<BoundingRect>, vp_size: (f64, f64)) -> [f32; 4] {
    let Some(r) = rect else {
        return [0.0; 4];
    };
    let (vp_w, vp_h) = vp_size;
    let out = [
        ((r.x / vp_w) * 2.0 - 1.0) as f32,
        (1.0 - (r.y / vp_h) * 2.0) as f32,
        (((r.x + r.width) / vp_w) * 2.0 - 1.0) as f32,
        (1.0 - ((r.y + r.height) / vp_h) * 2.0) as f32,
    ];
    if out.iter().all(|v| v.is_finite()) {
        out
    } else {
        [0.0; 4]
    }
}

fn logical_viewport_size(width: u32, height: u32, scale: f64) -> (f64, f64) {
    let s = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    (
        (f64::from(width) / s).max(1.0),
        (f64::from(height) / s).max(1.0),
    )
}

fn build_scene_vertex_bytes(snapshot: &SceneRenderSnapshot, vp_size: (f64, f64)) -> Vec<u8> {
    let colors = palette_colors(snapshot.palette);
    let mut bytes = Vec::with_capacity(VERTEX_BUFFER_BYTES);

    push_ndc_quad(&mut bytes, [-1.0, 1.0, 1.0, -1.0], colors.backdrop);

    let stage = snapshot.camera.world_rect_to_viewport(STAGE_RECT);
    push_ndc_quad(&mut bytes, rect_to_ndc(stage, vp_size), colors.stage);

    let selected = snapshot.items[snapshot.selected_idx.min(snapshot.items.len() - 1)];
    let halo_world = BoundingRect {
        x: selected.x - HALO_PAD,
        y: selected.y - HALO_PAD,
        width: selected.width + HALO_PAD * 2.0,
        height: selected.height + HALO_PAD * 2.0,
    };
    let halo = snapshot.camera.world_rect_to_viewport(halo_world);
    push_ndc_quad(&mut bytes, rect_to_ndc(halo, vp_size), colors.halo);

    for item in snapshot.items {
        let projected = snapshot.camera.world_rect_to_viewport(item.world_rect());
        push_ndc_quad(
            &mut bytes,
            rect_to_ndc(projected, vp_size),
            tinted(item.rgba, colors.tint),
        );
    }
    bytes
}

struct SceneGpu {
    pipeline: wgpu::RenderPipeline,
    vertex_buffer: wgpu::Buffer,
}

impl SceneGpu {
    fn new(device: &wgpu::Device) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: None,
            source: wgpu::ShaderSource::Wgsl(SCENE_WGSL.into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[],
            immediate_size: 0,
        });
        let attrs = wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x4];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: None,
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: VERTEX_STRIDE,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &attrs,
                })],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: OffscreenFormat::Rgba8Unorm.to_wgpu_format(),
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let vertex_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: VERTEX_BUFFER_BYTES as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            pipeline,
            vertex_buffer,
        }
    }

    fn encode_pass(
        &self,
        queue: &wgpu::Queue,
        encoder: &mut TrackedCommandEncoder<'_>,
        view: &wgpu::TextureView,
        snapshot: &SceneRenderSnapshot,
        vp_size: (f64, f64),
    ) {
        let vertices = build_scene_vertex_bytes(snapshot, vp_size);
        queue.write_buffer(&self.vertex_buffer, 0, &vertices);

        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
        for quad_idx in 0..QUAD_COUNT {
            let start = quad_idx * VERTS_PER_QUAD;
            pass.draw(start..(start + VERTS_PER_QUAD), 0..1);
        }
    }
}

type SceneDrawFn = dyn FnMut(
    &wgpu::Device,
    &wgpu::Queue,
    &mut TrackedCommandEncoder<'_>,
    &wgpu::TextureView,
    u32,
    u32,
    f64,
);

/// Viewport frame source for the interactive WGPU scene stand task.
pub(crate) enum WgpuSceneSource {
    Live(Box<TrackedOffscreenWgpuSource<Box<SceneDrawFn>>>),
    Unavailable,
}

impl WgpuSceneSource {
    /// Initializes a live offscreen WGSL source for `policy`, or falls back to
    /// [`Self::Unavailable`] when no matching WGPU adapter is present on the host.
    pub(crate) fn new(policy: AdapterPolicy, state: Arc<Mutex<WgpuSceneState>>) -> Self {
        let Ok(ctx) = HeadlessWgpuContext::select(HeadlessWgpuOptions {
            policy,
            ..Default::default()
        }) else {
            return Self::Unavailable;
        };
        let ctx = Arc::new(ctx);
        let gpu = SceneGpu::new(ctx.device());
        let draw: Box<SceneDrawFn> =
            Box::new(move |_device, queue, encoder, view, width, height, scale| {
                let snapshot = state
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .render_snapshot();
                let vp_size = logical_viewport_size(width, height, scale);
                gpu.encode_pass(queue, encoder, view, &snapshot, vp_size);
            });
        Self::Live(Box::new(TrackedOffscreenWgpuSource::new(ctx, draw)))
    }

    #[cfg(test)]
    pub(crate) fn unavailable() -> Self {
        Self::Unavailable
    }
}

impl fmt::Debug for WgpuSceneSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Live(source) => f.debug_tuple("Live").field(source).finish(),
            Self::Unavailable => f.write_str("Unavailable"),
        }
    }
}

impl ViewportFrameSource for WgpuSceneSource {
    fn render_frame(
        &mut self,
        width: u32,
        height: u32,
        scale: f64,
        options: &WgpuViewportOptions,
    ) -> Result<Raster, OffscreenReadbackError> {
        match self {
            Self::Live(source) => source.render_frame(width, height, scale, options),
            Self::Unavailable => Err(OffscreenReadbackError::GpuInternalError),
        }
    }

    fn target_allocations(&self) -> u64 {
        match self {
            Self::Live(source) => source.target_allocations(),
            Self::Unavailable => 0,
        }
    }

    fn release_resources(&mut self) {
        if let Self::Live(source) = self {
            source.release_resources();
        }
    }

    fn adapter_summary(&self) -> AdapterSummary {
        match self {
            Self::Live(source) => source.adapter_summary(),
            Self::Unavailable => AdapterSummary {
                class: AdapterClass::Software,
                backend: BackendKind::Other,
            },
        }
    }

    fn last_pass_stats(&self) -> RenderPassStats {
        match self {
            Self::Live(source) => source.last_pass_stats(),
            Self::Unavailable => RenderPassStats::default(),
        }
    }
}

#[cfg(test)]
#[path = "renderer_tests.rs"]
mod tests;
