//! Device changes (viewport resizes, zoom, color-scheme, media-type) are
//! coalesced: they accumulate on the document and are applied to the stylist
//! as a single device rebuild at the start of the next resolve.

use blitz_dom::parse_media_query;
use blitz_traits::shell::ColorScheme;

mod common;
use common::{VIEWPORT_DOC_HTML, make_viewport_doc, style_ptr, used_width};

fn make_doc(width: u32, height: u32) -> blitz_html::HtmlDocument {
    make_viewport_doc(VIEWPORT_DOC_HTML, width, height)
}

#[test]
fn multiple_resizes_between_resolves_apply_latest_size() {
    let mut doc = make_doc(800, 600);
    doc.resolve_at_time_origin();

    // Several resizes before the next resolve: only the latest matters.
    doc.viewport_mut().window_size = (900, 600);
    doc.viewport_mut().window_size = (1000, 700);
    doc.viewport_mut().window_size = (700, 500);
    doc.resolve_at_time_origin();

    assert_eq!(used_width(&doc, "#vw"), 350.0);
    // 700px is below the 850px breakpoint, so #mq must have its narrow width
    // even though intermediate sizes crossed the breakpoint.
    assert_eq!(used_width(&doc, "#mq"), 10.0);
}

#[test]
fn resize_and_zoom_coalesce() {
    let mut doc = make_doc(800, 600);
    doc.resolve_at_time_origin();

    {
        let mut viewport = doc.viewport_mut();
        viewport.window_size = (800, 600);
        *viewport.zoom_mut() = 2.0;
    }
    doc.resolve_at_time_origin();

    // CSS viewport is 400x300; 50vw = 200 CSS px.
    assert_eq!(used_width(&doc, "#vw"), 200.0);
    assert_eq!(used_width(&doc, "#mq"), 10.0);
}

#[test]
fn stylist_device_read_flushes_pending_changes() {
    let mut doc = make_doc(800, 600);
    doc.resolve_at_time_origin();

    doc.viewport_mut().window_size = (700, 500);

    // Reading the stylist device before the next resolve must observe the
    // pending viewport change.
    let size = doc.stylist_device().au_viewport_size();
    assert_eq!(size.width.to_f32_px(), 700.0);
    assert_eq!(size.height.to_f32_px(), 500.0);
}

#[test]
fn parsed_media_query_observes_pending_resize() {
    let query = parse_media_query("(min-width:850px)");
    assert_eq!(query.css_text(), "(min-width: 850px)");

    let mut doc = make_doc(800, 600);
    doc.resolve_at_time_origin();
    assert!(!query.matches(&mut doc));

    doc.viewport_mut().window_size = (900, 600);
    assert!(query.matches(&mut doc));
    doc.resolve_at_time_origin();
    assert_eq!(used_width(&doc, "#mq"), 30.0);
}

#[test]
fn parsed_media_query_empty_input_matches() {
    let mut doc = make_doc(800, 600);
    for input in ["", " \t\n", "/* comment */"] {
        let query = parse_media_query(input);
        assert_eq!(query.css_text(), "");
        assert!(query.matches(&mut doc));
    }
}

#[test]
fn parsed_media_query_preserves_valid_siblings() {
    let mut doc = make_doc(800, 600);
    let invalid = parse_media_query("bad$");
    assert!(!invalid.matches(&mut doc));

    let query = parse_media_query("bad$, screen");
    assert_eq!(query.css_text(), "not all, screen");
    assert!(query.matches(&mut doc));
}

#[test]
fn color_scheme_change_recascades_styles() {
    let mut doc = make_doc(800, 600);
    doc.resolve_at_time_origin();

    let static_style = style_ptr(&doc, "#static");

    doc.viewport_mut().color_scheme = ColorScheme::Dark;
    doc.resolve_at_time_origin();

    // Color-scheme-dependent values (light-dark(), system colors) resolve at
    // cascade time without necessarily flipping a media query, so a
    // color-scheme change must recascade even viewport-independent elements.
    assert_ne!(style_ptr(&doc, "#static"), static_style);
    // Layout is unaffected.
    assert_eq!(used_width(&doc, "#static"), 100.0);
}
