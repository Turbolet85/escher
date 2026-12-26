//! Shared helpers for headless WGPU integration tests (`harness_wgpu_*.rs`).
//!
//! Provides tracing span/sink capture types, deterministic WGSL shaders and pipeline/pass
//! builders, raster and virtual-node declaration constructors, JSON-RPC framing, and host-sterile
//! assertion helpers. This module holds no test.

#![allow(dead_code)]

use std::io;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use accesskit::Role;
use blitz_dom::{BoundingRect, VirtualNodeDeclaration};
use blitz_test_harness::{
    AdapterPolicy, HeadlessWgpuContext, HeadlessWgpuError, HeadlessWgpuOptions, Raster,
    TrackedCommandEncoder, wgpu,
};
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

pub const MAX_ANSWER_BYTES: usize = 1_048_576;

pub const FORBIDDEN_HOST_TOKENS: &[&str] = &[
    "NVIDIA", "AMD", "Intel", "llvmpipe", "Mesa", "PCI", "NodeId",
];

pub const FORBIDDEN_HOST_TOKENS_STRICT: &[&str] = &[
    "/", "\\", "NVIDIA", "AMD", "Intel", "llvmpipe", "Mesa", "PCI", "NodeId",
];

pub const FORBIDDEN_RECORDING_HOST_TOKENS: &[&str] = &[
    "NVIDIA",
    "AMD",
    "Intel",
    "llvmpipe",
    "Mesa",
    "WARP",
    "Apple M",
    "/home/",
    "/usr/",
    "C:\\",
    "VkDevice",
    "VkShaderModule",
    "NodeId",
];

pub const GRADIENT_WGSL: &str = r#"
struct VertexOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> VertexOut {
    var positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    let pos = positions[index];
    var out: VertexOut;
    out.clip_pos = vec4<f32>(pos, 0.0, 1.0);
    out.uv = vec2<f32>((pos.x + 1.0) * 0.5, (1.0 - pos.y) * 0.5);
    return out;
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    let r = clamp(in.uv.x, 0.0, 1.0);
    let g = clamp(in.uv.y, 0.0, 1.0);
    let b = clamp(1.0 - in.uv.x, 0.0, 1.0);
    return vec4<f32>(r, g, b, 1.0);
}
"#;

pub const TRIANGLE_WGSL: &str = r#"
@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> @builtin(position) vec4<f32> {
    var pos = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    return vec4<f32>(pos[idx], 0.0, 1.0);
}

@fragment
fn fs_main() -> @location(0) vec4<f32> {
    return vec4<f32>(0.2, 0.7, 0.45, 1.0);
}
"#;

pub const INVALID_WGSL: &str = r#"
@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> @builtin(position) vec4<f32> {
    let broken_secret_var: UndefinedType = 42;
    return vec4<f32>(0.0, 0.0, 0.0, 1.0);
}
"#;

pub fn lock_unpoison<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn solid_raster(width: u32, height: u32, rgba: [u8; 4]) -> Raster {
    let mut out = Vec::with_capacity((width * height * 4) as usize);
    for _ in 0..(width * height) {
        out.extend_from_slice(&rgba);
    }
    Raster {
        width,
        height,
        rgba: out,
    }
}

pub fn decl(
    key: &str,
    role: Role,
    name: &str,
    (x, y, width, height): (f64, f64, f64, f64),
    disabled: bool,
    selected: Option<bool>,
) -> VirtualNodeDeclaration {
    VirtualNodeDeclaration {
        key: key.to_string(),
        role,
        name: name.to_string(),
        region: BoundingRect {
            x,
            y,
            width,
            height,
        },
        disabled,
        selected,
    }
}

pub fn point_in_rect(px: f64, py: f64, r: BoundingRect) -> bool {
    px >= r.x && px <= r.x + r.width && py >= r.y && py <= r.y + r.height
}

pub fn rpc(id: usize, method: &str, params: &str) -> String {
    format!(r#"{{"jsonrpc":"2.0","id":{id},"method":"{method}","params":{params}}}"#)
}

#[track_caller]
pub fn assert_single_line_sterile_json(line: &str, forbidden: &[&str], at: &str) {
    assert!(!line.is_empty(), "{at}: json must be non-empty");
    assert!(!line.contains('\n'), "{at}: json must be single-line");
    assert!(!line.contains('\u{1b}'), "{at}: zero ESC bytes");
    assert!(
        line.len() <= MAX_ANSWER_BYTES,
        "{at}: exceeds byte bound ({})",
        line.len()
    );
    for token in forbidden {
        assert!(
            !line.contains(token),
            "{at}: leaked host token {token:?}: {line}"
        );
    }
}

#[track_caller]
pub fn assert_host_sterile_no_adapter_error(err: HeadlessWgpuError) {
    assert_eq!(err, HeadlessWgpuError::NoAdapter);
    let meaning = err.meaning();
    let remedy = err.remedy();
    let display = err.to_string();
    assert!(!meaning.is_empty() && !remedy.is_empty() && meaning != remedy);
    assert!(display.contains(meaning) && display.contains(remedy));
    for text in [meaning, remedy, display.as_str()] {
        assert!(
            !text.contains('/') && !text.contains('\\'),
            "NoAdapter text must remain path-free: {text}"
        );
    }
}

#[track_caller]
pub fn assert_host_sterile_no_adapter(policy: AdapterPolicy) {
    let err = HeadlessWgpuContext::select(HeadlessWgpuOptions {
        policy,
        ..Default::default()
    })
    .expect_err("absent adapter returns NoAdapter");
    assert_host_sterile_no_adapter_error(err);
}

pub fn build_gradient_pipeline(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("viewport-gradient-wgsl"),
        source: wgpu::ShaderSource::Wgsl(GRADIENT_WGSL.into()),
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("viewport-gradient-layout"),
        bind_group_layouts: &[],
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("viewport-gradient-pipeline"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

pub fn record_gradient_pass(
    pipeline: &wgpu::RenderPipeline,
    encoder: &mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
    clear: wgpu::Color,
) {
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("viewport-gradient-pass"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(clear),
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    pass.set_pipeline(pipeline);
    pass.draw(0..3, 0..1);
}

pub fn build_triangle_pipeline(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(TRIANGLE_WGSL.into()),
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: None,
        bind_group_layouts: &[],
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

pub fn record_clear_triangle_pass(
    encoder: &mut TrackedCommandEncoder,
    view: &wgpu::TextureView,
    pipeline: Option<&wgpu::RenderPipeline>,
) {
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
    if let Some(pipe) = pipeline {
        pass.set_pipeline(pipe);
        pass.draw(0..3, 0..1);
    }
}

pub struct SeenSpan {
    pub target: &'static str,
    pub name: &'static str,
    pub parent: Option<usize>,
    pub fields: Vec<(&'static str, String)>,
}

#[derive(Default)]
pub struct SpanLog {
    pub spans: Vec<SeenSpan>,
    pub stack: Vec<usize>,
    pub driver_events: usize,
}

#[derive(Clone, Default)]
pub struct SpanRecorder(pub Arc<Mutex<SpanLog>>);

pub struct FieldCollector<'a>(pub &'a mut Vec<(&'static str, String)>);

impl Visit for FieldCollector<'_> {
    fn record_str(&mut self, field: &Field, value: &str) {
        self.0.push((field.name(), value.to_string()));
    }

    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        self.0.push((field.name(), format!("{value:?}")));
    }
}

pub fn span_index(id: &Id) -> usize {
    (id.into_u64() - 1) as usize
}

impl Subscriber for SpanRecorder {
    fn enabled(&self, _: &Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, attrs: &Attributes<'_>) -> Id {
        let mut log = lock_unpoison(&self.0);
        let parent = if attrs.is_contextual() {
            log.stack.last().copied()
        } else {
            attrs.parent().map(span_index)
        };
        let mut fields = Vec::new();
        attrs.record(&mut FieldCollector(&mut fields));
        log.spans.push(SeenSpan {
            target: attrs.metadata().target(),
            name: attrs.metadata().name(),
            parent,
            fields,
        });
        Id::from_u64(log.spans.len() as u64)
    }

    fn record(&self, span: &Id, values: &Record<'_>) {
        let mut log = lock_unpoison(&self.0);
        let seen = &mut log.spans[span_index(span)];
        values.record(&mut FieldCollector(&mut seen.fields));
    }

    fn record_follows_from(&self, _: &Id, _: &Id) {}

    fn event(&self, event: &Event<'_>) {
        if event.metadata().target().starts_with("escher_driver") {
            lock_unpoison(&self.0).driver_events += 1;
        }
    }

    fn enter(&self, span: &Id) {
        lock_unpoison(&self.0).stack.push(span_index(span));
    }

    fn exit(&self, span: &Id) {
        let mut log = lock_unpoison(&self.0);
        if let Some(pos) = log.stack.iter().rposition(|id| *id == span_index(span)) {
            log.stack.remove(pos);
        }
    }
}

#[derive(Clone, Default)]
pub struct SinkBuf(pub Arc<Mutex<Vec<u8>>>);

impl io::Write for SinkBuf {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        lock_unpoison(&self.0).extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
