//! The `wheel` verb's schema row.

use super::{
    ADDED, ArgKind, ArgSpec, BUSY, CAUSED, CAUSED_PAST, CHANGED, Level, REMOVED, SETTLED, VerbSpec,
};

/// The `wheel` verb: dispatches a pointer-anchored mouse wheel event at logical viewport
/// coordinates `(x, y)` with pixel deltas `(dx, dy)` and optional modifiers, then settles.
pub(crate) const WHEEL: VerbSpec = VerbSpec {
    name: "wheel",
    level: Level::Instance,
    help: "dispatches a mouse wheel event at logical viewport coordinates (`x`, `y`) by CSS-pixel \
           deltas (`dx`, `dy`, each defaulting to 0; at least one of `dx` or `dy` is required) \
           with optional `shift`, `ctrl` and `alt` modifiers, then settles; negative `dy` scrolls \
           content down, coordinates outside the viewport are refused `off-screen` and time does \
           not advance",
    args: &[
        ArgSpec {
            name: "x",
            kind: ArgKind::Pixels,
            required: true,
            help: "the horizontal logical viewport coordinate in CSS pixels where the pointer \
                   stands",
        },
        ArgSpec {
            name: "y",
            kind: ArgKind::Pixels,
            required: true,
            help: "the vertical logical viewport coordinate in CSS pixels where the pointer \
                   stands",
        },
        ArgSpec {
            name: "dx",
            kind: ArgKind::Pixels,
            required: false,
            help: "the horizontal wheel delta in CSS pixels; defaults to 0 when absent; at least \
                   one of `dx` or `dy` is required",
        },
        ArgSpec {
            name: "dy",
            kind: ArgKind::Pixels,
            required: false,
            help: "the vertical wheel delta in CSS pixels (negative scrolls down); defaults to 0 \
                   when absent; at least one of `dx` or `dy` is required",
        },
        ArgSpec {
            name: "shift",
            kind: ArgKind::Flag,
            required: false,
            help: "whether shift is held during the wheel event; false when absent",
        },
        ArgSpec {
            name: "ctrl",
            kind: ArgKind::Flag,
            required: false,
            help: "whether the host's action key is held during the wheel event: ⌘ (Meta) on \
                   macOS, Ctrl elsewhere; false when absent",
        },
        ArgSpec {
            name: "alt",
            kind: ArgKind::Flag,
            required: false,
            help: "whether alt is held during the wheel event; false when absent",
        },
    ],
    fields: &[SETTLED, BUSY, ADDED, REMOVED, CHANGED, CAUSED, CAUSED_PAST],
};
