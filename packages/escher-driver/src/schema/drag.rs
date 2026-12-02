//! The `drag` verb's schema row.

use super::{
    ADDED, ArgKind, ArgSpec, BUSY, CAUSED, CAUSED_PAST, CHANGED, Level, REMOVED, SETTLED, VerbSpec,
};

/// The `drag` verb: presses on `id`, moves in interpolated pointer steps to `to` or by `(dx, dy)`
/// CSS pixels, releases, and settles.
pub(crate) const DRAG: VerbSpec = VerbSpec {
    name: "drag",
    level: Level::Instance,
    help: "drags from the element an id names to another element (`to`) or by a CSS-pixel offset \
           (`dx` and `dy`), moving in interpolated pointer steps (`steps`, default 10), then \
           settles; pass either `to` alone or both `dx` and `dy`; an id a snapshot lists for a \
           node a canvas declares is taken for `id` and `to` at the centre of its region, on its \
           canvas",
    args: &[
        ArgSpec {
            name: "id",
            kind: ArgKind::Id,
            required: true,
            help: "the id of the source element or canvas-declared node to press, as a snapshot \
                   lists it",
        },
        ArgSpec {
            name: "to",
            kind: ArgKind::Id,
            required: false,
            help: "the id of the destination element or canvas-declared node to release on; \
                   mutually exclusive with `dx` and `dy`",
        },
        ArgSpec {
            name: "dx",
            kind: ArgKind::Pixels,
            required: false,
            help: "the horizontal CSS-pixel offset from the source centre; paired with `dy` and \
                   mutually exclusive with `to`",
        },
        ArgSpec {
            name: "dy",
            kind: ArgKind::Pixels,
            required: false,
            help: "the vertical CSS-pixel offset from the source centre; paired with `dx` and \
                   mutually exclusive with `to`",
        },
        ArgSpec {
            name: "steps",
            kind: ArgKind::Steps,
            required: false,
            help: "the number of interpolated pointer moves from start to end; defaults to 10 when \
                   absent",
        },
    ],
    fields: &[SETTLED, BUSY, ADDED, REMOVED, CHANGED, CAUSED, CAUSED_PAST],
};
