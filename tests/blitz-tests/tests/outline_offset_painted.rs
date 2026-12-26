//! Headless CPU pixel-readback regression tests for CSS `outline-offset` and `outline-style`.
//!
//! Verifies positive, negative, and clamped `outline-offset`, patterned outline styles
//! (`dashed`, `dotted`) versus `solid`, and non-painted `outline-style: auto` / `none`
//! across DPR `1.0` and `2.0` and both full (`incremental = false`) and incremental
//! (`incremental = true`) layout modes.

use blitz_html::HtmlDocument;
use blitz_test_harness::{Harness, HarnessOptions, Raster};
use seven_guis::stand;

const CSS_WIDTH: u32 = 200;
const CSS_HEIGHT: u32 = 160;

#[track_caller]
fn render_outline(box_style: &str, scale: f32, incremental: bool) -> Raster {
    let html = format!(
        r#"<html><body style="margin:0; background:#ffffff;">
            <div id="target" style="{box_style}"></div>
        </body></html>"#
    );
    let mut harness = Harness::<HtmlDocument>::from_html_with(
        &html,
        HarnessOptions {
            width: (CSS_WIDTH as f32 * scale) as u32,
            height: (CSS_HEIGHT as f32 * scale) as u32,
            scale,
            font_ctx: Some(stand::font_ctx()),
            incremental: Some(incremental),
            ..Default::default()
        },
    );
    let rect = harness.layout_rect("#target");
    assert!(
        rect.width > 0.0 && rect.height > 0.0,
        "scale={scale}, incremental={incremental}: target box must have non-zero layout"
    );
    harness.screenshot().unwrap_or_else(|err| {
        panic!("scale={scale}, incremental={incremental}: screenshot failed: {err:?}")
    })
}

fn pixel(raster: &Raster, x: u32, y: u32) -> [u8; 3] {
    let idx = ((y * raster.width + x) * 4) as usize;
    [raster.rgba[idx], raster.rgba[idx + 1], raster.rgba[idx + 2]]
}

fn is_red(rgb: [u8; 3]) -> bool {
    rgb[0] >= 220 && rgb[1] <= 35 && rgb[2] <= 35
}

fn red_bbox_and_count(raster: &Raster) -> Option<((u32, u32, u32, u32), usize)> {
    let mut min_x = raster.width;
    let mut min_y = raster.height;
    let mut max_x = 0;
    let mut max_y = 0;
    let mut count = 0;
    for y in 0..raster.height {
        for x in 0..raster.width {
            if is_red(pixel(raster, x, y)) {
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
                count += 1;
            }
        }
    }
    (count > 0).then_some(((min_x, min_y, max_x, max_y), count))
}

#[test]
fn positive_outline_offset_shifts_ring_outward_across_scales_and_layout_modes() {
    let base_box = "position:absolute; left:60px; top:60px; width:60px; height:40px; background:#0000ff; outline:4px solid #ff0000;";
    let style_0 = format!("{base_box} outline-offset:0px;");
    let style_10 = format!("{base_box} outline-offset:10px;");

    for scale in [1.0_f32, 2.0_f32] {
        let s = scale as u32;
        let shot_0_full = render_outline(&style_0, scale, false);
        let shot_0_inc = render_outline(&style_0, scale, true);
        assert_eq!(
            shot_0_full, shot_0_inc,
            "scale={scale}: outline-offset:0px must be byte-identical across layout modes"
        );

        let shot_10_full = render_outline(&style_10, scale, false);
        let shot_10_inc = render_outline(&style_10, scale, true);
        assert_eq!(
            shot_10_full, shot_10_inc,
            "scale={scale}: outline-offset:10px must be byte-identical across layout modes"
        );

        let (bbox_0, count_0) = red_bbox_and_count(&shot_0_full)
            .unwrap_or_else(|| panic!("scale={scale}: expected red outline pixels at offset 0"));
        let (bbox_10, count_10) = red_bbox_and_count(&shot_10_full)
            .unwrap_or_else(|| panic!("scale={scale}: expected red outline pixels at offset 10"));

        assert_eq!(
            bbox_0,
            (56 * s, 56 * s, 124 * s - 1, 104 * s - 1),
            "scale={scale}: unexpected 0px outline bbox"
        );
        assert_eq!(
            bbox_10,
            (
                bbox_0.0 - 10 * s,
                bbox_0.1 - 10 * s,
                bbox_0.2 + 10 * s,
                bbox_0.3 + 10 * s,
            ),
            "scale={scale}: 10px outline-offset must shift outer ring by 10 * scale device px"
        );
        assert!(
            count_10 > count_0,
            "scale={scale}: outward offset ring perimeter must paint more red pixels"
        );

        // Gap between border box [60..120, 60..100] and inner outline edge [50..130, 50..110] stays white.
        for (gx, gy) in [
            (55 * s, 80 * s),
            (125 * s, 80 * s),
            (90 * s, 55 * s),
            (90 * s, 105 * s),
        ] {
            assert_eq!(
                pixel(&shot_10_full, gx, gy),
                [255, 255, 255],
                "scale={scale}: gap pixel ({gx}, {gy}) must remain white background"
            );
        }
        assert_eq!(
            pixel(&shot_10_full, 90 * s, 80 * s),
            [0, 0, 255],
            "scale={scale}: box interior must remain blue"
        );
    }
}

#[test]
fn negative_and_clamped_outline_offset_stay_inside_border_box() {
    let base_box = "position:absolute; left:40px; top:40px; width:80px; height:60px; box-sizing:border-box; border:2px solid #0000ff; background:transparent; outline:4px solid #ff0000;";
    let style_neg8 = format!("{base_box} outline-offset:-8px;");
    let style_neg200 = format!("{base_box} outline-offset:-200px;");

    let neg8_full = render_outline(&style_neg8, 1.0, false);
    let neg8_inc = render_outline(&style_neg8, 1.0, true);
    assert_eq!(
        neg8_full, neg8_inc,
        "outline-offset:-8px must be byte-identical across layout modes"
    );

    let (bbox_neg8, _) = red_bbox_and_count(&neg8_full)
        .expect("outline-offset:-8px must paint an inward outline ring");
    assert_eq!(
        bbox_neg8,
        (44, 44, 115, 95),
        "outline-offset:-8px with 4px width must sit 4px inside the [40..120, 40..100] border box"
    );
    assert_eq!(
        pixel(&neg8_full, 41, 70),
        [0, 0, 255],
        "element border must remain blue around inward outline"
    );
    assert_eq!(
        pixel(&neg8_full, 43, 70),
        [255, 255, 255],
        "gap between element border and inward outline must remain white"
    );
    assert_eq!(
        pixel(&neg8_full, 46, 70),
        [255, 0, 0],
        "inward outline ring must paint red"
    );
    assert_eq!(
        pixel(&neg8_full, 80, 70),
        [255, 255, 255],
        "box center inside inward outline ring must stay white"
    );

    let neg200_full = render_outline(&style_neg200, 1.0, false);
    let neg200_inc = render_outline(&style_neg200, 1.0, true);
    assert_eq!(
        neg200_full, neg200_inc,
        "outline-offset:-200px must be byte-identical across layout modes"
    );

    let (bbox_neg200, _) = red_bbox_and_count(&neg200_full)
        .expect("large negative outline-offset must clamp rather than vanish or panic");
    assert!(
        bbox_neg200.0 >= 40 && bbox_neg200.1 >= 40 && bbox_neg200.2 < 120 && bbox_neg200.3 < 100,
        "clamped negative outline must stay strictly inside border box [40..120, 40..100], got {bbox_neg200:?}"
    );
    assert_eq!(
        bbox_neg200,
        (76, 66, 83, 73),
        "large negative offset clamps to an 8x8 centered outline box inside [40..120, 40..100]"
    );
    assert_eq!(
        pixel(&neg200_full, 39, 70),
        [255, 255, 255],
        "nothing outside border box may be painted when outline-offset clamps"
    );
}

#[test]
fn patterned_and_hidden_outline_styles_render_distinctly_across_layout_modes() {
    let style_for = |outline_style: &str| {
        format!(
            "position:absolute; left:40px; top:40px; width:100px; height:60px; background:#0000ff; outline-width:6px; outline-offset:6px; outline-color:#ff0000; outline-style:{outline_style};"
        )
    };

    for incremental in [false, true] {
        let solid = render_outline(&style_for("solid"), 1.0, incremental);
        let dashed = render_outline(&style_for("dashed"), 1.0, incremental);
        let dotted = render_outline(&style_for("dotted"), 1.0, incremental);
        let auto = render_outline(&style_for("auto"), 1.0, incremental);
        let none = render_outline(&style_for("none"), 1.0, incremental);

        let (_, solid_count) = red_bbox_and_count(&solid)
            .unwrap_or_else(|| panic!("incremental={incremental}: solid outline must paint red"));
        let (_, dashed_count) = red_bbox_and_count(&dashed)
            .unwrap_or_else(|| panic!("incremental={incremental}: dashed outline must paint red"));
        let (_, dotted_count) = red_bbox_and_count(&dotted)
            .unwrap_or_else(|| panic!("incremental={incremental}: dotted outline must paint red"));

        assert!(
            dashed_count < solid_count,
            "incremental={incremental}: dashed outline ({dashed_count}) must paint fewer red pixels than solid ({solid_count})"
        );
        assert!(
            dotted_count < solid_count,
            "incremental={incremental}: dotted outline ({dotted_count}) must paint fewer red pixels than solid ({solid_count})"
        );
        assert_ne!(
            dashed, solid,
            "incremental={incremental}: dashed outline raster must differ from solid"
        );
        assert_ne!(
            dotted, solid,
            "incremental={incremental}: dotted outline raster must differ from solid"
        );
        assert_ne!(
            dotted, dashed,
            "incremental={incremental}: dotted outline raster must differ from dashed"
        );

        assert_eq!(
            red_bbox_and_count(&auto),
            None,
            "incremental={incremental}: outline-style:auto must paint zero outline pixels"
        );
        assert_eq!(
            red_bbox_and_count(&none),
            None,
            "incremental={incremental}: outline-style:none must paint zero outline pixels"
        );
        assert_eq!(
            auto, none,
            "incremental={incremental}: outline-style:auto and none must produce identical frames"
        );
    }

    for kind in ["solid", "dashed", "dotted", "auto", "none"] {
        assert_eq!(
            render_outline(&style_for(kind), 1.0, false),
            render_outline(&style_for(kind), 1.0, true),
            "outline-style:{kind} must be byte-identical across full and incremental layout"
        );
    }
}
