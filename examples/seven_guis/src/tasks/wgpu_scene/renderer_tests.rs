use super::*;

fn decode_quads(bytes: &[u8]) -> Vec<Vec<[f32; 6]>> {
    assert_eq!(
        bytes.len() % (VERTS_PER_QUAD as usize * VERTEX_STRIDE as usize),
        0
    );
    let mut quads = Vec::new();
    for quad_bytes in bytes.chunks_exact(VERTS_PER_QUAD as usize * VERTEX_STRIDE as usize) {
        let mut verts = Vec::with_capacity(VERTS_PER_QUAD as usize);
        for vert_bytes in quad_bytes.chunks_exact(VERTEX_STRIDE as usize) {
            let mut floats = [0.0f32; 6];
            for (slot, chunk) in floats.iter_mut().zip(vert_bytes.chunks_exact(4)) {
                *slot = f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
            }
            verts.push(floats);
        }
        quads.push(verts);
    }
    quads
}

fn assert_quad_matches(verts: &[[f32; 6]], bounds: [f32; 4], color: [f32; 4]) {
    let [l, t, r, b] = bounds;
    let expected_positions = [(l, b), (r, b), (r, t), (l, b), (r, t), (l, t)];
    assert_eq!(verts.len(), 6);
    for (vert, (ex, ey)) in verts.iter().zip(expected_positions) {
        assert!((vert[0] - ex).abs() <= 1e-6, "x: {} vs {}", vert[0], ex);
        assert!((vert[1] - ey).abs() <= 1e-6, "y: {} vs {}", vert[1], ey);
        assert_eq!(&vert[2..6], &color);
    }
}

fn sample_items() -> [SceneItem; 3] {
    [
        SceneItem {
            key: "a",
            name: "Item A",
            x: 40.0,
            y: 30.0,
            width: 80.0,
            height: 50.0,
            rgba: [0.2, 0.5, 0.9, 1.0],
        },
        SceneItem {
            key: "b",
            name: "Item B",
            x: 200.0,
            y: 90.0,
            width: 110.0,
            height: 60.0,
            rgba: [0.1, 0.7, 0.4, 0.8],
        },
        SceneItem {
            key: "c",
            name: "Item C",
            x: 360.0,
            y: 180.0,
            width: 90.0,
            height: 44.0,
            rgba: [0.95, 0.4, 0.25, 0.9],
        },
    ]
}

#[test]
fn palette_mode_and_colors_cover_day_and_dusk() {
    assert_eq!(ScenePaletteMode::Day.as_str(), "day");
    assert_eq!(ScenePaletteMode::Dusk.as_str(), "dusk");
    assert_eq!(ScenePaletteMode::Day.toggle(), ScenePaletteMode::Dusk);
    assert_eq!(ScenePaletteMode::Dusk.toggle(), ScenePaletteMode::Day);

    let item = sample_items()[1];
    assert_eq!(
        item.world_rect(),
        BoundingRect {
            x: 200.0,
            y: 90.0,
            width: 110.0,
            height: 60.0,
        }
    );

    let day = palette_colors(ScenePaletteMode::Day);
    let dusk = palette_colors(ScenePaletteMode::Dusk);
    assert_eq!(day.backdrop, [0.92, 0.94, 0.98, 1.0]);
    assert_eq!(day.stage, [1.0, 1.0, 1.0, 1.0]);
    assert_eq!(day.halo, [0.23, 0.36, 0.90, 1.0]);
    assert_eq!(day.tint, 1.0);

    assert_eq!(dusk.backdrop, [0.09, 0.12, 0.20, 1.0]);
    assert_eq!(dusk.stage, [0.16, 0.20, 0.31, 1.0]);
    assert_eq!(dusk.halo, [0.96, 0.72, 0.24, 1.0]);
    assert_eq!(dusk.tint, 1.12);
}

#[test]
fn tinted_scales_rgb_clamps_to_unit_interval_and_preserves_alpha() {
    let scaled = tinted([0.2, 0.5, 0.8, 0.4], 1.5);
    assert!((scaled[0] - 0.3).abs() <= 1e-6);
    assert!((scaled[1] - 0.75).abs() <= 1e-6);
    assert_eq!(scaled[2], 1.0);
    assert_eq!(scaled[3], 0.4);

    let clamped_low = tinted([-0.25, 0.5, 0.2, 0.75], -2.0);
    assert!((clamped_low[0] - 0.5).abs() <= 1e-6);
    assert_eq!(clamped_low[1], 0.0);
    assert_eq!(clamped_low[2], 0.0);
    assert_eq!(clamped_low[3], 0.75);

    let darkened = tinted([0.4, 0.6, 0.8, 0.25], 0.5);
    assert!((darkened[0] - 0.2).abs() <= 1e-6);
    assert!((darkened[1] - 0.3).abs() <= 1e-6);
    assert!((darkened[2] - 0.4).abs() <= 1e-6);
    assert_eq!(darkened[3], 0.25);
}

#[test]
fn rect_to_ndc_projects_valid_rects_and_guards_non_finite() {
    assert_eq!(rect_to_ndc(None, (800.0, 400.0)), [0.0; 4]);

    let rect = BoundingRect {
        x: 100.0,
        y: 50.0,
        width: 200.0,
        height: 100.0,
    };
    assert_eq!(
        rect_to_ndc(Some(rect), (800.0, 400.0)),
        [-0.75, 0.75, -0.25, 0.25]
    );

    assert_eq!(rect_to_ndc(Some(rect), (0.0, 400.0)), [0.0; 4]);
    assert_eq!(rect_to_ndc(Some(rect), (800.0, 0.0)), [0.0; 4]);
    assert_eq!(rect_to_ndc(Some(rect), (f64::NAN, 400.0)), [0.0; 4]);
    assert_eq!(
        rect_to_ndc(
            Some(BoundingRect {
                x: f64::INFINITY,
                y: 10.0,
                width: 20.0,
                height: 20.0,
            }),
            (800.0, 400.0)
        ),
        [0.0; 4]
    );
}

#[test]
fn build_scene_vertex_bytes_encodes_six_quads_with_halo_and_tint() {
    let items = sample_items();
    let vp_size = (696.0, 396.0);

    // Day mode with identity camera and middle selection.
    let day_snapshot = SceneRenderSnapshot {
        items,
        selected_idx: 1,
        palette: ScenePaletteMode::Day,
        camera: ViewportCamera2d::new(),
    };
    let day_bytes = build_scene_vertex_bytes(&day_snapshot, vp_size);
    assert_eq!(day_bytes.len(), VERTEX_BUFFER_BYTES);
    assert_eq!(day_bytes.len(), 864);

    let day_quads = decode_quads(&day_bytes);
    assert_eq!(day_quads.len(), 6);
    let day_colors = palette_colors(ScenePaletteMode::Day);
    assert_quad_matches(&day_quads[0], [-1.0, 1.0, 1.0, -1.0], day_colors.backdrop);
    assert_quad_matches(
        &day_quads[1],
        rect_to_ndc(
            day_snapshot.camera.world_rect_to_viewport(STAGE_RECT),
            vp_size,
        ),
        day_colors.stage,
    );
    let sel_day = items[1];
    let halo_day = BoundingRect {
        x: sel_day.x - HALO_PAD,
        y: sel_day.y - HALO_PAD,
        width: sel_day.width + HALO_PAD * 2.0,
        height: sel_day.height + HALO_PAD * 2.0,
    };
    assert_quad_matches(
        &day_quads[2],
        rect_to_ndc(
            day_snapshot.camera.world_rect_to_viewport(halo_day),
            vp_size,
        ),
        day_colors.halo,
    );
    for (idx, item) in items.iter().enumerate() {
        assert_quad_matches(
            &day_quads[3 + idx],
            rect_to_ndc(
                day_snapshot
                    .camera
                    .world_rect_to_viewport(item.world_rect()),
                vp_size,
            ),
            tinted(item.rgba, day_colors.tint),
        );
    }

    // Dusk mode with panned + zoomed camera and out-of-range selected_idx clamped to last item.
    let mut camera = ViewportCamera2d::new().with_zoom_bounds(0.5, 2.0);
    camera.pan_by(24.0, -12.0);
    camera.zoom_at(100.0, 60.0, 1.25);
    let dusk_snapshot = SceneRenderSnapshot {
        items,
        selected_idx: 99,
        palette: ScenePaletteMode::Dusk,
        camera,
    };
    let dusk_bytes = build_scene_vertex_bytes(&dusk_snapshot, vp_size);
    assert_eq!(dusk_bytes.len(), 864);

    let dusk_quads = decode_quads(&dusk_bytes);
    let dusk_colors = palette_colors(ScenePaletteMode::Dusk);
    assert_quad_matches(&dusk_quads[0], [-1.0, 1.0, 1.0, -1.0], dusk_colors.backdrop);
    assert_quad_matches(
        &dusk_quads[1],
        rect_to_ndc(camera.world_rect_to_viewport(STAGE_RECT), vp_size),
        dusk_colors.stage,
    );
    let sel_clamped = items[2];
    let halo_dusk = BoundingRect {
        x: sel_clamped.x - HALO_PAD,
        y: sel_clamped.y - HALO_PAD,
        width: sel_clamped.width + HALO_PAD * 2.0,
        height: sel_clamped.height + HALO_PAD * 2.0,
    };
    assert_quad_matches(
        &dusk_quads[2],
        rect_to_ndc(camera.world_rect_to_viewport(halo_dusk), vp_size),
        dusk_colors.halo,
    );
    for (idx, item) in items.iter().enumerate() {
        assert_quad_matches(
            &dusk_quads[3 + idx],
            rect_to_ndc(camera.world_rect_to_viewport(item.world_rect()), vp_size),
            tinted(item.rgba, dusk_colors.tint),
        );
    }
}

#[test]
fn logical_viewport_size_guards_non_positive_and_non_finite_scale() {
    assert_eq!(logical_viewport_size(696, 396, 2.0), (348.0, 198.0));
    assert_eq!(logical_viewport_size(696, 396, 1.0), (696.0, 396.0));
    assert_eq!(logical_viewport_size(696, 396, 0.0), (696.0, 396.0));
    assert_eq!(logical_viewport_size(696, 396, -1.0), (696.0, 396.0));
    assert_eq!(logical_viewport_size(696, 396, f64::NAN), (696.0, 396.0));
    assert_eq!(
        logical_viewport_size(696, 396, f64::INFINITY),
        (696.0, 396.0)
    );
    assert_eq!(
        logical_viewport_size(696, 396, f64::NEG_INFINITY),
        (696.0, 396.0)
    );
    assert_eq!(logical_viewport_size(0, 0, 1.0), (1.0, 1.0));
    assert_eq!(logical_viewport_size(0, 12, 1.0), (1.0, 12.0));
    assert_eq!(logical_viewport_size(12, 0, 1.0), (12.0, 1.0));
}

#[test]
fn unavailable_source_debug_metadata_and_release_are_host_sterile() {
    let mut source = WgpuSceneSource::unavailable();
    assert_eq!(format!("{source:?}"), "Unavailable");
    assert_eq!(
        source.adapter_summary(),
        AdapterSummary {
            class: AdapterClass::Software,
            backend: BackendKind::Other,
        }
    );
    assert_eq!(source.target_allocations(), 0);
    assert_eq!(source.last_pass_stats(), RenderPassStats::default());
    source.release_resources();
    assert_eq!(
        source.render_frame(696, 396, 1.0, &WgpuViewportOptions::default()),
        Err(OffscreenReadbackError::GpuInternalError)
    );
}
