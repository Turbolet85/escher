use std::collections::HashMap;

use anyrender::Scene;
use blitz_dom::{Attribute, BaseDocument, DocumentConfig, qual_name};
use blitz_traits::shell::{ColorScheme, Viewport};
use kurbo::{Affine, Rect};

use super::BlitzDomPainter;

#[test]
fn render_element_culls_singular_and_non_finite_transforms_and_paints_invertible() {
    let mut doc = BaseDocument::new(DocumentConfig {
        viewport: Some(Viewport::new(200, 200, 1.0, ColorScheme::Light)),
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
    let box_el = mutator.create_element(
        qual_name!("div", html),
        vec![Attribute {
            name: qual_name!("style"),
            value: "display: block; width: 40px; height: 40px; background: red;".to_string(),
        }],
    );
    mutator.append_children(body, &[box_el]);
    mutator.append_children(html, &[body]);
    mutator.append_children(root_id, &[html]);
    drop(mutator);

    doc.resolve_frame(blitz_traits::time::Timestamp::ZERO);

    let custom_widgets = HashMap::new();
    let painter = BlitzDomPainter::new(&doc, 1.0, 200, 200, 0.0, 0.0, &custom_widgets);
    let clip = Rect::new(0.0, 0.0, 200.0, 200.0);

    let mut invertible_scene = Scene::new();
    painter.render_element(&mut invertible_scene, box_el, Affine::IDENTITY, clip);
    assert!(
        !invertible_scene.commands.is_empty(),
        "invertible transform should emit paint commands"
    );

    let mut singular_scene = Scene::new();
    painter.render_element(&mut singular_scene, box_el, Affine::scale(0.0), clip);
    assert!(
        singular_scene.commands.is_empty(),
        "singular transform (det == 0.0) must cull element without painting"
    );

    let mut non_finite_scene = Scene::new();
    painter.render_element(
        &mut non_finite_scene,
        box_el,
        Affine::scale(f64::INFINITY),
        clip,
    );
    assert!(
        non_finite_scene.commands.is_empty(),
        "non-finite transform must cull element without painting"
    );
}
