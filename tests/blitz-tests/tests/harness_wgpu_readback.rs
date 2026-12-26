//! Offscreen WGPU render-target creation, clear-pass and WGSL shader rendering, and bounded
//! tightly packed RGBA8 pixel readback without a display server (`DISPLAY` / `WAYLAND_DISPLAY`
//! unset) and with zero `stderr` output when `RUST_LOG` is unset.

use std::process::Command;

use blitz_test_harness::{
    AdapterPolicy, BackendMask, DEFAULT_DEVICE_TIMEOUT, HeadlessWgpuContext, HeadlessWgpuError,
    HeadlessWgpuOptions, MAX_OFFSCREEN_DIMENSION, MAX_READBACK_BYTES, OffscreenFormat,
    OffscreenReadbackError, OffscreenRenderTarget, OffscreenTargetOptions, Raster,
    compute_offscreen_layout, enumerate_headless_adapters, raster_has_non_blank_pixels, wgpu,
};

const GRADIENT_WGSL: &str = r#"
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

#[track_caller]
fn assert_host_sterile_readback_error(err: OffscreenReadbackError, forbidden_echoes: &[&str]) {
    let meaning = err.meaning();
    let remedy = err.remedy();
    let display = err.to_string();
    assert!(!meaning.is_empty());
    assert!(!remedy.is_empty());
    assert_ne!(meaning, remedy);
    assert!(display.contains(meaning));
    assert!(display.contains(remedy));
    for text in [meaning, remedy, display.as_str()] {
        assert!(!text.contains('/'), "{text}");
        assert!(!text.contains('\\'), "{text}");
        for forbidden in forbidden_echoes {
            assert!(
                !text.contains(forbidden),
                "error echoed forbidden token {forbidden}: {text}"
            );
        }
    }
}

#[track_caller]
fn assert_host_sterile_adapter_error(err: HeadlessWgpuError) {
    let meaning = err.meaning();
    let remedy = err.remedy();
    let display = err.to_string();
    assert!(!meaning.is_empty());
    assert!(!remedy.is_empty());
    assert_ne!(meaning, remedy);
    assert!(display.contains(meaning));
    assert!(display.contains(remedy));
    for text in [meaning, remedy, display.as_str()] {
        assert!(!text.contains('/'), "{text}");
        assert!(!text.contains('\\'), "{text}");
    }
}

#[track_caller]
fn pixel_at(raster: &Raster, x: u32, y: u32) -> [u8; 4] {
    assert!(x < raster.width && y < raster.height);
    let offset = ((y * raster.width + x) * 4) as usize;
    [
        raster.rgba[offset],
        raster.rgba[offset + 1],
        raster.rgba[offset + 2],
        raster.rgba[offset + 3],
    ]
}

#[track_caller]
fn assert_rgba_near(actual: [u8; 4], expected: [u8; 4]) {
    for idx in 0..4 {
        let diff = actual[idx].abs_diff(expected[idx]);
        assert!(
            diff <= 1,
            "channel {idx} mismatch: actual={actual:?} expected={expected:?}"
        );
    }
}

#[test]
fn preflight_layout_rejects_degenerate_oversized_and_invalid_options() {
    let options = OffscreenTargetOptions::default();

    for (w, h) in [(0, 0), (0, 16), (16, 0)] {
        let err = compute_offscreen_layout(w, h, &options, 4096, MAX_READBACK_BYTES)
            .expect_err("degenerate dimensions must fail pre-flight");
        assert_eq!(err, OffscreenReadbackError::EmptyDimensions);
        assert_host_sterile_readback_error(err, &["16"]);
    }

    let too_wide = compute_offscreen_layout(
        MAX_OFFSCREEN_DIMENSION + 17,
        16,
        &options,
        8192,
        MAX_READBACK_BYTES,
    )
    .expect_err("oversized width must fail pre-flight");
    assert_eq!(too_wide, OffscreenReadbackError::DimensionsTooLarge);
    assert_host_sterile_readback_error(too_wide, &["4113", "8192"]);

    let too_tall_for_device = compute_offscreen_layout(16, 513, &options, 512, MAX_READBACK_BYTES)
        .expect_err("dimension above device limit must fail pre-flight");
    assert_eq!(
        too_tall_for_device,
        OffscreenReadbackError::DimensionsTooLarge
    );
    assert_host_sterile_readback_error(too_tall_for_device, &["513", "512"]);

    let tight_bytes = OffscreenTargetOptions {
        max_readback_bytes: 512,
        ..Default::default()
    };
    let too_large_readback =
        compute_offscreen_layout(13, 3, &tight_bytes, 4096, MAX_READBACK_BYTES)
            .expect_err("readback above byte cap must fail pre-flight");
    assert_eq!(too_large_readback, OffscreenReadbackError::ReadbackTooLarge);
    assert_host_sterile_readback_error(too_large_readback, &["768", "512"]);

    let invalid = OffscreenTargetOptions {
        max_dimension: 0,
        ..Default::default()
    };
    let invalid_err = compute_offscreen_layout(16, 16, &invalid, 4096, MAX_READBACK_BYTES)
        .expect_err("zero max_dimension must fail pre-flight");
    assert_eq!(invalid_err, OffscreenReadbackError::InvalidConfig);
    assert_host_sterile_readback_error(invalid_err, &["16"]);
}

#[test]
fn empty_backend_mask_refuses_with_host_sterile_no_adapter() {
    let err = HeadlessWgpuContext::select(HeadlessWgpuOptions {
        backends: BackendMask::EMPTY,
        ..Default::default()
    })
    .expect_err("empty backend mask must return NoAdapter");
    assert_eq!(err, HeadlessWgpuError::NoAdapter);
    assert_host_sterile_adapter_error(err);
}

#[test]
fn headless_offscreen_wgpu_render_and_readback_without_display_server_and_zero_stderr() {
    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            "child_headless_offscreen_readback_probe",
            "--nocapture",
        ])
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("RUST_LOG")
        .output()
        .unwrap();

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(
        output.status.success(),
        "headless offscreen readback child failed\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(
        output.stderr.is_empty(),
        "expected 0 bytes on stderr with RUST_LOG unset, got {} bytes:\n{stderr}",
        output.stderr.len()
    );
}

#[track_caller]
fn verify_live_preflight_rejections(ctx: &HeadlessWgpuContext) {
    let options = OffscreenTargetOptions::default();

    for (w, h) in [(0, 0), (0, 16), (16, 0)] {
        let err = OffscreenRenderTarget::new(ctx, w, h, options)
            .expect_err("degenerate dimensions must be rejected before GPU allocation");
        assert_eq!(err, OffscreenReadbackError::EmptyDimensions);
        assert_host_sterile_readback_error(err, &["16"]);
    }

    let device_max = ctx.device().limits().max_texture_dimension_2d;
    let above_device = device_max.saturating_add(1);
    let max_options = OffscreenTargetOptions {
        max_dimension: MAX_OFFSCREEN_DIMENSION,
        ..Default::default()
    };
    let oversized_err = OffscreenRenderTarget::new(ctx, above_device, 16, max_options)
        .expect_err("dimensions above device limit must be rejected");
    assert_eq!(oversized_err, OffscreenReadbackError::DimensionsTooLarge);
    assert_host_sterile_readback_error(oversized_err, &[&above_device.to_string()]);

    let above_ceiling = OffscreenRenderTarget::new(ctx, MAX_OFFSCREEN_DIMENSION + 1, 8, options)
        .expect_err("dimensions above MAX_OFFSCREEN_DIMENSION must be rejected");
    assert_eq!(above_ceiling, OffscreenReadbackError::DimensionsTooLarge);

    let tiny_byte_cap = OffscreenTargetOptions {
        max_readback_bytes: 512,
        ..Default::default()
    };
    let readback_cap_err = OffscreenRenderTarget::new(ctx, 13, 3, tiny_byte_cap)
        .expect_err("staging buffer above max_readback_bytes must be rejected");
    assert_eq!(readback_cap_err, OffscreenReadbackError::ReadbackTooLarge);
    assert_host_sterile_readback_error(readback_cap_err, &["512"]);

    let invalid_err = OffscreenRenderTarget::new(
        ctx,
        16,
        16,
        OffscreenTargetOptions {
            max_dimension: 0,
            ..Default::default()
        },
    )
    .expect_err("invalid options must be rejected");
    assert_eq!(invalid_err, OffscreenReadbackError::InvalidConfig);
}

#[track_caller]
fn verify_clear_pass_readbacks(ctx: &HeadlessWgpuContext) {
    let color = wgpu::Color {
        r: 0.25,
        g: 0.5,
        b: 0.75,
        a: 1.0,
    };
    let expected = [64u8, 128, 191, 255];

    for (width, height) in [(1, 1), (13, 7), (64, 32)] {
        let target =
            OffscreenRenderTarget::new(ctx, width, height, OffscreenTargetOptions::default())
                .expect("valid offscreen target must allocate");
        assert_eq!(target.width(), width);
        assert_eq!(target.height(), height);
        assert_eq!(target.format(), OffscreenFormat::Rgba8Unorm);
        assert_eq!(target.wgpu_format(), wgpu::TextureFormat::Rgba8Unorm);
        assert_eq!(target.layout().width(), width);
        assert_eq!(target.layout().height(), height);
        let _ = target.texture();
        let _ = target.view();
        let debug_repr = format!("{target:?}");
        assert!(debug_repr.contains("OffscreenRenderTarget"));
        assert!(!debug_repr.contains('/'));

        let raster = target
            .clear_and_readback(ctx, color)
            .expect("clear_and_readback must succeed");
        assert_eq!((raster.width, raster.height), (width, height));
        assert_eq!(raster.rgba.len(), (width * height * 4) as usize);
        assert!(raster_has_non_blank_pixels(&raster));
        assert_rgba_near(pixel_at(&raster, 0, 0), expected);
        assert_rgba_near(pixel_at(&raster, width - 1, height - 1), expected);
    }

    let srgb_target = OffscreenRenderTarget::new(
        ctx,
        13,
        7,
        OffscreenTargetOptions {
            format: OffscreenFormat::Rgba8UnormSrgb,
            ..Default::default()
        },
    )
    .expect("sRGB offscreen target must allocate");
    assert_eq!(srgb_target.format(), OffscreenFormat::Rgba8UnormSrgb);
    assert_eq!(
        srgb_target.wgpu_format(),
        wgpu::TextureFormat::Rgba8UnormSrgb
    );
    let srgb_raster = srgb_target
        .clear_and_readback(
            ctx,
            wgpu::Color {
                r: 0.5,
                g: 0.0,
                b: 1.0,
                a: 1.0,
            },
        )
        .expect("sRGB clear_and_readback must succeed");
    assert!(raster_has_non_blank_pixels(&srgb_raster));
    let px = pixel_at(&srgb_raster, 6, 3);
    assert!(
        (184..=192).contains(&px[0]),
        "expected sRGB-encoded 0.5 red near 188, got {px:?}"
    );
    assert_eq!(px[1], 0);
    assert_eq!(px[2], 255);
    assert_eq!(px[3], 255);
}

#[track_caller]
fn build_gradient_pipeline(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("offscreen-gradient-wgsl"),
        source: wgpu::ShaderSource::Wgsl(GRADIENT_WGSL.into()),
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("offscreen-gradient-layout"),
        bind_group_layouts: &[],
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("offscreen-gradient-pipeline"),
        layout: Some(&pipeline_layout),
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

#[track_caller]
fn verify_wgsl_gradient_and_reuse(ctx: &HeadlessWgpuContext) {
    let pipeline = build_gradient_pipeline(ctx.device(), wgpu::TextureFormat::Rgba8Unorm);

    for (width, height) in [(13, 7), (64, 32)] {
        let target =
            OffscreenRenderTarget::new(ctx, width, height, OffscreenTargetOptions::default())
                .expect("WGSL offscreen target must allocate");

        let draw_once = || {
            target
                .render_and_readback(ctx, |_device, _queue, encoder, view| {
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("offscreen-gradient-pass"),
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
                    pass.set_pipeline(&pipeline);
                    pass.draw(0..3, 0..1);
                })
                .expect("WGSL render_and_readback must succeed")
        };

        let first = draw_once();
        let second = draw_once();
        assert_eq!(first, second, "repeated offscreen readback must match");
        assert_eq!((first.width, first.height), (width, height));
        assert!(raster_has_non_blank_pixels(&first));

        let top_left = pixel_at(&first, 0, 0);
        let top_right = pixel_at(&first, width - 1, 0);
        let bottom_left = pixel_at(&first, 0, height - 1);
        let bottom_right = pixel_at(&first, width - 1, height - 1);

        assert!(
            top_left[0] < 32 && top_left[1] < 48 && top_left[2] > 210 && top_left[3] == 255,
            "unexpected top-left pixel: {top_left:?}"
        );
        assert!(
            top_right[0] > 210 && top_right[1] < 48 && top_right[2] < 32 && top_right[3] == 255,
            "unexpected top-right pixel: {top_right:?}"
        );
        assert!(
            bottom_left[0] < 32
                && bottom_left[1] > 200
                && bottom_left[2] > 210
                && bottom_left[3] == 255,
            "unexpected bottom-left pixel: {bottom_left:?}"
        );
        assert!(
            bottom_right[0] > 210
                && bottom_right[1] > 200
                && bottom_right[2] < 32
                && bottom_right[3] == 255,
            "unexpected bottom-right pixel: {bottom_right:?}"
        );
        assert_ne!(top_left, top_right);
        assert_ne!(top_left, bottom_left);
        assert_ne!(top_right, bottom_right);

        // Manually submit a solid clear into target.view(), then verify standalone readback().
        let mut encoder = ctx
            .device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("offscreen-manual-clear"),
            });
        {
            let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("offscreen-manual-clear-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target.view(),
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 1.0,
                            g: 0.0,
                            b: 0.5,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
        }
        ctx.queue().submit(Some(encoder.finish()));

        let manual = target
            .readback(ctx)
            .expect("standalone readback after manual submit must succeed");
        assert!(raster_has_non_blank_pixels(&manual));
        assert_rgba_near(pixel_at(&manual, 0, 0), [255, 0, 128, 255]);
        assert_rgba_near(pixel_at(&manual, width - 1, height - 1), [255, 0, 128, 255]);
    }
}

#[track_caller]
fn verify_policy_context(policy: AdapterPolicy) {
    let ctx = HeadlessWgpuContext::select(HeadlessWgpuOptions {
        policy,
        ..Default::default()
    })
    .expect("available adapter class must initialize");
    verify_live_preflight_rejections(&ctx);
    verify_clear_pass_readbacks(&ctx);
    verify_wgsl_gradient_and_reuse(&ctx);
}

#[test]
#[ignore = "spawned as a child process by headless_offscreen_wgpu_render_and_readback_without_display_server_and_zero_stderr"]
fn child_headless_offscreen_readback_probe() {
    let adapters = enumerate_headless_adapters(BackendMask::PRIMARY, DEFAULT_DEVICE_TIMEOUT)
        .expect("headless adapter enumeration must succeed");

    if adapters.is_empty() {
        for policy in [
            AdapterPolicy::PreferHardware,
            AdapterPolicy::PreferSoftware,
            AdapterPolicy::HardwareOnly,
            AdapterPolicy::SoftwareOnly,
        ] {
            let err = HeadlessWgpuContext::select(HeadlessWgpuOptions {
                policy,
                ..Default::default()
            })
            .expect_err("zero-adapter host must return NoAdapter");
            assert_eq!(err, HeadlessWgpuError::NoAdapter);
            assert_host_sterile_adapter_error(err);
        }
        return;
    }

    let has_hardware = adapters.iter().any(|summary| summary.class.is_hardware());
    let has_software = adapters.iter().any(|summary| summary.class.is_software());

    if has_hardware {
        verify_policy_context(AdapterPolicy::HardwareOnly);
        verify_policy_context(AdapterPolicy::PreferHardware);
    } else {
        let err = HeadlessWgpuContext::select(HeadlessWgpuOptions {
            policy: AdapterPolicy::HardwareOnly,
            ..Default::default()
        })
        .expect_err("HardwareOnly must return NoAdapter when no hardware adapter exists");
        assert_eq!(err, HeadlessWgpuError::NoAdapter);
        assert_host_sterile_adapter_error(err);
    }

    if has_software {
        verify_policy_context(AdapterPolicy::SoftwareOnly);
        verify_policy_context(AdapterPolicy::PreferSoftware);
    } else {
        let err = HeadlessWgpuContext::select(HeadlessWgpuOptions {
            policy: AdapterPolicy::SoftwareOnly,
            ..Default::default()
        })
        .expect_err("SoftwareOnly must return NoAdapter when no software adapter exists");
        assert_eq!(err, HeadlessWgpuError::NoAdapter);
        assert_host_sterile_adapter_error(err);
        if has_hardware {
            verify_policy_context(AdapterPolicy::PreferSoftware);
        }
    }
}
