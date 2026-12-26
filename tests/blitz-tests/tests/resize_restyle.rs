//! A viewport resize should not restyle the whole document: styles are only
//! invalidated for origins whose media query results changed and for elements
//! whose styles use viewport units (vw/vh/etc).

use markup5ever::{QualName, local_name, ns};

mod common;
use common::{VIEWPORT_DOC_HTML, make_viewport_doc, style_ptr, used_width};

fn make_doc(width: u32, height: u32) -> blitz_html::HtmlDocument {
    make_viewport_doc(VIEWPORT_DOC_HTML, width, height)
}

#[test]
fn viewport_units_update_after_resize() {
    let mut doc = make_doc(800, 600);
    doc.resolve_at_time_origin();

    assert_eq!(used_width(&doc, "#vw"), 400.0);

    doc.viewport_mut().window_size = (700, 600);
    doc.resolve_at_time_origin();

    assert_eq!(used_width(&doc, "#vw"), 350.0);
}

#[test]
fn media_query_flip_updates_styles_after_resize() {
    let mut doc = make_doc(800, 600);
    doc.resolve_at_time_origin();

    assert_eq!(used_width(&doc, "#mq"), 10.0);

    doc.viewport_mut().window_size = (900, 600);
    doc.resolve_at_time_origin();

    assert_eq!(used_width(&doc, "#mq"), 30.0);

    doc.viewport_mut().window_size = (800, 600);
    doc.resolve_at_time_origin();

    assert_eq!(used_width(&doc, "#mq"), 10.0);
}

#[test]
fn resize_does_not_restyle_viewport_independent_elements() {
    let mut doc = make_doc(800, 600);
    doc.resolve_at_time_origin();

    let static_style = style_ptr(&doc, "#static");
    let vw_style = style_ptr(&doc, "#vw");

    // Resize without crossing the media query breakpoint.
    doc.viewport_mut().window_size = (820, 600);
    doc.resolve_at_time_origin();

    // The viewport-unit-using element was restyled...
    assert_eq!(used_width(&doc, "#vw"), 410.0);
    assert_ne!(style_ptr(&doc, "#vw"), vw_style);
    // ...but the viewport-independent element kept its computed style.
    assert_eq!(style_ptr(&doc, "#static"), static_style);
}

#[test]
fn resize_after_appending_unstyled_child() {
    let mut doc = make_doc(800, 600);
    doc.resolve_at_time_origin();

    // The new child has (empty) style data but no computed styles until the
    // next resolve, when the resize is also flushed.
    let vw_id = doc.query_selector("#vw").unwrap().unwrap();
    let mut mutator = doc.mutate();
    let child_id = mutator.create_element(
        QualName::new(None, ns!(html), local_name!("div")),
        Vec::new(),
    );
    mutator.append_children(vw_id, &[child_id]);
    drop(mutator);

    doc.viewport_mut().window_size = (600, 600);
    doc.resolve_at_time_origin();

    assert_eq!(used_width(&doc, "#vw"), 300.0);
    assert_eq!(
        doc.get_node(child_id).unwrap().final_layout().size.width,
        300.0
    );
}
