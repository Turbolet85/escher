//! Headless CPU pixel-readback and `anyrender::Scene` regression tests for `paint_scene`
//! `visual_zoom`, HiDPI non-double-scaling in `Harness::screenshot()`, and open `<select>`
//! popup overlay alignment across DPR `1.0`/`2.0` and both layout modes.

use anyrender::{GlyphPixelSnap, Scene, recording::RenderCommand, render_to_buffer};
use anyrender_vello_cpu::VelloCpuImageRenderer;
use blitz_dom::SelectListView;
use blitz_html::HtmlDocument;
use blitz_paint::paint_scene;
use blitz_test_harness::{Harness, HarnessOptions, Raster};
use keyboard_types::{Key, NamedKey};
use seven_guis::stand;

fn pixel_rgb(rgba: &[u8], width: u32, x: u32, y: u32) -> [u8; 3] {
    let idx = ((y * width + x) * 4) as usize;
    [rgba[idx], rgba[idx + 1], rgba[idx + 2]]
}

#[track_caller]
fn assert_rgb_within(read: [u8; 3], expected: [u8; 3], tol: u8, context: &str) {
    for channel in 0..3 {
        assert!(
            read[channel].abs_diff(expected[channel]) <= tol,
            "{context}: channel {channel} read {read:?}, expected {expected:?} (tol {tol})"
        );
    }
}

fn highlight_band_bbox(
    rgba: &[u8],
    width: u32,
    height: u32,
    y_start: u32,
    min_row_pixels: usize,
    target: [u8; 3],
) -> Option<(u32, u32, u32, u32)> {
    let mut rows: Vec<(u32, u32, u32)> = Vec::new();
    for y in y_start..height {
        let mut row_min_x = width;
        let mut row_max_x = 0;
        let mut count = 0;
        for x in 0..width {
            if pixel_rgb(rgba, width, x, y) == target {
                row_min_x = row_min_x.min(x);
                row_max_x = row_max_x.max(x);
                count += 1;
            }
        }
        if count >= min_row_pixels {
            rows.push((y, row_min_x, row_max_x));
        }
    }
    // Keep only rows that belong to a >=2px tall band so no 1px anti-aliased border edge matches.
    let mut min_x = width;
    let mut min_y = height;
    let mut max_x = 0;
    let mut max_y = 0;
    let mut found = false;
    for (idx, &(y, rx0, rx1)) in rows.iter().enumerate() {
        let has_prev = idx > 0 && rows[idx - 1].0 + 1 == y;
        let has_next = idx + 1 < rows.len() && rows[idx + 1].0 == y + 1;
        if has_prev || has_next {
            min_x = min_x.min(rx0);
            min_y = min_y.min(y);
            max_x = max_x.max(rx1);
            max_y = max_y.max(y);
            found = true;
        }
    }
    found.then_some((min_x, min_y, max_x - min_x + 1, max_y - min_y + 1))
}

fn color_bbox(
    rgba: &[u8],
    width: u32,
    height: u32,
    predicate: impl Fn([u8; 3]) -> bool,
) -> Option<(u32, u32, u32, u32)> {
    let mut min_x = width;
    let mut min_y = height;
    let mut max_x = 0;
    let mut max_y = 0;
    let mut found = false;
    for y in 0..height {
        for x in 0..width {
            if predicate(pixel_rgb(rgba, width, x, y)) {
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
                found = true;
            }
        }
    }
    found.then_some((min_x, min_y, max_x - min_x + 1, max_y - min_y + 1))
}

fn render_red_box(
    width: u32,
    height: u32,
    scale: f32,
    layout_zoom: f32,
    incremental: bool,
) -> Raster {
    let html = r#"<html><body style="margin:0; background:#ffffff;">
        <div id="box" style="position:absolute; left:10px; top:10px; width:40px; height:20px; background:#ff0000;"></div>
    </body></html>"#;
    let mut harness = Harness::<HtmlDocument>::from_html_with(
        html,
        HarnessOptions {
            width,
            height,
            scale,
            font_ctx: Some(stand::font_ctx()),
            incremental: Some(incremental),
            ..Default::default()
        },
    );
    if (layout_zoom - 1.0).abs() > f32::EPSILON {
        harness.base_mut().viewport_mut().set_zoom(layout_zoom);
        harness.pump();
    }
    let rect = harness.layout_rect("#box");
    assert_eq!(
        (rect.width, rect.height),
        (40.0, 20.0),
        "scale={scale}, layout_zoom={layout_zoom}, incremental={incremental}: CSS layout box must stay 40x20"
    );
    harness.screenshot().unwrap_or_else(|err| {
        panic!("scale={scale}, layout_zoom={layout_zoom}, incremental={incremental}: screenshot failed: {err:?}")
    })
}

#[test]
fn harness_screenshot_does_not_double_scale_under_hidpi_or_viewport_zoom() {
    let is_red = |rgb: [u8; 3]| rgb[0] >= 220 && rgb[1] <= 35 && rgb[2] <= 35;

    let cases = [
        ("1x", 200_u32, 120_u32, 1.0_f32, 1.0_f32, (10, 10, 40, 20)),
        ("dpr_2x", 400, 240, 2.0, 1.0, (20, 20, 80, 40)),
        ("zoom_2x", 400, 240, 1.0, 2.0, (20, 20, 80, 40)),
    ];

    for (label, w, h, scale, zoom, expected_bbox) in cases {
        let full = render_red_box(w, h, scale, zoom, false);
        let inc = render_red_box(w, h, scale, zoom, true);
        assert_eq!(
            full, inc,
            "{label}: full and incremental screenshots must be byte-identical"
        );
        let bbox = color_bbox(&full.rgba, full.width, full.height, is_red)
            .unwrap_or_else(|| panic!("{label}: expected painted red box"));
        assert_eq!(
            bbox, expected_bbox,
            "{label}: red box device-pixel bbox must match single-scaled geometry"
        );
    }
}

fn overflowing_select_harness(scale: f32, incremental: bool) -> Harness<HtmlDocument> {
    let mut options_html = String::new();
    for i in 0..30 {
        let selected = if i == 1 { " selected" } else { "" };
        options_html.push_str(&format!(r#"<option value="{i}"{selected}>R{i}</option>"#));
    }
    let html = format!(
        r#"<html><body style="margin:0; background:#204060;">
            <select id="pick" style="position:absolute; left:20px; top:20px; width:140px; height:28px; font-size:16px;">
                {options_html}
            </select>
        </body></html>"#
    );
    let mut harness = Harness::<HtmlDocument>::from_html_with(
        &html,
        HarnessOptions {
            width: (300.0 * scale) as u32,
            height: (360.0 * scale) as u32,
            scale,
            font_ctx: Some(stand::font_ctx()),
            incremental: Some(incremental),
            ..Default::default()
        },
    );
    let pick = harness.node("#pick");
    harness.base_mut().set_focus_to(pick);
    harness.pump();
    harness.press(Key::Named(NamedKey::Enter));
    assert_eq!(
        harness.base().open_select(),
        Some(pick),
        "scale={scale}, incremental={incremental}: select popup must be open"
    );
    harness
}

fn paint_zoomed_buffer(
    harness: &mut Harness<HtmlDocument>,
    visual_zoom: f64,
    width: u32,
    height: u32,
) -> Vec<u8> {
    let mut doc = harness.base_mut();
    doc.resolve_at_frame_time();
    render_to_buffer::<VelloCpuImageRenderer, _>(
        |scene| paint_scene(scene, &mut doc, visual_zoom, width, height, 0, 0),
        width,
        height,
    )
}

#[test]
fn open_select_overlay_scales_and_aligns_with_visual_zoom() {
    let page_bg = [0x20_u8, 0x40, 0x60];
    let hl = SelectListView::HIGHLIGHT_BACKGROUND;

    for scale in [1.0_f32, 2.0_f32] {
        let mut full_harness = overflowing_select_harness(scale, false);
        let mut inc_harness = overflowing_select_harness(scale, true);

        let anchor = full_harness.layout_rect("#pick");
        let view = full_harness
            .base()
            .select_list_view()
            .unwrap_or_else(|| panic!("scale={scale}: open select must provide a SelectListView"));
        let thumb = view
            .thumb
            .unwrap_or_else(|| panic!("scale={scale}: 30 options must expose a scroll thumb"));
        let highlighted = view
            .rows
            .iter()
            .find(|row| row.highlighted)
            .unwrap_or_else(|| panic!("scale={scale}: open select must have a highlighted row"));
        assert!(
            (view.bounds.x - f64::from(anchor.x)).abs() <= 1.0,
            "scale={scale}: popup left {} must align with select anchor {}",
            view.bounds.x,
            anchor.x
        );

        let mut highlight_sizes = Vec::new();
        for visual_zoom in [1.0_f64, 2.0_f64, 0.5_f64] {
            let ctx = format!("scale={scale}, visual_zoom={visual_zoom}");
            let effective = f64::from(scale) * visual_zoom;
            let buf_w = (300.0 * effective).round() as u32;
            let buf_h = (360.0 * effective).round() as u32;

            let buf_full = paint_zoomed_buffer(&mut full_harness, visual_zoom, buf_w, buf_h);
            let buf_inc = paint_zoomed_buffer(&mut inc_harness, visual_zoom, buf_w, buf_h);
            assert_eq!(
                buf_full, buf_inc,
                "{ctx}: full and incremental zoomed rasters must be byte-identical"
            );

            // Highlight band sits at exact zoomed coordinates inside the popup and right of short label.
            let sample_x = ((thumb.x - 6.0) * effective).round() as u32;
            let sample_y = ((highlighted.bounds.y + highlighted.bounds.height * 0.5) * effective)
                .round() as u32;
            let hl_px = pixel_rgb(&buf_full, buf_w, sample_x, sample_y);
            assert_rgb_within(hl_px, hl, 1, &format!("{ctx}: highlight interior"));

            // Highlight pixel bbox below the anchor matches zoomed row bounds and aligns with anchor.
            let popup_y_start = ((f64::from(anchor.y + anchor.height)) * effective).ceil() as u32;
            let min_row_pixels = (20.0 * effective).round().max(4.0) as usize;
            let (hx, hy, hw, hh) =
                highlight_band_bbox(&buf_full, buf_w, buf_h, popup_y_start, min_row_pixels, hl)
                    .unwrap_or_else(|| panic!("{ctx}: highlight band must paint"));
            let thumb_overlaps_row = thumb.y < highlighted.bounds.y + highlighted.bounds.height
                && thumb.y + thumb.height > highlighted.bounds.y;
            let visible_right = if thumb_overlaps_row {
                thumb.x
            } else {
                highlighted.bounds.x + highlighted.bounds.width
            };
            let expected_x = (highlighted.bounds.x * effective).round() as i32;
            let expected_y = (highlighted.bounds.y * effective).round() as i32;
            let expected_w = ((visible_right - highlighted.bounds.x) * effective).round() as i32;
            let expected_h = (highlighted.bounds.height * effective).round() as i32;
            assert!(
                (hx as i32 - expected_x).abs() <= 2
                    && (hy as i32 - expected_y).abs() <= 2
                    && (hw as i32 - expected_w).abs() <= 4
                    && (hh as i32 - expected_h).abs() <= 4,
                "{ctx}: highlight bbox ({hx},{hy},{hw},{hh}) must match expected ({expected_x},{expected_y},{expected_w},{expected_h})"
            );
            let anchor_zoomed_x = (f64::from(anchor.x) * effective).round() as i32;
            assert!(
                (hx as i32 - anchor_zoomed_x).abs() <= (4.0 * effective).ceil() as i32,
                "{ctx}: highlight x {hx} must stay aligned with zoomed select anchor x {anchor_zoomed_x}"
            );
            highlight_sizes.push((visual_zoom, hw, hh));

            // Pixels immediately outside zoomed popup bounds remain the page background.
            let mid_y = ((view.bounds.y + view.bounds.height * 0.5) * effective).round() as u32;
            let left_out_x = ((view.bounds.x - 4.0) * effective).round() as u32;
            let right_out_x =
                ((view.bounds.x + view.bounds.width + 4.0) * effective).round() as u32;
            assert_rgb_within(
                pixel_rgb(&buf_full, buf_w, left_out_x, mid_y),
                page_bg,
                1,
                &format!("{ctx}: left of popup must stay page background"),
            );
            assert_rgb_within(
                pixel_rgb(&buf_full, buf_w, right_out_x, mid_y),
                page_bg,
                1,
                &format!("{ctx}: right of popup must stay page background"),
            );

            // Popup left border sits at scaled bounds.x.
            let border_x =
                ((view.bounds.x + SelectListView::BORDER_WIDTH * 0.5) * effective).floor() as u32;
            let border_px = pixel_rgb(&buf_full, buf_w, border_x, mid_y);
            if SelectListView::BORDER_WIDTH * effective >= 1.0 {
                assert_rgb_within(
                    border_px,
                    SelectListView::BORDER,
                    2,
                    &format!("{ctx}: popup left border"),
                );
            } else {
                assert_ne!(
                    border_px, page_bg,
                    "{ctx}: subpixel border must still paint visibly against page background"
                );
            }

            // Overflowing scroll thumb sits at scaled thumb center and contrasts with adjacent row fill.
            let thumb_x = ((thumb.x + thumb.width * 0.5) * effective).round() as u32;
            let thumb_y = ((thumb.y + thumb.height * 0.5) * effective).round() as u32;
            let adj_x = ((thumb.x - 6.0) * effective).round() as u32;
            let thumb_px = pixel_rgb(&buf_full, buf_w, thumb_x, thumb_y);
            let adj_px = pixel_rgb(&buf_full, buf_w, adj_x, thumb_y);
            assert_ne!(
                thumb_px, adj_px,
                "{ctx}: scroll thumb at ({thumb_x},{thumb_y}) must paint distinctly from adjacent row"
            );
            assert!(
                thumb_px.iter().all(|&ch| ch < 225),
                "{ctx}: light-scheme thumb must paint darker than white, got {thumb_px:?}"
            );
        }

        // Verify proportional scaling across 1.0, 2.0, and 0.5 visual_zoom.
        let (_, w1, h1) = highlight_sizes[0];
        let (_, w2, h2) = highlight_sizes[1];
        let (_, wh, hh) = highlight_sizes[2];
        assert!(
            (w2 as i32 - (w1 * 2) as i32).abs() <= 4 && (h2 as i32 - (h1 * 2) as i32).abs() <= 4,
            "scale={scale}: 2x highlight ({w2}x{h2}) must be ~2x the 1x highlight ({w1}x{h1})"
        );
        assert!(
            (wh as i32 - (w1 / 2) as i32).abs() <= 4 && (hh as i32 - (h1 / 2) as i32).abs() <= 4,
            "scale={scale}: 0.5x highlight ({wh}x{hh}) must be ~0.5x the 1x highlight ({w1}x{h1})"
        );

        // Non-positive and non-finite visual_zoom return cleanly without painting.
        for bad_zoom in [0.0_f64, -1.0, -0.25, f64::NAN, f64::INFINITY] {
            let mut scene = Scene::new();
            {
                let mut doc = full_harness.base_mut();
                paint_scene(&mut scene, &mut doc, bad_zoom, 300, 360, 0, 0);
            }
            assert!(
                scene.commands.is_empty(),
                "scale={scale}, bad_zoom={bad_zoom}: paint_scene must emit zero commands"
            );
        }
    }
}

#[test]
fn open_select_row_glyph_runs_scale_and_disable_pixel_snap_under_visual_zoom() {
    let html = r#"<html><body style="margin:0; background:#ffffff;">
        <select id="pick" style="position:absolute; left:16px; top:16px; width:160px; font-size:16px;">
            <option value="a">Alpha</option>
            <option value="b" selected>Beta</option>
            <option value="c">Gamma</option>
        </select>
    </body></html>"#;

    for scale in [1.0_f32, 2.0_f32] {
        for incremental in [false, true] {
            let ctx = format!("scale={scale}, incremental={incremental}");
            let mut harness = Harness::<HtmlDocument>::from_html_with(
                html,
                HarnessOptions {
                    width: (320.0 * scale) as u32,
                    height: (240.0 * scale) as u32,
                    scale,
                    font_ctx: Some(stand::font_ctx()),
                    incremental: Some(incremental),
                    ..Default::default()
                },
            );

            // Count GlyphRun commands while the select is closed so we can isolate overlay rows.
            let mut closed_scene = Scene::new();
            {
                let mut doc = harness.base_mut();
                paint_scene(&mut closed_scene, &mut doc, 1.0, 320, 240, 0, 0);
            }
            let closed_glyph_count = closed_scene
                .commands
                .iter()
                .filter(|cmd| matches!(cmd, RenderCommand::GlyphRun(_)))
                .count();
            assert!(
                closed_glyph_count >= 1,
                "{ctx}: closed select must emit at least one GlyphRun for its label"
            );

            let pick = harness.node("#pick");
            harness.base_mut().set_focus_to(pick);
            harness.pump();
            harness.press(Key::Named(NamedKey::Enter));
            let view = harness
                .base()
                .select_list_view()
                .unwrap_or_else(|| panic!("{ctx}: select list view expected when open"));
            assert_eq!(view.rows.len(), 3, "{ctx}: expected 3 visible popup rows");

            // At visual_zoom == 1.0: identity linear transform and pixel snapping active.
            let mut scene_1x = Scene::new();
            {
                let mut doc = harness.base_mut();
                paint_scene(
                    &mut scene_1x,
                    &mut doc,
                    1.0,
                    (320.0 * scale) as u32,
                    (240.0 * scale) as u32,
                    0,
                    0,
                );
            }
            let glyphs_1x: Vec<_> = scene_1x
                .commands
                .iter()
                .filter_map(|cmd| match cmd {
                    RenderCommand::GlyphRun(g) => Some(g),
                    _ => None,
                })
                .collect();
            let overlay_1x = &glyphs_1x[closed_glyph_count..];
            assert_eq!(
                overlay_1x.len(),
                3,
                "{ctx}: expected 3 overlay row GlyphRuns at 1.0x"
            );
            for (idx, glyph) in overlay_1x.iter().enumerate() {
                let c = glyph.transform.as_coeffs();
                assert_eq!(
                    (c[0], c[1], c[2], c[3]),
                    (1.0, 0.0, 0.0, 1.0),
                    "{ctx}: row {idx} at 1.0x must use identity linear transform"
                );
                assert_ne!(
                    glyph.pixel_snap,
                    GlyphPixelSnap::None,
                    "{ctx}: row {idx} at 1.0x must keep pixel snapping enabled"
                );
            }

            // At visual_zoom != 1.0: visual_zoom scale transform and GlyphPixelSnap::None.
            for visual_zoom in [1.5_f64, 2.0_f64] {
                let mut scene_z = Scene::new();
                {
                    let mut doc = harness.base_mut();
                    paint_scene(
                        &mut scene_z,
                        &mut doc,
                        visual_zoom,
                        (320.0 * f64::from(scale) * visual_zoom) as u32,
                        (240.0 * f64::from(scale) * visual_zoom) as u32,
                        0,
                        0,
                    );
                }
                let glyphs_z: Vec<_> = scene_z
                    .commands
                    .iter()
                    .filter_map(|cmd| match cmd {
                        RenderCommand::GlyphRun(g) => Some(g),
                        _ => None,
                    })
                    .collect();
                let overlay_z = &glyphs_z[closed_glyph_count..];
                assert_eq!(
                    overlay_z.len(),
                    3,
                    "{ctx}, zoom={visual_zoom}: expected 3 overlay row GlyphRuns"
                );
                for (idx, (g1, gz)) in overlay_1x.iter().zip(overlay_z.iter()).enumerate() {
                    let c1 = g1.transform.as_coeffs();
                    let cz = gz.transform.as_coeffs();
                    assert_eq!(
                        (cz[0], cz[1], cz[2], cz[3]),
                        (visual_zoom, 0.0, 0.0, visual_zoom),
                        "{ctx}, zoom={visual_zoom}: row {idx} must scale by visual_zoom"
                    );
                    assert_eq!(
                        gz.pixel_snap,
                        GlyphPixelSnap::None,
                        "{ctx}, zoom={visual_zoom}: row {idx} must disable pixel snapping"
                    );
                    assert!(
                        (cz[4] - c1[4] * visual_zoom).abs() < 1e-6,
                        "{ctx}, zoom={visual_zoom}: row {idx} x-origin {} must scale from {} * {}",
                        cz[4],
                        c1[4],
                        visual_zoom
                    );
                    assert!(
                        (cz[5] - c1[5] * visual_zoom).abs() < 1e-6,
                        "{ctx}, zoom={visual_zoom}: row {idx} y-origin {} must scale from {} * {}",
                        cz[5],
                        c1[5],
                        visual_zoom
                    );
                }
            }
        }
    }
}

#[test]
fn open_select_scene_commands_pin_border_text_offset_and_thumb_geometry() {
    use peniko::kurbo::{Rect, Shape as _};

    let scale = 2.0_f32;
    let visual_zoom = 1.5_f64;
    let effective = f64::from(scale) * visual_zoom;
    let initial_x = 13_u32;
    let initial_y = 7_u32;

    let mut harness = overflowing_select_harness(scale, false);
    let view = harness
        .base()
        .select_list_view()
        .expect("open overflowing select exposes SelectListView");
    let thumb_css = view.thumb.expect("overflowing select exposes scroll thumb");

    let mut scene = Scene::new();
    {
        let mut doc = harness.base_mut();
        paint_scene(
            &mut scene,
            &mut doc,
            visual_zoom,
            (320.0 * effective) as u32,
            (380.0 * effective) as u32,
            initial_x,
            initial_y,
        );
    }

    let device_rect = |r: blitz_dom::BoundingRect| {
        Rect::new(
            f64::from(initial_x) + r.x * effective,
            f64::from(initial_y) + r.y * effective,
            f64::from(initial_x) + (r.x + r.width) * effective,
            f64::from(initial_y) + (r.y + r.height) * effective,
        )
    };

    // 1. List box border stroke: exact width and inset rect (select_list.rs:89,95).
    let expected_box_w = SelectListView::BORDER_WIDTH * effective;
    let expected_box_rect = device_rect(view.bounds).inset(-expected_box_w / 2.0);
    let box_stroke = scene
        .commands
        .iter()
        .filter_map(|cmd| match cmd {
            RenderCommand::Stroke(s) => Some(s),
            _ => None,
        })
        .find(|s| {
            let bb = s.shape.bounding_box();
            (bb.x0 - expected_box_rect.x0).abs() < 1e-3
                && (bb.y0 - expected_box_rect.y0).abs() < 1e-3
                && (bb.x1 - expected_box_rect.x1).abs() < 1e-3
                && (bb.y1 - expected_box_rect.y1).abs() < 1e-3
        })
        .expect("list box border stroke present");
    assert!(
        (box_stroke.style.width - expected_box_w).abs() < 1e-6,
        "list box border width: expected {expected_box_w}, got {}",
        box_stroke.style.width
    );

    // 2. Row glyph x-origin includes non-zero initial_x + row.text_x * effective (select_list.rs:128).
    let first_row = &view.rows[0];
    let expected_text_x = f64::from(initial_x) + first_row.text_x * effective;
    assert!(
        scene.commands.iter().any(|cmd| match cmd {
            RenderCommand::GlyphRun(g) =>
                (g.transform.as_coeffs()[4] - expected_text_x).abs() < 1e-3,
            _ => false,
        }),
        "expected overlay row GlyphRun at x={expected_text_x}"
    );

    // 3. Scroll thumb fill rounded-rect radius and stroke inset + radius (select_list.rs:180,190,196).
    let thumb_dev = device_rect(thumb_css);
    let expected_radius = thumb_dev.width() / 2.0;
    let expected_fill_path = thumb_dev.to_rounded_rect(expected_radius).to_path(0.1);
    assert!(
        scene.commands.iter().any(|cmd| match cmd {
            RenderCommand::Fill(f) => f.shape == expected_fill_path,
            _ => false,
        }),
        "thumb fill rounded-rect must match exact device rect and radius={expected_radius}"
    );

    let expected_stroke_rect = thumb_dev.inset(-effective / 2.0);
    let expected_stroke_radius = (expected_radius - effective / 2.0).max(0.0);
    let expected_stroke_path = expected_stroke_rect
        .to_rounded_rect(expected_stroke_radius)
        .to_path(0.1);
    let thumb_stroke = scene
        .commands
        .iter()
        .filter_map(|cmd| match cmd {
            RenderCommand::Stroke(s) => Some(s),
            _ => None,
        })
        .find(|s| s.shape == expected_stroke_path)
        .expect("thumb stroke rounded-rect must match exact inset rect and radius");
    assert!(
        (thumb_stroke.style.width - effective).abs() < 1e-6,
        "thumb stroke width: expected {effective}, got {}",
        thumb_stroke.style.width
    );
}
