//! Every driver command through the real `escher-session` binary: `start`, `status`, `stop` and
//! each of the twelve verbs answer one line of uncoloured JSON on stdout and end with a status
//! that tells accepted (`0`) from refused (`1`) and from a session error (`3`); each of the ten
//! served tasks — the four lean tasks, Cells, the load page, the order page, Circle Drawer,
//! Node Graph and WGPU Scene — starts, answers and stops, and the usage line names the ten. The snapshot's
//! line is the library's own form of the screen booted in process, inside its byte budget; the
//! screenshot's `png` is the PNG of the screen booted in process, 800 × 600; a lint on a held
//! counter answers one line whose `findings` is empty, and a graph on it one line naming the
//! counter's component, its click handler and the state it is declared to write, and an actions
//! read on it one line listing its button with every verb accepted, and a layout of its button
//! one line of the table's layout fields, an unread id refused `not-found` and a layout with no
//! id refused `malformed`, neither writing back what the line named. A Counter session kept
//! through `start --record`, its button clicked, read back by `coverage counter <check>` answers
//! one line leaving the back button alone; a file that is no check is refused `malformed` with
//! nothing of its path written back, and `coverage` on an app the binary does not boot is a usage
//! error. A Cells session kept through `start --record`, a cell clicked, its editor clicked and
//! Enter pressed there, read back by `coverage cells <check>` lists the grid's `keydown`, which the
//! editor's stop kept the event from, and not the editor's own. Cells' graph, over the budget,
//! answers part 1 of more than one with no part asked and `graph --part 2` its four fields, a part
//! outside its bound or of another kind refused `malformed`; `press --ctrl` is accepted and a
//! repeated `--ctrl` refused. On a screen inside the budget,
//! `snapshot --part 1` answers that screen's text as part 1 of 1, a part past it the empty text,
//! and a part outside its bound or of another kind is refused `malformed`, its line the
//! library's own refusal.
//! On a canvas page of this file's own, served by a test host, `canvas` answers its summary,
//! `--full` its dump and `--full --part 1` its part, each one line of the table's keys, a
//! `canvas` with no id is refused `malformed`, and on the served Counter a button answers
//! `canvas` false.
//! `help` answers the library's own description of the tool, reaching no session. Every
//! refusal the binary is driven to — six causes, all but `covered` and `fonts-unavailable` — and
//! every session error
//! read here names the remedy the table states, and on Linux a state directory of 94 bytes, as
//! given, holds a session while one of 95 is refused with its bound. With its stdout a pipe no
//! one reads, a command drops its answer's write and ends with its ending's status, no panic
//! and nothing typed written back. Each check starts and stops
//! its own session; a failure names a kind, a status or a count, never an id, a name or a
//! value. Unix only: a session crosses a Unix-domain socket.

#![cfg(unix)]

mod common;

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use common::{
    RUN_BOUND, Ran, Started, cause, clear, client, drain, keys, number, run_guarded, start_guarded,
    state_dir, string_at, text,
};
use escher_driver::{CAUSES, Call, Fault, Outcome, Refusal, SessionError, VERBS, describe, verb};
use seven_guis::stand::{self, LeanTask};

const BINARY: &str = env!("CARGO_BIN_EXE_escher-session");

/// The ten tasks the binary serves, by the slug `start` takes.
const TASKS: [&str; 10] = [
    "counter",
    "flight-booker",
    "timer",
    "crud",
    "cells",
    "load",
    "order",
    "circle-drawer",
    "node-graph",
    "wgpu-scene",
];

/// The four lean tasks among them, each with the stand's own task.
const LEAN: [(&str, LeanTask); 4] = [
    ("counter", LeanTask::Counter),
    ("flight-booker", LeanTask::FlightBooker),
    ("timer", LeanTask::Timer),
    ("crud", LeanTask::Crud),
];

/// An id no element of the stand carries.
const NOBODY: &str = "cli-names-no-element";

/// The cause a refused command's line names, read once its remedy is checked against the one
/// the cause states.
#[track_caller]
fn remedied(line: &str) -> String {
    let named = cause(line).expect("a refused command answers its refusal");
    let stated = CAUSES
        .into_iter()
        .find(|cause| cause.name() == named)
        .expect("the refusal names a cause of the set");
    assert!(
        string_at(line, "remedy").as_deref() == Some(stated.remedy()),
        "the refusal names its cause's remedy"
    );
    named.to_string()
}

/// The fields the table states for `name`, without the one present only when a step did not
/// go quiet.
fn fields(name: &str) -> Vec<String> {
    verb(name)
        .expect("the table lists the verb")
        .fields
        .iter()
        .filter(|field| field.always)
        .map(|field| field.name.to_string())
        .collect()
}

/// A session started through the binary, and the commands run against it.
struct Session {
    started: Started,
}

impl Session {
    #[track_caller]
    fn start(name: &str, task: &str) -> Session {
        let dir = state_dir(name);
        clear(&dir);
        let (ran, started) = start_guarded(
            BINARY,
            &["start", task, "--session", text(&dir)],
            dir.clone(),
        );
        assert_eq!(ran.status, Some(0), "start ends accepted");
        assert!(
            !ran.line().contains("\"pid\""),
            "start JSON must not expose pid"
        );
        Session { started }
    }

    fn run(&self, args: &[&str]) -> Ran {
        let mut line = args.to_vec();
        line.extend(["--session", text(&self.started.dir)]);
        client(BINARY, &line)
    }

    /// The answer of a command that must end accepted, with nothing on its stderr.
    #[track_caller]
    fn accepted(&self, args: &[&str]) -> String {
        let ran = self.run(args);
        assert_eq!(ran.status, Some(0), "the command ends accepted");
        assert!(
            ran.stderr.is_empty(),
            "an accepted command wrote {} bytes to stderr",
            ran.stderr.len()
        );
        ran.line().to_string()
    }

    /// The cause of a command that must end refused.
    #[track_caller]
    fn refused(&self, args: &[&str]) -> String {
        let ran = self.run(args);
        assert_eq!(ran.status, Some(1), "the command ends refused");
        remedied(ran.line())
    }

    #[track_caller]
    fn stop(self) {
        assert_eq!(self.accepted(&["stop"]), r#"{"stopped":true}"#);
        assert!(!self.started.dir.exists(), "stop leaves no state directory");
    }
}

#[test]
fn each_task_starts_answers_and_stops() {
    assert_eq!(VERBS.len(), 18);
    for (index, task) in TASKS.into_iter().enumerate() {
        let dir = state_dir(&format!("cc-life-{index}"));
        clear(&dir);
        let at = text(&dir);

        let (ran, _guard) = start_guarded(BINARY, &["start", task, "--session", at], dir.clone());
        assert_eq!(ran.status, Some(0), "task {index}: start ends accepted");
        assert!(
            ran.stderr.is_empty(),
            "task {index}: start's stderr is empty"
        );
        let started = ran.line().to_string();
        assert!(
            !started.contains("\"pid\""),
            "task {index}: start JSON omits pid"
        );
        assert!(
            keys(&started) == fields("start"),
            "task {index}: start's fields"
        );
        assert!(
            started.starts_with(&format!("{{\"label\":\"{task}\",")),
            "task {index}: start answers the task's label"
        );
        assert_eq!(number(&started, "idle_expiry_s"), Some(1800));

        let ran = client(BINARY, &["status", "--session", at]);
        assert_eq!(ran.status, Some(0), "task {index}: status ends accepted");
        assert!(
            ran.stderr.is_empty(),
            "task {index}: status's stderr is empty"
        );
        let status = ran.line();
        assert!(
            !status.contains("\"pid\""),
            "task {index}: status JSON omits pid"
        );
        assert!(
            keys(status) == fields("status"),
            "task {index}: status's fields"
        );
        assert!(
            status.starts_with(&format!("{{\"label\":\"{task}\",")),
            "task {index}: status answers the task's label"
        );
        assert_eq!(number(status, "served"), Some(1), "start counted one hello");
        assert_eq!(number(status, "idle_expiry_s"), Some(1800));

        let again = client(BINARY, &["start", task, "--session", at]);
        assert_eq!(
            again.status,
            Some(3),
            "task {index}: a start while the session is up is a session error"
        );
        assert!(
            again.line() == SessionError::AlreadyRunning.to_json(),
            "task {index}: the error is the one for a running session"
        );

        let ran = client(BINARY, &["stop", "--session", at]);
        assert_eq!(ran.status, Some(0), "task {index}: stop ends accepted");
        assert!(
            ran.stderr.is_empty(),
            "task {index}: stop's stderr is empty"
        );
        assert!(
            keys(ran.line()) == fields("stop"),
            "task {index}: stop's fields"
        );
        assert_eq!(ran.line(), r#"{"stopped":true}"#);
        assert!(
            !dir.exists(),
            "task {index}: stop leaves no state directory"
        );

        let after = client(BINARY, &["status", "--session", at]);
        assert_eq!(
            after.status,
            Some(3),
            "task {index}: a command after stop is a session error"
        );
    }
}

#[test]
fn each_verb_is_accepted_and_answers_its_fields() {
    let crud = Session::start("cc-verbs", "crud");
    let rows: [(&str, &[&str]); 9] = [
        ("snapshot", &["snapshot"]),
        ("click", &["click", "--id", "crud-create"]),
        (
            "type",
            &["type", "--id", "crud-name", "--text", "Ada Lovelace"],
        ),
        ("press", &["press", "--key", "tab"]),
        ("press", &["press", "--key", "tab", "--shift"]),
        ("press", &["press", "--key", "a", "--alt"]),
        ("scroll", &["scroll", "--id", "crud-create"]),
        (
            "drag",
            &[
                "drag",
                "--id",
                "crud-list",
                "--dx",
                "10",
                "--dy",
                "10",
                "--steps",
                "3",
            ],
        ),
        (
            "wheel",
            &["wheel", "--x", "100", "--y", "100", "--dy", "-60", "--alt"],
        ),
    ];
    for (row, (name, args)) in rows.into_iter().enumerate() {
        let answer = crud.accepted(args);
        assert!(
            keys(&answer) == fields(name),
            "row {row}: the verb's fields"
        );
        if name != "snapshot" {
            assert!(
                answer.starts_with("{\"settled\":true,"),
                "row {row}: the step went quiet"
            );
        }
    }
    let typed = crud.accepted(&["type", "--id", "crud-surname", "--text", "Byron \"B\"\n"]);
    assert!(
        typed.contains(r#""value":"Byron \"B\"""#),
        "the typed text is the control's value in the answer, a line break typing nothing"
    );
    let scrolled = crud.accepted(&["scroll", "--id", "crud-create"]);
    assert!(
        scrolled.ends_with(",\"in_view\":true}"),
        "a scroll says its target is in view"
    );
    crud.stop();

    let timer = Session::start("cc-verbs-t", "timer");
    let advanced = timer.accepted(&["advance", "--ms", "100"]);
    assert!(keys(&advanced) == fields("advance"), "advance's fields");
    assert_eq!(number(&advanced, "advanced_ms"), Some(100));
    timer.stop();
}

#[test]
fn a_snapshot_is_the_in_process_text_as_one_line_inside_its_budget() {
    for (index, (task, lean)) in LEAN.into_iter().enumerate() {
        // The host boots in the incremental layout mode; so does this.
        let screen = stand::boot(lean, stand::options(true)).doc.snapshot();
        let in_process = Outcome::Screen {
            text: screen.to_text(),
        }
        .to_json();
        assert!(
            screen.nodes().count() >= 10,
            "task {index}: the screen read in process holds its nodes"
        );

        let session = Session::start(&format!("cc-snap-{index}"), task);
        let answer = session.accepted(&["snapshot"]);
        assert!(
            answer == in_process,
            "task {index}: the command's line is the in-process screen's written form \
             ({} bytes against {})",
            answer.len(),
            in_process.len()
        );
        // The whole stdout line — the answer and its line break — is inside the budget.
        assert!(
            answer.len() < dioxus_native::SNAPSHOT_TEXT_BUDGET,
            "task {index}: the line is {} bytes",
            answer.len() + 1
        );
        assert_eq!(dioxus_native::SNAPSHOT_TEXT_BUDGET, 10_000);
        assert!(keys(&answer) == ["text"], "task {index}: one field");
        session.stop();
    }
}

#[test]
fn snapshot_reads_a_part_by_number_and_a_part_outside_its_bound_is_refused() {
    let counter = Session::start("cc-part", "counter");
    let whole = counter.accepted(&["snapshot"]);
    assert!(
        keys(&whole) == ["text"],
        "a whole snapshot holds its text alone"
    );
    let first = counter.accepted(&["snapshot", "--part", "1"]);
    assert!(
        keys(&first) == ["text", "part", "parts"],
        "a part's line holds its three fields"
    );
    assert!(
        string_at(&first, "text") == string_at(&whole, "text"),
        "part 1 of a screen inside the budget is its whole text"
    );
    assert!(
        first.ends_with(",\"part\":1,\"parts\":1}"),
        "the screen reads as one part"
    );
    assert_eq!(
        counter.accepted(&["snapshot", "--part", "2"]),
        r#"{"text":"","part":2,"parts":1}"#
    );
    let rows: [(&str, Fault); 3] = [
        ("0", Fault::OutOfBound("part")),
        ("1001", Fault::OutOfBound("part")),
        ("x", Fault::WrongKind("part")),
    ];
    for (row, (part, fault)) in rows.into_iter().enumerate() {
        let ran = counter.run(&["snapshot", "--part", part]);
        assert_eq!(ran.status, Some(1), "row {row}: the command ends refused");
        assert!(remedied(ran.line()) == "malformed", "row {row}: its cause");
        assert!(
            ran.line() == Refusal::malformed(fault).to_json(),
            "row {row}: the line is the library's refusal, holding nothing typed"
        );
        assert!(ran.stderr.is_empty(), "row {row}: its stderr is empty");
    }
    assert!(
        counter.accepted(&["snapshot"]) == whole,
        "a plain snapshot is unchanged"
    );
    counter.stop();
}

/// Reads RFC 4648 base64 with padding: `None` for any other text.
fn decode_base64(text: &str) -> Option<Vec<u8>> {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    if text.len() % 4 != 0 {
        return None;
    }
    let mut out = Vec::new();
    for chunk in text.as_bytes().chunks(4) {
        let padding = chunk.iter().rev().take_while(|byte| **byte == b'=').count();
        let mut n = 0u32;
        for byte in &chunk[..4 - padding] {
            n = n << 6 | ALPHABET.iter().position(|letter| letter == byte)? as u32;
        }
        n <<= 6 * padding as u32;
        out.extend_from_slice(&n.to_be_bytes()[1..4 - padding]);
    }
    Some(out)
}

/// The width and height a PNG's header states: `None` for bytes that do not open as a PNG.
fn png_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let header = bytes.strip_prefix(b"\x89PNG\r\n\x1a\n")?;
    let ihdr = header.get(4..16)?.strip_prefix(b"IHDR")?;
    let width = u32::from_be_bytes(ihdr.get(0..4)?.try_into().ok()?);
    let height = u32::from_be_bytes(ihdr.get(4..8)?.try_into().ok()?);
    Some((width, height))
}

#[test]
fn a_screenshot_answers_one_line_whose_png_is_the_screen() {
    // The host boots in the incremental layout mode; so does this.
    let mut held =
        escher_driver::Session::start("crud", || stand::boot(LeanTask::Crud, stand::options(true)))
            .expect("the slug is a label");
    let call = Call {
        verb: "screenshot".to_string(),
        args: Vec::new(),
    };
    let Ok(Outcome::Shot { png, .. }) = held.run(&call) else {
        panic!("the screenshot runs in process");
    };

    let crud = Session::start("cc-shot", "crud");
    let answer = crud.accepted(&["screenshot"]);
    assert!(
        keys(&answer) == fields("screenshot"),
        "the screenshot's fields"
    );
    assert_eq!(number(&answer, "width"), Some(800));
    assert_eq!(number(&answer, "height"), Some(600));
    let shot = string_at(&answer, "png")
        .and_then(|text| decode_base64(&text))
        .expect("the png is base64");
    assert_eq!(png_size(&shot), Some((800, 600)), "the PNG is 800 × 600");
    assert!(
        shot == png,
        "the PNG is the screen's, as painted in process"
    );

    let element = crud.accepted(&["screenshot", "--id", "crud-list"]);
    assert_eq!(number(&element, "width"), Some(369));
    assert_eq!(number(&element, "height"), Some(420));

    let ran = crud.run(&["screenshot", "--id", NOBODY]);
    assert_eq!(ran.status, Some(1), "an unread id ends refused");
    assert_eq!(remedied(ran.line()), "not-found");
    assert!(
        !ran.line().contains(NOBODY) && ran.stderr.is_empty(),
        "the refusal writes back nothing the line named"
    );
    crud.stop();
}

#[test]
fn a_hosted_click_opens_a_list_a_shot_shows_it_and_a_click_on_a_row_chooses() {
    // The host boots in the incremental layout mode; so does this.
    let mut held = escher_driver::Session::start("flight-booker", || {
        stand::boot(LeanTask::FlightBooker, stand::options(true))
    })
    .expect("the slug is a label");
    let opening = Call {
        verb: "click".to_string(),
        args: vec![(
            "id".to_string(),
            escher_driver::ArgValue::Text("flight-type".to_string()),
        )],
    };
    assert!(held.run(&opening).is_ok(), "the click runs in process");
    let shot = Call {
        verb: "screenshot".to_string(),
        args: Vec::new(),
    };
    let Ok(Outcome::Shot { png, .. }) = held.run(&shot) else {
        panic!("the screenshot runs in process");
    };

    let flight = Session::start("cc-popup", "flight-booker");
    let opened = flight.accepted(&["click", "--id", "flight-type"]);
    assert!(
        opened.contains("flight-type-return"),
        "the click's diff names the rows"
    );
    let answer = flight.accepted(&["screenshot"]);
    let hosted = string_at(&answer, "png")
        .and_then(|text| decode_base64(&text))
        .expect("the png is base64");
    assert!(
        hosted == png,
        "the shot with the list open is the screen's, as painted in process"
    );
    flight.accepted(&["click", "--id", "flight-type-return"]);
    assert!(
        flight
            .accepted(&["snapshot"])
            .contains("value=\\\"return\\\""),
        "the next snapshot reads the row's value"
    );
    flight.stop();
}

#[test]
fn graph_answers_one_line_of_the_ui_graph() {
    let counter = Session::start("cc-graph", "counter");
    let answer = counter.accepted(&["graph"]);
    assert!(keys(&answer) == fields("graph"), "the graph's fields");
    assert!(
        answer.contains(r#"{"id":"counter-increment","component":"Counter","handlers":[{"event":"click","writes":[{"state":"count","declared":true,"confirmed":false}]}],"reads":["count"]}"#),
        "the button's node reads its component, its handler and its declared write"
    );
    assert!(
        answer.contains(r#""states":[{"name":"count","component":"Counter","declared":[{"id":"counter-increment","event":"click"}],"#),
        "the state reads its component and its declaration"
    );
    let ran = counter.run(&["graph", "--id", NOBODY]);
    assert_eq!(
        ran.status,
        Some(1),
        "a graph naming an argument ends refused"
    );
    assert_eq!(remedied(ran.line()), "malformed");
    assert!(
        !ran.line().contains(NOBODY) && ran.stderr.is_empty(),
        "the refusal writes back nothing the line named"
    );
    counter.stop();
}

#[test]
fn graph_reads_cells_in_parts_and_press_takes_ctrl() {
    let cells = Session::start("cc-graph-parts", "cells");
    let first = cells.accepted(&["graph"]);
    assert!(
        keys(&first) == ["nodes", "states", "part", "parts"],
        "a graph over the budget answers a part's four fields"
    );
    let parts = number(&first, "parts").expect("the part count");
    assert!(
        first.contains(",\"part\":1,\"parts\":") && parts > 1,
        "with no part asked, part 1 of more than one"
    );
    let second = cells.accepted(&["graph", "--part", "2"]);
    assert!(
        keys(&second) == ["nodes", "states", "part", "parts"]
            && second.contains(r#""states":[],"part":2,"parts":"#),
        "part 2 holds its nodes and no state"
    );
    assert!(
        !second.contains('\u{1b}') && second.len() <= 10_000,
        "one uncoloured line within the budget"
    );
    let rows: [(&str, Fault); 2] = [
        ("0", Fault::OutOfBound("part")),
        ("x", Fault::WrongKind("part")),
    ];
    for (row, (part, fault)) in rows.into_iter().enumerate() {
        let ran = cells.run(&["graph", "--part", part]);
        assert_eq!(ran.status, Some(1), "row {row}: the command ends refused");
        assert!(
            ran.line() == Refusal::malformed(fault).to_json() && ran.stderr.is_empty(),
            "row {row}: the line is the library's refusal, holding nothing typed"
        );
    }
    let pressed = cells.accepted(&["press", "--key", "arrow-down", "--ctrl"]);
    assert!(
        keys(&pressed) == fields("press") && pressed.starts_with("{\"settled\":true,"),
        "a press with ctrl is accepted and settles"
    );
    let ran = cells.run(&["press", "--key", "tab", "--ctrl", "--ctrl"]);
    assert_eq!(ran.status, Some(1), "a repeated ctrl ends refused");
    assert!(ran.line() == Refusal::malformed(Fault::Repeated("ctrl")).to_json());
    cells.stop();
}

#[test]
fn an_enter_the_cell_editor_stops_leaves_the_grids_keydown_unexercised_through_the_coverage_role() {
    let kept = state_dir("cc-cover-stop-rec");
    let _ = std::fs::remove_dir_all(&kept);
    std::fs::create_dir_all(&kept).expect("the recording directory is made");
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&kept, std::fs::Permissions::from_mode(0o700))
            .expect("the recording directory is owner-only");
    }
    let dir = state_dir("cc-cover-stop");
    clear(&dir);
    let (ran, started) = start_guarded(
        BINARY,
        &[
            "start",
            "cells",
            "--session",
            text(&dir),
            "--record",
            text(&kept),
        ],
        dir.clone(),
    );
    assert_eq!(ran.status, Some(0), "start ends accepted");
    let cells = Session { started };
    cells.accepted(&["click", "--id", "cell-A1"]);
    cells.accepted(&["click", "--id", "cell-input"]);
    cells.accepted(&["press", "--key", "enter"]);
    cells.stop();

    let check = kept.join("check-1.json");
    let ran = client(BINARY, &["coverage", "cells", text(&check)]);
    assert_eq!(ran.status, Some(0), "the coverage run ends accepted");
    assert!(ran.stderr.is_empty(), "an accepted run writes no stderr");
    assert!(
        ran.line()
            .contains(r#"{"id":"cells-grid","event":"keydown"}"#),
        "the grid's keydown, which the editor's stop kept the event from, is listed"
    );
    assert!(
        !ran.line()
            .contains(r#"{"id":"cell-input","event":"keydown"}"#),
        "the editor's own keydown is not"
    );
    assert!(
        ran.line().ends_with(r#""checks":1,"held":1}"#),
        "the one check holds"
    );
    let _ = std::fs::remove_dir_all(&kept);
}

#[test]
fn actions_answers_one_line_of_the_actionable_nodes() {
    let counter = Session::start("cc-actions", "counter");
    let answer = counter.accepted(&["actions"]);
    assert!(keys(&answer) == fields("actions"), "the read's fields");
    assert!(
        answer.contains(r#"{"id":"counter-increment","keyed":true,"verbs":[{"verb":"click"},{"verb":"type"},{"verb":"scroll"},{"verb":"screenshot"},{"verb":"layout"},{"verb":"canvas"},{"verb":"drag"}]}"#),
        "the button's node reads keyed with every verb accepted"
    );
    let ran = counter.run(&["actions", "--id", NOBODY]);
    assert_eq!(
        ran.status,
        Some(1),
        "an actions naming an argument ends refused"
    );
    assert_eq!(remedied(ran.line()), "malformed");
    assert!(
        !ran.line().contains(NOBODY) && ran.stderr.is_empty(),
        "the refusal writes back nothing the line named"
    );
    counter.stop();
}

#[test]
fn layout_answers_one_line_of_the_elements_placement_and_sizes() {
    let counter = Session::start("cc-layout", "counter");
    let answer = counter.accepted(&["layout", "--id", "counter-increment"]);
    assert!(keys(&answer) == fields("layout"), "the layout's fields");
    assert!(
        answer.starts_with(r#"{"id":"counter-increment","bounds":{"x":"#),
        "the answer names the element it explains"
    );
    assert!(
        answer.contains(r#""placed":{"by":""#) && answer.contains(r#""width":{"px":"#),
        "the answer holds the placement and the width's cause"
    );
    let ran = counter.run(&["layout", "--id", NOBODY]);
    assert_eq!(ran.status, Some(1), "an unread id ends refused");
    assert_eq!(remedied(ran.line()), "not-found");
    assert!(
        !ran.line().contains(NOBODY) && ran.stderr.is_empty(),
        "the refusal writes back nothing the line named"
    );
    let ran = counter.run(&["layout"]);
    assert_eq!(ran.status, Some(1), "a layout with no id ends refused");
    assert_eq!(remedied(ran.line()), "malformed");
    assert!(
        ran.stderr.is_empty(),
        "the refusal writes nothing to stderr"
    );
    counter.stop();
}

#[test]
fn coverage_replays_a_kept_check_and_lists_the_handlers_it_left() {
    let kept = state_dir("cc-cover-rec");
    let _ = std::fs::remove_dir_all(&kept);
    let dir = state_dir("cc-cover");
    clear(&dir);
    let (ran, started) = start_guarded(
        BINARY,
        &[
            "start",
            "counter",
            "--session",
            text(&dir),
            "--record",
            text(&kept),
        ],
        dir.clone(),
    );
    assert_eq!(ran.status, Some(0), "start ends accepted");
    let counter = Session { started };
    counter.accepted(&["click", "--id", "counter-increment"]);
    counter.stop();

    let check = kept.join("check-1.json");
    let ran = client(BINARY, &["coverage", "counter", text(&check)]);
    assert_eq!(ran.status, Some(0), "the coverage run ends accepted");
    assert!(ran.stderr.is_empty(), "an accepted run writes no stderr");
    assert!(
        ran.line() == r#"{"unexercised":[{"id":"back-btn","event":"click"}],"checks":1,"held":1}"#,
        "the back button alone is left, the click on the counter exercised"
    );

    // A file that is no check is refused, and nothing of its path is written back.
    let not_a_check = kept.join("cc-not-a-check.json");
    std::fs::write(&not_a_check, "[]").expect("a file is written");
    let ran = client(BINARY, &["coverage", "counter", text(&not_a_check)]);
    assert_eq!(ran.status, Some(1), "the run ends refused");
    assert_eq!(remedied(ran.line()), "malformed");
    assert!(
        !ran.line().contains(text(&kept)) && !ran.line().contains("cc-not-a-check"),
        "the refusal writes back nothing of the path"
    );
    assert!(ran.stderr.is_empty(), "a refused run writes no stderr");
    let _ = std::fs::remove_dir_all(&kept);
}

#[test]
fn lint_answers_one_line_of_findings() {
    let counter = Session::start("cc-lint", "counter");
    let answer = counter.accepted(&["lint"]);
    assert!(keys(&answer) == fields("lint"), "the lint's fields");
    assert_eq!(
        answer, r#"{"findings":[]}"#,
        "the counter at boot reads no finding"
    );
    let ran = counter.run(&["lint", "--id", NOBODY]);
    assert_eq!(
        ran.status,
        Some(1),
        "a lint naming an argument ends refused"
    );
    assert_eq!(remedied(ran.line()), "malformed");
    assert!(
        !ran.line().contains(NOBODY) && ran.stderr.is_empty(),
        "the refusal writes back nothing the line named"
    );
    counter.stop();
}

#[test]
fn a_call_a_target_cannot_take_is_refused_with_its_cause() {
    let crud = Session::start("cc-refuse", "crud");
    assert_eq!(crud.refused(&["click", "--id", "crud-delete"]), "disabled");
    assert_eq!(crud.refused(&["click", "--id", NOBODY]), "not-found");
    assert_eq!(crud.refused(&["scroll", "--id", NOBODY]), "not-found");

    // Twelve rows more put the last one past the list's box: refused, scrolled to, clicked.
    for _ in 0..12 {
        crud.accepted(&["click", "--id", "crud-create"]);
    }
    assert_eq!(
        crud.refused(&["click", "--id", "crud-person-14"]),
        "off-screen"
    );
    let scrolled = crud.accepted(&["scroll", "--id", "crud-person-14"]);
    assert!(
        scrolled.ends_with(",\"in_view\":true}"),
        "the scroll says the row is in view"
    );
    crud.accepted(&["click", "--id", "crud-person-14"]);

    // The row the click selected is deleted: its id was read and names nothing now.
    crud.accepted(&["click", "--id", "crud-delete"]);
    assert_eq!(crud.refused(&["click", "--id", "crud-person-14"]), "stale");
    crud.stop();

    let flight = Session::start("cc-refuse-f", "flight-booker");
    assert_eq!(
        flight.refused(&["click", "--id", "flight-return-date"]),
        "disabled"
    );
    assert_eq!(
        flight.refused(&["type", "--id", "flight-return-date", "--text", "02.02.2026"]),
        "disabled"
    );
    flight.stop();

    // A session with no time step of its own still moves its clock.
    let counter = Session::start("cc-refuse-c", "counter");
    let advanced = counter.accepted(&["advance", "--ms", "100"]);
    assert_eq!(number(&advanced, "advanced_ms"), Some(100));
    counter.stop();
}

#[test]
fn a_call_the_schema_refuses_reaches_no_session() {
    let dir = state_dir("cc-none");
    clear(&dir);
    let at = text(&dir);
    let rows: [(&[&str], &str); 6] = [
        (&["capture", "--session", at], "unknown-verb"),
        (&["capture"], "unknown-verb"),
        (&["click", "--session", at], "malformed"),
        (&["click"], "malformed"),
        (&["advance", "--ms", "soon", "--session", at], "malformed"),
        (&["press", "--key", "f1", "--session", at], "malformed"),
    ];
    for (row, (args, refused)) in rows.into_iter().enumerate() {
        let ran = client(BINARY, args);
        assert_eq!(ran.status, Some(1), "row {row}: the command ends refused");
        assert!(remedied(ran.line()) == refused, "row {row}: its cause");
        assert!(ran.stderr.is_empty(), "row {row}: its stderr is empty");
        assert!(!dir.exists(), "row {row}: no state directory is created");
    }
    let missing = client(BINARY, &["click", "--session", at]);
    assert!(
        missing
            .line()
            .ends_with(",\"fault\":\"the required argument `id` is missing\"}}"),
        "a malformed call's answer names the rule it broke"
    );
}

#[test]
fn a_command_with_no_session_is_a_session_error() {
    let dir = state_dir("cc-absent");
    clear(&dir);
    let at = text(&dir);
    let rows: [&[&str]; 4] = [
        &["snapshot", "--session", at],
        &["click", "--id", "counter-increment", "--session", at],
        &["status", "--session", at],
        &["stop", "--session", at],
    ];
    for (row, args) in rows.into_iter().enumerate() {
        let ran = client(BINARY, args);
        assert_eq!(
            ran.status,
            Some(3),
            "row {row}: the command is a session error"
        );
        assert!(
            ran.line() == SessionError::NoSession.to_json(),
            "row {row}: stdout is the error for no session"
        );
        assert!(
            string_at(ran.line(), "remedy").as_deref() == Some(SessionError::NoSession.remedy()),
            "row {row}: the error names its remedy"
        );
        assert!(
            ran.stderr == format!("{}\n", SessionError::NoSession).as_bytes(),
            "row {row}: stderr is the error's fixed message, {} bytes",
            ran.stderr.len()
        );
        assert!(!dir.exists(), "row {row}: no state directory is created");
    }
}

#[test]
fn a_line_that_is_no_command_is_a_usage_error() {
    let dir = state_dir("cc-usage");
    clear(&dir);
    let at = text(&dir);
    let rows: [&[&str]; 10] = [
        &[],
        &["snapshot"],
        &["click", "--id", "counter-increment"],
        &["status", "--session", at, "--session", at],
        &["start", "no-such-task", "--session", at],
        // A recording directory anywhere but on `start` and the two roles, or with no value.
        &["snapshot", "--session", at, "--record", at],
        &["start", "counter", "--session", at, "--record"],
        &["mcp", "--record"],
        &["serve", "counter", "--session", at, "--record"],
        // The coverage role on an app the binary does not boot.
        &["coverage", "nowhere", at],
    ];
    for (row, args) in rows.into_iter().enumerate() {
        let ran = client(BINARY, args);
        assert_eq!(ran.status, Some(2), "row {row}: the line is a usage error");
        assert!(
            ran.stdout.is_empty(),
            "row {row}: stdout holds {} bytes",
            ran.stdout.len()
        );
        let stderr = String::from_utf8_lossy(&ran.stderr);
        assert!(
            stderr.starts_with("usage: ") && stderr.lines().count() == 1,
            "row {row}: stderr is one usage line"
        );
        // The usage line names the recording directory where it is taken.
        for spelt in [
            " start <app> [--record <dir>] ",
            "; host role: serve <app> --session <dir> [--record <dir>]; ",
            "; mcp role: mcp [--record <dir>]; ",
            "; coverage role: coverage <app> <check>...; ",
        ] {
            assert!(
                stderr.contains(spelt),
                "row {row}: the usage line names --record"
            );
        }
        assert!(
            stderr
                .trim_end()
                .ends_with(&format!("; apps: {}", TASKS.join(" | "))),
            "row {row}: the usage line names the ten served tasks"
        );
        assert!(!dir.exists(), "row {row}: no state directory is created");
    }
}

#[test]
fn tab_on_a_fresh_boot_moves_focus_to_the_back_button_alone() {
    let counter = Session::start("cc-tab", "counter");
    let answer = counter.accepted(&["press", "--key", "tab"]);
    assert!(
        answer.starts_with(
            "{\"settled\":true,\"added\":[],\"removed\":[],\"changed\":[{\"id\":\"back-btn\","
        ),
        "the diff adds and removes nothing and its first changed node is the back button"
    );
    assert!(
        answer.matches("\"id\":").count() == 1 && answer.matches("\"focused\":true").count() == 1,
        "the diff names one node, and it reads focused"
    );
    counter.stop();
}

#[test]
fn help_answers_the_tools_description_and_reaches_no_session() {
    let dir = state_dir("cc-help");
    clear(&dir);
    let rows: [&[&str]; 2] = [&["help"], &["help", "--session", text(&dir)]];
    for (row, args) in rows.into_iter().enumerate() {
        let ran = client(BINARY, args);
        assert_eq!(ran.status, Some(0), "row {row}: help ends accepted");
        assert!(
            ran.line() == describe(),
            "row {row}: stdout is the tool's description, {} bytes against {}",
            ran.line().len(),
            describe().len()
        );
        assert!(
            ran.stderr.is_empty(),
            "row {row}: stderr holds {} bytes",
            ran.stderr.len()
        );
        assert!(!dir.exists(), "row {row}: no state directory is created");
    }
    let named = client(BINARY, &["help", "--verb", "click"]);
    assert_eq!(named.status, Some(1), "an argument to help is refused");
    assert_eq!(remedied(named.line()), "malformed");
    assert!(
        !named.line().contains("--verb") && !named.line().contains("click"),
        "the refusal holds nothing the line named"
    );
}

/// Runs the binary as a client, `RUST_LOG` unset, with its stdout a pipe whose read end is
/// closed before the binary starts, for at most [`RUN_BOUND`]: its answer's write meets a closed
/// pipe. Nothing is read from its stdout.
fn with_stdout_closed(args: &[&str]) -> Ran {
    let (reader, writer) = std::io::pipe().expect("a pipe opens");
    drop(reader);
    let mut child = Command::new(BINARY)
        .args(args)
        .env_remove("RUST_LOG")
        .stdin(Stdio::null())
        .stdout(writer)
        .stderr(Stdio::piped())
        .spawn()
        .expect("the binary spawns");
    let stderr = drain(child.stderr.take().expect("stderr is piped"));
    let deadline = Instant::now() + RUN_BOUND;
    let status = loop {
        if let Some(status) = child.try_wait().expect("the binary can be waited on") {
            break status.code();
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    Ran {
        status,
        stdout: Vec::new(),
        stderr: stderr
            .join()
            .expect("the stderr reader ends")
            .expect("stderr is read to its end"),
    }
}

#[test]
fn a_closed_stdout_drops_the_answer_and_keeps_the_ending() {
    let help = with_stdout_closed(&["help"]);
    assert_eq!(help.status, Some(0), "help still ends accepted");
    let stderr = String::from_utf8_lossy(&help.stderr);
    assert!(
        !stderr.contains("panicked") && !help.stderr.contains(&0x1b),
        "help's stderr holds no panic and no ESC byte, {} bytes",
        help.stderr.len()
    );

    let dir = state_dir("cc-closed");
    clear(&dir);
    let snapshot = with_stdout_closed(&["snapshot", "--session", text(&dir)]);
    assert_eq!(
        snapshot.status,
        Some(3),
        "a command with no session still ends a session error"
    );
    assert!(
        snapshot.stderr == format!("{}\n", SessionError::NoSession).as_bytes(),
        "stderr is the error's fixed message alone, {} bytes",
        snapshot.stderr.len()
    );
    assert!(!dir.exists(), "no state directory is created");
}

#[cfg(target_os = "linux")]
#[test]
fn a_state_directory_of_94_bytes_holds_a_session_and_one_of_95_is_refused_with_its_bound() {
    a_state_directory_at_the_bound_holds_a_session_and_one_byte_more_is_refused(94);
}

#[cfg(not(target_os = "linux"))]
#[test]
fn a_state_directory_of_90_bytes_holds_a_session_and_one_of_91_is_refused_with_its_bound() {
    a_state_directory_at_the_bound_holds_a_session_and_one_byte_more_is_refused(90);
}

/// A state directory given in `bound` bytes starts a session and stops it; one byte more is a
/// session error whose message states the bound and holds no path.
fn a_state_directory_at_the_bound_holds_a_session_and_one_byte_more_is_refused(bound: usize) {
    use std::path::{Path, PathBuf};
    use std::process::Command;

    let base = Path::new(env!("CARGO_TARGET_TMPDIR"));
    // A path as given: absolute when the target dir leaves room for a name, else relative to the
    // child's working directory, which counts its own bytes alone.
    let at = |length: usize| -> (PathBuf, String) {
        let prefix = format!("{}/", text(base));
        let given = if prefix.len() + 8 <= length {
            format!("{prefix}{}", "b".repeat(length - prefix.len()))
        } else {
            "b".repeat(length)
        };
        (base.join(&given), given)
    };
    let run = |args: &[&str]| {
        let mut command = Command::new(BINARY);
        command.args(args).current_dir(base).env_remove("RUST_LOG");
        common::run(command)
    };

    let (dir, given) = at(bound);
    assert_eq!(given.len(), bound);
    clear(&dir);
    let mut start_cmd = Command::new(BINARY);
    start_cmd
        .args(["start", "counter", "--session", &given])
        .current_dir(base)
        .env_remove("RUST_LOG");
    let (ran, _started) = run_guarded(start_cmd, dir.clone());
    assert_eq!(ran.status, Some(0), "a {bound}-byte state directory starts");
    let ran = run(&["stop", "--session", &given]);
    assert_eq!(ran.status, Some(0), "and stops");
    assert!(!dir.exists(), "stop leaves no state directory");

    let (dir, given) = at(bound + 1);
    assert_eq!(given.len(), bound + 1);
    clear(&dir);
    let ran = run(&["start", "counter", "--session", &given]);
    assert_eq!(
        ran.status,
        Some(3),
        "a {}-byte state directory is a session error",
        bound + 1
    );
    let error = SessionError::StateDirTooLong;
    assert!(
        ran.line() == error.to_json(),
        "stdout is the error for a state directory too long"
    );
    let message = string_at(ran.line(), "message").expect("the error holds its message");
    assert!(
        message.contains(&format!("at most {bound} bytes")),
        "the message names the bound"
    );
    assert!(!message.contains(&given), "the message holds no path");
    assert!(
        string_at(ran.line(), "remedy").as_deref() == Some(error.remedy()),
        "the error names its remedy"
    );
    assert!(
        ran.stderr == format!("{error}\n").as_bytes(),
        "stderr is the error's fixed message"
    );
    assert!(!dir.exists(), "no state directory is created");
}

type Fonts = std::sync::Arc<std::sync::Mutex<parley::FontContext>>;

/// A widget painting a clip layer, a fill, a stroke and a glyph run shaped from the document's
/// own fonts, then the pop.
struct SevenCanvas {
    fonts: Option<Fonts>,
    layouts: parley::LayoutContext<()>,
}

impl dioxus_native::Widget for SevenCanvas {
    fn fonts(&mut self, fonts: &Fonts) {
        self.fonts = Some(std::sync::Arc::clone(fonts));
    }

    fn paint(
        &mut self,
        _ctx: &mut dyn anyrender::RenderContext,
        _styles: &blitz_dom::node::ComputedStyles,
        width: u32,
        height: u32,
        _scale: f64,
    ) -> anyrender::Scene {
        use anyrender::{AntiAliasing, PaintScene as _};
        use peniko::kurbo::{Affine, Circle, Rect, Stroke, Vec2};
        use peniko::{Color, Fill};

        let mut scene = anyrender::Scene::new();
        let bounds = Rect::new(0.0, 0.0, f64::from(width), f64::from(height));
        scene.push_clip_layer(Fill::NonZero, Affine::IDENTITY, &bounds);
        scene.fill(
            Fill::NonZero,
            Affine::IDENTITY,
            Color::from_rgb8(200, 220, 240),
            None,
            &Rect::new(4.0, 4.0, 40.0, 30.0),
            AntiAliasing::Enabled,
        );
        scene.stroke(
            &Stroke::new(1.5),
            Affine::IDENTITY,
            Color::from_rgb8(0, 0, 0),
            None,
            &Circle::new((80.0, 40.0), 20.0),
            AntiAliasing::Enabled,
        );
        if let Some(fonts) = self.fonts.clone() {
            let mut fonts = fonts.lock().expect("the font context is not poisoned");
            let mut builder = self.layouts.ranged_builder(&mut fonts, "Go", 1.0, true);
            builder.push_default(parley::StyleProperty::FontSize(14.0));
            builder.push_default(parley::GenericFamily::SansSerif);
            let mut layout = builder.build("Go");
            layout.break_all_lines(None);
            for line in layout.lines() {
                for item in line.items() {
                    if let parley::PositionedLayoutItem::GlyphRun(glyphs) = item {
                        let run = glyphs.run();
                        scene.draw_glyphs(
                            run.font(),
                            run.font_size(),
                            anyrender::GlyphPixelSnap::Hinted,
                            &[],
                            Vec2::default(),
                            Fill::NonZero,
                            &anyrender::Paint::from(Color::from_rgb8(0, 0, 0)),
                            1.0,
                            Affine::translate((110.0, 20.0)),
                            None,
                            glyphs.positioned_glyphs().map(|g| anyrender::Glyph {
                                id: g.id as _,
                                x: g.x.round(),
                                y: g.y.round(),
                            }),
                            AntiAliasing::Enabled,
                        );
                    }
                }
            }
        }
        scene.pop_layer();
        scene
    }
}

/// This check's own canvas page: one keyed canvas painted from Rust.
fn seven_canvas_page() -> dioxus_native::prelude::Element {
    use dioxus_native::prelude::*;
    let canvas = use_hook(|| {
        dioxus_native::CustomWidgetAttr::new(SevenCanvas {
            fonts: None,
            layouts: parley::LayoutContext::new(),
        })
    });
    rsx! {
        object {
            id: "seven-canvas",
            style: "display: block; width: 200px; height: 80px;",
            "data": canvas,
        }
    }
}

/// The state directory the canvas page's test host serves.
const CANVAS_DIR: &str = "cc-canvas";

#[test]
#[ignore = "spawned as the session host by canvas_answers_one_line_through_the_binary"]
fn canvas_host() {
    let session = escher_driver::Session::start("canvas", || {
        stand::boot_alone(seven_canvas_page, || (), stand::options(true))
    })
    .expect("canvas is a label");
    escher_driver::serve(&state_dir(CANVAS_DIR), session, Duration::from_secs(120))
        .expect("the host serves until it is stopped");
}

#[test]
fn canvas_answers_one_line_through_the_binary() {
    let dir = state_dir(CANVAS_DIR);
    clear(&dir);
    let mut host_command =
        Command::new(std::env::current_exe().expect("the test binary has a path"));
    host_command
        .args(["--ignored", "--exact", "canvas_host", "--nocapture"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let started = escher_driver::start(&dir, host_command, Duration::from_secs(60))
        .expect("the canvas host starts");
    let mut host = common::Host(started.child);
    let run = |args: &[&str]| {
        let mut line = args.to_vec();
        line.extend(["--session", text(&dir)]);
        client(BINARY, &line)
    };
    let rows: [(&[&str], &[&str]); 3] = [
        (
            &["canvas", "--id", "seven-canvas"],
            &["canvas", "width", "height", "kinds", "depth", "digest"],
        ),
        (
            &["canvas", "--id", "seven-canvas", "--full"],
            &["canvas", "text", "fonts", "images"],
        ),
        (
            &["canvas", "--id", "seven-canvas", "--full", "--part", "1"],
            &["canvas", "text", "fonts", "images", "part", "parts"],
        ),
    ];
    for (row, (args, stated)) in rows.into_iter().enumerate() {
        let ran = run(args);
        assert_eq!(ran.status, Some(0), "row {row}: the read ends accepted");
        assert!(ran.stderr.is_empty(), "row {row}: nothing on stderr");
        assert!(keys(ran.line()) == stated, "row {row}: the answer's keys");
    }
    let ran = run(&["canvas"]);
    assert_eq!(ran.status, Some(1), "a canvas with no id ends refused");
    assert_eq!(remedied(ran.line()), "malformed");
    assert!(ran.stderr.is_empty(), "a refusal writes nothing to stderr");
    assert!(escher_driver::stop(&dir).is_ok(), "the canvas host stops");
    assert_eq!(
        host.exit_code(),
        Some(0),
        "the canvas host exits 0 after stop"
    );

    let counter = Session::start("cc-canvas-c", "counter");
    let answer = counter.accepted(&["canvas", "--id", "counter-increment"]);
    assert!(
        answer.starts_with(r#"{"canvas":false,"#),
        "a button holds no canvas"
    );
    counter.stop();
}

#[test]
fn circle_drawer_and_node_graph_run_through_the_binary() {
    let cd = Session::start("cc-cd", "circle-drawer");
    cd.accepted(&["click", "--id", "circle-canvas"]);
    cd.accepted(&["advance", "--ms", "1000"]);
    let cd_snap1 =
        string_at(&cd.accepted(&["snapshot"]), "text").expect("circle-drawer snapshot holds text");
    assert!(
        cd_snap1.contains(r#"Image "Circle 1, 40 px" id="circle-canvas///c1""#),
        "circle-drawer snapshot lists the created circle virtual node"
    );
    cd.accepted(&["click", "--id", "circle-canvas///c1"]);
    let cd_snap2 = string_at(&cd.accepted(&["snapshot"]), "text")
        .expect("circle-drawer second snapshot holds text");
    assert!(
        cd_snap2.contains(r#"Image "Circle 1, 40 px" id="circle-canvas///c1" enabled selected"#),
        "clicking the circle virtual node selects it"
    );
    let cd_canvas = cd.accepted(&["canvas", "--id", "circle-canvas"]);
    assert!(
        cd_canvas.starts_with(r#"{"canvas":true,"#),
        "circle-drawer canvas answers canvas:true"
    );
    cd.stop();

    let ng = Session::start("cc-ng", "node-graph");
    let ng_snap0 =
        string_at(&ng.accepted(&["snapshot"]), "text").expect("node-graph snapshot holds text");
    assert!(
        ng_snap0.contains("ng-canvas///node-src") && ng_snap0.contains("wires=3"),
        "node-graph snapshot lists its source virtual node and three wires"
    );
    ng.accepted(&[
        "drag",
        "--id",
        "ng-canvas///port-src-out",
        "--to",
        "ng-canvas///port-merge-in-b",
    ]);
    ng.accepted(&["click", "--id", "ng-zoom-in"]);
    let ng_snap1 = string_at(&ng.accepted(&["snapshot"]), "text")
        .expect("node-graph updated snapshot holds text");
    assert!(
        ng_snap1.contains(r#"Unknown "nodes=4 wires=4 "#)
            && ng_snap1.contains(r#" zoom=1.25" id="ng-status""#),
        "dragging ports adds a fourth wire and zoom-in sets zoom=1.25"
    );
    let ng_canvas = ng.accepted(&["canvas", "--id", "ng-canvas"]);
    assert!(
        ng_canvas.starts_with(r#"{"canvas":true,"#),
        "node-graph canvas answers canvas:true"
    );
    ng.stop();
}

#[test]
fn wgpu_scene_runs_through_the_binary() {
    let adapters = blitz_test_harness::enumerate_headless_adapters(
        blitz_test_harness::BackendMask::PRIMARY,
        blitz_test_harness::DEFAULT_DEVICE_TIMEOUT,
    )
    .expect("adapter enumeration succeeds");

    let ws = Session::start("cc-ws", "wgpu-scene");
    let snap0 = string_at(&ws.accepted(&["snapshot"]), "text")
        .expect("wgpu-scene initial snapshot holds text");
    assert!(
        snap0.contains("ws-viewport///item-beacon")
            && snap0.contains("ws-viewport///item-prism")
            && snap0.contains("ws-viewport///item-gate")
            && snap0.contains("items=3 selected=item-beacon mode=day pan=(0,0) zoom=1.00"),
        "wgpu-scene boot snapshot lists all 3 virtual nodes and deterministic status"
    );
    assert_eq!(
        ws.accepted(&["lint"]),
        r#"{"findings":[]}"#,
        "wgpu-scene boots with zero lint findings"
    );
    let actions = ws.accepted(&["actions"]);
    assert!(
        actions.contains(r#""id":"ws-viewport""#)
            && actions.contains(r#""id":"ws-viewport///item-beacon""#)
            && actions.contains(r#""id":"ws-select-next""#),
        "wgpu-scene actions list viewport, virtual nodes, and controls"
    );
    let graph = ws.accepted(&["graph"]);
    assert!(
        graph.contains(r#""name":"revision""#) && graph.contains(r#""id":"ws-viewport""#),
        "wgpu-scene graph exposes revision state and viewport"
    );
    let layout = ws.accepted(&["layout", "--id", "ws-viewport///item-beacon"]);
    assert!(
        layout.starts_with(r#"{"id":"ws-viewport///item-beacon","#),
        "wgpu-scene layout explains virtual node bounds"
    );

    ws.accepted(&["click", "--id", "ws-viewport///item-prism"]);
    ws.accepted(&[
        "drag",
        "--id",
        "ws-viewport///item-beacon",
        "--dx",
        "24",
        "--dy",
        "36",
    ]);
    ws.accepted(&["click", "--id", "ws-zoom-in"]);
    ws.accepted(&["click", "--id", "ws-toggle-mode"]);
    ws.accepted(&["click", "--id", "ws-viewport"]);
    ws.accepted(&["press", "--key", "end"]);
    let snap1 = string_at(&ws.accepted(&["snapshot"]), "text")
        .expect("wgpu-scene updated snapshot holds text");
    assert!(
        snap1.contains("mode=dusk") && snap1.contains("zoom=1.25"),
        "wgpu-scene interactions update mode and zoom in snapshot"
    );

    if adapters.is_empty() {
        assert_eq!(
            ws.refused(&["canvas", "--id", "ws-viewport"]),
            "render-failed"
        );
        assert_eq!(ws.refused(&["screenshot"]), "render-failed");
        assert_eq!(
            ws.refused(&["screenshot", "--id", "ws-viewport"]),
            "render-failed"
        );
    } else {
        let canvas = ws.accepted(&["canvas", "--id", "ws-viewport"]);
        assert!(
            canvas.starts_with(r#"{"canvas":true,"#)
                && canvas.contains(r#""wgpu":{"#)
                && canvas.contains(r#""format":"rgba8-unorm""#)
                && canvas.contains(r#""width":696,"height":396,"#)
                && canvas.contains(r#""passes":1,"draws":6,"non_blank":true}"#),
            "live wgpu-scene canvas returns tracked host-sterile wgpu metadata"
        );
        let full_shot = ws.accepted(&["screenshot"]);
        assert_eq!(number(&full_shot, "width"), Some(800));
        assert_eq!(number(&full_shot, "height"), Some(600));
        let vp_shot = ws.accepted(&["screenshot", "--id", "ws-viewport"]);
        assert_eq!(number(&vp_shot, "width"), Some(700));
        assert_eq!(number(&vp_shot, "height"), Some(400));
    }
    ws.stop();

    // Record a portable interaction flow and verify `coverage wgpu-scene <check>`.
    let kept = state_dir("cc-ws-rec");
    let _ = std::fs::remove_dir_all(&kept);
    let dir = state_dir("cc-ws-cov");
    clear(&dir);
    let (ran, started) = start_guarded(
        BINARY,
        &[
            "start",
            "wgpu-scene",
            "--session",
            text(&dir),
            "--record",
            text(&kept),
        ],
        dir.clone(),
    );
    assert_eq!(ran.status, Some(0), "wgpu-scene recording start accepted");
    let rec = Session { started };
    rec.accepted(&["click", "--id", "ws-select-next"]);
    rec.accepted(&["click", "--id", "ws-toggle-mode"]);
    rec.accepted(&[
        "drag",
        "--id",
        "ws-viewport///item-beacon",
        "--dx",
        "16",
        "--dy",
        "12",
    ]);
    rec.accepted(&["click", "--id", "ws-zoom-in"]);
    rec.accepted(&["click", "--id", "ws-zoom-out"]);
    rec.accepted(&["click", "--id", "ws-reset"]);
    rec.accepted(&["press", "--key", "tab"]);
    rec.accepted(&["press", "--key", "end"]);
    rec.stop();

    let check = kept.join("check-1.json");
    let cov = client(BINARY, &["coverage", "wgpu-scene", text(&check)]);
    assert_eq!(cov.status, Some(0), "wgpu-scene coverage ends accepted");
    assert!(
        cov.stderr.is_empty(),
        "wgpu-scene coverage writes no stderr"
    );
    assert!(
        cov.line().ends_with(r#""checks":1,"held":1}"#),
        "wgpu-scene recorded check holds on coverage replay"
    );
    assert!(
        !cov.line()
            .contains(r#"{"id":"ws-select-next","event":"click"}"#)
            && !cov
                .line()
                .contains(r#"{"id":"ws-viewport","event":"keydown"}"#),
        "exercised handlers are not listed as unexercised"
    );
    let _ = std::fs::remove_dir_all(&kept);
}
