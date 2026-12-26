//! The `escher-session` binary in its `mcp` role, run as a child the way an MCP client runs it:
//! it answers `initialize` in the revision asked for and `2025-11-25` to one it does not speak,
//! lists exactly the seventeen verbs of the driver's table as tools, `screenshot`, `lint`,
//! `graph`, `actions`, `layout`, `canvas` and `drag` before `start` and `help` last, answers a `screenshot` tool call with an
//! image block, then a text block, a `lint` tool call on a fresh Counter with the line of its
//! empty findings, a `graph` tool call with the line of its UI graph, an `actions` tool call with
//! the line of its actionable nodes, a `layout` tool call with the same bytes the command line's
//! `layout` writes for the same id on a fresh Counter, a `canvas` tool call with the same bytes
//! the command line's `canvas` writes for the Counter's button,
//! answers `help` — first after
//! `initialize`, before any `start` — with the tool's description of itself, the same bytes the
//! command line's `help` writes, and completes the Counter flow by tool calls alone — `start`, a
//! snapshot, three clicks, a snapshot reading 3, `status`, `stop`. A refused call, a malformed
//! call, an unknown method, a line that is not JSON, a line over the bound and an unknown tool
//! are each answered and run nothing, and no reply holds what they named. Stdout holds one
//! protocol line per request answered, with no ESC byte; closing stdin ends the process with
//! status 0. A fresh Counter's snapshot reads the same through `mcp` as through the command
//! line. A failure message names a kind, a call and a count — never a captured line.

#![cfg(not(target_arch = "wasm32"))]

mod common;

use std::process::Command;

use common::{Speaker, cause, number, string_at};
use escher_driver::{VERBS, describe};

const BINARY: &str = env!("CARGO_BIN_EXE_escher-session");

/// An id no element of the stand carries.
const NOBODY: &str = "mcp-server-names-no-element";

/// A tool name the table lacks.
const UNKNOWN_TOOL: &str = "capture-mq4";

/// The byte an over-bound line is made of: no reply may hold a run of it.
const FILLER: &str = "Q";

/// The longest request line the server reads, in bytes.
const MAX_MCP_REQUEST_BYTES: usize = 65_536;

/// The Counter's display reading 3, as its snapshot line writes it.
const READS_THREE: &str = " \"3\" id=\"counter-value\" ";

fn mcp() -> Speaker {
    let mut command = Command::new(BINARY);
    command.arg("mcp").env_remove("RUST_LOG");
    Speaker::spawn(command)
}

fn tool_call(id: u32, name: &str, arguments: &str) -> String {
    format!(
        r#"{{"jsonrpc":"2.0","id":{id},"method":"tools/call","params":{{"name":"{name}","arguments":{arguments}}}}}"#
    )
}

/// One tool call's reply read off: whether it is marked as an error, and its text block.
#[track_caller]
fn result(reply: &str, id: u32) -> (bool, String) {
    assert!(
        reply.starts_with(&format!(
            r#"{{"jsonrpc":"2.0","id":{id},"result":{{"content":[{{"type":"text","text":""#
        )),
        "call {id}: the reply is a tool result for its request"
    );
    let is_error = if reply.ends_with(r#""isError":false}}"#) {
        false
    } else {
        assert!(
            reply.ends_with(r#""isError":true}}"#),
            "call {id}: the result says whether it is an error"
        );
        true
    };
    let text = string_at(reply, "text").expect("a tool result holds a text block");
    (is_error, text)
}

/// Sends a tool call and returns its result.
#[track_caller]
fn call(speaker: &mut Speaker, id: u32, name: &str, arguments: &str) -> (bool, String) {
    speaker.send(tool_call(id, name, arguments).as_bytes());
    result(&speaker.reply(), id)
}

/// Sends a tool call that must run and returns its text block.
#[track_caller]
fn accepted(speaker: &mut Speaker, id: u32, name: &str, arguments: &str) -> String {
    let (is_error, text) = call(speaker, id, name, arguments);
    assert!(!is_error, "call {id}: it ran");
    text
}

/// The string values a listing holds under `name`, in order: the tools' names.
fn names(listing: &str) -> Vec<String> {
    listing
        .split("\"name\":\"")
        .skip(1)
        .filter_map(|rest| rest.split_once('"').map(|(name, _)| name.to_string()))
        .collect()
}

#[test]
fn the_mcp_role_completes_the_counter_flow_by_tool_calls_alone() {
    let mut speaker = mcp();
    let mut answered = 0;

    speaker.send(
        br#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"check","version":"1"}}}"#,
    );
    let initialized = speaker.reply();
    answered += 1;
    assert!(
        initialized
            .starts_with(r#"{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2025-06-18","#),
        "initialize answers the revision asked for"
    );
    // A notification is not answered: the next reply is the next request's.
    speaker.send(br#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#);

    speaker.send(br#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#);
    let listing = speaker.reply();
    answered += 1;
    assert!(
        listing.starts_with(r#"{"jsonrpc":"2.0","id":2,"result":{"tools":["#),
        "tools/list answers the tools"
    );
    let verbs: Vec<&str> = VERBS.iter().map(|verb| verb.name).collect();
    assert_eq!(verbs.len(), 18);
    assert!(
        names(&listing) == verbs,
        "the tools are the table's eighteen verbs in its order"
    );
    let at = |name: &str| verbs.iter().position(|verb| *verb == name);
    assert!(
        at("screenshot") < at("lint")
            && at("lint") < at("graph")
            && at("graph").map(|at| at + 1) == at("actions")
            && at("actions").map(|at| at + 1) == at("layout")
            && at("layout").map(|at| at + 1) == at("canvas")
            && at("canvas").map(|at| at + 1) == at("drag")
            && at("drag").map(|at| at + 1) == at("wheel")
            && at("wheel") < at("start")
            && at("help") == Some(verbs.len() - 1),
        "screenshot, lint, graph, actions, layout, canvas, drag and wheel stand before start, and help last"
    );
    let described = listing
        .split_once(r#"{"name":"screenshot","description":""#)
        .and_then(|(_, rest)| rest.split_once("\",\"inputSchema\""))
        .map(|(description, _)| description)
        .expect("the screenshot tool is described");
    assert!(
        described.contains(". Returns: ")
            && ["width (count): ", "height (count): ", "png (png): "]
                .iter()
                .all(|field| described.contains(field)),
        "the screenshot tool's description names its three result fields"
    );
    assert!(
        listing.contains(r#""node-graph","wgpu-scene"]"#),
        "the start tool schema lists wgpu-scene after node-graph"
    );

    let started = accepted(&mut speaker, 3, "start", r#"{"app":"counter"}"#);
    assert!(
        string_at(&started, "label").as_deref() == Some("counter"),
        "start answers the app's name"
    );
    let first = accepted(&mut speaker, 4, "snapshot", "{}");
    assert!(
        first.contains(" \"0\" id=\"counter-value\" "),
        "the counter reads 0 at boot"
    );
    for id in 5..8 {
        let clicked = accepted(&mut speaker, id, "click", r#"{"id":"counter-increment"}"#);
        assert!(
            clicked.starts_with(r#"{"settled":true,"#),
            "call {id}: the click's result is its line of JSON"
        );
    }
    let three = accepted(&mut speaker, 8, "snapshot", "{}");
    assert!(three.contains(READS_THREE), "the counter reads 3");
    let status = accepted(&mut speaker, 9, "status", "{}");
    assert_eq!(
        number(&status, "served"),
        Some(5),
        "status counts the calls answered since start"
    );
    answered += 7;

    // A refused call and a malformed call run nothing.
    let (is_error, refused) = call(
        &mut speaker,
        10,
        "click",
        &format!(r#"{{"id":"{NOBODY}"}}"#),
    );
    assert!(
        is_error && cause(&refused) == Some("not-found"),
        "call 10: refused not-found"
    );
    assert!(
        accepted(&mut speaker, 11, "snapshot", "{}") == three,
        "call 11: nothing ran"
    );
    let (is_error, malformed) = call(&mut speaker, 12, "type", r#"{"id":"counter-increment"}"#);
    assert!(
        is_error && cause(&malformed) == Some("malformed"),
        "call 12: refused malformed"
    );
    assert!(
        accepted(&mut speaker, 13, "snapshot", "{}") == three,
        "call 13: nothing ran"
    );
    answered += 4;

    // Lines outside the protocol are answered with a fixed error and run nothing.
    let mut errors = Vec::new();
    speaker.send(br#"{"jsonrpc":"2.0","id":14,"method":"server/discover"}"#);
    errors.push((speaker.reply(), "14", -32601));
    speaker.send(b"this line is not JSON");
    errors.push((speaker.reply(), "null", -32700));
    let over = FILLER.repeat(MAX_MCP_REQUEST_BYTES + 1);
    speaker.send(over.as_bytes());
    errors.push((speaker.reply(), "null", -32700));
    speaker.send(tool_call(15, UNKNOWN_TOOL, "{}").as_bytes());
    errors.push((speaker.reply(), "15", -32602));
    for (row, (reply, id, code)) in errors.iter().enumerate() {
        assert!(
            reply.starts_with(&format!(
                r#"{{"jsonrpc":"2.0","id":{id},"error":{{"code":{code},"message":""#
            )),
            "row {row}: the fixed error for its line"
        );
    }
    answered += errors.len();
    assert!(
        accepted(&mut speaker, 16, "snapshot", "{}") == three,
        "call 16: nothing ran"
    );
    let stopped = accepted(&mut speaker, 17, "stop", "{}");
    assert_eq!(stopped, r#"{"stopped":true}"#, "stop answers stopped");
    answered += 2;

    let spoke = speaker.close();
    assert_eq!(
        spoke.status,
        Some(0),
        "closing stdin ends the process with status 0"
    );
    assert!(
        spoke.stdout.is_empty(),
        "{} stdout lines past the {answered} replies",
        spoke.stdout.len()
    );

    // No reply holds what a refused or rejected line named.
    let replies = [&refused, &malformed]
        .into_iter()
        .cloned()
        .chain(errors.iter().map(|(reply, _, _)| reply.clone()))
        .collect::<Vec<_>>();
    let leaks = replies
        .iter()
        .filter(|reply| {
            reply.contains(NOBODY)
                || reply.contains(UNKNOWN_TOOL)
                || reply.contains(&FILLER.repeat(16))
        })
        .count();
    assert_eq!(leaks, 0, "{leaks} replies hold what their request named");
}

/// What `initialize` answers when it asks for `asked`.
#[track_caller]
fn initialized(speaker: &mut Speaker, id: u32, asked: &str) -> String {
    speaker.send(
        format!(
            r#"{{"jsonrpc":"2.0","id":{id},"method":"initialize","params":{{"protocolVersion":"{asked}","capabilities":{{}},"clientInfo":{{"name":"check","version":"1"}}}}}}"#
        )
        .as_bytes(),
    );
    speaker.reply()
}

#[test]
fn the_newest_revision_is_spoken_and_help_answers_before_any_start() {
    let mut speaker = mcp();
    let rows = [
        ("2025-11-25", "2025-11-25"),
        ("2026-07-28", "2025-11-25"),
        ("2025-06-18", "2025-06-18"),
    ];
    for (id, (asked, answered)) in (1u32..).zip(rows) {
        assert!(
            initialized(&mut speaker, id, asked).starts_with(&format!(
                r#"{{"jsonrpc":"2.0","id":{id},"result":{{"protocolVersion":"{answered}","#
            )),
            "call {id}: initialize answers its revision"
        );
    }
    let help = accepted(&mut speaker, 4, "help", "{}");
    assert!(
        help == describe(),
        "help answers the tool's description of itself, {} bytes against {}",
        help.len(),
        describe().len()
    );
    speaker.send(br#"{"jsonrpc":"2.0","id":5,"method":"server/discover"}"#);
    assert!(
        speaker
            .reply()
            .starts_with(r#"{"jsonrpc":"2.0","id":5,"error":{"code":-32601,"message":""#),
        "server/discover is still a method not found"
    );
    let spoke = speaker.close();
    assert_eq!(spoke.status, Some(0), "the mcp role ends with status 0");
    assert!(spoke.stdout.is_empty(), "no line past the replies");
}

#[test]
fn a_screenshot_tool_call_answers_an_image_block_then_a_text_block() {
    let mut speaker = mcp();
    accepted(&mut speaker, 1, "start", r#"{"app":"crud"}"#);
    speaker.send(tool_call(2, "screenshot", "{}").as_bytes());
    let reply = speaker.reply();
    assert!(
        reply.starts_with(
            r#"{"jsonrpc":"2.0","id":2,"result":{"content":[{"type":"image","data":"iVBORw0KGgo"#
        ),
        "the image block comes first, its data a PNG in base64"
    );
    assert!(
        reply.contains(r#"","mimeType":"image/png"},{"type":"text","text":"{\"width\":800,\"height\":600}"}],"isError":false}}"#),
        "the text block follows, the shot's line without its image"
    );
    let (is_error, refused) = call(
        &mut speaker,
        3,
        "screenshot",
        &format!(r#"{{"id":"{NOBODY}"}}"#),
    );
    assert!(
        is_error && cause(&refused) == Some("not-found") && !refused.contains(NOBODY),
        "a refused shot is one text block naming its cause, holding nothing it named"
    );
    accepted(&mut speaker, 4, "stop", "{}");
    let spoke = speaker.close();
    assert_eq!(spoke.status, Some(0), "the mcp role ends with status 0");
    assert!(spoke.stdout.is_empty(), "no line past the replies");
}

#[test]
fn a_graph_tool_call_answers_its_line_of_the_ui_graph() {
    let mut speaker = mcp();
    accepted(&mut speaker, 1, "start", r#"{"app":"counter"}"#);
    let graphed = accepted(&mut speaker, 2, "graph", "{}");
    assert!(
        graphed.starts_with(r#"{"nodes":["#)
            && graphed.contains(r#""component":"Counter""#)
            && graphed.contains(r#"{"name":"count","component":"Counter","#),
        "a fresh Counter's graph names its component and its state"
    );
    let (is_error, refused) = call(&mut speaker, 3, "graph", &format!(r#"{{"id":"{NOBODY}"}}"#));
    assert!(
        is_error && cause(&refused) == Some("malformed") && !refused.contains(NOBODY),
        "a graph naming an argument is one text block naming its cause, holding nothing it named"
    );
    accepted(&mut speaker, 4, "stop", "{}");
    let spoke = speaker.close();
    assert_eq!(spoke.status, Some(0), "the mcp role ends with status 0");
    assert!(spoke.stdout.is_empty(), "no line past the replies");
}

#[test]
fn an_actions_tool_call_answers_its_line_of_the_actionable_nodes() {
    let mut speaker = mcp();
    accepted(&mut speaker, 1, "start", r#"{"app":"counter"}"#);
    let actioned = accepted(&mut speaker, 2, "actions", "{}");
    assert!(
        actioned.starts_with(r#"{"nodes":["#)
            && actioned.contains(r#"{"id":"counter-increment","keyed":true,"verbs":[{"verb":"click"},{"verb":"type"},{"verb":"scroll"},{"verb":"screenshot"},{"verb":"layout"},{"verb":"canvas"},{"verb":"drag"}]}"#),
        "a fresh Counter's read lists its button with every verb accepted"
    );
    let (is_error, refused) = call(
        &mut speaker,
        3,
        "actions",
        &format!(r#"{{"id":"{NOBODY}"}}"#),
    );
    assert!(
        is_error && cause(&refused) == Some("malformed") && !refused.contains(NOBODY),
        "an actions naming an argument is one text block naming its cause, holding nothing it named"
    );
    accepted(&mut speaker, 4, "stop", "{}");
    let spoke = speaker.close();
    assert_eq!(spoke.status, Some(0), "the mcp role ends with status 0");
    assert!(spoke.stdout.is_empty(), "no line past the replies");
}

#[test]
fn a_lint_tool_call_answers_its_line_of_findings() {
    let mut speaker = mcp();
    accepted(&mut speaker, 1, "start", r#"{"app":"counter"}"#);
    let linted = accepted(&mut speaker, 2, "lint", "{}");
    assert_eq!(
        linted, r#"{"findings":[]}"#,
        "a fresh Counter reads no finding"
    );
    let (is_error, refused) = call(&mut speaker, 3, "lint", &format!(r#"{{"id":"{NOBODY}"}}"#));
    assert!(
        is_error && cause(&refused) == Some("malformed") && !refused.contains(NOBODY),
        "a lint naming an argument is one text block naming its cause, holding nothing it named"
    );
    accepted(&mut speaker, 4, "stop", "{}");
    let spoke = speaker.close();
    assert_eq!(spoke.status, Some(0), "the mcp role ends with status 0");
    assert!(spoke.stdout.is_empty(), "no line past the replies");
}

#[cfg(unix)]
#[test]
fn help_reads_the_same_bytes_through_mcp_and_the_command_line() {
    use common::client;

    let mut speaker = mcp();
    let through_mcp = accepted(&mut speaker, 1, "help", "{}");
    assert_eq!(
        speaker.close().status,
        Some(0),
        "the mcp role ends with status 0"
    );
    let ran = client(BINARY, &["help"]);
    assert_eq!(ran.status, Some(0), "the command line answers help");
    assert!(
        through_mcp == ran.line(),
        "help reads {} bytes through mcp and {} through the command line",
        through_mcp.len(),
        ran.line().len()
    );
}

#[cfg(unix)]
#[test]
fn a_layout_reads_the_same_through_mcp_and_the_command_line() {
    use common::{clear, client, start_guarded, state_dir, text};

    let mut speaker = mcp();
    accepted(&mut speaker, 1, "start", r#"{"app":"counter"}"#);
    let through_mcp = accepted(&mut speaker, 2, "layout", r#"{"id":"counter-increment"}"#);
    let (is_error, refused) = call(&mut speaker, 3, "layout", "{}");
    assert!(
        is_error && cause(&refused) == Some("malformed"),
        "a layout with no id is one text block naming its cause"
    );
    accepted(&mut speaker, 4, "stop", "{}");
    assert_eq!(
        speaker.close().status,
        Some(0),
        "the mcp role ends with status 0"
    );

    let dir = state_dir("ms-layout");
    clear(&dir);
    let at = text(&dir);
    let (ran, _started) =
        start_guarded(BINARY, &["start", "counter", "--session", at], dir.clone());
    assert_eq!(ran.status, Some(0), "the command line starts a session");
    let ran = client(
        BINARY,
        &["layout", "--id", "counter-increment", "--session", at],
    );
    assert_eq!(ran.status, Some(0), "the command line explains the button");
    let through_command_line = ran.line().to_string();
    let ran = client(BINARY, &["stop", "--session", at]);
    assert_eq!(ran.status, Some(0), "the command line stops the session");

    assert!(
        through_mcp.starts_with(r#"{"id":"counter-increment","#),
        "the layout read through mcp is the button's"
    );
    assert!(
        through_mcp == through_command_line,
        "the layout reads {} bytes through mcp and {} through the command line",
        through_mcp.len(),
        through_command_line.len()
    );
}

#[cfg(unix)]
#[test]
fn a_canvas_reads_the_same_through_mcp_and_the_command_line() {
    use common::{clear, client, start_guarded, state_dir, text};

    let mut speaker = mcp();
    accepted(&mut speaker, 1, "start", r#"{"app":"counter"}"#);
    let through_mcp = accepted(&mut speaker, 2, "canvas", r#"{"id":"counter-increment"}"#);
    accepted(&mut speaker, 3, "stop", "{}");
    assert_eq!(
        speaker.close().status,
        Some(0),
        "the mcp role ends with status 0"
    );

    let dir = state_dir("ms-canvas");
    clear(&dir);
    let at = text(&dir);
    let (ran, _started) =
        start_guarded(BINARY, &["start", "counter", "--session", at], dir.clone());
    assert_eq!(ran.status, Some(0), "the command line starts a session");
    let ran = client(
        BINARY,
        &["canvas", "--id", "counter-increment", "--session", at],
    );
    assert_eq!(ran.status, Some(0), "the command line reads the button");
    let through_command_line = ran.line().to_string();
    let ran = client(BINARY, &["stop", "--session", at]);
    assert_eq!(ran.status, Some(0), "the command line stops the session");

    assert!(
        through_mcp.starts_with(r#"{"canvas":false,"#),
        "the button holds no canvas"
    );
    assert!(
        through_mcp == through_command_line,
        "the canvas reads {} bytes through mcp and {} through the command line",
        through_mcp.len(),
        through_command_line.len()
    );
}

#[cfg(unix)]
#[test]
fn a_fresh_counters_snapshot_reads_the_same_through_mcp_and_the_command_line() {
    use common::{clear, client, start_guarded, state_dir, text};

    let mut speaker = mcp();
    accepted(&mut speaker, 1, "start", r#"{"app":"counter"}"#);
    let through_mcp = accepted(&mut speaker, 2, "snapshot", "{}");
    accepted(&mut speaker, 3, "stop", "{}");
    assert_eq!(
        speaker.close().status,
        Some(0),
        "the mcp role ends with status 0"
    );

    let dir = state_dir("ms-same");
    clear(&dir);
    let at = text(&dir);
    let (ran, _started) =
        start_guarded(BINARY, &["start", "counter", "--session", at], dir.clone());
    assert_eq!(ran.status, Some(0), "the command line starts a session");
    let ran = client(BINARY, &["snapshot", "--session", at]);
    assert_eq!(ran.status, Some(0), "the command line reads the screen");
    let through_command_line =
        string_at(ran.line(), "text").expect("a snapshot's answer holds its text");
    let ran = client(BINARY, &["stop", "--session", at]);
    assert_eq!(ran.status, Some(0), "the command line stops the session");

    assert!(
        through_mcp.contains(" id=\"counter-value\" "),
        "the screen read through mcp is the Counter's"
    );
    assert!(
        through_mcp == through_command_line,
        "the screen reads {} bytes through mcp and {} through the command line",
        through_mcp.len(),
        through_command_line.len()
    );
}

#[cfg(unix)]
#[test]
fn a_drag_reads_the_same_through_mcp_and_the_command_line() {
    use common::{clear, client, start_guarded, state_dir, text};

    let mut speaker = mcp();
    accepted(&mut speaker, 1, "start", r#"{"app":"counter"}"#);
    let through_mcp = accepted(
        &mut speaker,
        2,
        "drag",
        r#"{"id":"counter-increment","dx":0,"dy":0,"steps":2}"#,
    );
    let (is_error, refused) = call(&mut speaker, 3, "drag", r#"{"id":"counter-increment"}"#);
    assert!(
        is_error && cause(&refused) == Some("malformed"),
        "a drag with no destination is refused malformed"
    );
    accepted(&mut speaker, 4, "stop", "{}");
    assert_eq!(
        speaker.close().status,
        Some(0),
        "the mcp role ends with status 0"
    );

    let dir = state_dir("ms-drag");
    clear(&dir);
    let at = text(&dir);
    let (ran, _started) =
        start_guarded(BINARY, &["start", "counter", "--session", at], dir.clone());
    assert_eq!(ran.status, Some(0), "the command line starts a session");
    let ran = client(
        BINARY,
        &[
            "drag",
            "--id",
            "counter-increment",
            "--dx",
            "0",
            "--dy",
            "0",
            "--steps",
            "2",
            "--session",
            at,
        ],
    );
    assert_eq!(ran.status, Some(0), "the command line drags the button");
    let through_command_line = ran.line().to_string();
    let ran = client(BINARY, &["stop", "--session", at]);
    assert_eq!(ran.status, Some(0), "the command line stops the session");

    assert!(
        through_mcp.starts_with(r#"{"settled":true,"#),
        "the drag settled"
    );
    assert!(
        through_mcp == through_command_line,
        "the drag reads {} bytes through mcp and {} through the command line",
        through_mcp.len(),
        through_command_line.len()
    );
}

#[cfg(unix)]
#[test]
fn wheel_and_extended_press_read_the_same_through_mcp_and_the_command_line() {
    use common::{clear, client, start_guarded, state_dir, text};

    let mut speaker = mcp();
    accepted(&mut speaker, 1, "start", r#"{"app":"counter"}"#);
    let press_mcp = accepted(&mut speaker, 2, "press", r#"{"key":"a","alt":true}"#);
    let wheel_mcp = accepted(
        &mut speaker,
        3,
        "wheel",
        r#"{"x":100,"y":100,"dy":-60,"alt":true}"#,
    );
    let (is_error, refused) = call(&mut speaker, 4, "wheel", r#"{"x":100,"y":100}"#);
    assert!(
        is_error && cause(&refused) == Some("malformed"),
        "a wheel with neither dx nor dy is refused malformed"
    );
    accepted(&mut speaker, 5, "stop", "{}");
    assert_eq!(
        speaker.close().status,
        Some(0),
        "the mcp role ends with status 0"
    );

    let dir = state_dir("ms-wheel");
    clear(&dir);
    let at = text(&dir);
    let (ran, _started) =
        start_guarded(BINARY, &["start", "counter", "--session", at], dir.clone());
    assert_eq!(ran.status, Some(0), "the command line starts a session");
    let ran_press = client(BINARY, &["press", "--key", "a", "--alt", "--session", at]);
    assert_eq!(ran_press.status, Some(0), "the command line presses a+alt");
    let press_cli = ran_press.line().to_string();
    let ran_wheel = client(
        BINARY,
        &[
            "wheel",
            "--x",
            "100",
            "--y",
            "100",
            "--dy",
            "-60",
            "--alt",
            "--session",
            at,
        ],
    );
    assert_eq!(ran_wheel.status, Some(0), "the command line wheels");
    let wheel_cli = ran_wheel.line().to_string();
    let ran = client(BINARY, &["stop", "--session", at]);
    assert_eq!(ran.status, Some(0), "the command line stops the session");

    assert!(
        press_mcp == press_cli
            && wheel_mcp == wheel_cli
            && wheel_mcp.starts_with(r#"{"settled":true,"#),
        "extended press and wheel read identically through mcp and the command line"
    );
}

#[test]
fn the_mcp_role_drives_circle_drawer_and_node_graph() {
    let mut speaker = mcp();

    accepted(&mut speaker, 1, "start", r#"{"app":"circle-drawer"}"#);
    accepted(&mut speaker, 2, "click", r#"{"id":"circle-canvas"}"#);
    accepted(&mut speaker, 3, "advance", r#"{"ms":1000}"#);
    let cd_snap1 = accepted(&mut speaker, 4, "snapshot", "{}");
    assert!(
        cd_snap1.contains(r#"Image "Circle 1, 40 px" id="circle-canvas///c1""#),
        "circle-drawer snapshot through mcp lists the created circle"
    );
    accepted(&mut speaker, 5, "click", r#"{"id":"circle-canvas///c1"}"#);
    let cd_snap2 = accepted(&mut speaker, 6, "snapshot", "{}");
    assert!(
        cd_snap2.contains(r#"Image "Circle 1, 40 px" id="circle-canvas///c1" enabled selected"#),
        "circle-drawer virtual-node click through mcp selects the circle"
    );
    let cd_canvas = accepted(&mut speaker, 7, "canvas", r#"{"id":"circle-canvas"}"#);
    assert!(
        cd_canvas.starts_with(r#"{"canvas":true,"#),
        "circle-drawer canvas through mcp answers canvas:true"
    );
    accepted(&mut speaker, 8, "stop", "{}");

    accepted(&mut speaker, 9, "start", r#"{"app":"node-graph"}"#);
    let ng_snap0 = accepted(&mut speaker, 10, "snapshot", "{}");
    assert!(
        ng_snap0.contains("ng-canvas///node-src")
            && ng_snap0.contains("ng-canvas///port-src-out")
            && ng_snap0.contains("wires=3"),
        "node-graph snapshot through mcp lists its virtual nodes and initial wires"
    );
    accepted(
        &mut speaker,
        11,
        "drag",
        r#"{"id":"ng-canvas///port-src-out","to":"ng-canvas///port-merge-in-b"}"#,
    );
    accepted(&mut speaker, 12, "click", r#"{"id":"ng-zoom-in"}"#);
    let ng_snap1 = accepted(&mut speaker, 13, "snapshot", "{}");
    assert!(
        ng_snap1.contains(r#"Unknown "nodes=4 wires=4 "#)
            && ng_snap1.contains(r#" zoom=1.25" id="ng-status""#),
        "node-graph drag and zoom through mcp reach 4 wires and zoom=1.25"
    );
    let ng_canvas = accepted(&mut speaker, 14, "canvas", r#"{"id":"ng-canvas"}"#);
    assert!(
        ng_canvas.starts_with(r#"{"canvas":true,"#),
        "node-graph canvas through mcp answers canvas:true"
    );
    accepted(&mut speaker, 15, "stop", "{}");

    let spoke = speaker.close();
    assert_eq!(spoke.status, Some(0), "the mcp role ends with status 0");
    assert!(spoke.stdout.is_empty(), "no line past the replies");
}

#[test]
fn the_mcp_role_drives_wgpu_scene() {
    let adapters = blitz_test_harness::enumerate_headless_adapters(
        blitz_test_harness::BackendMask::PRIMARY,
        blitz_test_harness::DEFAULT_DEVICE_TIMEOUT,
    )
    .expect("adapter enumeration succeeds");

    let mut speaker = mcp();
    accepted(&mut speaker, 1, "start", r#"{"app":"wgpu-scene"}"#);
    let snap0 = accepted(&mut speaker, 2, "snapshot", "{}");
    assert!(
        snap0.contains("ws-viewport///item-beacon")
            && snap0.contains("ws-viewport///item-prism")
            && snap0.contains("ws-viewport///item-gate")
            && snap0.contains("items=3 selected=item-beacon mode=day pan=(0,0) zoom=1.00"),
        "wgpu-scene boot snapshot through mcp lists virtual nodes and deterministic status"
    );
    assert_eq!(
        accepted(&mut speaker, 3, "lint", "{}"),
        r#"{"findings":[]}"#,
        "wgpu-scene boots with zero lint findings through mcp"
    );
    accepted(
        &mut speaker,
        4,
        "click",
        r#"{"id":"ws-viewport///item-prism"}"#,
    );
    accepted(
        &mut speaker,
        5,
        "drag",
        r#"{"id":"ws-viewport///item-beacon","dx":24,"dy":36}"#,
    );
    accepted(&mut speaker, 6, "click", r#"{"id":"ws-zoom-in"}"#);
    accepted(&mut speaker, 7, "click", r#"{"id":"ws-toggle-mode"}"#);
    accepted(&mut speaker, 8, "click", r#"{"id":"ws-viewport"}"#);
    accepted(&mut speaker, 9, "press", r#"{"key":"end"}"#);
    let snap1 = accepted(&mut speaker, 10, "snapshot", "{}");
    assert!(
        snap1.contains("mode=dusk") && snap1.contains("zoom=1.25"),
        "wgpu-scene interactions update mode and zoom through mcp"
    );

    let (canvas_err, canvas_text) = call(&mut speaker, 11, "canvas", r#"{"id":"ws-viewport"}"#);
    if adapters.is_empty() {
        assert!(
            canvas_err && cause(&canvas_text) == Some("render-failed"),
            "adapter-less wgpu-scene canvas refuses honestly as render-failed through mcp"
        );
    } else {
        assert!(
            !canvas_err
                && canvas_text.starts_with(r#"{"canvas":true,"#)
                && canvas_text.contains(r#""wgpu":{"#)
                && canvas_text.contains(r#""format":"rgba8-unorm""#)
                && canvas_text.contains(r#""passes":1,"draws":6,"non_blank":true}"#),
            "live wgpu-scene canvas returns tracked host-sterile metadata through mcp"
        );
    }

    accepted(&mut speaker, 12, "stop", "{}");
    let spoke = speaker.close();
    assert_eq!(spoke.status, Some(0), "the mcp role ends with status 0");
    assert!(spoke.stdout.is_empty(), "no line past the replies");
}
