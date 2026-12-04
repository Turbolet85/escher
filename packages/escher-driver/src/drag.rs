//! Execution of the `drag` verb: resolves source and destination against one snapshot before
//! dispatching any pointer event, then runs a scroll-aware interpolated drag inside `acted`.

use blitz_test_harness::Harness;
use dioxus_native_dom::{DioxusDocument, Snapshot, VIRTUAL_KEY_SEPARATOR};
use tracing::Span;

use crate::command::DragDestination;
use crate::execute::{Outcome, Target, acted, action_point, locate, locate_virtual, record};
use crate::refusal::{Cause, Refusal};
use crate::session::SeenIds;

/// Runs `drag`: resolves `id` and `destination` against a single pre-flight snapshot, verifies
/// that both points can take the action before dispatching any pointer event, and executes the
/// interpolated drag inside [`acted`].
pub(crate) fn run(
    harness: &mut Harness<DioxusDocument>,
    seen: &mut SeenIds,
    span: &Span,
    id: &str,
    destination: &DragDestination,
    steps: u32,
) -> Result<Outcome, Refusal> {
    let before = harness.doc.snapshot();
    let src_seen = seen.holds(id);
    let dst_seen = match destination {
        DragDestination::To(to) => seen.holds(to),
        DragDestination::Offset { .. } => false,
    };
    let src = locate_any(harness, &before, id);
    let dst = match destination {
        DragDestination::To(to) => locate_any(harness, &before, to),
        DragDestination::Offset { .. } => None,
    };
    record(seen, &before);

    let src = resolve_target(src, src_seen)?;
    let from = check_target(harness, &src)?;
    let to = match destination {
        DragDestination::To(_) => {
            let dst = resolve_target(dst, dst_seen)?;
            check_target(harness, &dst)?
        }
        DragDestination::Offset { dx, dy } => offset_point(harness, &src, *dx, *dy)?,
    };

    Ok(acted(harness, seen, span, before, |harness| {
        harness.drag(from, to, steps)
    }))
}

/// Verifies `target` can take a `drag` and returns its page-coordinate centre: refuses
/// `<input type="file">` pre-flight as [`Cause::Disabled`] regardless of feature flags, then
/// delegates to [`action_point`].
pub(crate) fn check_target(
    harness: &Harness<DioxusDocument>,
    target: &Target,
) -> Result<(f32, f32), Refusal> {
    if target.is_file_input() {
        return Err(Refusal::new(Cause::Disabled));
    }
    action_point(harness, target)
}

/// The clip region a virtual target is checked against by `in_view`: an open select list's
/// scrollport when `target` is a virtual node owned by the open select, or `None` otherwise
/// (falling back to `BaseDocument::visible_region`).
pub(crate) fn virtual_target_clip_region(
    harness: &Harness<DioxusDocument>,
    target: &Target,
) -> Option<dioxus_native_dom::BoundingRect> {
    if !target.is_virtual() {
        return None;
    }
    let doc = harness.base();
    if doc.open_select() == Some(target.node()) {
        doc.select_list_view().map(|view| view.scrollport)
    } else {
        None
    }
}

fn locate_any(harness: &Harness<DioxusDocument>, screen: &Snapshot, id: &str) -> Option<Target> {
    if id.contains(VIRTUAL_KEY_SEPARATOR) {
        locate_virtual(harness, screen, id)
    } else {
        locate(harness, screen, id)
    }
}

fn resolve_target(target: Option<Target>, read_earlier: bool) -> Result<Target, Refusal> {
    match target {
        Some(target) => Ok(target),
        None if read_earlier => Err(Refusal::new(Cause::Stale)),
        None => Err(Refusal::new(Cause::NotFound)),
    }
}

fn offset_point(
    harness: &Harness<DioxusDocument>,
    src: &Target,
    dx: i32,
    dy: i32,
) -> Result<(f32, f32), Refusal> {
    let doc = harness.base();
    let viewport = doc.viewport();
    let scale = viewport.scale_f64();
    let bounds = (
        f64::from(viewport.window_size.0) / scale,
        f64::from(viewport.window_size.1) / scale,
    );
    let scroll = doc.viewport_scroll();
    offset_to_page(src.centre(), (dx, dy), bounds, (scroll.x, scroll.y))
}

/// Converts a viewport-relative `centre` plus CSS-pixel `offset` into page coordinates, refusing
/// any destination outside the logical viewport `[0, vw) x [0, vh)` as [`Cause::OffScreen`].
fn offset_to_page(
    centre: (f64, f64),
    offset: (i32, i32),
    viewport: (f64, f64),
    scroll: (f64, f64),
) -> Result<(f32, f32), Refusal> {
    let dst_vx = centre.0 + f64::from(offset.0);
    let dst_vy = centre.1 + f64::from(offset.1);
    if dst_vx < 0.0 || dst_vx >= viewport.0 || dst_vy < 0.0 || dst_vy >= viewport.1 {
        return Err(Refusal::new(Cause::OffScreen));
    }
    Ok(((dst_vx + scroll.0) as f32, (dst_vy + scroll.1) as f32))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offset_inside_viewport_converts_to_page_coordinates_with_scroll() {
        let page = offset_to_page((100.0, 50.0), (25, -20), (800.0, 600.0), (10.0, 200.0))
            .expect("destination inside viewport is accepted");
        assert_eq!(page, (135.0, 230.0));

        let origin = offset_to_page((50.0, 40.0), (-50, -40), (800.0, 600.0), (0.0, 0.0))
            .expect("(0, 0) is inside the viewport");
        assert_eq!(origin, (0.0, 0.0));

        let zero_distance = offset_to_page((120.5, 80.25), (0, 0), (800.0, 600.0), (15.0, 30.0))
            .expect("zero-distance drag is accepted");
        assert_eq!(zero_distance, (135.5, 110.25));
    }

    #[test]
    fn offset_outside_logical_viewport_is_refused_off_screen() {
        let cases = [
            ((10.0, 10.0), (-11, 0)),
            ((10.0, 10.0), (0, -11)),
            ((790.0, 10.0), (10, 0)),
            ((10.0, 590.0), (0, 10)),
            ((400.0, 300.0), (500, 0)),
            ((400.0, 300.0), (0, 400)),
        ];
        for (centre, offset) in cases {
            let err = offset_to_page(centre, offset, (800.0, 600.0), (0.0, 100.0))
                .expect_err("destination outside viewport is refused");
            assert_eq!(
                err,
                Refusal::new(Cause::OffScreen),
                "{centre:?} + {offset:?}"
            );
        }
    }
}
