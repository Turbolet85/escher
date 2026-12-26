use dioxus_native_dom::{
    BoundingRect, LayoutReason, Length, NodeId, Placed, PlacedBy, Shift, ShiftBy, SizeCause,
    SizeReason,
};

use super::{Placer, ShiftReading, declared, explain, unexplained};
use crate::lint::Bounds;

fn rect(x: f64, y: f64) -> BoundingRect {
    BoundingRect {
        x,
        y,
        width: 40.0,
        height: 20.0,
    }
}

fn reason(px: f64, by: SizeCause) -> SizeReason {
    SizeReason {
        px,
        by,
        size: Length::Px(px as f32),
        min: Length::Auto,
        max: Length::None,
        flex: None,
    }
}

/// A reason placed by flex in node 2, scrolled by node 2, moved by node 9's transform and the
/// viewport.
fn engine_reason() -> LayoutReason {
    LayoutReason {
        bounds: rect(10.0, 5.0),
        laid_out: rect(12.0, 6.0),
        placed: Placed {
            by: PlacedBy::Flex,
            container: Some(NodeId::from_u64(2)),
            at: (4.0, 3.0),
            relative: Some((1.0, 0.0)),
        },
        shifts: vec![
            Shift {
                by: ShiftBy::Scroll,
                holder: Some(NodeId::from_u64(2)),
                dx: 0.0,
                dy: -8.0,
            },
            Shift {
                by: ShiftBy::Transform,
                holder: Some(NodeId::from_u64(9)),
                dx: 0.0,
                dy: 0.0,
            },
            Shift {
                by: ShiftBy::Scroll,
                holder: None,
                dx: 0.0,
                dy: -1.0,
            },
        ],
        width: reason(40.0, SizeCause::Style),
        height: reason(20.0, SizeCause::Stretch),
    }
}

fn stable_id(node: NodeId) -> Option<String> {
    (node == NodeId::from_u64(2)).then(|| "list".to_string())
}

#[test]
fn an_engine_reason_reads_by_stable_id() {
    let explained = explain("row", engine_reason(), &stable_id);
    assert_eq!(explained.id, "row");
    assert_eq!(
        explained.bounds,
        Bounds {
            x: 10.0,
            y: 5.0,
            width: 40.0,
            height: 20.0
        }
    );
    assert_eq!(explained.laid_out.x, 12.0);
    assert_eq!(explained.placed.placer, Placer::Engine(PlacedBy::Flex));
    assert_eq!(explained.placed.container.as_deref(), Some("list"));
    assert_eq!(explained.placed.at, (4.0, 3.0));
    assert_eq!(explained.placed.relative, Some((1.0, 0.0)));
    let holders: Vec<Option<&str>> = explained
        .shifts
        .iter()
        .map(|shift| shift.holder.as_deref())
        .collect();
    assert_eq!(holders, [Some("list"), None, None]);
    assert_eq!(explained.shifts[0].dy, -8.0);
    assert_eq!(explained.shifts[1].by, ShiftBy::Transform);
    assert_eq!(explained.width.by, SizeCause::Style);
    assert_eq!(explained.height.by, SizeCause::Stretch);
}

#[test]
fn a_container_with_no_stable_id_reads_none() {
    let explained = explain("row", engine_reason(), &|_| None);
    assert_eq!(explained.placed.container, None);
    assert!(explained.shifts.iter().all(|shift| shift.holder.is_none()));
}

#[test]
fn an_unexplained_element_reads_its_bounds_and_layout_causes() {
    let bounds = Bounds {
        x: 1.0,
        y: 2.0,
        width: 3.0,
        height: 4.0,
    };
    let explained = unexplained("group", bounds);
    assert_eq!(explained.placed.placer, Placer::Unexplained);
    assert_ne!(explained.placed.placer, Placer::Engine(PlacedBy::Block));
    assert_eq!(explained.bounds, bounds);
    assert_eq!(explained.laid_out, bounds);
    assert_eq!(explained.placed.container, None);
    assert!(explained.shifts.is_empty());
    assert_eq!(explained.width.by, SizeCause::Layout);
    assert_eq!(explained.height.by, SizeCause::Layout);
    assert_eq!(explained.height.px, 4.0);
}

#[test]
fn the_reserved_app_placer_is_spelled_and_matched() {
    let placer = Placer::App {
        canvas: "board".to_string(),
    };
    let canvas = match &placer {
        Placer::App { canvas } => Some(canvas.as_str()),
        Placer::Engine(_) | Placer::Unexplained => None,
    };
    assert_eq!(canvas, Some("board"));
    assert_ne!(placer, Placer::Engine(PlacedBy::Block));
}

fn transformed_canvas_reading(
    laid_out: Bounds,
    bounds: Bounds,
    transform_holder: &str,
) -> super::LayoutExplanation {
    super::LayoutExplanation {
        id: "pz-canvas".to_string(),
        bounds,
        laid_out,
        placed: super::Placement {
            placer: Placer::Engine(PlacedBy::Block),
            container: Some("pz-world".to_string()),
            at: (20.0, 260.0),
            relative: None,
        },
        shifts: vec![ShiftReading {
            by: ShiftBy::Transform,
            holder: Some(transform_holder.to_string()),
            dx: 0.0,
            dy: 0.0,
        }],
        width: reason(laid_out.width, SizeCause::Style),
        height: reason(laid_out.height, SizeCause::Style),
    }
}

#[test]
fn declared_virtual_node_on_translated_canvas_keeps_untransformed_laid_out_and_at() {
    let canvas_laid = Bounds {
        x: 20.0,
        y: 260.0,
        width: 240.0,
        height: 140.0,
    };
    let canvas_shown = Bounds {
        x: 70.0,
        y: 290.0,
        width: 240.0,
        height: 140.0,
    };
    let region = BoundingRect {
        x: 16.0,
        y: 12.0,
        width: 48.0,
        height: 28.0,
    };
    let inset = (6.0, 4.0);
    let shown = Bounds {
        x: 92.0,
        y: 306.0,
        width: 48.0,
        height: 28.0,
    };
    let reading = declared(
        "pz-canvas///v0",
        "pz-canvas",
        shown,
        canvas_shown,
        Some(transformed_canvas_reading(
            canvas_laid,
            canvas_shown,
            "pz-world",
        )),
        Some((region, inset)),
    );
    assert_eq!(reading.bounds, shown);
    assert_eq!(reading.placed.at, (22.0, 16.0));
    assert_eq!(
        reading.laid_out,
        Bounds {
            x: 42.0,
            y: 276.0,
            width: 48.0,
            height: 28.0,
        }
    );
    assert_eq!(reading.width.px, 48.0);
    assert_eq!(reading.height.px, 28.0);
    assert_eq!(reading.shifts.len(), 1);
    assert_eq!(reading.shifts[0].by, ShiftBy::Transform);
}

#[test]
fn declared_virtual_node_on_scaled_canvas_separates_bounds_from_laid_out() {
    let canvas_laid = Bounds {
        x: 20.0,
        y: 260.0,
        width: 240.0,
        height: 140.0,
    };
    let canvas_shown = Bounds {
        x: 40.0,
        y: 520.0,
        width: 480.0,
        height: 280.0,
    };
    let region = BoundingRect {
        x: 16.0,
        y: 12.0,
        width: 48.0,
        height: 28.0,
    };
    let inset = (6.0, 4.0);
    // At scale(2), snapshot bounds double both offset and size.
    let shown = Bounds {
        x: 84.0,
        y: 552.0,
        width: 96.0,
        height: 56.0,
    };
    let reading = declared(
        "pz-canvas///v0",
        "pz-canvas",
        shown,
        canvas_shown,
        Some(transformed_canvas_reading(
            canvas_laid,
            canvas_shown,
            "pz-world",
        )),
        Some((region, inset)),
    );
    assert_eq!(reading.bounds, shown);
    assert_eq!(reading.placed.at, (22.0, 16.0));
    assert_eq!(
        reading.laid_out,
        Bounds {
            x: 42.0,
            y: 276.0,
            width: 48.0,
            height: 28.0,
        }
    );
    assert_eq!(reading.width.px, 48.0);
    assert_eq!(reading.height.px, 28.0);
    assert_eq!(reading.shifts[0].by, ShiftBy::Transform);
}

#[test]
fn declared_virtual_node_on_rotated_canvas_keeps_unrotated_laid_out_and_size() {
    let canvas_laid = Bounds {
        x: 20.0,
        y: 100.0,
        width: 240.0,
        height: 140.0,
    };
    let canvas_shown = Bounds {
        x: 160.0,
        y: 20.0,
        width: 140.0,
        height: 240.0,
    };
    let region = BoundingRect {
        x: 10.0,
        y: 20.0,
        width: 50.0,
        height: 24.0,
    };
    let inset = (4.0, 4.0);
    // Under rotate(90deg), snapshot bounds swaps width and height.
    let shown = Bounds {
        x: 252.0,
        y: 34.0,
        width: 24.0,
        height: 50.0,
    };
    let reading = declared(
        "pz-canvas///v0",
        "pz-canvas",
        shown,
        canvas_shown,
        Some(transformed_canvas_reading(
            canvas_laid,
            canvas_shown,
            "pz-world",
        )),
        Some((region, inset)),
    );
    assert_eq!(reading.bounds, shown);
    assert_eq!(reading.placed.at, (14.0, 24.0));
    assert_eq!(
        reading.laid_out,
        Bounds {
            x: 34.0,
            y: 124.0,
            width: 50.0,
            height: 24.0,
        }
    );
    assert_eq!(reading.width.px, 50.0);
    assert_eq!(reading.height.px, 24.0);
    assert_eq!(reading.shifts[0].by, ShiftBy::Transform);
}
