//! A CPU raster of the harness's document: the whole viewport, or a pixel rectangle of it.

use anyrender::render_to_buffer;
use anyrender_vello_cpu::VelloCpuImageRenderer;
use blitz_dom::Document;
use blitz_paint::paint_scene;
use blitz_traits::node_id::NodeId;

use crate::Harness;
use crate::phase_timings::{
    current_readback_phase, phase_timing_now, record_paint_phase, record_readback_phase,
};
use crate::wgpu_error::{WgpuFailureKind, capture_paint_wgpu_error};
use crate::wgpu_metadata::{WgpuViewportMetadata, capture_viewport_inspection};

/// A rectangle of device pixels, its origin at the viewport's top-left.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct PixelRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// What a screenshot holds: `width` × `height` pixels, row by row, four bytes (RGBA8) each.
#[derive(Clone, PartialEq, Eq)]
pub struct Raster {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl std::fmt::Debug for Raster {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Raster")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("rgba_bytes", &self.rgba.len())
            .finish()
    }
}

/// Why a screenshot was not taken. Nothing is painted when rejected pre-flight, and partial
/// rasters are discarded on viewport render failure.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ScreenshotError {
    /// The document's font context resolves no family to paint text with
    /// ([`blitz_dom::BaseDocument::can_paint_text`]).
    FontsUnavailable,
    /// The rectangle asked for holds no pixel of the viewport.
    EmptyRect,
    /// A custom WGPU viewport widget failed to render its frame.
    WgpuFailure(WgpuFailureKind),
}

impl<D: Document> Harness<D> {
    /// The whole viewport as painted now, at the harness's own time: the document painted at
    /// the viewport's scale and device size, over opaque white. Does not tick or pump.
    pub fn screenshot(&mut self) -> Result<Raster, ScreenshotError> {
        self.paint_viewport()
    }

    /// The pixels of `rect` in [`screenshot`](Self::screenshot)'s frame. A rectangle reaching
    /// past the viewport is clipped to it; one that holds no pixel of it is an error.
    pub fn screenshot_rect(&mut self, rect: PixelRect) -> Result<Raster, ScreenshotError> {
        let frame = self.paint_viewport()?;
        let x0 = rect.x.min(frame.width);
        let y0 = rect.y.min(frame.height);
        let x1 = rect.x.saturating_add(rect.width).min(frame.width);
        let y1 = rect.y.saturating_add(rect.height).min(frame.height);
        if x1 <= x0 || y1 <= y0 {
            return Err(ScreenshotError::EmptyRect);
        }
        let crop_start = phase_timing_now();
        let row_bytes = frame.width as usize * 4;
        let (left, right) = (x0 as usize * 4, x1 as usize * 4);
        let rgba = frame
            .rgba
            .chunks_exact(row_bytes)
            .skip(y0 as usize)
            .take((y1 - y0) as usize)
            .filter_map(|row| row.get(left..right))
            .flatten()
            .copied()
            .collect();
        if let Some(start) = crop_start {
            record_readback_phase(start.elapsed());
        }
        Ok(Raster {
            width: x1 - x0,
            height: y1 - y0,
            rgba,
        })
    }

    /// The draw commands the custom widget at `node` records for one paint at the viewport's
    /// scale, read outside a raster through [`blitz_paint::custom_widget_scene`]. It reads the
    /// layout the last settle left: it runs no resolve, tick or pump, and changes nothing a
    /// screen reads. `None` for a node that holds no widget or whose content box is empty.
    pub fn canvas_scene(&mut self, node: NodeId) -> Option<anyrender::Scene> {
        let mut doc = self.base_mut();
        let scale = doc.get_viewport().scale_f64();
        let paint_start = phase_timing_now();
        let readback_before = current_readback_phase();
        let scene =
            capture_viewport_inspection(|| blitz_paint::custom_widget_scene(&mut doc, node, scale))
                .0;
        if scene.is_some() {
            finish_paint_timing(paint_start, readback_before);
        }
        scene
    }

    /// Like [`Self::canvas_scene`], surfacing any fatal [`WgpuFailureKind`] reported while
    /// inspecting a [`WgpuViewportWidget`](crate::WgpuViewportWidget) and returning its host-sterile
    /// [`WgpuViewportMetadata`] without mutating [`ViewportPaintState`](crate::ViewportPaintState).
    pub fn canvas_inspect_checked(
        &mut self,
        node: NodeId,
    ) -> Result<Option<(anyrender::Scene, Option<WgpuViewportMetadata>)>, WgpuFailureKind> {
        let mut doc = self.base_mut();
        let scale = doc.get_viewport().scale_f64();
        let paint_start = phase_timing_now();
        let readback_before = current_readback_phase();
        let ((scene, metadata), wgpu_err) = capture_paint_wgpu_error(|| {
            capture_viewport_inspection(|| blitz_paint::custom_widget_scene(&mut doc, node, scale))
        });
        if scene.is_some() || wgpu_err.is_some() {
            finish_paint_timing(paint_start, readback_before);
        }
        match wgpu_err {
            Some(kind) => Err(kind),
            None => Ok(scene.map(|scene| (scene, metadata))),
        }
    }

    /// Like [`Self::canvas_scene`], but surfaces any fatal [`WgpuFailureKind`] reported while
    /// painting a [`WgpuViewportWidget`](crate::WgpuViewportWidget) instead of returning an empty
    /// scene.
    pub fn canvas_scene_checked(
        &mut self,
        node: NodeId,
    ) -> Result<Option<anyrender::Scene>, WgpuFailureKind> {
        self.canvas_inspect_checked(node)
            .map(|opt| opt.map(|(scene, _)| scene))
    }

    fn paint_viewport(&mut self) -> Result<Raster, ScreenshotError> {
        let mut doc = self.base_mut();
        if !doc.can_paint_text() {
            return Err(ScreenshotError::FontsUnavailable);
        }
        doc.resolve_at_frame_time();
        let viewport = doc.get_viewport();
        let (width, height) = viewport.window_size;
        let paint_start = phase_timing_now();
        let readback_before = current_readback_phase();
        let (mut rgba, wgpu_err) = capture_paint_wgpu_error(|| {
            render_to_buffer::<VelloCpuImageRenderer, _>(
                |scene| paint_scene(scene, &mut doc, 1.0, width, height, 0, 0),
                width,
                height,
            )
        });
        finish_paint_timing(paint_start, readback_before);
        if let Some(kind) = wgpu_err {
            return Err(ScreenshotError::WgpuFailure(kind));
        }
        let composite_start = phase_timing_now();
        // The renderer writes premultiplied RGBA8, so source-over white adds the uncovered
        // part, 255 - alpha, to each channel.
        for [red, green, blue, alpha] in rgba.as_chunks_mut::<4>().0 {
            let uncovered = 255 - *alpha;
            for channel in [red, green, blue] {
                *channel = channel.saturating_add(uncovered);
            }
            *alpha = 255;
        }
        if let Some(start) = composite_start {
            record_readback_phase(start.elapsed());
        }
        Ok(Raster {
            width,
            height,
            rgba,
        })
    }
}

fn finish_paint_timing(start: Option<std::time::Instant>, readback_before: std::time::Duration) {
    if let Some(start) = start {
        let elapsed = start.elapsed();
        let nested_readback = current_readback_phase().saturating_sub(readback_before);
        record_paint_phase(elapsed.saturating_sub(nested_readback));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::HarnessOptions;

    const PAGE: &str = r#"<html><body style="margin:0; background:#ff0000;">
        <div style="position:absolute; left:10px; top:20px; width:30px; height:40px; background:#0000ff;"></div>
    </body></html>"#;

    fn harness(font_ctx: Option<blitz_dom::FontContext>) -> Harness {
        Harness::from_html_with(
            PAGE,
            HarnessOptions {
                width: 100,
                height: 80,
                font_ctx,
                ..Default::default()
            },
        )
    }

    fn bullet_font() -> Option<blitz_dom::FontContext> {
        Some(blitz_dom::build_single_font_ctx(blitz_dom::BULLET_FONT))
    }

    fn pixel(raster: &Raster, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * raster.width + x) * 4) as usize;
        [
            raster.rgba[i],
            raster.rgba[i + 1],
            raster.rgba[i + 2],
            raster.rgba[i + 3],
        ]
    }

    #[test]
    fn the_whole_viewport_is_painted_at_its_device_size() {
        let shot = harness(bullet_font()).screenshot().unwrap();
        assert_eq!((shot.width, shot.height), (100, 80));
        assert_eq!(shot.rgba.len(), 100 * 80 * 4);
        assert_eq!(pixel(&shot, 0, 0), [255, 0, 0, 255]);
        assert_eq!(pixel(&shot, 20, 30), [0, 0, 255, 255]);
    }

    #[test]
    fn what_the_page_leaves_unpainted_reads_opaque_white() {
        let mut harness = Harness::from_html_with(
            r#"<html><body style="margin:0;">
                <div style="width:20px; height:20px; background:rgba(0,0,255,0.5);"></div>
            </body></html>"#,
            HarnessOptions {
                width: 100,
                height: 80,
                font_ctx: bullet_font(),
                ..Default::default()
            },
        );
        let shot = harness.screenshot().unwrap();
        assert_eq!(pixel(&shot, 50, 50), [255, 255, 255, 255]);
        let [r, g, b, a] = pixel(&shot, 5, 5);
        assert_eq!((b, a), (255, 255));
        assert!(
            (126..=129).contains(&r) && r == g,
            "half blue over white: {r} {g}"
        );
    }

    #[test]
    fn a_rectangle_is_that_part_of_the_frame() {
        let mut harness = harness(bullet_font());
        let whole = harness.screenshot().unwrap();
        let rect = PixelRect {
            x: 5,
            y: 15,
            width: 20,
            height: 10,
        };
        let part = harness.screenshot_rect(rect).unwrap();
        assert_eq!((part.width, part.height), (20, 10));
        for y in 0..10 {
            for x in 0..20 {
                assert_eq!(pixel(&part, x, y), pixel(&whole, x + 5, y + 15));
            }
        }
    }

    #[test]
    fn a_rectangle_past_the_viewport_is_clipped_and_one_outside_it_is_an_error() {
        let mut harness = harness(bullet_font());
        let clipped = PixelRect {
            x: 90,
            y: 70,
            width: 50,
            height: 50,
        };
        let part = harness.screenshot_rect(clipped).unwrap();
        assert_eq!((part.width, part.height), (10, 10));
        let outside = PixelRect {
            x: 100,
            y: 0,
            width: 5,
            height: 5,
        };
        assert_eq!(
            harness.screenshot_rect(outside),
            Err(ScreenshotError::EmptyRect)
        );
        let empty = PixelRect {
            x: 10,
            y: 10,
            width: 0,
            height: 5,
        };
        assert_eq!(
            harness.screenshot_rect(empty),
            Err(ScreenshotError::EmptyRect)
        );
    }

    #[test]
    fn a_document_with_no_font_is_refused() {
        let mut harness = harness(Some(blitz_dom::build_single_font_ctx(&[0u8; 16])));
        assert_eq!(harness.screenshot(), Err(ScreenshotError::FontsUnavailable));
        let rect = PixelRect {
            x: 0,
            y: 0,
            width: 10,
            height: 10,
        };
        assert_eq!(
            harness.screenshot_rect(rect),
            Err(ScreenshotError::FontsUnavailable)
        );
    }

    #[test]
    fn a_shot_is_the_same_twice() {
        let mut harness = harness(bullet_font());
        assert_eq!(harness.screenshot(), harness.screenshot());
    }

    #[test]
    fn failing_wgpu_viewport_aborts_screenshot_and_canvas_scene_checked() {
        use crate::{OffscreenReadbackError, WgpuViewportOptions, WgpuViewportWidget};

        let mut harness = Harness::from_html_with(
            r#"<html><body style="margin:0;">
                <object id="vp" style="display:block; width:40px; height:30px;"></object>
            </body></html>"#,
            HarnessOptions {
                width: 100,
                height: 80,
                font_ctx: bullet_font(),
                ..Default::default()
            },
        );
        let vp_node = harness.node("#vp");
        let widget =
            WgpuViewportWidget::from_raster_fn(WgpuViewportOptions::default(), |_, _, _, _| {
                Err(OffscreenReadbackError::ShaderCompilation)
            });
        harness
            .base_mut()
            .set_custom_widget(vp_node, Box::new(widget));

        assert_eq!(
            harness.screenshot(),
            Err(ScreenshotError::WgpuFailure(
                WgpuFailureKind::ShaderCompilation
            ))
        );
        assert_eq!(
            harness.screenshot_rect(PixelRect {
                x: 0,
                y: 0,
                width: 40,
                height: 30,
            }),
            Err(ScreenshotError::WgpuFailure(
                WgpuFailureKind::ShaderCompilation
            ))
        );
        assert_eq!(
            harness.canvas_scene_checked(vp_node),
            Err(WgpuFailureKind::ShaderCompilation)
        );

        // Non-widget element succeeds cleanly on canvas_scene_checked.
        let body = harness.node("body");
        assert!(harness.canvas_scene_checked(body).is_ok());
    }

    #[test]
    fn raster_debug_prints_dimensions_and_byte_count_without_raw_pixels() {
        let raster = Raster {
            width: 3,
            height: 2,
            rgba: vec![
                173, 211, 241, 255, 173, 211, 241, 255, 173, 211, 241, 255, 173, 211, 241, 255,
                173, 211, 241, 255, 173, 211, 241, 255,
            ],
        };
        let dbg = format!("{raster:?}");
        assert!(dbg.contains("Raster"));
        assert!(dbg.contains("width: 3"));
        assert!(dbg.contains("height: 2"));
        assert!(dbg.contains("rgba_bytes: 24"));
        for sentinel in ["173", "211", "241"] {
            assert!(
                !dbg.contains(sentinel),
                "Raster::Debug must not emit raw pixel bytes: {dbg}"
            );
        }
    }

    #[test]
    fn canvas_inspect_checked_returns_wgpu_metadata_read_only_and_none_for_2d_or_plain_nodes() {
        use crate::{
            AdapterClass, AdapterSummary, BackendKind, OffscreenFormat, OffscreenReadbackError,
            RasterViewportSource, RenderPassStats, WgpuViewportOptions, WgpuViewportWidget,
        };

        struct Plain2dWidget;
        impl blitz_dom::Widget for Plain2dWidget {
            fn paint(
                &mut self,
                _render_ctx: &mut dyn anyrender::RenderContext,
                _styles: &blitz_dom::node::ComputedStyles,
                _width: u32,
                _height: u32,
                _scale: f64,
            ) -> anyrender::Scene {
                anyrender::Scene::new()
            }
        }

        let mut harness = Harness::from_html_with(
            r#"<html><body style="margin:0;">
                <object id="vp" style="display:block; width:40px; height:30px;"></object>
                <object id="plain2d" style="display:block; width:20px; height:10px;"></object>
                <object id="bad" style="display:block; width:20px; height:10px;"></object>
            </body></html>"#,
            HarnessOptions {
                width: 100,
                height: 80,
                font_ctx: bullet_font(),
                ..Default::default()
            },
        );
        let vp_node = harness.node("#vp");
        let summary = AdapterSummary {
            class: AdapterClass::DiscreteGpu,
            backend: BackendKind::Vulkan,
        };
        let stats = RenderPassStats::new(1, 2);
        let source = RasterViewportSource::new(|w, h, _, _| {
            Ok(Raster {
                width: w,
                height: h,
                rgba: vec![255u8; (w * h * 4) as usize],
            })
        })
        .with_adapter_summary(summary)
        .with_pass_stats(stats);
        let widget = WgpuViewportWidget::new(source, WgpuViewportOptions::default());
        let handle = widget.state_handle();
        harness
            .base_mut()
            .set_custom_widget(vp_node, Box::new(widget));

        let plain_node = harness.node("#plain2d");
        harness
            .base_mut()
            .set_custom_widget(plain_node, Box::new(Plain2dWidget));

        let bad_node = harness.node("#bad");
        let bad_widget =
            WgpuViewportWidget::from_raster_fn(WgpuViewportOptions::default(), |_, _, _, _| {
                Err(OffscreenReadbackError::DeviceLost)
            });
        harness
            .base_mut()
            .set_custom_widget(bad_node, Box::new(bad_widget));

        // Read-only inspection via canvas_inspect_checked and canvas_scene never mutates painted_frames.
        let inspected = harness
            .canvas_inspect_checked(vp_node)
            .expect("wgpu inspect ok")
            .expect("wgpu scene present");
        assert_eq!(handle.get().painted_frames, 0);
        assert_eq!(
            inspected.1,
            Some(WgpuViewportMetadata::from_frame(
                summary,
                OffscreenFormat::Rgba8Unorm,
                40,
                30,
                0,
                stats,
                true,
            ))
        );
        assert!(harness.canvas_scene(vp_node).is_some());
        assert_eq!(handle.get().painted_frames, 0);

        // 2D custom widget returns Ok(Some((_, None))).
        let plain = harness
            .canvas_inspect_checked(plain_node)
            .expect("2d inspect ok")
            .expect("2d scene present");
        assert_eq!(plain.1, None);

        // Non-widget element returns Ok(None).
        let body = harness.node("body");
        assert!(harness.canvas_inspect_checked(body).unwrap().is_none());

        // Fatal viewport error surfaces Err(WgpuFailureKind::DeviceLost).
        assert_eq!(
            harness.canvas_inspect_checked(bad_node),
            Err(WgpuFailureKind::DeviceLost)
        );
    }

    #[test]
    fn phase_timings_capture_screenshot_crop_and_canvas_paint_without_double_counting_readback() {
        use std::time::Duration;

        use crate::phase_timings::{
            capture_phase_timings, is_phase_timing_active, record_readback_phase,
        };
        use crate::{RasterViewportSource, WgpuViewportOptions, WgpuViewportWidget};

        let mut h = Harness::from_html_with(
            r#"<html><body style="margin:0;">
                <object id="vp" style="display:block; width:40px; height:30px;"></object>
            </body></html>"#,
            HarnessOptions {
                width: 100,
                height: 80,
                font_ctx: bullet_font(),
                ..Default::default()
            },
        );
        let vp_node = h.node("#vp");
        let body_node = h.node("body");
        let source = RasterViewportSource::new(|w, h, _, _| {
            record_readback_phase(Duration::from_millis(5));
            Ok(Raster {
                width: w,
                height: h,
                rgba: vec![255u8; (w * h * 4) as usize],
            })
        });
        let widget = WgpuViewportWidget::new(source, WgpuViewportOptions::default());
        let handle = widget.state_handle();
        h.base_mut().set_custom_widget(vp_node, Box::new(widget));

        // Inactive calls leave timing inactive and inspect read-only without mutating paint state.
        assert!(!is_phase_timing_active());
        assert!(h.canvas_inspect_checked(vp_node).unwrap().is_some());
        assert_eq!(handle.get().painted_frames, 0);
        assert!(!is_phase_timing_active());

        // Active screenshot and screenshot_rect record paint and readback.
        let (shot_res, shot_timings) = capture_phase_timings(|| h.screenshot());
        assert!(shot_res.is_ok());
        assert!(shot_timings.paint.is_some());
        assert!(
            shot_timings
                .readback
                .is_some_and(|d| d >= Duration::from_millis(5))
        );
        assert_eq!(shot_timings.settle, None);

        let (crop_res, crop_timings) = capture_phase_timings(|| {
            h.screenshot_rect(PixelRect {
                x: 0,
                y: 0,
                width: 20,
                height: 20,
            })
        });
        assert!(crop_res.is_ok());
        assert!(crop_timings.paint.is_some());
        assert!(
            crop_timings
                .readback
                .is_some_and(|d| d >= Duration::from_millis(5))
        );

        // Active canvas_inspect_checked subtracts nested readback from paint and stays read-only.
        let before_frames = handle.get().painted_frames;
        let (inspected, inspect_timings) =
            capture_phase_timings(|| h.canvas_inspect_checked(vp_node));
        assert!(inspected.unwrap().is_some());
        assert_eq!(handle.get().painted_frames, before_frames);
        assert!(inspect_timings.paint.is_some());
        assert_eq!(inspect_timings.readback, Some(Duration::from_millis(5)));
        assert!(
            inspect_timings.paint.unwrap() < Duration::from_millis(5),
            "nested readback must be subtracted from paint"
        );

        // Active canvas_scene records paint on widget nodes and None on plain nodes.
        let (scene, scene_timings) = capture_phase_timings(|| h.canvas_scene(vp_node));
        assert!(scene.is_some());
        assert!(scene_timings.paint.is_some());
        assert_eq!(scene_timings.readback, Some(Duration::from_millis(5)));

        let (plain_scene, plain_timings) = capture_phase_timings(|| h.canvas_scene(body_node));
        assert!(plain_scene.is_none());
        assert_eq!(plain_timings.paint, None);
        assert_eq!(plain_timings.readback, None);

        // Active canvas_inspect_checked leaves paint == None on non-canvas nodes.
        let (plain_inspected, plain_inspect_timings) =
            capture_phase_timings(|| h.canvas_inspect_checked(body_node));
        assert!(plain_inspected.unwrap().is_none());
        assert_eq!(plain_inspect_timings.paint, None);
        assert_eq!(plain_inspect_timings.readback, None);

        // Active canvas_inspect_checked records paint timing on fatal WGPU error.
        let err_widget = crate::WgpuViewportWidget::from_raster_fn(
            WgpuViewportOptions::default(),
            |_, _, _, _| Err(crate::OffscreenReadbackError::ShaderCompilation),
        );
        h.base_mut()
            .set_custom_widget(vp_node, Box::new(err_widget));
        let (err_inspected, err_timings) =
            capture_phase_timings(|| h.canvas_inspect_checked(vp_node));
        assert_eq!(
            err_inspected.unwrap_err(),
            WgpuFailureKind::ShaderCompilation
        );
        assert!(err_timings.paint.is_some());
    }

    #[test]
    fn finish_paint_timing_subtracts_readback_before_deterministically() {
        use crate::{capture_phase_timings, record_readback_phase};
        use std::time::{Duration, Instant};

        let ((), timings) = capture_phase_timings(|| {
            record_readback_phase(Duration::from_millis(40));
            let readback_before = current_readback_phase();
            assert_eq!(readback_before, Duration::from_millis(40));
            record_readback_phase(Duration::from_millis(10));
            let start = Instant::now()
                .checked_sub(Duration::from_millis(30))
                .expect("checked_sub 30ms");
            finish_paint_timing(Some(start), readback_before);
        });
        let paint = timings.paint.expect("paint timing recorded");
        assert!(
            paint >= Duration::from_millis(15) && paint <= Duration::from_millis(28),
            "expected paint around 20ms (30ms elapsed - 10ms nested readback), got {paint:?}"
        );
    }
}
