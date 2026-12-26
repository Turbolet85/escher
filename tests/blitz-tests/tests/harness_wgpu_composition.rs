//! End-to-end headless WGPU viewport composition tests.
//!
//! Verifies that [`WgpuViewportWidget`] composites RGBA8 frames strictly inside each `<object>`'s
//! physical content box across `Harness::screenshot`, `Harness::screenshot_rect`,
//! `escher_driver::Session` (whole and element-cropped), Unix socket wire, and MCP framing,
//! byte-identically across both layout modes (`incremental = false` and `incremental = true`),
//! with DOM overlays and open `<select>` popups painting above and answering hits first, DPR
//! scaling, ancestor clipping, CSS transforms (including panic-free non-invertible transforms),
//! password masking, `off-screen` and `fonts-unavailable` refusals, the `1,048,576`-byte answer
//! size bound, and display-free zero-stderr live WGPU shader composition.

use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use blitz_test_harness::{
    AdapterPolicy, BackendMask, DEFAULT_DEVICE_TIMEOUT, HarnessOptions, HeadlessWgpuContext,
    HeadlessWgpuError, HeadlessWgpuOptions, OffscreenReadbackError, OffscreenTargetOptions,
    PixelRect, Raster, ScreenshotError, ViewportSampling, ViewportStateHandle, WgpuViewportOptions,
    WgpuViewportWidget, enumerate_headless_adapters, raster_has_non_blank_pixels, wgpu,
};
use blitz_traits::shell::{ColorScheme, Viewport};
use dioxus::prelude::*;
use dioxus_native_dom::CustomWidgetAttr;
use escher_driver::{Cause, Session, SessionError};
use seven_guis::stand;

mod session_common;
use session_common::{
    act, canvas_full, click, mcp_tool_result, refused, refused_unchanged, screenshot,
    screenshot_of, serve_lines, shot, tool_call, type_into,
};
mod wgpu_common;
use wgpu_common::{build_gradient_pipeline, record_gradient_pass};

const VIEWPORT_W: u32 = 800;
const VIEWPORT_H: u32 = 600;

/// Distinct RGBA8 colors for the 4 quadrants of deterministic test frames.
const QUAD_TL: [u8; 4] = [220, 30, 30, 255];
const QUAD_TR: [u8; 4] = [30, 200, 40, 255];
const QUAD_BL: [u8; 4] = [35, 60, 230, 255];
const QUAD_BR: [u8; 4] = [240, 210, 20, 255];

const PADDING_BG: [u8; 4] = [180, 180, 180, 255];
const BORDER_COLOR: [u8; 4] = [20, 20, 20, 255];
const OVERLAY_BG: [u8; 4] = [160, 20, 200, 255];
const WHITE: [u8; 4] = [255, 255, 255, 255];

fn quadrant_raster(width: u32, height: u32) -> Raster {
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    let half_w = width / 2;
    let half_h = height / 2;
    for y in 0..height {
        for x in 0..width {
            let color = match (x < half_w, y < half_h) {
                (true, true) => QUAD_TL,
                (false, true) => QUAD_TR,
                (true, false) => QUAD_BL,
                (false, false) => QUAD_BR,
            };
            rgba.extend_from_slice(&color);
        }
    }
    Raster {
        width,
        height,
        rgba,
    }
}

fn high_entropy_raster(width: u32, height: u32) -> Raster {
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    let mut state: u32 = 0x1234_5678;
    for _ in 0..(width * height) {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        let bytes = state.to_le_bytes();
        rgba.extend_from_slice(&[bytes[0], bytes[1], bytes[2], 255]);
    }
    Raster {
        width,
        height,
        rgba,
    }
}

#[track_caller]
fn decode_png(png_bytes: &[u8]) -> (u32, u32, Vec<u8>) {
    let decoder = png::Decoder::new(std::io::Cursor::new(png_bytes));
    let mut reader = decoder.read_info().expect("shot must decode as PNG");
    let mut buf = vec![0; reader.output_buffer_size().expect("bounded image")];
    let info = reader.next_frame(&mut buf).expect("PNG must hold a frame");
    assert!(info.color_type == png::ColorType::Rgba && info.bit_depth == png::BitDepth::Eight);
    buf.truncate(info.buffer_size());
    (info.width, info.height, buf)
}

#[track_caller]
fn pixel(rgba: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
    let at = ((y * width + x) * 4) as usize;
    [rgba[at], rgba[at + 1], rgba[at + 2], rgba[at + 3]]
}

fn crop_rgba(
    rgba: &[u8],
    frame_width: u32,
    (x, y, width, height): (u32, u32, u32, u32),
) -> Vec<u8> {
    let mut out = Vec::with_capacity((width * height * 4) as usize);
    for row in y..(y + height) {
        let start = ((row * frame_width + x) * 4) as usize;
        out.extend_from_slice(&rgba[start..start + (width * 4) as usize]);
    }
    out
}

#[track_caller]
fn assert_host_sterile_readback_error(err: OffscreenReadbackError) {
    let meaning = err.meaning();
    let remedy = err.remedy();
    let display = err.to_string();
    assert!(!meaning.is_empty() && !remedy.is_empty() && meaning != remedy);
    assert!(display.contains(meaning) && display.contains(remedy));
    for text in [meaning, remedy, display.as_str()] {
        assert!(!text.contains('/') && !text.contains('\\'), "{text}");
    }
}

#[track_caller]
fn assert_host_sterile_adapter_error(err: HeadlessWgpuError) {
    let meaning = err.meaning();
    let remedy = err.remedy();
    let display = err.to_string();
    assert!(!meaning.is_empty() && !remedy.is_empty() && meaning != remedy);
    assert!(display.contains(meaning) && display.contains(remedy));
    for text in [meaning, remedy, display.as_str()] {
        assert!(!text.contains('/') && !text.contains('\\'), "{text}");
    }
}

type StateSlot = Arc<Mutex<Option<ViewportStateHandle>>>;

#[derive(Props, Clone)]
struct ViewportProps {
    style: &'static str,
    options: WgpuViewportOptions,
    slot: StateSlot,
}

impl PartialEq for ViewportProps {
    fn eq(&self, other: &Self) -> bool {
        self.style == other.style
            && self.options == other.options
            && Arc::ptr_eq(&self.slot, &other.slot)
    }
}

fn single_quadrant_viewport(props: ViewportProps) -> Element {
    let slot = props.slot.clone();
    let options = props.options;
    let attr = use_hook(move || {
        let widget =
            WgpuViewportWidget::from_raster_fn(options, |w, h, _, _| Ok(quadrant_raster(w, h)));
        *slot.lock().expect("state slot unlocked") = Some(widget.state_handle());
        CustomWidgetAttr::new(widget)
    });
    rsx! {
        object { id: "wgpu-vp", style: props.style, "data": attr }
    }
}

// ---------------------------------------------------------------------------
// 1. Content-box placement, full-screen & element-cropped shots, Session::canvas
// ---------------------------------------------------------------------------

#[test]
fn content_box_placement_and_driver_shots_match_across_layout_modes() {
    // Border box at (20, 20)..(170, 120): 5px border + 10px padding -> content box (35, 35)..(155, 105) = 120x70.
    const PADDED_STYLE: &str = "position: fixed; left: 20px; top: 20px; display: block; \
        box-sizing: content-box; width: 120px; height: 70px; padding: 10px; \
        border: 5px solid rgb(20, 20, 20); background: rgb(180, 180, 180);";

    let mut mode_frames: Vec<Raster> = Vec::new();

    for incremental in [false, true] {
        let at = format!("incremental={incremental}");
        let slot: StateSlot = Arc::new(Mutex::new(None));
        let slot_for_boot = slot.clone();
        let mut session = Session::start("wgpu-placement", move || {
            stand::boot_alone(
                single_quadrant_viewport,
                move || ViewportProps {
                    style: PADDED_STYLE,
                    options: WgpuViewportOptions::default(),
                    slot: slot_for_boot.clone(),
                },
                stand::options(incremental),
            )
        })
        .expect("session starts");

        let harness_whole = session
            .harness_mut()
            .screenshot()
            .expect("harness whole shot succeeds");
        assert_eq!(
            (harness_whole.width, harness_whole.height),
            (VIEWPORT_W, VIEWPORT_H)
        );

        // Verify content-box quadrants, padding, border, and outside page.
        assert_eq!(
            pixel(&harness_whole.rgba, VIEWPORT_W, 45, 45),
            QUAD_TL,
            "{at}: TL quadrant"
        );
        assert_eq!(
            pixel(&harness_whole.rgba, VIEWPORT_W, 145, 45),
            QUAD_TR,
            "{at}: TR quadrant"
        );
        assert_eq!(
            pixel(&harness_whole.rgba, VIEWPORT_W, 45, 95),
            QUAD_BL,
            "{at}: BL quadrant"
        );
        assert_eq!(
            pixel(&harness_whole.rgba, VIEWPORT_W, 145, 95),
            QUAD_BR,
            "{at}: BR quadrant"
        );
        assert_eq!(
            pixel(&harness_whole.rgba, VIEWPORT_W, 28, 50),
            PADDING_BG,
            "{at}: left padding"
        );
        assert_eq!(
            pixel(&harness_whole.rgba, VIEWPORT_W, 160, 50),
            PADDING_BG,
            "{at}: right padding"
        );
        assert_eq!(
            pixel(&harness_whole.rgba, VIEWPORT_W, 22, 50),
            BORDER_COLOR,
            "{at}: left border"
        );
        assert_eq!(
            pixel(&harness_whole.rgba, VIEWPORT_W, 220, 220),
            WHITE,
            "{at}: outside page"
        );

        // Harness::screenshot_rect over the content box matches whole frame slice.
        let rect_shot = session
            .harness_mut()
            .screenshot_rect(PixelRect {
                x: 35,
                y: 35,
                width: 120,
                height: 70,
            })
            .expect("harness screenshot_rect succeeds");
        assert_eq!((rect_shot.width, rect_shot.height), (120, 70));
        assert_eq!(
            rect_shot.rgba,
            crop_rgba(&harness_whole.rgba, VIEWPORT_W, (35, 35, 120, 70)),
            "{at}: screenshot_rect matches whole frame slice"
        );

        // Driver whole screenshot PNG decodes byte-identically to harness raster.
        let driver_whole = shot(&mut session, &screenshot()).expect("driver whole shot succeeds");
        let (dw, dh, driver_rgba) = decode_png(&driver_whole.png);
        assert_eq!((dw, dh), (VIEWPORT_W, VIEWPORT_H));
        assert_eq!(
            driver_rgba, harness_whole.rgba,
            "{at}: driver PNG matches harness raster"
        );

        // Driver element-cropped screenshot crops to the border box (20, 20, 150, 100).
        let elem_shot =
            shot(&mut session, &screenshot_of("wgpu-vp")).expect("element shot succeeds");
        let (ew, eh, elem_rgba) = decode_png(&elem_shot.png);
        assert_eq!(
            (ew, eh),
            (150, 100),
            "{at}: element crop matches border box"
        );
        assert_eq!(
            elem_rgba,
            crop_rgba(&harness_whole.rgba, VIEWPORT_W, (20, 20, 150, 100)),
            "{at}: element crop matches whole slice"
        );

        // Session::canvas records Paint::Image without leaking raw pixel bytes.
        let canvas_reading = session.canvas("wgpu-vp").expect("canvas reading succeeds");
        assert!(canvas_reading.canvas, "{at}: element has canvas");
        assert_eq!((canvas_reading.width, canvas_reading.height), (120.0, 70.0));
        assert_eq!(
            canvas_reading.images.len(),
            1,
            "{at}: one Paint::Image resource"
        );
        let canvas_json = session
            .run(&canvas_full("wgpu-vp"))
            .expect("canvas full succeeds")
            .to_json();
        assert!(
            canvas_json.contains(r#""images":["#),
            "{at}: JSON lists image metadata"
        );
        assert!(
            canvas_json.len() < 4096,
            "{at}: canvas JSON does not dump raw pixel bytes"
        );

        // ViewportStateHandle recorded paint metrics cleanly.
        let handle = slot
            .lock()
            .expect("slot unlocked")
            .clone()
            .expect("handle set");
        let state = handle.get();
        assert!(state.painted_frames >= 1, "{at}: frames recorded");
        assert_eq!(state.last_size, Some((120, 70)), "{at}: content box size");
        assert_eq!(state.last_raster_size, Some((120, 70)), "{at}: raster size");
        assert_eq!(state.last_error, None, "{at}: no error");

        mode_frames.push(harness_whole);
    }

    assert_eq!(
        mode_frames[0], mode_frames[1],
        "incremental=false and incremental=true must be byte-identical"
    );
}

// ---------------------------------------------------------------------------
// 2. CSS stacking order, DOM overlays & open <select> popups
// ---------------------------------------------------------------------------

#[derive(Props, Clone)]
struct OverlayProps {
    overlay_clicks: Arc<AtomicU64>,
}

impl PartialEq for OverlayProps {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.overlay_clicks, &other.overlay_clicks)
    }
}

fn stacking_and_select_page(props: OverlayProps) -> Element {
    let clicks = props.overlay_clicks.clone();
    let mut chosen = use_signal(|| "a".to_string());
    let attr = use_hook(|| {
        let widget =
            WgpuViewportWidget::from_raster_fn(WgpuViewportOptions::default(), |w, h, _, _| {
                Ok(quadrant_raster(w, h))
            });
        CustomWidgetAttr::new(widget)
    });
    rsx! {
        div { id: "stack-root", style: "position: fixed; left: 0; top: 0; width: 800px; height: 600px;",
            // Select positioned directly above the WGPU viewport so its open list overlaps it.
            select {
                id: "stack-select",
                style: "position: absolute; left: 40px; top: 10px; width: 140px; height: 28px; font-size: 16px; z-index: 2;",
                value: "{chosen}",
                onchange: move |evt| chosen.set(evt.value()),
                option { id: "opt-a", value: "a", "Alpha" }
                option { id: "opt-b", value: "b", "Beta" }
                option { id: "opt-c", value: "c", "Gamma" }
            }
            // WGPU viewport at (20, 50)..(260, 210) with z-index: 1.
            object {
                id: "wgpu-under",
                style: "position: absolute; left: 20px; top: 50px; display: block; width: 240px; height: 160px; z-index: 1;",
                "data": attr,
            }
            // Higher z-index DOM overlay at (160, 80)..(240, 140) covering the right half of WGPU viewport.
            button {
                id: "dom-overlay",
                style: "position: absolute; left: 160px; top: 80px; width: 80px; height: 60px; \
                        z-index: 10; background: rgb(160, 20, 200); border: none; color: white;",
                onclick: move |_| {
                    clicks.fetch_add(1, Ordering::SeqCst);
                },
                "Top"
            }
        }
    }
}

#[test]
fn dom_overlay_and_open_select_paint_above_wgpu_viewport_and_answer_hits_first() {
    let mut mode_closed_frames: Vec<Raster> = Vec::new();
    let mut mode_open_frames: Vec<Raster> = Vec::new();

    for incremental in [false, true] {
        let at = format!("incremental={incremental}");
        let clicks = Arc::new(AtomicU64::new(0));
        let clicks_for_boot = clicks.clone();
        let mut session = Session::start("wgpu-stack", move || {
            stand::boot_alone(
                stacking_and_select_page,
                move || OverlayProps {
                    overlay_clicks: clicks_for_boot.clone(),
                },
                stand::options(incremental),
            )
        })
        .expect("session starts");

        // Closed state: overlay paints above WGPU pixels at (170, 90); WGPU quadrant paints at (40, 70).
        let closed = session
            .harness_mut()
            .screenshot()
            .expect("closed shot succeeds");
        assert_eq!(
            pixel(&closed.rgba, VIEWPORT_W, 40, 70),
            QUAD_TL,
            "{at}: uncovered WGPU TL"
        );
        assert_eq!(
            pixel(&closed.rgba, VIEWPORT_W, 170, 90),
            OVERLAY_BG,
            "{at}: overlay above WGPU"
        );

        // Hit-testing over the overlay hits #dom-overlay, not #wgpu-under, and driver click fires handler.
        let overlay_node = session.harness().node("#dom-overlay");
        let hit = session.harness().hit(170.0, 90.0).expect("hit at overlay");
        let resolved_hit = session
            .harness()
            .base()
            .nearest_non_anonymous_ancestor(hit.node_id);
        assert_eq!(
            resolved_hit,
            Some(overlay_node),
            "{at}: overlay answers hit first"
        );
        assert!(
            act(&mut session, &click("dom-overlay")).is_some(),
            "{at}: driver click hits overlay"
        );
        assert_eq!(
            clicks.load(Ordering::SeqCst),
            1,
            "{at}: overlay click handler ran"
        );

        // Open the <select> list so it drops over the WGPU viewport at x=40..180, y>=38.
        assert!(
            act(&mut session, &click("stack-select")).is_some(),
            "{at}: select opens"
        );
        let select_node = session.harness().node("#stack-select");
        assert_eq!(
            session.harness().base().open_select(),
            Some(select_node),
            "{at}: select list is open"
        );

        let opt_b_node = session.harness().node("#opt-b");
        let opt_b_rect = session
            .harness()
            .base()
            .select_list_bounds(opt_b_node)
            .expect("opt-b has open select row bounds");
        let sample_x = (opt_b_rect.x + opt_b_rect.width - 4.0) as u32;
        let sample_y = (opt_b_rect.y + opt_b_rect.height / 2.0) as u32;
        assert!(
            sample_y >= 50 && sample_y < 210 && sample_x >= 20 && sample_x < 260,
            "{at}: opt-b row ({sample_x}, {sample_y}) must overlap WGPU viewport"
        );

        // Open select paints white row background above the WGPU pixels.
        let open = session
            .harness_mut()
            .screenshot()
            .expect("open shot succeeds");
        let row_px = pixel(&open.rgba, VIEWPORT_W, sample_x, sample_y);
        assert_eq!(
            row_px, WHITE,
            "{at}: open select row paints above WGPU viewport"
        );

        // Hit testing over the overlapping select row answers the option, not the WGPU object.
        let list_hit = session
            .harness()
            .hit(sample_x as f32, sample_y as f32)
            .expect("hit on open select row");
        assert_ne!(
            list_hit.node_id,
            session.harness().node("#wgpu-under"),
            "{at}: open select row answers hit ahead of WGPU viewport"
        );

        // Driver screenshot --id opt-b crops to the row and leaves the select list open.
        let opt_shot = shot(&mut session, &screenshot_of("opt-b")).expect("option shot succeeds");
        let (ow, oh, opt_rgba) = decode_png(&opt_shot.png);
        assert!(ow > 0 && oh > 0, "{at}: option crop is non-empty");
        let x0 = opt_b_rect.x.floor().max(0.0) as u32;
        let y0 = opt_b_rect.y.floor().max(0.0) as u32;
        let x1 = (opt_b_rect.x + opt_b_rect.width).ceil() as u32;
        let y1 = (opt_b_rect.y + opt_b_rect.height).ceil() as u32;
        assert_eq!(
            (ow, oh),
            (x1 - x0, y1 - y0),
            "{at}: option crop dimensions match outward bounds"
        );
        assert_eq!(
            opt_rgba,
            crop_rgba(&open.rgba, VIEWPORT_W, (x0, y0, ow, oh)),
            "{at}: option crop matches open frame"
        );
        assert_eq!(
            session.harness().base().open_select(),
            Some(select_node),
            "{at}: screenshot --id <option> leaves select open"
        );

        // Clicking opt-b through driver chooses it and closes the list.
        assert!(
            act(&mut session, &click("opt-b")).is_some(),
            "{at}: click opt-b succeeds"
        );
        assert_eq!(
            session
                .harness()
                .base()
                .select_value(select_node)
                .as_deref(),
            Some("b"),
            "{at}: option b selected"
        );
        assert_eq!(
            session.harness().base().open_select(),
            None,
            "{at}: select closed after choice"
        );

        mode_closed_frames.push(closed);
        mode_open_frames.push(open);
    }

    assert_eq!(mode_closed_frames[0], mode_closed_frames[1]);
    assert_eq!(mode_open_frames[0], mode_open_frames[1]);
}

// ---------------------------------------------------------------------------
// 3. DPR scale = 2.0, ancestor clipping (overflow: hidden + border-radius),
//    and CSS transforms (translate, scale, rotate)
// ---------------------------------------------------------------------------

#[test]
fn dpr_scaling_hands_2x_physical_pixels_and_blits_one_to_one() {
    const STYLE: &str = "position: fixed; left: 20px; top: 20px; display: block; \
        box-sizing: content-box; width: 100px; height: 60px; padding: 10px; \
        border: 2px solid rgb(20, 20, 20); background: rgb(180, 180, 180);";

    let mut mode_frames: Vec<Raster> = Vec::new();
    for incremental in [false, true] {
        let at = format!("incremental={incremental}");
        let slot: StateSlot = Arc::new(Mutex::new(None));
        let slot_for_boot = slot.clone();
        let mut session = Session::start("wgpu-dpr", move || {
            stand::boot_alone(
                single_quadrant_viewport,
                move || ViewportProps {
                    style: STYLE,
                    options: WgpuViewportOptions::default(),
                    slot: slot_for_boot.clone(),
                },
                HarnessOptions {
                    width: 800,
                    height: 600,
                    scale: 2.0,
                    ..stand::options(incremental)
                },
            )
        })
        .expect("dpr session starts");

        let raster = session
            .harness_mut()
            .screenshot()
            .expect("dpr shot succeeds");
        let handle = slot.lock().unwrap().clone().unwrap();
        let state = handle.get();
        // 100x60 CSS px * 2.0 DPR = 200x120 physical px handed to WgpuViewportWidget.
        assert_eq!(
            state.last_size,
            Some((200, 120)),
            "{at}: 2x physical content box"
        );
        assert_eq!(
            state.last_raster_size,
            Some((200, 120)),
            "{at}: 2x raster size"
        );

        // Content box in physical px: origin = (20 + 2 + 10) * 2 = 64, size = 200x120 -> (64..264, 64..184).
        assert_eq!(pixel(&raster.rgba, 800, 80, 80), QUAD_TL, "{at}: 2x TL");
        assert_eq!(pixel(&raster.rgba, 800, 240, 80), QUAD_TR, "{at}: 2x TR");
        assert_eq!(pixel(&raster.rgba, 800, 80, 160), QUAD_BL, "{at}: 2x BL");
        assert_eq!(pixel(&raster.rgba, 800, 240, 160), QUAD_BR, "{at}: 2x BR");
        // Padding at physical x = (20 + 2 + 5) * 2 = 54.
        assert_eq!(
            pixel(&raster.rgba, 800, 54, 100),
            PADDING_BG,
            "{at}: 2x padding"
        );

        mode_frames.push(raster);
    }
    assert_eq!(mode_frames[0], mode_frames[1]);
}

fn clipped_viewport_page() -> Element {
    let attr = use_hook(|| {
        let widget =
            WgpuViewportWidget::from_raster_fn(WgpuViewportOptions::default(), |w, h, _, _| {
                Ok(quadrant_raster(w, h))
            });
        CustomWidgetAttr::new(widget)
    });
    rsx! {
        // Clipping ancestor: (40, 40)..(140, 140) with rounded 20px corners.
        // Child WGPU viewport is 200x160 starting at (40, 40), so x>=140 and y>=140 are clipped.
        div {
            id: "clip-box",
            style: "position: fixed; left: 40px; top: 40px; width: 100px; height: 100px; \
                    overflow: hidden; border-radius: 20px;",
            object {
                id: "wgpu-clipped",
                style: "display: block; width: 200px; height: 160px;",
                "data": attr,
            }
        }
    }
}

#[test]
fn ancestor_overflow_hidden_and_border_radius_clip_viewport_and_narrow_element_crop() {
    let mut mode_frames: Vec<Raster> = Vec::new();
    for incremental in [false, true] {
        let at = format!("incremental={incremental}");
        let mut session = Session::start("wgpu-clip", move || {
            stand::boot_alone(clipped_viewport_page, || (), stand::options(incremental))
        })
        .expect("clip session starts");

        let whole = session
            .harness_mut()
            .screenshot()
            .expect("clip whole shot succeeds");
        // Inside unclipped TL quadrant of 200x160 viewport (center of clip box is (90, 90)).
        assert_eq!(
            pixel(&whole.rgba, VIEWPORT_W, 90, 90),
            QUAD_TL,
            "{at}: visible clipped interior"
        );
        // Rounded corner outside border-radius arc at top-left (41, 41) stays white.
        assert_eq!(
            pixel(&whole.rgba, VIEWPORT_W, 41, 41),
            WHITE,
            "{at}: border-radius clips corner"
        );
        // Past clip-box right/bottom edges at (160, 90) and (90, 160) stays white.
        assert_eq!(
            pixel(&whole.rgba, VIEWPORT_W, 160, 90),
            WHITE,
            "{at}: right overflow clipped"
        );
        assert_eq!(
            pixel(&whole.rgba, VIEWPORT_W, 90, 160),
            WHITE,
            "{at}: bottom overflow clipped"
        );

        // Driver element-cropped screenshot is narrowed to the 100x100 clip box.
        let cropped =
            shot(&mut session, &screenshot_of("wgpu-clipped")).expect("clipped crop succeeds");
        let (cw, ch, _) = decode_png(&cropped.png);
        assert_eq!(
            (cw, ch),
            (100, 100),
            "{at}: element crop narrowed by overflow: hidden"
        );

        mode_frames.push(whole);
    }
    assert_eq!(mode_frames[0], mode_frames[1]);
}

#[test]
fn css_transforms_translate_scale_rotate_composite_without_wraparound() {
    let cases: [(&str, &str, (u32, u32), [u8; 4], (u32, u32), [u8; 4]); 3] = [
        (
            "translate",
            "position: fixed; left: 20px; top: 20px; display: block; width: 100px; height: 80px; \
             transform: translate(120px, 60px);",
            (150, 90),
            QUAD_TL,
            (230, 150),
            QUAD_BR,
        ),
        (
            "scale",
            "position: fixed; left: 20px; top: 20px; display: block; width: 100px; height: 80px; \
             transform-origin: 0 0; transform: scale(2);",
            (40, 40),
            QUAD_TL,
            (200, 160),
            QUAD_BR,
        ),
        (
            "rotate-90",
            // 100x100 square at (100, 100) rotated 90deg clockwise around its center (150, 150):
            // TL quadrant moves to top-right (175, 125); BR moves to bottom-left (125, 175).
            "position: fixed; left: 100px; top: 100px; display: block; width: 100px; height: 100px; \
             transform: rotate(90deg);",
            (175, 125),
            QUAD_TL,
            (125, 175),
            QUAD_BR,
        ),
    ];

    for (name, style, p1, c1, p2, c2) in cases {
        let mut mode_frames: Vec<Raster> = Vec::new();
        for incremental in [false, true] {
            let at = format!("{name} incremental={incremental}");
            let slot: StateSlot = Arc::new(Mutex::new(None));
            let slot_for_boot = slot.clone();
            let mut session = Session::start("wgpu-xform", move || {
                stand::boot_alone(
                    single_quadrant_viewport,
                    move || ViewportProps {
                        style,
                        options: WgpuViewportOptions {
                            sampling: ViewportSampling::Linear,
                            ..Default::default()
                        },
                        slot: slot_for_boot.clone(),
                    },
                    stand::options(incremental),
                )
            })
            .expect("transform session starts");

            let raster = session
                .harness_mut()
                .screenshot()
                .expect("transform shot succeeds");
            assert_eq!(
                pixel(&raster.rgba, VIEWPORT_W, p1.0, p1.1),
                c1,
                "{at}: transformed p1"
            );
            assert_eq!(
                pixel(&raster.rgba, VIEWPORT_W, p2.0, p2.1),
                c2,
                "{at}: transformed p2"
            );
            // Outside transformed footprint stays pure white (Extend::Pad produces zero wraparound).
            assert_eq!(
                pixel(&raster.rgba, VIEWPORT_W, 500, 500),
                WHITE,
                "{at}: outside white"
            );
            mode_frames.push(raster);
        }
        assert_eq!(mode_frames[0], mode_frames[1], "{name}: layout modes match");
    }
}

// ---------------------------------------------------------------------------
// 4. Non-invertible transforms & degenerate / oversized bounds
// ---------------------------------------------------------------------------

#[test]
fn non_invertible_transforms_render_zero_pixels_panic_free_and_refuse_off_screen() {
    let singular_styles = [
        (
            "scale-zero-subpixel",
            "position: fixed; left: 110.5px; top: 50.5px; display: block; width: 100px; height: 80px; \
             transform-origin: 0 0; transform: scale(0);",
        ),
        (
            "zero-matrix",
            "position: fixed; left: 60.5px; top: 40.5px; display: block; width: 100px; height: 80px; \
             transform: matrix(0, 0, 0, 0, 0, 0);",
        ),
    ];

    for (label, style) in singular_styles {
        let mut mode_frames: Vec<Raster> = Vec::new();
        for incremental in [false, true] {
            let at = format!("{label} incremental={incremental}");
            let slot: StateSlot = Arc::new(Mutex::new(None));
            let slot_for_boot = slot.clone();
            let mut session = Session::start("wgpu-singular", move || {
                stand::boot_alone(
                    single_quadrant_viewport,
                    move || ViewportProps {
                        style,
                        options: WgpuViewportOptions::default(),
                        slot: slot_for_boot.clone(),
                    },
                    stand::options(incremental),
                )
            })
            .expect("singular session starts");

            let raster = session
                .harness_mut()
                .screenshot()
                .expect("singular transform must not panic");
            assert!(
                raster.rgba.chunks_exact(4).all(|px| px == WHITE),
                "{at}: singular transform must paint zero WGPU pixels"
            );
            assert_eq!(
                refused(&mut session, &screenshot_of("wgpu-vp")),
                Some(Cause::OffScreen),
                "{at}: element crop on singular transform refuses OffScreen"
            );
            mode_frames.push(raster);
        }
        assert_eq!(mode_frames[0], mode_frames[1], "{label}: modes agree");
    }
}

#[test]
fn degenerate_and_oversized_bounds_never_panic_and_record_sterile_errors() {
    for incremental in [false, true] {
        let at = format!("incremental={incremental}");

        // 0x0 degenerate viewport paints zero pixels and refuses element crop.
        let zero_slot: StateSlot = Arc::new(Mutex::new(None));
        let zero_slot_boot = zero_slot.clone();
        let mut zero_session = Session::start("wgpu-zero", move || {
            stand::boot_alone(
                single_quadrant_viewport,
                move || ViewportProps {
                    style: "position: fixed; left: 20px; top: 20px; display: block; width: 0px; height: 0px;",
                    options: WgpuViewportOptions::default(),
                    slot: zero_slot_boot.clone(),
                },
                stand::options(incremental),
            )
        })
        .expect("zero session starts");
        let zero_raster = zero_session
            .harness_mut()
            .screenshot()
            .expect("0x0 shot succeeds");
        assert!(
            zero_raster.rgba.chunks_exact(4).all(|px| px == WHITE),
            "{at}: 0x0 paints nothing"
        );
        assert_eq!(
            refused(&mut zero_session, &screenshot_of("wgpu-vp")),
            Some(Cause::OffScreen),
            "{at}: 0x0 element shot refuses OffScreen"
        );

        // Oversized > max_dimension records DimensionsTooLarge cleanly.
        let dim_slot: StateSlot = Arc::new(Mutex::new(None));
        let dim_slot_boot = dim_slot.clone();
        let mut dim_session = Session::start("wgpu-overdim", move || {
            stand::boot_alone(
                single_quadrant_viewport,
                move || ViewportProps {
                    style: "position: fixed; left: 20px; top: 20px; display: block; width: 100px; height: 60px;",
                    options: WgpuViewportOptions {
                        target: OffscreenTargetOptions {
                            max_dimension: 64,
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                    slot: dim_slot_boot.clone(),
                },
                stand::options(incremental),
            )
        })
        .expect("overdim session starts");
        let dim_raster = dim_session
            .harness_mut()
            .screenshot()
            .expect("overdim shot succeeds");
        assert!(
            dim_raster.rgba.chunks_exact(4).all(|px| px == WHITE),
            "{at}: overdim paints empty"
        );
        let dim_err = dim_slot
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .get()
            .last_error
            .expect("overdim error recorded");
        assert_eq!(dim_err, OffscreenReadbackError::DimensionsTooLarge);
        assert_host_sterile_readback_error(dim_err);

        // Oversized > max_readback_bytes records ReadbackTooLarge cleanly.
        let bytes_slot: StateSlot = Arc::new(Mutex::new(None));
        let bytes_slot_boot = bytes_slot.clone();
        let mut bytes_session = Session::start("wgpu-overbytes", move || {
            stand::boot_alone(
                single_quadrant_viewport,
                move || ViewportProps {
                    style: "position: fixed; left: 20px; top: 20px; display: block; width: 40px; height: 10px;",
                    options: WgpuViewportOptions {
                        target: OffscreenTargetOptions {
                            max_readback_bytes: 512,
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                    slot: bytes_slot_boot.clone(),
                },
                stand::options(incremental),
            )
        })
        .expect("overbytes session starts");
        let bytes_raster = bytes_session
            .harness_mut()
            .screenshot()
            .expect("overbytes shot succeeds");
        assert!(
            bytes_raster.rgba.chunks_exact(4).all(|px| px == WHITE),
            "{at}: overbytes paints empty"
        );
        let bytes_err = bytes_slot
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .get()
            .last_error
            .expect("overbytes error recorded");
        assert_eq!(bytes_err, OffscreenReadbackError::ReadbackTooLarge);
        assert_host_sterile_readback_error(bytes_err);
    }
}

// ---------------------------------------------------------------------------
// 5. Password masking, off-screen & fonts-unavailable refusals, and
//    MAX_ANSWER_BYTES (1,048,576) over Unix socket and MCP
// ---------------------------------------------------------------------------

#[derive(Props, Clone, PartialEq)]
struct InputBesideViewportProps {
    input_type: &'static str,
}

fn input_beside_viewport_page(props: InputBesideViewportProps) -> Element {
    let attr = use_hook(|| {
        let widget =
            WgpuViewportWidget::from_raster_fn(WgpuViewportOptions::default(), |w, h, _, _| {
                Ok(quadrant_raster(w, h))
            });
        CustomWidgetAttr::new(widget)
    });
    rsx! {
        div { id: "pw-root", style: "position: fixed; left: 0; top: 0; width: 800px; height: 600px;",
            object {
                id: "wgpu-bg",
                style: "position: absolute; left: 20px; top: 20px; display: block; width: 220px; height: 120px; z-index: 1;",
                "data": attr,
            }
            input {
                id: "secret-field",
                r#type: props.input_type,
                aria_label: "Secret",
                style: "position: absolute; left: 40px; top: 50px; width: 180px; font-size: 18px; z-index: 5;",
            }
            object {
                id: "wgpu-offscreen",
                style: "position: absolute; left: 1200px; top: 20px; display: block; width: 80px; height: 60px;",
            }
        }
    }
}

#[test]
fn password_masking_and_offscreen_and_fonts_unavailable_refusals_hold_with_wgpu_viewport() {
    const SECRET_A: &str = "Wgpu-Secret-aqzx";
    const SECRET_B: &str = "WGPU_SECRET_BWYV";
    assert_eq!(SECRET_A.len(), SECRET_B.len());

    for incremental in [false, true] {
        let at = format!("incremental={incremental}");

        let take_typed = |input_type: &'static str, text: &str| -> Vec<u8> {
            let mut session = Session::start("wgpu-pw", move || {
                stand::boot_alone(
                    input_beside_viewport_page,
                    move || InputBesideViewportProps { input_type },
                    stand::options(incremental),
                )
            })
            .expect("pw session starts");
            assert!(
                act(&mut session, &type_into("secret-field", text)).is_some(),
                "{at}: type succeeds"
            );
            // Also confirm off-screen element refuses OffScreen on this page.
            assert_eq!(
                refused_unchanged(&mut session, &screenshot_of("wgpu-offscreen")),
                (Some(Cause::OffScreen), true),
                "{at}: off-screen viewport refuses OffScreen"
            );
            shot(&mut session, &screenshot())
                .expect("screenshot succeeds")
                .png
        };

        let pw_a = take_typed("password", SECRET_A);
        let pw_b = take_typed("password", SECRET_B);
        assert_eq!(
            pw_a, pw_b,
            "{at}: equal-length passwords over WGPU viewport produce identical PNGs"
        );

        let txt_a = take_typed("text", SECRET_A);
        let txt_b = take_typed("text", SECRET_B);
        assert_ne!(
            txt_a, txt_b,
            "{at}: plain text inputs differ so test observes typed glyphs"
        );

        // Empty-font document refuses Harness::screenshot and driver screenshot with FontsUnavailable.
        let mut no_font_session = Session::start("wgpu-nofont", move || {
            stand::boot_alone(
                input_beside_viewport_page,
                || InputBesideViewportProps {
                    input_type: "password",
                },
                HarnessOptions {
                    font_ctx: Some(blitz_dom::build_single_font_ctx(&[0u8; 16])),
                    ..stand::options(incremental)
                },
            )
        })
        .expect("no-font session starts");
        assert_eq!(
            no_font_session.harness_mut().screenshot(),
            Err(ScreenshotError::FontsUnavailable),
            "{at}: harness refuses missing fonts"
        );
        assert_eq!(
            refused_unchanged(&mut no_font_session, &screenshot()),
            (Some(Cause::FontsUnavailable), true),
            "{at}: driver whole shot refuses FontsUnavailable"
        );
        assert_eq!(
            refused_unchanged(&mut no_font_session, &screenshot_of("wgpu-bg")),
            (Some(Cause::FontsUnavailable), true),
            "{at}: driver element shot refuses FontsUnavailable"
        );
    }
}

fn answer_bound_page() -> Element {
    let normal_attr = use_hook(|| {
        let widget =
            WgpuViewportWidget::from_raster_fn(WgpuViewportOptions::default(), |w, h, _, _| {
                Ok(quadrant_raster(w, h))
            });
        CustomWidgetAttr::new(widget)
    });
    let oversize_attr = use_hook(|| {
        let widget =
            WgpuViewportWidget::from_raster_fn(WgpuViewportOptions::default(), |w, h, _, _| {
                Ok(high_entropy_raster(w, h))
            });
        CustomWidgetAttr::new(widget)
    });
    rsx! {
        div { id: "bound-root", style: "position: fixed; left: 0; top: 0; width: 800px; height: 600px;",
            object {
                id: "wgpu-normal",
                style: "position: absolute; left: 10px; top: 10px; display: block; width: 80px; height: 60px;",
                "data": normal_attr,
            }
            // 560x480 incompressible RGBA8 -> PNG > 1.07 MiB -> base64 JSON > 1.43 MiB > 1,048,576 B.
            object {
                id: "wgpu-oversize",
                style: "position: absolute; left: 120px; top: 10px; display: block; width: 560px; height: 480px;",
                "data": oversize_attr,
            }
        }
    }
}

fn answer_bound_session(incremental: bool) -> Session {
    Session::start("wgpu-bound", move || {
        stand::boot_alone(answer_bound_page, || (), stand::options(incremental))
    })
    .expect("bound session starts")
}

#[test]
fn mcp_framing_enforces_answer_bound_on_oversize_wgpu_shot_and_accepts_normal_shot() {
    for incremental in [false, true] {
        let at = format!("incremental={incremental}");
        let requests = vec![
            tool_call(1, "start", r#"{"app":"wgpu-bound"}"#),
            tool_call(2, "screenshot", r#"{"id":"wgpu-normal"}"#),
            tool_call(3, "screenshot", r#"{"id":"wgpu-oversize"}"#),
            tool_call(4, "stop", "{}"),
        ];
        let replies = serve_lines(&requests, &["wgpu-bound"], |_| {
            Ok(answer_bound_session(incremental))
        });
        assert_eq!(replies.len(), 4, "{at}: four replies");

        let normal_reply = &replies[1];
        assert!(
            normal_reply.contains(r#""type":"image""#)
                && normal_reply.contains(r#""mimeType":"image/png""#)
                && normal_reply.ends_with(r#""isError":false}}"#),
            "{at}: normal WGPU viewport shot succeeds over MCP"
        );

        let (is_error, text) = mcp_tool_result(&replies[2]);
        assert!(is_error, "{at}: oversize WGPU viewport shot fails over MCP");
        assert_eq!(
            text,
            SessionError::AnswerTooLarge.to_json(),
            "{at}: oversize shot returns AnswerTooLarge"
        );
    }
}

#[cfg(unix)]
const SOCKET_DIRS: [&str; 2] = ["wg-c-f", "wg-c-i"];

#[cfg(unix)]
fn short_socket_dir(name: &str) -> PathBuf {
    assert!(name.len() <= 8, "socket dir name must stay <= 8 bytes");
    std::env::temp_dir().join(name)
}

#[cfg(unix)]
#[test]
fn unix_socket_host_enforces_answer_bound_on_oversize_wgpu_shot_and_accepts_normal_shot() {
    use escher_driver::{call, start, stop};
    use session_common::{Host, READY, clear, host_command};

    let children = ["wgpu_bound_host_full", "wgpu_bound_host_incremental"];
    for (row, incremental) in [false, true].into_iter().enumerate() {
        let at = format!("incremental={incremental}");
        let dir = short_socket_dir(SOCKET_DIRS[row]);
        clear(&dir);
        let started = start(&dir, host_command(children[row]), READY)
            .unwrap_or_else(|err| panic!("{at}: host failed to start: {err:?}"));
        let mut host = Host::new(started.child);

        // Normal WGPU viewport element shot succeeds over the Unix socket.
        let ok_answer = call(&dir, &screenshot_of("wgpu-normal"))
            .unwrap_or_else(|err| panic!("{at}: normal shot failed: {err:?}"));
        assert!(ok_answer.accepted, "{at}: normal socket shot accepted");
        assert!(
            ok_answer.json.contains(r#""width":80,"height":60,"png":""#),
            "{at}: normal socket shot carries 80x60 PNG"
        );

        // Oversize high-entropy WGPU viewport shot is refused with SessionError::AnswerTooLarge.
        let oversize = call(&dir, &screenshot_of("wgpu-oversize"));
        assert_eq!(
            oversize,
            Err(SessionError::AnswerTooLarge),
            "{at}: oversize socket shot returns AnswerTooLarge"
        );

        assert_eq!(stop(&dir), Ok(()), "{at}: host stops cleanly");
        assert_eq!(
            host.exit_code(),
            Some(0),
            "{at}: host exits with code 0 after stop"
        );
        clear(&dir);
    }
}

#[cfg(unix)]
fn serve_bound_host(row: usize, incremental: bool) {
    let dir = short_socket_dir(SOCKET_DIRS[row]);
    escher_driver::serve(
        &dir,
        answer_bound_session(incremental),
        std::time::Duration::from_secs(120),
    )
    .expect("bound host serves until stopped");
}

#[cfg(unix)]
#[test]
#[ignore = "spawned by unix_socket_host_enforces_answer_bound_on_oversize_wgpu_shot_and_accepts_normal_shot"]
fn wgpu_bound_host_full() {
    serve_bound_host(0, false);
}

#[cfg(unix)]
#[test]
#[ignore = "spawned by unix_socket_host_enforces_answer_bound_on_oversize_wgpu_shot_and_accepts_normal_shot"]
fn wgpu_bound_host_incremental() {
    serve_bound_host(1, true);
}

// ---------------------------------------------------------------------------
// 6. Display-free live WGPU adapter/shader composition with zero stderr
// ---------------------------------------------------------------------------

#[test]
fn headless_wgpu_viewport_composition_without_display_server_and_zero_stderr() {
    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            "child_headless_wgpu_viewport_composition_probe",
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
        "live WGPU viewport composition child failed\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(
        output.stderr.is_empty(),
        "expected 0 bytes on stderr with RUST_LOG unset, got {} bytes:\n{stderr}",
        output.stderr.len()
    );
}

#[derive(Props, Clone)]
struct LiveGpuProps {
    ctx: Arc<HeadlessWgpuContext>,
    pipeline: Arc<wgpu::RenderPipeline>,
    slot: StateSlot,
}

impl PartialEq for LiveGpuProps {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.ctx, &other.ctx)
            && Arc::ptr_eq(&self.pipeline, &other.pipeline)
            && Arc::ptr_eq(&self.slot, &other.slot)
    }
}

fn live_gpu_composition_page(props: LiveGpuProps) -> Element {
    let ctx = props.ctx.clone();
    let pipeline = props.pipeline.clone();
    let slot = props.slot.clone();
    let mut chosen = use_signal(|| "a".to_string());
    let attr = use_hook(move || {
        let widget = WgpuViewportWidget::from_wgpu(
            ctx,
            WgpuViewportOptions::default(),
            move |_device, _queue, encoder, view, _w, _h, _scale| {
                record_gradient_pass(&pipeline, encoder, view, wgpu::Color::TRANSPARENT);
            },
        );
        let repr = format!("{widget:?}");
        assert!(repr.contains("WgpuViewportWidget") && !repr.contains('/'));
        *slot.lock().expect("live slot unlocked") = Some(widget.state_handle());
        CustomWidgetAttr::new(widget)
    });
    // Border box at (20, 50)..(170, 150); 5px border + 10px padding -> content box (35, 65)..(155, 135) = 120x70.
    rsx! {
        div { id: "live-root", style: "position: fixed; left: 0; top: 0; width: 800px; height: 600px;",
            select {
                id: "live-select",
                style: "position: absolute; left: 40px; top: 10px; width: 120px; height: 28px; z-index: 2;",
                value: "{chosen}",
                onchange: move |evt| chosen.set(evt.value()),
                option { id: "live-opt-a", value: "a", "One" }
                option { id: "live-opt-b", value: "b", "Two" }
            }
            object {
                id: "live-wgpu",
                style: "position: absolute; left: 20px; top: 50px; display: block; \
                        box-sizing: content-box; width: 120px; height: 70px; padding: 10px; \
                        border: 5px solid rgb(20, 20, 20); background: rgb(180, 180, 180); z-index: 1;",
                "data": attr,
            }
            div {
                id: "live-overlay",
                style: "position: absolute; left: 110px; top: 85px; width: 30px; height: 25px; \
                        background: rgb(160, 20, 200); z-index: 10;",
            }
        }
    }
}

#[track_caller]
fn verify_live_policy_composition(policy: AdapterPolicy) {
    let ctx = Arc::new(
        HeadlessWgpuContext::select(HeadlessWgpuOptions {
            policy,
            ..Default::default()
        })
        .expect("available adapter class must initialize"),
    );
    let pipeline = Arc::new(build_gradient_pipeline(
        ctx.device(),
        wgpu::TextureFormat::Rgba8Unorm,
    ));

    let mut closed_frames: Vec<Raster> = Vec::new();
    let mut open_frames: Vec<Raster> = Vec::new();

    for incremental in [false, true] {
        let at = format!("policy={policy:?} incremental={incremental}");
        let slot: StateSlot = Arc::new(Mutex::new(None));
        let ctx_boot = ctx.clone();
        let pipe_boot = pipeline.clone();
        let slot_boot = slot.clone();
        let mut session = Session::start("live-wgpu", move || {
            stand::boot_alone(
                live_gpu_composition_page,
                move || LiveGpuProps {
                    ctx: ctx_boot.clone(),
                    pipeline: pipe_boot.clone(),
                    slot: slot_boot.clone(),
                },
                stand::options(incremental),
            )
        })
        .expect("live session starts");

        let first = session.harness_mut().screenshot().expect("first live shot");
        let second = session
            .harness_mut()
            .screenshot()
            .expect("second live shot");
        assert_eq!(first, second, "{at}: repeated live frames match");
        assert!(raster_has_non_blank_pixels(&first));

        let handle = slot.lock().unwrap().clone().unwrap();
        let state = handle.get();
        assert_eq!(state.painted_frames, 2, "{at}: two frames painted");
        assert_eq!(
            state.target_allocations, 1,
            "{at}: offscreen target reused across same-size frames"
        );
        assert_eq!(state.last_size, Some((120, 70)));
        assert_eq!(state.last_raster_size, Some((120, 70)));
        assert_eq!(state.last_error, None);

        // Verify real WGSL gradient corners strictly inside content box (35, 65)..(155, 135).
        let tl = pixel(&first.rgba, VIEWPORT_W, 37, 67);
        let tr = pixel(&first.rgba, VIEWPORT_W, 152, 67);
        let bl = pixel(&first.rgba, VIEWPORT_W, 37, 132);
        let br = pixel(&first.rgba, VIEWPORT_W, 152, 132);
        assert!(
            tl[0] < 40 && tl[1] < 48 && tl[2] > 200 && tl[3] == 255,
            "{at}: TL={tl:?}"
        );
        assert!(
            tr[0] > 200 && tr[1] < 48 && tr[2] < 40 && tr[3] == 255,
            "{at}: TR={tr:?}"
        );
        assert!(
            bl[0] < 40 && bl[1] > 195 && bl[2] > 200 && bl[3] == 255,
            "{at}: BL={bl:?}"
        );
        assert!(
            br[0] > 200 && br[1] > 195 && br[2] < 40 && br[3] == 255,
            "{at}: BR={br:?}"
        );

        // Padding, border, and higher-z-index DOM overlay are preserved.
        assert_eq!(
            pixel(&first.rgba, VIEWPORT_W, 28, 80),
            PADDING_BG,
            "{at}: padding intact"
        );
        assert_eq!(
            pixel(&first.rgba, VIEWPORT_W, 22, 80),
            BORDER_COLOR,
            "{at}: border intact"
        );
        assert_eq!(
            pixel(&first.rgba, VIEWPORT_W, 120, 95),
            OVERLAY_BG,
            "{at}: overlay above GPU"
        );

        // Open select popup paints above GPU pixels and answers hits first.
        assert!(
            act(&mut session, &click("live-select")).is_some(),
            "{at}: select opens"
        );
        let open = session.harness_mut().screenshot().expect("open live shot");
        let opt_b = session.harness().node("#live-opt-b");
        let opt_rect = session
            .harness()
            .base()
            .select_list_bounds(opt_b)
            .expect("live opt-b bounds");
        let sx = (opt_rect.x + opt_rect.width - 4.0) as u32;
        let sy = (opt_rect.y + opt_rect.height / 2.0) as u32;
        assert_eq!(
            pixel(&open.rgba, VIEWPORT_W, sx, sy),
            WHITE,
            "{at}: open select above GPU"
        );

        // Resize via DPR 1.0 -> 2.0 reallocates cached OffscreenRenderTarget cleanly.
        session.harness_mut().base_mut().set_viewport(Viewport::new(
            VIEWPORT_W,
            VIEWPORT_H,
            2.0,
            ColorScheme::Light,
        ));
        session.harness_mut().pump();
        let dpr_shot = session.harness_mut().screenshot().expect("dpr live shot");
        assert!(raster_has_non_blank_pixels(&dpr_shot));
        let resized_state = handle.get();
        assert_eq!(
            resized_state.target_allocations, 2,
            "{at}: DPR resize reallocates target once"
        );
        assert_eq!(
            resized_state.last_size,
            Some((240, 140)),
            "{at}: 2x content box size"
        );
        assert_eq!(resized_state.last_error, None);

        // destroy_surfaces releases cached target; subsequent paint reallocates cleanly.
        session.harness_mut().base_mut().destroy_surfaces();
        let _after_release = session
            .harness_mut()
            .screenshot()
            .expect("post-release shot");
        assert_eq!(
            handle.get().target_allocations,
            3,
            "{at}: post-release paint allocates fresh target"
        );

        closed_frames.push(first);
        open_frames.push(open);
    }

    assert_eq!(
        closed_frames[0], closed_frames[1],
        "live closed frames match across layout modes"
    );
    assert_eq!(
        open_frames[0], open_frames[1],
        "live open frames match across layout modes"
    );
}

#[test]
#[ignore = "spawned as a child process by headless_wgpu_viewport_composition_without_display_server_and_zero_stderr"]
fn child_headless_wgpu_viewport_composition_probe() {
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
        verify_live_policy_composition(AdapterPolicy::HardwareOnly);
        verify_live_policy_composition(AdapterPolicy::PreferHardware);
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
        verify_live_policy_composition(AdapterPolicy::SoftwareOnly);
        verify_live_policy_composition(AdapterPolicy::PreferSoftware);
    } else {
        let err = HeadlessWgpuContext::select(HeadlessWgpuOptions {
            policy: AdapterPolicy::SoftwareOnly,
            ..Default::default()
        })
        .expect_err("SoftwareOnly must return NoAdapter when no software adapter exists");
        assert_eq!(err, HeadlessWgpuError::NoAdapter);
        assert_host_sterile_adapter_error(err);
        if has_hardware {
            verify_live_policy_composition(AdapterPolicy::PreferSoftware);
        }
    }
}
