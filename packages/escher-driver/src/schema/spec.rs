//! The shapes the verb table is written in: argument and result-field kinds, an argument, a
//! result field, a verb's level and the verb itself.

/// The kind of an argument's value, each with the bound it states.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArgKind {
    /// An element id: 1 to [`MAX_ID_BYTES`](super::MAX_ID_BYTES) bytes of text.
    Id,
    /// Text of 0 to [`MAX_TEXT_BYTES`](super::MAX_TEXT_BYTES) bytes.
    Text,
    /// One name of [`KEY_NAMES`](super::KEY_NAMES) or a single non-control Unicode character.
    Key,
    /// True or false.
    Flag,
    /// A whole number of milliseconds, 1 to [`MAX_MILLISECONDS`](super::MAX_MILLISECONDS).
    Milliseconds,
    /// A name: 1 to 32 bytes of `a-z`, `0-9` and `-`.
    Name,
    /// A part of a screen read in parts, counted from 1: a whole number from 1 to
    /// [`MAX_PART`](super::MAX_PART).
    Part,
    /// A signed CSS-pixel offset, from -[`MAX_OFFSET`](super::MAX_OFFSET) to
    /// [`MAX_OFFSET`](super::MAX_OFFSET).
    Pixels,
    /// A count of interpolated pointer moves, from 1 to
    /// [`MAX_DRAG_STEPS`](super::MAX_DRAG_STEPS).
    Steps,
}

impl ArgKind {
    /// The kind's name.
    pub const fn name(self) -> &'static str {
        match self {
            ArgKind::Id => "id",
            ArgKind::Text => "text",
            ArgKind::Key => "key",
            ArgKind::Flag => "flag",
            ArgKind::Milliseconds => "milliseconds",
            ArgKind::Name => "name",
            ArgKind::Part => "part",
            ArgKind::Pixels => "pixels",
            ArgKind::Steps => "steps",
        }
    }

    /// The bound a value of the kind keeps, in words.
    pub const fn bound(self) -> &'static str {
        match self {
            ArgKind::Id => "1 to 1024 bytes of text",
            ArgKind::Text => "0 to 4096 bytes of text",
            ArgKind::Key => "one name of the key list or a single non-control character",
            ArgKind::Flag => "true or false",
            ArgKind::Milliseconds => "a whole number from 1 to 60000",
            ArgKind::Name => "1 to 32 bytes of a-z, 0-9 and -",
            ArgKind::Part => "a whole number from 1 to 1000",
            ArgKind::Pixels => "a whole number from -10000 to 10000",
            ArgKind::Steps => "a whole number from 1 to 100",
        }
    }
}

/// One argument of a verb.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArgSpec {
    /// The argument's name.
    pub name: &'static str,
    /// The kind of its value.
    pub kind: ArgKind,
    /// Whether a call must pass it.
    pub required: bool,
    /// What it is for.
    pub help: &'static str,
}

/// The kind of a result field's value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldKind {
    /// Text.
    Text,
    /// True or false.
    Flag,
    /// A whole number of milliseconds.
    Milliseconds,
    /// A whole number.
    Count,
    /// One name of [`BUSY_CLASSES`](super::BUSY_CLASSES).
    Busy,
    /// A list of element ids.
    Ids,
    /// A list of nodes, each with the fields [`NODE_FIELDS`](super::NODE_FIELDS) names.
    Nodes,
    /// A list of fixed words.
    Words,
    /// A list of entries, each keyed as its field's help names.
    Entries,
    /// A PNG image, written as base64 text (RFC 4648 §4, padded).
    Png,
    /// A list of UI-graph nodes, each keyed as its field's help names.
    GraphNodes,
    /// A list of UI-graph states, each keyed as its field's help names.
    GraphStates,
    /// A list of actionable nodes, each keyed as its field's help names.
    ActionNodes,
    /// A box, keyed x, y, width and height, in CSS pixels.
    Rect,
    /// What placed an element, in which element and at what offset, keyed as its field's help
    /// names.
    Placement,
    /// A list of the boxes that move an element from where layout put it, each keyed as its
    /// field's help names.
    Shifts,
    /// The cause of one axis's size with its computed inputs, keyed as its field's help names.
    Size,
    /// A length in CSS pixels.
    Length,
    /// A count per draw-command kind, keyed by the kind's word.
    CommandCounts,
    /// A 64-bit digest, written as 16 lowercase hexadecimal digits.
    Digest,
    /// Draw commands, as text: one line per command, as its field's help states.
    Commands,
    /// A list of 64-bit digests, each written as 16 lowercase hexadecimal digits.
    Digests,
    /// Host-sterile WGPU viewport metadata, keyed as its field's help names.
    WgpuViewport,
}

impl FieldKind {
    /// The kind's name.
    pub const fn name(self) -> &'static str {
        match self {
            FieldKind::Text => "text",
            FieldKind::Flag => "flag",
            FieldKind::Milliseconds => "milliseconds",
            FieldKind::Count => "count",
            FieldKind::Busy => "busy",
            FieldKind::Ids => "ids",
            FieldKind::Nodes => "nodes",
            FieldKind::Words => "words",
            FieldKind::Entries => "entries",
            FieldKind::Png => "png",
            FieldKind::GraphNodes => "graph-nodes",
            FieldKind::GraphStates => "graph-states",
            FieldKind::ActionNodes => "action-nodes",
            FieldKind::Rect => "rect",
            FieldKind::Placement => "placement",
            FieldKind::Shifts => "shifts",
            FieldKind::Size => "size",
            FieldKind::Length => "length",
            FieldKind::CommandCounts => "command-counts",
            FieldKind::Digest => "digest",
            FieldKind::Commands => "commands",
            FieldKind::Digests => "digests",
            FieldKind::WgpuViewport => "wgpu-viewport",
        }
    }
}

/// One field of a verb's result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FieldSpec {
    /// The field's name.
    pub name: &'static str,
    /// The kind of its value.
    pub kind: FieldKind,
    /// Whether every result carries it; a field that is not always present says when in its
    /// help.
    pub always: bool,
    /// What it reads.
    pub help: &'static str,
}

/// What a verb is asked of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    /// The held instance: the verb reads its screen or acts on it.
    Instance,
    /// The session itself: the verb starts it, reaches it or stops it.
    Session,
    /// The tool itself: the verb describes the tool and asks nothing of a session.
    Tool,
}

impl Level {
    /// The level's name.
    pub const fn name(self) -> &'static str {
        match self {
            Level::Instance => "instance",
            Level::Session => "session",
            Level::Tool => "tool",
        }
    }
}

/// One verb: its name, what it does, the arguments it takes and the fields of its result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VerbSpec {
    /// The verb's name.
    pub name: &'static str,
    /// What the verb is asked of.
    pub level: Level,
    /// What the verb does.
    pub help: &'static str,
    /// Its arguments, in the schema's order.
    pub args: &'static [ArgSpec],
    /// The fields of its result, in the schema's order.
    pub fields: &'static [FieldSpec],
}
