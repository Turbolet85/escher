//! Reads the verb table against itself: the verb names and their order, each verb's arguments
//! and result fields with their kinds and help, the node keys, and the exit statuses. A child
//! module of `schema`, so it reads the table through the module's own names and its tests keep
//! their `schema::tests` paths.

use blitz_test_harness::Busy;

use super::*;

const VERB_NAMES: [&str; 18] = [
    "snapshot",
    "click",
    "type",
    "press",
    "advance",
    "scroll",
    "screenshot",
    "lint",
    "graph",
    "actions",
    "layout",
    "canvas",
    "drag",
    "wheel",
    "start",
    "status",
    "stop",
    "help",
];

#[test]
fn the_eighteen_verbs_are_named_in_order_each_at_its_level() {
    assert_eq!(VERBS.len(), 18);
    let names: Vec<&str> = VERBS.iter().map(|verb| verb.name).collect();
    assert_eq!(names, VERB_NAMES);
    let levels: Vec<Level> = VERBS.iter().map(|verb| verb.level).collect();
    let stated = [
        [Level::Instance; 14].as_slice(),
        &[Level::Session; 3],
        &[Level::Tool; 1],
    ]
    .concat();
    assert_eq!(levels, stated);
    let level_names = [
        (Level::Instance, "instance"),
        (Level::Session, "session"),
        (Level::Tool, "tool"),
    ];
    assert_eq!(level_names.len(), 3);
    for (row, (level, name)) in level_names.into_iter().enumerate() {
        assert!(level.name() == name, "row {row}");
    }
}

#[test]
fn every_verb_states_its_help_its_arguments_and_a_result() {
    assert_eq!(VERBS.len(), 18);
    let field_help = |verb: &VerbSpec, name: &str| {
        verb.fields
            .iter()
            .find(|field| field.name == name)
            .map(|field| field.help)
    };
    // The help strings that state a measured limit or a decided behaviour, word for word.
    let amended = [
        (
            field_help(&SNAPSHOT, "text"),
            "the screen as one text, or the part of it asked for: one line per element, nested \
             by indent, a part's lines as they read in the whole text; a line's state words, \
             each written only where the element states it, are enabled or disabled, checked \
             or unchecked, value=, selected or unselected, pressed or unpressed, invalid, \
             focused, clickable and highlighted; a mixed toggle reads unpressed, and a grammar \
             or spelling \
             error reads invalid",
        ),
        (
            Some(SNAPSHOT.help),
            "reads the screen: every element with its id, role, name, state and bounds; a \
             screen whose text is over 10,000 bytes is read in parts, each a run of whole lines \
             of at most 10,000 bytes, and the parts in order are the whole text; without \
             `part`, a screen over the budget answers part 1, and one inside it answers whole \
             with no `part` or `parts`; a part past the last is the empty text; one element's \
             line longer than 10,000 bytes is a part alone, longer than the budget; each part \
             is read from the screen as it stands, so a step between two reads gives parts of \
             the new screen",
        ),
        (
            field_help(&SNAPSHOT, "part"),
            "the part this answer holds, present when the screen is read in parts",
        ),
        (
            field_help(&SNAPSHOT, "parts"),
            "how many parts the screen reads as, present with `part`",
        ),
        (
            field_help(&CLICK, "changed"),
            "the elements on the screen before and after the step whose role, name, state, \
             bounds or parent differ, as they read after it, `clickable` and `highlighted` among \
             its state; `highlighted` is written only when true; \
             `selected` and `pressed` are left out where the element states neither, `pressed` is false for a mixed \
             toggle, and `invalid` is true for a grammar or spelling error",
        ),
        (
            Some(TYPE.help),
            "types text into the element an id names, replacing what the element holds, then \
             settles; an empty text clears it; on a select, focused with no click and leaving no \
             list open, the text chooses the first option whose label starts with it, and on a \
             `multiple` select that option alone, with no click on a row; a text no label starts, \
             or an empty one, leaves a select's choice",
        ),
        (
            Some(PRESS.help),
            "presses one key — a name of the key list or a single non-control character — on the \
             focused element, then settles; on a closed drop-down select `enter` and `space` open \
             its list, and on an open one the arrows, `home` and `end` move its highlight, which \
             only a screenshot shows, `enter` or `space` chooses the highlighted row and `escape` \
             closes with no choice; on a single select whose `size` is above 1 the arrows, `home` \
             and `end` choose a row and nothing opens; on a `multiple` select the arrows, `home` \
             and `end` choose a row alone and with `shift` span to it, and with `ctrl` move the \
             current row without choosing, `space` then flipping it in or out of the set; `alt` \
             holds Alt without triggering select typeahead",
        ),
        (
            Some(SCREENSHOT.help),
            "the screen, or the element an id names, as a PNG image; an element shot is \
             cropped to the part of its bounds that can be seen",
        ),
        (
            Some(CLICK.help),
            "clicks the element an id names, then settles; a click on a drop-down select opens its \
             list or closes the one standing, and a click on a row of an open list chooses it; a \
             click on a row of a list box, a `multiple` select or a single select whose `size` is \
             above 1, chooses it; a click on the same point within 500 ms of the session's time after the last click there, \
             `type`'s own click included, is a double click, and an `advance` of at least 500 ms \
             separates two single clicks; an id a snapshot lists for a node a canvas declares is \
             clicked at the centre of its region, on its canvas, whose own code reads which node \
             the point falls in",
        ),
        (
            Some(ADVANCE.help),
            "moves the session's clock forward by `ms` milliseconds, then settles; on every \
             session it moves the engine's animations, the overlay scrollbar fade and the \
             app's own time together, and `advanced_ms` is that move",
        ),
        (
            field_help(&ADVANCE, "advanced_ms"),
            "the time the session's clock moved, in milliseconds: exactly `ms`",
        ),
        (
            Some(ACTIONS.help),
            "reads what can be done on the screen now: every actionable element — focusable, of \
             an interactive role, carrying a handler now, or served by an owner's handler — by \
             its id, with its owner, whether its id is an author key, and each verb a call can \
             name it by, the table's instance verbs that take an id; a verb with no cause would \
             be accepted now, and one with a cause would be refused with it; accepted is not \
             acting: a type on a button is accepted, a click in the scrollbar band of a box just \
             scrolled is accepted and dispatches nothing, and press and advance act on focus and \
             the clock, so no element lists them; it runs no step and changes nothing",
        ),
    ];
    assert_eq!(amended.len(), 12);
    for (row, (stated, text)) in amended.into_iter().enumerate() {
        assert!(stated == Some(text), "row {row}");
    }
    for acting in [&CLICK, &TYPE, &PRESS, &ADVANCE, &SCROLL, &DRAG, &WHEEL] {
        assert_eq!(field_help(acting, "changed"), field_help(&CLICK, "changed"));
    }
    for verb in VERBS {
        let name = verb.name;
        assert!(!verb.help.is_empty(), "{name}");
        assert!(!verb.fields.is_empty(), "{name}");
        for (index, arg) in verb.args.iter().enumerate() {
            assert!(!arg.name.is_empty(), "{name}");
            assert!(!arg.help.is_empty(), "{name} {}", arg.name);
            for other in verb.args.iter().skip(index + 1) {
                assert_ne!(arg.name, other.name, "{name}");
            }
        }
        for (index, field) in verb.fields.iter().enumerate() {
            assert!(!field.name.is_empty(), "{name}");
            assert!(!field.help.is_empty(), "{name} {}", field.name);
            for other in verb.fields.iter().skip(index + 1) {
                assert_ne!(field.name, other.name, "{name}");
            }
        }
    }
}

#[test]
fn the_settled_help_states_the_load_wait_and_the_wait_ends_before_an_answer_read() {
    let stated = format!(
        "whether the app went quiet after the step, a load in flight waited for up to {} s",
        crate::LOAD_WAIT.as_secs()
    );
    assert_eq!(SETTLED.help, stated);
    assert_eq!(crate::LOAD_WAIT.subsec_nanos(), 0);
    for acting in [&CLICK, &TYPE, &PRESS, &ADVANCE, &SCROLL, &DRAG, &WHEEL] {
        assert!(acting.fields.contains(&SETTLED), "{}", acting.name);
    }
    assert!(crate::LOAD_WAIT < crate::wire::ANSWER_BOUND);
}

#[test]
fn a_verb_is_found_by_its_exact_name_only() {
    for name in VERB_NAMES {
        assert_eq!(verb(name).map(|verb| verb.name), Some(name));
    }
    let near = [
        "", "Click", "SNAPSHOT", " click", "click ", "click\n", "clic", "clicks",
    ];
    for name in near {
        assert_eq!(verb(name), None, "{name:?}");
    }
}

#[test]
fn each_verb_has_its_stated_shapes_and_the_key_list_its_twelve_names() {
    const ACTING: [&str; 5] = ["settled", "busy", "added", "removed", "changed"];
    type Args = &'static [(&'static str, ArgKind, bool)];
    let rows: [(&str, Args, Vec<&str>); 18] = [
        (
            "snapshot",
            &[("part", ArgKind::Part, false)],
            vec!["text", "part", "parts"],
        ),
        (
            "click",
            &[("id", ArgKind::Id, true)],
            [&ACTING[..], &["caused", "caused_past"]].concat(),
        ),
        (
            "type",
            &[("id", ArgKind::Id, true), ("text", ArgKind::Text, true)],
            [&ACTING[..], &["caused", "caused_past"]].concat(),
        ),
        (
            "press",
            &[
                ("key", ArgKind::Key, true),
                ("shift", ArgKind::Flag, false),
                ("ctrl", ArgKind::Flag, false),
                ("alt", ArgKind::Flag, false),
            ],
            [&ACTING[..], &["caused", "caused_past"]].concat(),
        ),
        (
            "advance",
            &[("ms", ArgKind::Milliseconds, true)],
            [&ACTING[..], &["advanced_ms", "caused", "caused_past"]].concat(),
        ),
        (
            "scroll",
            &[("id", ArgKind::Id, true)],
            [&ACTING[..], &["in_view", "caused", "caused_past"]].concat(),
        ),
        (
            "screenshot",
            &[("id", ArgKind::Id, false)],
            vec!["width", "height", "png"],
        ),
        ("lint", &[], vec!["findings"]),
        (
            "graph",
            &[("part", ArgKind::Part, false)],
            vec!["nodes", "states", "part", "parts"],
        ),
        ("actions", &[], vec!["nodes"]),
        (
            "layout",
            &[("id", ArgKind::Id, true)],
            vec![
                "id", "bounds", "laid_out", "placed", "shifts", "width", "height",
            ],
        ),
        (
            "canvas",
            &[
                ("id", ArgKind::Id, true),
                ("full", ArgKind::Flag, false),
                ("part", ArgKind::Part, false),
            ],
            vec![
                "canvas", "width", "height", "kinds", "depth", "digest", "wgpu", "text", "fonts",
                "images", "part", "parts",
            ],
        ),
        (
            "drag",
            &[
                ("id", ArgKind::Id, true),
                ("to", ArgKind::Id, false),
                ("dx", ArgKind::Pixels, false),
                ("dy", ArgKind::Pixels, false),
                ("steps", ArgKind::Steps, false),
            ],
            [&ACTING[..], &["caused", "caused_past"]].concat(),
        ),
        (
            "wheel",
            &[
                ("x", ArgKind::Pixels, true),
                ("y", ArgKind::Pixels, true),
                ("dx", ArgKind::Pixels, false),
                ("dy", ArgKind::Pixels, false),
                ("shift", ArgKind::Flag, false),
                ("ctrl", ArgKind::Flag, false),
                ("alt", ArgKind::Flag, false),
            ],
            [&ACTING[..], &["caused", "caused_past"]].concat(),
        ),
        (
            "start",
            &[("app", ArgKind::Name, true)],
            vec!["label", "idle_expiry_s"],
        ),
        ("status", &[], vec!["label", "served", "idle_expiry_s"]),
        ("stop", &[], vec!["stopped"]),
        (
            "help",
            &[],
            vec![
                "verbs",
                "node_keys",
                "key_names",
                "busy_classes",
                "causes",
                "exit_statuses",
                "session_errors",
            ],
        ),
    ];
    assert_eq!(VERBS.len(), rows.len());
    for (verb, (name, args, fields)) in VERBS.iter().zip(rows) {
        assert_eq!(verb.name, name);
        let stated: Vec<_> = verb
            .args
            .iter()
            .map(|arg| (arg.name, arg.kind, arg.required))
            .collect();
        assert_eq!(stated, args, "{name}");
        let stated: Vec<&str> = verb.fields.iter().map(|field| field.name).collect();
        assert_eq!(stated, fields, "{name}");
        for field in verb.fields {
            // A canvas answer is the summary or the dump: `canvas` alone stands in both.
            let sometimes = if name == "canvas" {
                field.name != "canvas"
            } else {
                ["busy", "part", "parts", "caused", "caused_past"].contains(&field.name)
            };
            assert_eq!(field.always, !sometimes, "{name} {}", field.name);
        }
    }

    let field_kinds = [
        ("text", FieldKind::Text),
        ("part", FieldKind::Count),
        ("parts", FieldKind::Count),
        ("settled", FieldKind::Flag),
        ("busy", FieldKind::Busy),
        ("added", FieldKind::Nodes),
        ("removed", FieldKind::Ids),
        ("changed", FieldKind::Nodes),
        ("advanced_ms", FieldKind::Milliseconds),
        ("in_view", FieldKind::Flag),
        ("caused", FieldKind::Entries),
        ("caused_past", FieldKind::Entries),
        ("label", FieldKind::Text),
        ("served", FieldKind::Count),
        ("idle_expiry_s", FieldKind::Count),
        ("stopped", FieldKind::Flag),
        ("width", FieldKind::Count),
        ("height", FieldKind::Count),
        ("png", FieldKind::Png),
        ("findings", FieldKind::Entries),
        ("graph.nodes", FieldKind::GraphNodes),
        ("actions.nodes", FieldKind::ActionNodes),
        ("states", FieldKind::GraphStates),
        ("layout.id", FieldKind::Text),
        ("bounds", FieldKind::Rect),
        ("laid_out", FieldKind::Rect),
        ("placed", FieldKind::Placement),
        ("shifts", FieldKind::Shifts),
        ("layout.width", FieldKind::Size),
        ("layout.height", FieldKind::Size),
        ("canvas", FieldKind::Flag),
        ("canvas.width", FieldKind::Length),
        ("canvas.height", FieldKind::Length),
        ("kinds", FieldKind::CommandCounts),
        ("depth", FieldKind::Count),
        ("digest", FieldKind::Digest),
        ("wgpu", FieldKind::WgpuViewport),
        ("canvas.text", FieldKind::Commands),
        ("fonts", FieldKind::Digests),
        ("images", FieldKind::Digests),
        ("verbs", FieldKind::Entries),
        ("node_keys", FieldKind::Entries),
        ("key_names", FieldKind::Words),
        ("busy_classes", FieldKind::Words),
        ("causes", FieldKind::Entries),
        ("exit_statuses", FieldKind::Entries),
        ("session_errors", FieldKind::Entries),
    ];
    assert_eq!(field_kinds.len(), 47);
    for verb in VERBS {
        for field in verb.fields {
            // A name two verbs give fields of different kinds is stated per verb.
            let qualified = format!("{}.{}", verb.name, field.name);
            let stated = field_kinds
                .iter()
                .find(|(name, _)| *name == qualified)
                .or_else(|| field_kinds.iter().find(|(name, _)| *name == field.name));
            assert_eq!(stated.map(|(_, kind)| *kind), Some(field.kind));
        }
    }

    assert_eq!(
        KEY_NAMES,
        [
            "tab",
            "enter",
            "escape",
            "backspace",
            "delete",
            "space",
            "arrow-up",
            "arrow-down",
            "arrow-left",
            "arrow-right",
            "home",
            "end",
        ]
    );
    assert_eq!(BUSY_CLASSES, ["render", "layout", "loads"]);
    let classes = [Busy::Render, Busy::Layout, Busy::Loads];
    assert_eq!(
        classes.map(|busy| format!("{busy:?}").to_lowercase()),
        BUSY_CLASSES
    );

    assert_eq!(MAX_ID_BYTES, 1024);
    assert_eq!(MAX_TEXT_BYTES, 4096);
    assert_eq!(MAX_MILLISECONDS, 60_000);
    assert_eq!(MAX_PART, 1000);
    assert_eq!(MAX_OFFSET, 10_000);
    assert_eq!(MAX_DRAG_STEPS, 100);
    assert_eq!(DEFAULT_DRAG_STEPS, 10);
    let arg_kinds = [
        (ArgKind::Id, "id", "1 to 1024 bytes of text"),
        (ArgKind::Text, "text", "0 to 4096 bytes of text"),
        (
            ArgKind::Key,
            "key",
            "one name of the key list or a single non-control character",
        ),
        (ArgKind::Flag, "flag", "true or false"),
        (
            ArgKind::Milliseconds,
            "milliseconds",
            "a whole number from 1 to 60000",
        ),
        (ArgKind::Name, "name", "1 to 32 bytes of a-z, 0-9 and -"),
        (ArgKind::Part, "part", "a whole number from 1 to 1000"),
        (
            ArgKind::Pixels,
            "pixels",
            "a whole number from -10000 to 10000",
        ),
        (ArgKind::Steps, "steps", "a whole number from 1 to 100"),
    ];
    assert_eq!(arg_kinds.len(), 9);
    for (kind, name, bound) in arg_kinds {
        assert_eq!(kind.name(), name);
        assert_eq!(kind.bound(), bound, "{name}");
    }
    let field_kind_names = [
        (FieldKind::Text, "text"),
        (FieldKind::Flag, "flag"),
        (FieldKind::Milliseconds, "milliseconds"),
        (FieldKind::Count, "count"),
        (FieldKind::Busy, "busy"),
        (FieldKind::Ids, "ids"),
        (FieldKind::Nodes, "nodes"),
        (FieldKind::Words, "words"),
        (FieldKind::Entries, "entries"),
        (FieldKind::Png, "png"),
        (FieldKind::GraphNodes, "graph-nodes"),
        (FieldKind::GraphStates, "graph-states"),
        (FieldKind::ActionNodes, "action-nodes"),
        (FieldKind::Rect, "rect"),
        (FieldKind::Placement, "placement"),
        (FieldKind::Shifts, "shifts"),
        (FieldKind::Size, "size"),
        (FieldKind::Length, "length"),
        (FieldKind::CommandCounts, "command-counts"),
        (FieldKind::Digest, "digest"),
        (FieldKind::Commands, "commands"),
        (FieldKind::Digests, "digests"),
        (FieldKind::WgpuViewport, "wgpu-viewport"),
    ];
    assert_eq!(field_kind_names.len(), 23);
    for (kind, name) in field_kind_names {
        assert_eq!(kind.name(), name);
    }
}

#[test]
fn the_fifteen_node_keys_are_named_in_order_each_with_its_help() {
    let names = [
        "id",
        "parent",
        "role",
        "name",
        "enabled",
        "checked",
        "value",
        "selected",
        "pressed",
        "invalid",
        "focused",
        "clickable",
        "highlighted",
        "bounds",
        "differs",
    ];
    assert_eq!(NODE_FIELDS.len(), 15);
    assert_eq!(NODE_FIELDS.map(|key| key.name), names);
    for (row, key) in NODE_FIELDS.iter().enumerate() {
        assert!(!key.help.is_empty(), "row {row}");
        assert!(!key.help.contains('/'), "row {row}");
    }
    let help = |name: &str| {
        NODE_FIELDS
            .iter()
            .find(|key| key.name == name)
            .map_or("", |key| key.help)
    };
    // The boolean model's two limits, each in its key's help; no role set and no kind.
    assert!(help("pressed").contains("a mixed toggle reads false"));
    assert!(help("invalid").contains("a grammar or spelling error reads true"));
    assert!(!help("pressed").contains("aria-checked"));
    for name in ["role", "name"] {
        assert!(
            help(name).contains("as the accessibility tree reads it"),
            "{name}"
        );
    }
    assert!(help("enabled").contains("the reading follows the attribute's presence"));
}

#[test]
fn the_graph_states_its_parts_and_a_later_parts_empty_states_and_press_its_action_key() {
    let field_help = |verb: &VerbSpec, name: &str| {
        verb.fields
            .iter()
            .find(|field| field.name == name)
            .map(|field| field.help)
    };
    assert!(GRAPH.help.contains(
        "part 1 carries the whole `states` list, and a later part's empty `states` means read \
         part 1, not no states"
    ));
    assert!(
        GRAPH
            .help
            .contains("is read in parts, each a run of whole nodes of at most 10,000 bytes")
    );
    assert_eq!(
        field_help(&GRAPH, "states").map(|help| help.ends_with(
            "read in parts, part 1 holds every state and a later part's empty list means read \
             part 1, not no states"
        )),
        Some(true)
    );
    assert_eq!(
        field_help(&GRAPH, "parts"),
        Some("how many parts the graph reads as, present with `part`")
    );
    let ctrl = PRESS
        .args
        .iter()
        .find(|arg| arg.name == "ctrl")
        .map(|arg| arg.help);
    assert_eq!(
        ctrl,
        Some(
            "whether the host's action key is held while the key is pressed: ⌘ (Meta) on \
             macOS, Ctrl elsewhere; false when absent"
        )
    );
}

#[test]
fn the_four_exit_statuses_are_stated_in_status_order() {
    let rows = [
        (0, "accepted"),
        (1, "refused"),
        (2, "usage"),
        (3, "session-error"),
    ];
    assert_eq!(EXIT_STATUSES.len(), 4);
    assert_eq!(rows.len(), EXIT_STATUSES.len());
    for (row, (ending, (status, name))) in EXIT_STATUSES.iter().zip(rows).enumerate() {
        assert!(ending.status == status, "row {row}");
        assert!(ending.name == name, "row {row}");
        assert!(!ending.meaning.is_empty(), "row {row}");
    }
}
