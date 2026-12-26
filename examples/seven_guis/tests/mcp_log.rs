//! The `escher-session` binary in its `mcp` role, its telemetry sink installed, writes nothing a
//! tool call handled to stderr at `RUST_LOG=trace`: no stable element id, no accessible name, no
//! typed text and no image byte — while a CRUD flow runs through it by tool calls, a `type`, two
//! `screenshot`s, the whole screen and one element, a `lint`, a `snapshot` of part 1, a `graph`
//! and an `actions` among them, a `layout`, a `canvas` (summary and full), and `drag` (offset,
//! `to`, and refused), nor any component or
//! registered state name the graph answered nor any id the actions read listed nor any key of the
//! layout answer nor any key or digest of the canvas answer — and
//! each tool call leaves exactly one `tool_call` line there, holding only its `tool` and its
//! `ending` beside the sink's own fields, and each call run on the held instance one `command`
//! line. Stdout holds protocol lines only. The check reads the binary as its own build makes
//! it; the workspace build compiles the engine's tracing call sites in, and the same check is
//! run on that build too. The flow runs once more on a role keeping each session as a check
//! (`mcp --record`): its stderr then holds neither the recording directory's name nor any
//! digest the check keeps, and its span lines are as many as without. The role serving the flight
//! booker writes none of the flight type's option ids, names or values while a `click` opens its
//! list, another chooses a row by id, and a third opens it for an `escape` to close. A failure
//! message names a kind and a count, never a captured line.

#![cfg(not(target_arch = "wasm32"))]

mod common;

use std::process::Command;

use common::{
    Needles, Speaker, actions_needles, canvas_needles, found, graph_needles, occurrences,
    stamped_lines, stand_needles, string_at,
};

const BINARY: &str = env!("CARGO_BIN_EXE_escher-session");

/// The text the `type` types: synthetic, and no part of any id or name.
const SENTINEL: &str = "Typed-Sentinel-Mq83vn";

/// An id no element of the stand carries.
const NOBODY: &str = "mcp-log-names-no-element";

/// The field names a `tool_call` line may carry after the service identity: the span's name,
/// its two own fields, and the three the sink adds when a span closes.
const TOOL_CALL_FIELDS: [&str; 6] = [
    "span",
    "tool",
    "ending",
    "message",
    "time.busy",
    "time.idle",
];

/// The words a `tool_call` line's `ending` may hold.
const ENDINGS: [&str; 3] = ["accepted", "refused", "error"];

/// Keys only a layout answer writes, each quoted as the answer writes it.
const LAYOUT_KEYS: [&str; 3] = ["laid_out", "placed", "shifts"];

fn tool_call(id: u32, name: &str, arguments: &str) -> String {
    format!(
        r#"{{"jsonrpc":"2.0","id":{id},"method":"tools/call","params":{{"name":"{name}","arguments":{arguments}}}}}"#
    )
}

#[test]
fn the_mcp_role_logs_no_id_no_name_and_no_typed_text_at_trace() {
    mcp_flow(None);
}

// Recording is unix-only: off unix `mcp --record` is refused before it serves.
#[cfg(unix)]
#[test]
fn a_recording_mcp_role_logs_nothing_of_its_checks_at_trace() {
    let kept = common::state_dir("ml-rec-kept");
    let _ = std::fs::remove_dir_all(&kept);
    mcp_flow(Some(&kept));
    let _ = std::fs::remove_dir_all(&kept);
}

#[test]
fn a_select_list_opened_and_chosen_through_the_role_logs_no_option_at_trace() {
    let needles = common::option_needles();

    let mut command = Command::new(BINARY);
    command.arg("mcp").env("RUST_LOG", "trace");
    let mut speaker = Speaker::spawn(command);
    speaker.send(
        br#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#,
    );
    let _ = speaker.reply();
    let calls = [
        ("start", r#"{"app":"flight-booker"}"#),
        ("click", r#"{"id":"flight-type"}"#),
        ("click", r#"{"id":"flight-type-return"}"#),
        ("snapshot", "{}"),
        ("click", r#"{"id":"flight-type"}"#),
        ("press", r#"{"key":"escape"}"#),
        ("stop", "{}"),
    ];
    assert_eq!(calls.len(), 7);
    let mut replies = Vec::new();
    for (index, (name, arguments)) in calls.iter().enumerate() {
        speaker.send(tool_call(index as u32 + 2, name, arguments).as_bytes());
        let reply = speaker.reply();
        assert!(
            reply.ends_with(r#""isError":false}}"#),
            "call {index}: accepted"
        );
        replies.push(reply);
    }
    assert!(
        replies[1].contains("flight-type-return") && replies[3].contains("return flight"),
        "the replies hold the options the absences read below are of"
    );
    let spoke = speaker.close();
    assert_eq!(spoke.status, Some(0), "closing stdin ends the process");
    let stderr = String::from_utf8_lossy(&spoke.stderr);
    let lines = stamped_lines(&stderr);
    let needles_found = found(&stderr, &needles);
    assert!(
        needles_found == 0,
        "{needles_found} of {} option needles found in {lines} stderr lines",
        needles.len()
    );
}

/// The role's CRUD flow at `RUST_LOG=trace`, keeping its session as a check in `record` when
/// one is named.
fn mcp_flow(record: Option<&std::path::Path>) {
    // The needles are read from the screen the role serves, as the host's own log check reads
    // them.
    let Needles { ids, names } = stand_needles(SENTINEL);
    let graph = graph_needles();
    let listed = actions_needles();
    let canvased = canvas_needles();
    assert!(
        ids.iter().any(|id| id == "crud-name"),
        "the screen's author keys are among the id needles"
    );

    let mut command = Command::new(BINARY);
    command.arg("mcp").env("RUST_LOG", "trace");
    if let Some(kept) = record {
        command.arg("--record").arg(kept);
    }
    let mut speaker = Speaker::spawn(command);

    speaker.send(
        br#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#,
    );
    let mut replies = vec![speaker.reply()];
    // The flow: each tool call with whether it runs on the held instance and whether its
    // result is marked as an error.
    let calls = [
        ("start", r#"{"app":"crud"}"#.to_string(), false, false),
        ("snapshot", "{}".to_string(), true, false),
        (
            "type",
            format!(r#"{{"id":"crud-name","text":"{SENTINEL}"}}"#),
            true,
            false,
        ),
        ("click", r#"{"id":"crud-create"}"#.to_string(), true, false),
        ("click", format!(r#"{{"id":"{NOBODY}"}}"#), true, true),
        ("screenshot", "{}".to_string(), true, false),
        (
            "screenshot",
            r#"{"id":"crud-list"}"#.to_string(),
            true,
            false,
        ),
        ("lint", "{}".to_string(), true, false),
        ("snapshot", r#"{"part":1}"#.to_string(), true, false),
        ("graph", "{}".to_string(), true, false),
        ("actions", "{}".to_string(), true, false),
        ("layout", r#"{"id":"crud-list"}"#.to_string(), true, false),
        ("canvas", r#"{"id":"crud-list"}"#.to_string(), true, false),
        (
            "canvas",
            r#"{"id":"crud-list","full":true}"#.to_string(),
            true,
            false,
        ),
        (
            "drag",
            r#"{"id":"crud-list","dx":10,"dy":10,"steps":3}"#.to_string(),
            true,
            false,
        ),
        (
            "drag",
            r#"{"id":"crud-list","to":"crud-create","steps":3}"#.to_string(),
            true,
            false,
        ),
        (
            "drag",
            format!(r#"{{"id":"crud-list","to":"{NOBODY}","steps":3}}"#),
            true,
            true,
        ),
        ("stop", "{}".to_string(), false, false),
    ];
    assert_eq!(calls.len(), 18);
    for (index, (name, arguments, _, is_error)) in calls.iter().enumerate() {
        let id = index as u32 + 2;
        speaker.send(tool_call(id, name, arguments).as_bytes());
        let reply = speaker.reply();
        let marked = if *is_error {
            r#""isError":true}}"#
        } else {
            r#""isError":false}}"#
        };
        assert!(reply.ends_with(marked), "call {id}: marked as expected");
        replies.push(reply);
    }
    // What the flow handled is in the replies, so the absences read below are of things the
    // role did handle.
    let snapshot = string_at(&replies[2], "text").expect("the snapshot's text block");
    let ids_answered = ids
        .iter()
        .filter(|id| snapshot.contains(&format!("id=\"{id}\"")))
        .count();
    assert!(
        ids_answered == ids.len(),
        "the snapshot holds {ids_answered} of {} id needles",
        ids.len()
    );
    assert!(
        replies[3].contains(SENTINEL),
        "the type's result holds the typed text as the control's value"
    );
    // The first 64 characters of each shot's image block: the image as it crosses.
    let images: Vec<String> = replies[6..8]
        .iter()
        .map(|reply| {
            let (_, data) = reply
                .split_once(r#"{"type":"image","data":""#)
                .expect("a shot's result holds its image block");
            data.chars().take(64).collect()
        })
        .collect();
    assert!(
        images.iter().all(|image| image.len() == 64),
        "each shot's result holds an image"
    );
    assert!(
        string_at(&replies[8], "text").is_some_and(|text| text.starts_with(r#"{"findings":["#)),
        "the lint's result holds its findings"
    );
    assert!(
        string_at(&replies[9], "text")
            .is_some_and(|text| text.starts_with(r#"{"text":""#)
                && text.ends_with(r#","part":1,"parts":1}"#)),
        "the part's result holds the screen as its one part"
    );
    assert!(
        string_at(&replies[10], "text").is_some_and(|text| {
            text.starts_with(r#"{"nodes":["#)
                && graph
                    .iter()
                    .all(|needle| text.contains(&format!("\"{needle}\"")))
        }),
        "the graph's result holds its component and state names"
    );
    assert!(
        string_at(&replies[11], "text").is_some_and(|text| {
            text.starts_with(r#"{"nodes":["#)
                && listed
                    .iter()
                    .all(|needle| text.contains(&format!("\"{needle}\"")))
        }),
        "the actions result holds its listed ids"
    );
    assert!(
        string_at(&replies[12], "text").is_some_and(|text| {
            text.starts_with(r#"{"id":"crud-list","bounds":{"#)
                && LAYOUT_KEYS
                    .iter()
                    .all(|key| text.contains(&format!("\"{key}\"")))
        }),
        "the layout result holds its element's reading"
    );
    let summary = string_at(&replies[13], "text").unwrap_or_default();
    let dump = string_at(&replies[14], "text").unwrap_or_default();
    assert!(
        canvased[..2]
            .iter()
            .chain(&canvased[3..])
            .all(|needle| summary.contains(needle.as_str()))
            && dump.contains(canvased[2].as_str()),
        "the canvas results hold their keys and the summary its digest"
    );
    assert!(
        string_at(&replies[15], "text").is_some_and(|text| text.starts_with(r#"{"settled":true,"#))
            && string_at(&replies[16], "text")
                .is_some_and(|text| text.starts_with(r#"{"settled":true,"#)),
        "the accepted drag results settled"
    );

    let spoke = speaker.close();
    assert_eq!(
        spoke.status,
        Some(0),
        "closing stdin ends the process with status 0"
    );
    assert!(
        spoke.stdout.is_empty(),
        "{} stdout lines past the replies",
        spoke.stdout.len()
    );
    let protocol = replies
        .iter()
        .filter(|reply| reply.starts_with(r#"{"jsonrpc":"2.0","id":"#))
        .count();
    assert!(
        protocol == calls.len() + 1,
        "{protocol} of {} stdout lines are protocol replies",
        replies.len()
    );

    let stderr = String::from_utf8_lossy(&spoke.stderr);
    let lines = stamped_lines(&stderr);

    let span_lines = |span: &str| -> Vec<&str> {
        stderr
            .lines()
            .filter(|line| {
                line.contains(" escher_driver ") && line.contains(&format!(" span=\"{span}\""))
            })
            .collect()
    };
    let tool_calls = span_lines("tool_call");
    assert_eq!(
        tool_calls.len(),
        calls.len(),
        "{} tool_call lines for {} tool calls sent",
        tool_calls.len(),
        calls.len()
    );
    for (index, line) in tool_calls.iter().enumerate() {
        // `{time} {LEVEL} {target} service.name=… service.version=…`, then the span's pairs.
        let pairs: Vec<(&str, &str)> = line
            .split(' ')
            .skip(5)
            .filter_map(|pair| pair.split_once('='))
            .collect();
        let outside = pairs
            .iter()
            .filter(|(name, _)| !TOOL_CALL_FIELDS.contains(name))
            .count();
        assert_eq!(
            outside, 0,
            "tool_call line {index}: {outside} fields outside the set"
        );
        let endings = pairs
            .iter()
            .filter(|(name, value)| *name == "ending" && ENDINGS.contains(&value.trim_matches('"')))
            .count();
        assert_eq!(
            endings, 1,
            "tool_call line {index}: one ending of the three words"
        );
    }
    let refused = tool_calls
        .iter()
        .filter(|line| line.contains(" ending=\"refused\" "))
        .count();
    assert_eq!(refused, 2, "{refused} tool_call lines read refused");

    let instance_calls = calls.iter().filter(|(_, _, instance, _)| *instance).count();
    let commands = span_lines("command").len();
    assert_eq!(
        commands, instance_calls,
        "{commands} command lines for {instance_calls} calls run on the held instance"
    );

    let (ids_found, names_found) = (found(&stderr, &ids), found(&stderr, &names));
    let graph_found = found(&stderr, &graph);
    let listed_found = found(&stderr, &listed);
    let canvas_found = found(&stderr, &canvased);
    let layout_keys: usize = LAYOUT_KEYS
        .iter()
        .map(|key| stderr.matches(&format!("\"{key}\"")).count())
        .sum();
    assert!(
        layout_keys == 0,
        "{layout_keys} occurrences of a layout answer's key found in {lines} stderr lines"
    );
    let sentinels = stderr.matches(SENTINEL).count();
    let nobodies = stderr.matches(NOBODY).count();
    let image_bytes = occurrences(&stderr, &images);
    assert!(
        ids_found == 0
            && names_found == 0
            && graph_found == 0
            && listed_found == 0
            && canvas_found == 0
            && sentinels == 0
            && nobodies == 0
            && image_bytes == 0,
        "{ids_found} of {} id needles, {names_found} of {} name needles, {graph_found} of {} \
         graph needles, {listed_found} of {} actions needles, {canvas_found} of {} canvas \
         needles, {sentinels} occurrences of the typed text, {nobodies} of the refused id and \
         {image_bytes} of an image found in {lines} stderr lines",
        ids.len(),
        names.len(),
        graph.len(),
        listed.len(),
        canvased.len()
    );

    #[cfg(unix)]
    if let Some(kept) = record {
        let recorded = common::recorded_needles(kept);
        let recorded_found = found(&stderr, &recorded);
        assert!(
            recorded_found == 0,
            "{recorded_found} of {} recording needles found in {lines} stderr lines",
            recorded.len()
        );
    }
}

#[test]
fn canvas_apps_driven_through_mcp_log_no_virtual_node_id_or_name_at_trace() {
    let mut command = Command::new(BINARY);
    command.arg("mcp").env("RUST_LOG", "trace");
    let mut speaker = Speaker::spawn(command);
    speaker.send(
        br#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#,
    );
    let _ = speaker.reply();

    let calls = [
        ("start", r#"{"app":"circle-drawer"}"#),
        ("click", r#"{"id":"circle-canvas"}"#),
        ("advance", r#"{"ms":1000}"#),
        ("snapshot", "{}"),
        ("click", r#"{"id":"circle-canvas///c1"}"#),
        ("snapshot", "{}"),
        ("canvas", r#"{"id":"circle-canvas"}"#),
        ("canvas", r#"{"id":"circle-canvas","full":true}"#),
        ("stop", "{}"),
        ("start", r#"{"app":"node-graph"}"#),
        ("snapshot", "{}"),
        (
            "drag",
            r#"{"id":"ng-canvas///port-src-out","to":"ng-canvas///port-merge-in-b"}"#,
        ),
        ("click", r#"{"id":"ng-zoom-in"}"#),
        ("snapshot", "{}"),
        ("canvas", r#"{"id":"ng-canvas"}"#),
        ("canvas", r#"{"id":"ng-canvas","full":true}"#),
        ("stop", "{}"),
    ];
    let mut replies = Vec::new();
    for (index, (name, arguments)) in calls.iter().enumerate() {
        speaker.send(tool_call(index as u32 + 2, name, arguments).as_bytes());
        let reply = speaker.reply();
        assert!(
            reply.ends_with(r#""isError":false}}"#),
            "call {index}: accepted"
        );
        replies.push(reply);
    }

    let cd_needles = ["circle-canvas///c1", "Circle 1, 40 px"];
    let ng_needles = [
        "ng-canvas///node-src",
        "ng-canvas///port-src-out",
        "ng-canvas///port-merge-in-b",
        "Source node",
        "Source output port",
        "Merge input B port",
    ];
    let cd_snap = string_at(&replies[5], "text").expect("circle-drawer snapshot text");
    let ng_snap0 = string_at(&replies[10], "text").expect("node-graph initial snapshot text");
    let ng_snap1 = string_at(&replies[13], "text").expect("node-graph updated snapshot text");
    assert!(
        cd_needles.iter().all(|n| cd_snap.contains(n))
            && ng_needles.iter().all(|n| ng_snap0.contains(n))
            && ng_snap1.contains("wires=4"),
        "the replies hold the virtual-node needles the absences read below are of"
    );
    assert!(
        string_at(&replies[6], "text").is_some_and(|t| t.starts_with(r#"{"canvas":true,"#))
            && string_at(&replies[7], "text").is_some_and(|t| t.starts_with(r#"{"canvas":true,"#))
            && string_at(&replies[14], "text").is_some_and(|t| t.starts_with(r#"{"canvas":true,"#))
            && string_at(&replies[15], "text").is_some_and(|t| t.starts_with(r#"{"canvas":true,"#)),
        "the canvas replies hold canvas:true"
    );

    let spoke = speaker.close();
    assert_eq!(spoke.status, Some(0), "closing stdin ends the process");
    assert!(spoke.stdout.is_empty(), "no stdout lines past the replies");
    let stderr = String::from_utf8_lossy(&spoke.stderr);
    let lines = stamped_lines(&stderr);
    let needles: Vec<String> = cd_needles
        .iter()
        .chain(&ng_needles)
        .map(|s| (*s).to_string())
        .collect();
    let leaked = found(&stderr, &needles);
    assert!(
        leaked == 0,
        "{leaked} of {} virtual-node needles found in {lines} stderr lines",
        needles.len()
    );
}

#[test]
fn wgpu_scene_driven_through_mcp_logs_no_virtual_node_or_wgpu_chatter_at_trace() {
    let adapters = blitz_test_harness::enumerate_headless_adapters(
        blitz_test_harness::BackendMask::PRIMARY,
        blitz_test_harness::DEFAULT_DEVICE_TIMEOUT,
    )
    .expect("adapter enumeration succeeds");
    let has_adapter = !adapters.is_empty();

    let mut command = Command::new(BINARY);
    command.arg("mcp").env("RUST_LOG", "trace");
    let mut speaker = Speaker::spawn(command);
    speaker.send(
        br#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#,
    );
    let _ = speaker.reply();

    let calls = [
        ("start", r#"{"app":"wgpu-scene"}"#, false),
        ("snapshot", "{}", false),
        ("click", r#"{"id":"ws-viewport///item-prism"}"#, false),
        (
            "drag",
            r#"{"id":"ws-viewport///item-beacon","dx":24,"dy":36}"#,
            false,
        ),
        ("click", r#"{"id":"ws-zoom-in"}"#, false),
        ("click", r#"{"id":"ws-toggle-mode"}"#, false),
        ("snapshot", "{}", false),
        ("canvas", r#"{"id":"ws-viewport"}"#, !has_adapter),
        ("screenshot", "{}", !has_adapter),
        ("stop", "{}", false),
    ];
    let mut replies = Vec::new();
    for (index, (name, arguments, expect_error)) in calls.iter().enumerate() {
        speaker.send(tool_call(index as u32 + 2, name, arguments).as_bytes());
        let reply = speaker.reply();
        let expected_tail = if *expect_error {
            r#""isError":true}}"#
        } else {
            r#""isError":false}}"#
        };
        assert!(
            reply.ends_with(expected_tail),
            "wgpu-scene mcp call {index} error marker matches adapter availability"
        );
        replies.push(reply);
    }

    let snap0 = string_at(&replies[1], "text").expect("wgpu-scene initial snapshot");
    let snap1 = string_at(&replies[6], "text").expect("wgpu-scene updated snapshot");
    assert!(
        snap0.contains("ws-viewport///item-beacon")
            && snap0.contains("Beacon shape")
            && snap1.contains("mode=dusk"),
        "wgpu-scene mcp replies hold virtual nodes and updated state"
    );

    let spoke = speaker.close();
    assert_eq!(spoke.status, Some(0), "closing stdin ends the process");
    assert!(spoke.stdout.is_empty(), "no stdout lines past the replies");
    let stderr = String::from_utf8_lossy(&spoke.stderr);
    let lines = stamped_lines(&stderr);
    let needles: Vec<String> = [
        "ws-viewport///item-beacon",
        "ws-viewport///item-prism",
        "ws-viewport///item-gate",
        "Beacon shape",
        "Prism shape",
        "Gate shape",
        "wgpu_core",
        "wgpu_hal",
        "naga",
        "NVIDIA",
        "AMD",
        "Intel",
        "llvmpipe",
        "Mesa",
        "WARP",
        "iVBORw0KGgo",
        "/home/",
        "/usr/",
    ]
    .iter()
    .map(|s| (*s).to_string())
    .collect();
    let leaked = found(&stderr, &needles);
    assert!(
        leaked == 0,
        "wgpu-scene mcp: {leaked} of {} needles leaked in {lines} stderr lines",
        needles.len()
    );
}
