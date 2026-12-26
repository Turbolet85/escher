//! Execution of the `wheel` verb: validates logical viewport bounds before dispatching any input
//! event, converts logical viewport coordinates to page coordinates, and runs a modifier-aware
//! wheel dispatch inside `acted`.

use blitz_test_harness::Harness;
use dioxus_native_dom::DioxusDocument;
use tracing::Span;

use crate::execute::{Outcome, acted, modifiers, read_screen};
use crate::refusal::{Cause, Refusal};
use crate::session::SeenIds;

/// Runs `wheel`: checks that `point` lies inside the logical viewport `[0, vw) x [0, vh)`,
/// converts it to page coordinates, and dispatches the wheel event with `delta` and `mods`
/// inside [`acted`].
pub(crate) fn run(
    harness: &mut Harness<DioxusDocument>,
    seen: &mut SeenIds,
    span: &Span,
    point: (i32, i32),
    delta: (i32, i32),
    mods: (bool, bool, bool),
) -> Result<Outcome, Refusal> {
    let page = viewport_point(harness, point)?;
    let before = read_screen(harness, seen);
    let mods = modifiers(mods.0, mods.1, mods.2);
    Ok(acted(harness, seen, span, before, |harness| {
        harness.wheel_at_with_modifiers(
            page.0,
            page.1,
            f64::from(delta.0),
            f64::from(delta.1),
            mods,
        );
    }))
}

fn viewport_point(
    harness: &Harness<DioxusDocument>,
    point: (i32, i32),
) -> Result<(f32, f32), Refusal> {
    let doc = harness.base();
    let viewport = doc.viewport();
    let bounds = logical_viewport(viewport.window_size, viewport.scale_f64())
        .ok_or(Refusal::new(Cause::OffScreen))?;
    let scroll = doc.viewport_scroll();
    viewport_to_page(point, bounds, (scroll.x, scroll.y))
}

fn logical_viewport(window_size: (u32, u32), scale: f64) -> Option<(f64, f64)> {
    if !(scale.is_finite() && scale > 0.0) {
        return None;
    }
    let vw = f64::from(window_size.0) / scale;
    let vh = f64::from(window_size.1) / scale;
    (vw.is_finite() && vh.is_finite() && vw > 0.0 && vh > 0.0).then_some((vw, vh))
}

/// Converts a logical viewport coordinate `point` into page coordinates, refusing any point
/// outside `[0, vw) x [0, vh)` or non-finite viewport/scroll geometry as [`Cause::OffScreen`].
fn viewport_to_page(
    point: (i32, i32),
    viewport: (f64, f64),
    scroll: (f64, f64),
) -> Result<(f32, f32), Refusal> {
    let (vw, vh) = viewport;
    if !(vw.is_finite()
        && vh.is_finite()
        && vw > 0.0
        && vh > 0.0
        && scroll.0.is_finite()
        && scroll.1.is_finite())
    {
        return Err(Refusal::new(Cause::OffScreen));
    }
    let x = f64::from(point.0);
    let y = f64::from(point.1);
    if x < 0.0 || x >= vw || y < 0.0 || y >= vh {
        return Err(Refusal::new(Cause::OffScreen));
    }
    let page_x = (x + scroll.0) as f32;
    let page_y = (y + scroll.1) as f32;
    if !(page_x.is_finite() && page_y.is_finite()) {
        return Err(Refusal::new(Cause::OffScreen));
    }
    Ok((page_x, page_y))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logical_viewport_scales_positive_dimensions_and_rejects_invalid_geometry() {
        assert_eq!(logical_viewport((800, 600), 1.0), Some((800.0, 600.0)));
        assert_eq!(logical_viewport((1600, 1200), 2.0), Some((800.0, 600.0)));
        assert_eq!(logical_viewport((0, 600), 1.0), None);
        assert_eq!(logical_viewport((800, 0), 1.0), None);
        assert_eq!(logical_viewport((800, 600), 0.0), None);
        assert_eq!(logical_viewport((800, 600), -1.0), None);
        assert_eq!(logical_viewport((800, 600), f64::NAN), None);
        assert_eq!(logical_viewport((800, 600), f64::INFINITY), None);
    }

    #[test]
    fn point_inside_viewport_converts_to_page_coordinates_with_scroll() {
        let page = viewport_to_page((120, 80), (800.0, 600.0), (15.0, 200.0))
            .expect("point inside viewport is accepted");
        assert_eq!(page, (135.0, 280.0));

        let origin = viewport_to_page((0, 0), (800.0, 600.0), (0.0, 0.0))
            .expect("(0, 0) is inside the viewport");
        assert_eq!(origin, (0.0, 0.0));

        let far = viewport_to_page((799, 599), (800.0, 600.0), (10.0, 20.0))
            .expect("upper-exclusive boundary minus 1 is accepted");
        assert_eq!(far, (809.0, 619.0));
    }

    #[test]
    fn point_outside_viewport_or_non_finite_geometry_is_refused_off_screen() {
        let out_of_bounds = [
            (-1, 0),
            (0, -1),
            (800, 0),
            (0, 600),
            (1000, 1000),
            (-100, -100),
        ];
        for point in out_of_bounds {
            assert_eq!(
                viewport_to_page(point, (800.0, 600.0), (0.0, 50.0)),
                Err(Refusal::new(Cause::OffScreen)),
                "{point:?}"
            );
        }
        let non_finite_cases = [
            ((10, 10), (0.0, 600.0), (0.0, 0.0)),
            ((10, 10), (800.0, 0.0), (0.0, 0.0)),
            ((10, 10), (f64::NAN, 600.0), (0.0, 0.0)),
            ((10, 10), (800.0, f64::INFINITY), (0.0, 0.0)),
            ((10, 10), (800.0, 600.0), (f64::NAN, 0.0)),
            ((10, 10), (800.0, 600.0), (0.0, f64::INFINITY)),
            ((10, 10), (800.0, 600.0), (f64::MAX, 0.0)),
            ((10, 10), (800.0, 600.0), (0.0, f64::MAX)),
        ];
        for (point, viewport, scroll) in non_finite_cases {
            assert_eq!(
                viewport_to_page(point, viewport, scroll),
                Err(Refusal::new(Cause::OffScreen)),
                "{point:?} {viewport:?} {scroll:?}"
            );
        }
    }
}
