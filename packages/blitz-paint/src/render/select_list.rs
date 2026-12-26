//! A single-choice select's open list: an engine overlay painted last, above every stacking level
//! and outside every effect layer and clip, from the one read
//! [`BaseDocument::select_list_view`](blitz_dom::BaseDocument::select_list_view).

use anyrender::PaintScene;
use blitz_dom::{BoundingRect, CopyStyleGetters, SelectListRow, SelectListView};
use kurbo::{Affine, Rect, Stroke};
use peniko::Fill;

use super::BlitzDomPainter;
use crate::color::{Color, ToColorColor as _};
use crate::text::RunPaint;

/// The colour of one of the list's fixed `[r, g, b]` values.
fn fixed(rgb: [u8; 3]) -> Color {
    let [r, g, b] = rgb;
    Color::from_rgba8(r, g, b, 255)
}

impl BlitzDomPainter<'_, '_> {
    /// Paints the list that stands open, if any.
    pub(super) fn paint_select_list(&self, scene: &mut impl PaintScene) {
        let Some(view) = self.dom.select_list_view() else {
            return;
        };
        let Some(bounds) = self.device_rect(view.bounds) else {
            return;
        };
        let Some(scrollport) = self.device_rect(view.scrollport) else {
            return;
        };
        self.paint_list_box(scene, &view, bounds);
        scene.push_clip_layer(Fill::NonZero, Affine::IDENTITY, &scrollport);
        for row in &view.rows {
            self.paint_list_row(scene, row);
        }
        self.paint_list_thumb(scene, &view);
        scene.pop_layer();
    }

    /// Device pixels per CSS pixel, combining layout scale and visual zoom.
    fn effective_scale(&self) -> f64 {
        self.scale * self.visual_zoom
    }

    /// `rect`, in CSS px relative to the viewport, as device pixels on the scene; `None` for a box
    /// with an edge that is not finite, which is not painted.
    fn device_rect(&self, rect: BoundingRect) -> Option<Rect> {
        let scale = self.effective_scale();
        let device = Rect::new(
            self.initial_x + rect.x * scale,
            self.initial_y + rect.y * scale,
            self.initial_x + (rect.x + rect.width) * scale,
            self.initial_y + (rect.y + rect.height) * scale,
        );
        device.is_finite().then_some(device)
    }

    /// The list's background and border. The background is the select's own over opaque white, so
    /// no page shows through the list.
    fn paint_list_box(&self, scene: &mut impl PaintScene, view: &SelectListView, bounds: Rect) {
        scene.fill(
            Fill::NonZero,
            Affine::IDENTITY,
            Color::from_rgba8(255, 255, 255, 255),
            None,
            &bounds,
            anyrender::AntiAliasing::Enabled,
        );
        if let Some(styles) = self
            .dom
            .get_node(view.select)
            .and_then(|node| node.primary_styles())
        {
            let background = styles
                .get_background()
                .background_color
                .resolve_to_absolute(&styles.clone_color())
                .as_srgb_color();
            scene.fill(
                Fill::NonZero,
                Affine::IDENTITY,
                background,
                None,
                &bounds,
                anyrender::AntiAliasing::Enabled,
            );
        }
        let width = SelectListView::BORDER_WIDTH * self.effective_scale();
        scene.stroke(
            &Stroke::new(width),
            Affine::IDENTITY,
            fixed(SelectListView::BORDER),
            None,
            &bounds.inset(-width / 2.0),
            anyrender::AntiAliasing::Enabled,
        );
    }

    /// One row: the highlight behind a highlighted one, then its text, clipped to the row so that
    /// a larger font or a longer label than the row holds crosses no other.
    fn paint_list_row(&self, scene: &mut impl PaintScene, row: &SelectListRow) {
        let Some(bounds) = self.device_rect(row.bounds) else {
            return;
        };
        if row.highlighted {
            scene.fill(
                Fill::NonZero,
                Affine::IDENTITY,
                fixed(SelectListView::HIGHLIGHT_BACKGROUND),
                None,
                &bounds,
                anyrender::AntiAliasing::Enabled,
            );
        }
        let Some(layout) = self.dom.select_row_layout(row.node, &row.label) else {
            return;
        };
        let color = if row.highlighted {
            Some(fixed(SelectListView::HIGHLIGHT_TEXT))
        } else if row.disabled {
            Some(fixed(SelectListView::DISABLED_TEXT))
        } else {
            None
        };
        let inset = (bounds.height() - f64::from(layout.height()) * self.visual_zoom) / 2.0;
        let origin = (
            self.initial_x + row.text_x * self.effective_scale(),
            bounds.y0 + inset,
        );
        let transform = if self.visual_zoom == 1.0 {
            Affine::translate(origin)
        } else {
            Affine::translate(origin) * Affine::scale(self.visual_zoom)
        };
        scene.push_clip_layer(Fill::NonZero, Affine::IDENTITY, &bounds);
        crate::text::stroke_text_as(
            scene,
            layout.lines(),
            self.dom,
            transform,
            self.scale,
            row.node,
            &mut self.draw_text_context.borrow_mut(),
            RunPaint {
                color,
                synthesize_bold: true,
                hint: self.visual_zoom == 1.0,
            },
        );
        scene.pop_layer();
    }

    /// The scroll thumb, painted visibly whenever the open list overflows, with an active drag
    /// tint and a thin contrast stroke so it stays legible over light and dark option backgrounds.
    fn paint_list_thumb(&self, scene: &mut impl PaintScene, view: &SelectListView) {
        let Some(thumb) = view.thumb.and_then(|thumb| self.device_rect(thumb)) else {
            return;
        };
        let dark = self.dom.viewport().color_scheme == blitz_traits::shell::ColorScheme::Dark;
        let active = self.dom.is_select_list_thumb_dragging(view.select);
        let (fill, stroke) = match (dark, active) {
            (true, true) => (
                Color::from_rgba8(172, 172, 172, 255),
                Color::from_rgba8(0, 0, 0, 102),
            ),
            (true, false) => (
                Color::from_rgba8(214, 214, 214, 178),
                Color::from_rgba8(0, 0, 0, 102),
            ),
            (false, true) => (
                Color::from_rgba8(170, 170, 170, 255),
                Color::from_rgba8(255, 255, 255, 102),
            ),
            (false, false) => (
                Color::from_rgba8(128, 128, 128, 178),
                Color::from_rgba8(255, 255, 255, 102),
            ),
        };
        // `to_rounded_rect` clamps corner radii to `min(w, h) / 2.0`, producing exact pill caps.
        scene.fill(
            Fill::NonZero,
            Affine::IDENTITY,
            fill,
            None,
            &thumb.to_rounded_rect(thumb.width()),
            anyrender::AntiAliasing::Enabled,
        );
        let stroke_width = self.effective_scale();
        let stroke_rect = thumb.inset(-stroke_width / 2.0);
        scene.stroke(
            &Stroke::new(stroke_width),
            Affine::IDENTITY,
            stroke,
            None,
            &stroke_rect.to_rounded_rect(stroke_rect.width()),
            anyrender::AntiAliasing::Enabled,
        );
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Arc;

    use anyrender::{
        AntiAliasing, BoxShadowKind, Glyph, GlyphPixelSnap, MaskMode, NormalizedCoord, PaintRef,
        PaintScene, RenderContext,
    };
    use blitz_dom::{
        Attribute, BaseDocument, BoundingRect, DocumentConfig, SelectListRow, SelectListView,
        qual_name,
    };
    use blitz_traits::shell::{ColorScheme, Viewport};
    use kurbo::{Affine, Rect, Shape, Stroke, Vec2};
    use peniko::{BlendMode, Color, Fill, FontData, StyleRef};

    use super::BlitzDomPainter;

    #[derive(Default)]
    struct RecordingPaintScene {
        fills: Vec<(Rect, Option<f64>)>,
        strokes: Vec<(f64, Rect, Option<f64>)>,
        glyph_runs: Vec<(Affine, GlyphPixelSnap)>,
    }

    impl RenderContext for RecordingPaintScene {}

    impl PaintScene for RecordingPaintScene {
        fn reset(&mut self) {
            self.fills.clear();
            self.strokes.clear();
            self.glyph_runs.clear();
        }

        fn push_layer(
            &mut self,
            _fill: Fill,
            _blend: impl Into<BlendMode>,
            _alpha: f32,
            _transform: Affine,
            _clip: &impl Shape,
            _filter: Option<Arc<anyrender::Filter>>,
            _backdrop_filter: Option<Arc<anyrender::Filter>>,
        ) {
        }

        fn push_clip_layer(&mut self, _fill: Fill, _transform: Affine, _clip: &impl Shape) {}

        fn push_mask_layer(
            &mut self,
            _fill: Fill,
            _mode: MaskMode,
            _transform: Affine,
            _clip: &impl Shape,
        ) {
        }

        fn pop_layer(&mut self) {}

        fn stroke<'a>(
            &mut self,
            style: &Stroke,
            _transform: Affine,
            _brush: impl Into<PaintRef<'a>>,
            _brush_transform: Option<Affine>,
            shape: &impl Shape,
            _anti_aliasing: AntiAliasing,
        ) {
            let radius = shape.as_rounded_rect().map(|rr| rr.radii().top_left);
            self.strokes
                .push((style.width, shape.bounding_box(), radius));
        }

        fn fill<'a>(
            &mut self,
            _style: Fill,
            _transform: Affine,
            _brush: impl Into<PaintRef<'a>>,
            _brush_transform: Option<Affine>,
            shape: &impl Shape,
            _anti_aliasing: AntiAliasing,
        ) {
            let radius = shape.as_rounded_rect().map(|rr| rr.radii().top_left);
            self.fills.push((shape.bounding_box(), radius));
        }

        fn draw_glyphs<'a, 's: 'a>(
            &'s mut self,
            _font: &'a FontData,
            _font_size: f32,
            pixel_snap: GlyphPixelSnap,
            _normalized_coords: &'a [NormalizedCoord],
            _embolden: Vec2,
            _style: impl Into<StyleRef<'a>>,
            _brush: impl Into<PaintRef<'a>>,
            _brush_alpha: f32,
            transform: Affine,
            _glyph_transform: Option<Affine>,
            _glyphs: impl Iterator<Item = Glyph> + Clone,
            _anti_aliasing: AntiAliasing,
        ) {
            self.glyph_runs.push((transform, pixel_snap));
        }

        fn draw_box_shadow(
            &mut self,
            _transform: Affine,
            _box_shape: &anyrender::NonUniformRoundedRect,
            _offset: Vec2,
            _spread: f64,
            _std_dev: f64,
            _color: Color,
            _kind: BoxShadowKind,
        ) {
        }
    }

    fn assert_close(actual: f64, expected: f64, label: &str) {
        assert!(
            (actual - expected).abs() < 1e-6,
            "{label}: expected {expected}, got {actual}"
        );
    }

    fn assert_rect_close(actual: Rect, expected: Rect, label: &str) {
        assert_close(actual.x0, expected.x0, &format!("{label}.x0"));
        assert_close(actual.y0, expected.y0, &format!("{label}.y0"));
        assert_close(actual.x1, expected.x1, &format!("{label}.x1"));
        assert_close(actual.y1, expected.y1, &format!("{label}.y1"));
    }

    fn make_select_doc() -> (BaseDocument, blitz_dom::NodeId, blitz_dom::NodeId) {
        let mut doc = BaseDocument::new(DocumentConfig {
            viewport: Some(Viewport::new(800, 600, 2.0, ColorScheme::Light)),
            font_ctx: Some(blitz_dom::build_single_font_ctx(blitz_dom::BULLET_FONT)),
            ..Default::default()
        });
        let root_id = doc.root_node().id;
        let mut mutator = doc.mutate();
        let html = mutator.create_element(
            qual_name!("html", html),
            vec![Attribute {
                name: qual_name!("style"),
                value: "display: block;".to_string(),
            }],
        );
        let body = mutator.create_element(
            qual_name!("body", html),
            vec![Attribute {
                name: qual_name!("style"),
                value: "display: block; margin: 0;".to_string(),
            }],
        );
        let select = mutator.create_element(
            qual_name!("select", html),
            vec![Attribute {
                name: qual_name!("style"),
                value: "display: block; width: 120px; height: 24px; background: #eee;".to_string(),
            }],
        );
        let option = mutator.create_element(qual_name!("option", html), vec![]);
        let opt_text = mutator.create_text_node("\u{2022}");
        mutator.append_children(option, &[opt_text]);
        mutator.append_children(select, &[option]);
        mutator.append_children(body, &[select]);
        mutator.append_children(html, &[body]);
        mutator.append_children(root_id, &[html]);
        drop(mutator);
        doc.resolve_frame(blitz_traits::time::Timestamp::ZERO);
        (doc, select, option)
    }

    #[test]
    fn select_list_box_row_and_thumb_geometry_pin_scaled_coordinates() {
        let (doc, select, option) = make_select_doc();
        let custom_widgets = HashMap::new();
        let initial_x = 13.0;
        let initial_y = 7.0;
        let visual_zoom = 1.5;
        let painter = BlitzDomPainter::new(
            &doc,
            visual_zoom,
            800,
            600,
            initial_x,
            initial_y,
            &custom_widgets,
        );
        let eff = painter.effective_scale();
        assert_close(eff, 3.0, "effective_scale");

        let box_css = BoundingRect {
            x: 20.0,
            y: 30.0,
            width: 100.0,
            height: 80.0,
        };
        let thumb_css = BoundingRect {
            x: 112.0,
            y: 34.0,
            width: 6.0,
            height: 28.0,
        };
        let view = SelectListView {
            select,
            bounds: box_css,
            scrollport: box_css,
            rows: vec![],
            thumb: Some(thumb_css),
        };

        // paint_list_box: stroke width = BORDER_WIDTH * effective_scale and inset = -width / 2.0.
        let mut box_scene = RecordingPaintScene::default();
        let bounds = painter.device_rect(box_css).expect("finite box");
        painter.paint_list_box(&mut box_scene, &view, bounds);
        assert_eq!(box_scene.strokes.len(), 1);
        let expected_border_w = SelectListView::BORDER_WIDTH * eff;
        assert_close(
            box_scene.strokes[0].0,
            expected_border_w,
            "list box border width",
        );
        assert_rect_close(
            box_scene.strokes[0].1,
            bounds.inset(-expected_border_w / 2.0),
            "list box border rect",
        );

        // paint_list_row: glyph run origin uses initial_x + row.text_x * effective_scale.
        let row = SelectListRow {
            node: option,
            bounds: BoundingRect {
                x: 20.0,
                y: 32.0,
                width: 90.0,
                height: 24.0,
            },
            text_x: 12.0,
            label: "\u{2022}".to_string(),
            highlighted: false,
            disabled: false,
        };
        let row_bounds = painter.device_rect(row.bounds).expect("finite row");
        let layout = doc
            .select_row_layout(option, &row.label)
            .expect("row layout");
        let expected_x = initial_x + row.text_x * eff;
        let expected_y =
            row_bounds.y0 + (row_bounds.height() - f64::from(layout.height()) * visual_zoom) / 2.0;

        let mut row_scene = RecordingPaintScene::default();
        painter.paint_list_row(&mut row_scene, &row);
        assert!(!row_scene.glyph_runs.is_empty(), "row must draw glyphs");
        let (transform, snap) = row_scene.glyph_runs[0];
        let coeffs = transform.as_coeffs();
        assert_close(coeffs[0], visual_zoom, "glyph scale x");
        assert_close(coeffs[3], visual_zoom, "glyph scale y");
        assert_close(coeffs[4], expected_x, "glyph origin x");
        assert_close(coeffs[5], expected_y, "glyph origin y");
        assert_eq!(snap, GlyphPixelSnap::None);

        // paint_list_thumb: fill radius = thumb.width() / 2.0, stroke inset = -eff / 2.0,
        // stroke radius = (radius - eff / 2.0).max(0.0).
        let mut thumb_scene = RecordingPaintScene::default();
        painter.paint_list_thumb(&mut thumb_scene, &view);
        let thumb_dev = painter.device_rect(thumb_css).expect("finite thumb");
        let expected_radius = thumb_dev.width() / 2.0;
        assert_eq!(thumb_scene.fills.len(), 1);
        assert_rect_close(thumb_scene.fills[0].0, thumb_dev, "thumb fill rect");
        assert_close(
            thumb_scene.fills[0].1.expect("thumb fill rounded rect"),
            expected_radius,
            "thumb fill radius",
        );

        assert_eq!(thumb_scene.strokes.len(), 1);
        assert_close(thumb_scene.strokes[0].0, eff, "thumb stroke width");
        assert_rect_close(
            thumb_scene.strokes[0].1,
            thumb_dev.inset(-eff / 2.0),
            "thumb stroke rect",
        );
        assert_close(
            thumb_scene.strokes[0].2.expect("thumb stroke rounded rect"),
            (expected_radius - eff / 2.0).max(0.0),
            "thumb stroke radius",
        );
    }
}
