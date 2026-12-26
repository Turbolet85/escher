//! The `escher-session` host, its telemetry sink installed, writes nothing a command handled to
//! stderr at `RUST_LOG=trace`: no stable element id, no accessible name, no typed text and no
//! image byte — while a hosted `snapshot`, `click`, `type`, two `screenshot`s, the whole
//! screen and one element, a `lint`, a `snapshot` of part 1, a `graph`, an `actions`, a
//! `layout`, a `canvas` (summary and full), and `drag` (offset, `to`, and refused) run on it — and no component or registered state
//! name the graph answered, no id the actions read listed, no key of the layout answer, no
//! key or digest of the canvas answer, and no unknown refused target id; and each call it runs leaves
//! exactly one command-span line there. Guards a measured leak: the sink printed records from
//! third-party targets as written, which put every author key of the screen on stderr at
//! `debug` and each row's name and each label's text at `trace`. The check reads the host as
//! its own build makes it; the workspace build compiles the engine's tracing call sites in, and
//! the same check is run on that host too. The flow runs once more on a host keeping its session
//! as a check (`--record`): its stderr then holds neither the recording directory's name nor
//! any digest the check keeps, and its command-span lines are as many as without. The clients
//! of a session `start --record` launched, each run at `RUST_LOG=trace` — `start`, a `type`, a
//! `snapshot`, a `snapshot` of part 1, a `lint`, `canvas` (summary and full), `drag` (offset and
//! `to`), and `stop` — write to their own stderr no id, no
//! name, no typed text, no recording directory's path and nothing the kept check holds; the
//! host `start` spawns has its streams closed, so this reads the clients alone. And a host
//! serving Cells, whose screen reads in parts, writes to stderr at `RUST_LOG=trace` none of part
//! 2's ids and not the name a `type` committed to one of its cells while it answers that part. A
//! host serving the flight booker writes none of the flight type's option ids, names or values
//! while a `click` opens its list, another chooses a row by id, and a third opens it for an
//! `escape` to close. A coverage run (`coverage crud <check>`) over a CRUD session kept through the
//! binary writes to its stderr at `RUST_LOG=trace` no id, no name, none of the ids its answer
//! lists, no typed text, no recording directory's path and nothing the check keeps. A host serving
//! the order page, driven through a failing Submit, a Retry, a good Submit and Export, writes to
//! stderr at `RUST_LOG=trace` neither the page's logged message nor its quantity rule, and the
//! Export panic's payload only on std's own panic line.

#![cfg(not(target_arch = "wasm32"))]

mod common;

#[cfg(unix)]
const BINARY: &str = env!("CARGO_BIN_EXE_escher-session");

/// The text a hosted `type` types: synthetic, and no part of any id or name.
#[cfg(unix)]
const SENTINEL: &str = "Typed-Sentinel-71kWzq";

#[cfg(unix)]
#[test]
fn the_host_logs_no_id_no_name_and_no_typed_text_at_trace() {
    host_flow("hl-trace", false);
}

#[cfg(unix)]
#[test]
fn a_recording_host_logs_nothing_of_its_check_at_trace() {
    host_flow("hl-rec", true);
}

#[cfg(unix)]
#[test]
fn a_recording_sessions_clients_log_nothing_of_it_at_trace() {
    use std::process::Command;

    use common::{
        Needles, Ran, clear, found, occurrences, recorded_needles, run, run_guarded, stand_needles,
        state_dir, text,
    };

    let Needles { ids, names } = stand_needles(SENTINEL);
    let dir = state_dir("hl-client");
    clear(&dir);
    let kept = state_dir("hl-client-rec");
    let _ = std::fs::remove_dir_all(&kept);

    // One client run of the binary at `RUST_LOG=trace`, its arguments as given.
    let client = |args: &[&str]| -> Ran {
        let mut command = Command::new(BINARY);
        command.args(args).env("RUST_LOG", "trace");
        run(command)
    };
    let mut stderr = Vec::new();
    let mut ended = |step: usize, ran: Ran| -> String {
        assert_eq!(ran.status, Some(0), "client {step} ends accepted");
        let line = ran.line().to_string();
        stderr.extend_from_slice(&ran.stderr);
        line
    };

    let mut start_cmd = Command::new(BINARY);
    start_cmd
        .args([
            "start",
            "crud",
            "--record",
            text(&kept),
            "--session",
            text(&dir),
        ])
        .env("RUST_LOG", "trace");
    let (start_ran, _guard) = run_guarded(start_cmd, dir.clone());
    let started = ended(0, start_ran);
    assert!(!started.contains("\"pid\""), "start JSON omits pid");
    let calls: [&[&str]; 9] = [
        &["type", "--id", "crud-name", "--text", SENTINEL],
        &["snapshot"],
        &["snapshot", "--part", "1"],
        &["lint"],
        &["canvas", "--id", "crud-list"],
        &["canvas", "--id", "crud-list", "--full"],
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
        &[
            "drag",
            "--id",
            "crud-list",
            "--to",
            "crud-create",
            "--steps",
            "3",
        ],
        &["stop"],
    ];
    let answers: Vec<String> = calls
        .iter()
        .enumerate()
        .map(|(index, args)| {
            let mut line = args.to_vec();
            line.extend(["--session", text(&dir)]);
            ended(index + 1, client(&line))
        })
        .collect();
    assert!(
        answers[0].contains(SENTINEL) && ids.iter().all(|id| answers[1].contains(id.as_str())),
        "the answers hold the typed text and the screen's ids"
    );
    assert!(
        answers[3].starts_with(r#"{"findings":["#),
        "the lint's answer holds its findings"
    );
    assert!(
        answers[4].starts_with(r#"{"canvas":false,"#)
            && answers[5].starts_with(r#"{"canvas":false,"#),
        "the canvas answers hold their non-canvas reading"
    );
    assert!(
        answers[6].starts_with(r#"{"settled":true,"#)
            && answers[7].starts_with(r#"{"settled":true,"#),
        "the drag answers settled"
    );
    assert!(!dir.exists(), "stop leaves no state directory");

    // A failure names a kind and a count only: what the session handled is ids and names.
    let stderr = String::from_utf8_lossy(&stderr);
    let lines = stderr.lines().count();
    let (ids_found, names_found) = (found(&stderr, &ids), found(&stderr, &names));
    let sentinels = stderr.matches(SENTINEL).count();
    let paths = occurrences(
        &stderr,
        &[
            text(&kept).to_string(),
            text(&dir).to_string(),
            "session.sock".to_string(),
        ],
    );
    let auth_leaks = occurrences(
        &stderr,
        &[
            "pid=".to_string(),
            "uid=".to_string(),
            "peer_uid".to_string(),
            "euid".to_string(),
        ],
    );
    let recorded = recorded_needles(&kept);
    let recorded_found = occurrences(&stderr, &recorded);
    assert!(
        ids_found == 0
            && names_found == 0
            && sentinels == 0
            && paths == 0
            && auth_leaks == 0
            && recorded_found == 0,
        "{ids_found} of {} id needles, {names_found} of {} name needles, {sentinels} \
         occurrences of the typed text, {paths} path needles, {auth_leaks} uid/pid needles and \
         {recorded_found} of {} recording needles found in {lines} client stderr lines",
        ids.len(),
        names.len(),
        recorded.len()
    );
    let _ = std::fs::remove_dir_all(&kept);
}

#[cfg(unix)]
#[test]
fn a_coverage_run_logs_no_id_no_name_and_nothing_of_its_check_at_trace() {
    use std::process::Command;

    use common::{
        Needles, Ran, clear, client, coverage_needles, found, occurrences, recorded_needles, run,
        stand_needles, start_guarded, state_dir, text,
    };

    let Needles { ids, names } = stand_needles(SENTINEL);
    let listed = coverage_needles();
    let dir = state_dir("hl-cover");
    clear(&dir);
    let kept = state_dir("hl-cover-rec");
    let _ = std::fs::remove_dir_all(&kept);

    // A CRUD session kept as a check through the binary, its clients quiet.
    let session = |args: &[&str]| -> Ran {
        let mut line = args.to_vec();
        line.extend(["--session", text(&dir)]);
        client(BINARY, &line)
    };
    let (started, _guard) = start_guarded(
        BINARY,
        &[
            "start",
            "crud",
            "--record",
            text(&kept),
            "--session",
            text(&dir),
        ],
        dir.clone(),
    );
    assert_eq!(started.status, Some(0), "start ends accepted");
    for (step, args) in [
        &["type", "--id", "crud-name", "--text", SENTINEL][..],
        &["click", "--id", "crud-person-0"],
        &["stop"],
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(session(args).status, Some(0), "step {step} ends accepted");
    }
    let recorded = recorded_needles(&kept);
    let check = kept.join("check-1.json");

    // The coverage run, at `RUST_LOG=trace`.
    let mut command = Command::new(BINARY);
    command
        .args(["coverage", "crud", text(&check)])
        .env("RUST_LOG", "trace");
    let ran = run(command);
    assert_eq!(ran.status, Some(0), "the coverage run ends accepted");
    let answer = ran.line().to_string();
    assert!(
        answer.starts_with(r#"{"unexercised":["#)
            && listed
                .iter()
                .filter(|id| *id != "crud-name" && *id != "crud-person-0")
                .all(|id| answer.contains(&format!(r#""id":"{id}""#))),
        "the answer lists the handlers the check left"
    );

    // A failure names a kind and a count only: what the run handled is ids and names.
    let stderr = String::from_utf8_lossy(&ran.stderr);
    let lines = stderr.lines().count();
    let (ids_found, names_found) = (found(&stderr, &ids), found(&stderr, &names));
    let listed_found = found(&stderr, &listed);
    let sentinels = stderr.matches(SENTINEL).count();
    let paths = occurrences(&stderr, &[text(&kept).to_string()]);
    let recorded_found = occurrences(&stderr, &recorded);
    assert!(
        ids_found == 0
            && names_found == 0
            && listed_found == 0
            && sentinels == 0
            && paths == 0
            && recorded_found == 0,
        "{ids_found} of {} id needles, {names_found} of {} name needles, {listed_found} of {} \
         coverage needles, {sentinels} occurrences of the typed text, {paths} of the recording \
         directory's path and {recorded_found} of {} recording needles found in {lines} stderr \
         lines",
        ids.len(),
        names.len(),
        listed.len(),
        recorded.len()
    );
    let _ = std::fs::remove_dir_all(&kept);
}

#[cfg(unix)]
#[test]
fn a_cells_part_read_through_the_host_logs_no_id_and_no_name_at_trace() {
    use std::process::{Command, Stdio};
    use std::thread;
    use std::time::{Duration, Instant};

    use common::{Host, cells_needles, clear, drain, found, stamped_lines, state_dir};
    use escher_driver::{ArgValue, Call, attach, call, stop};

    const READY: Duration = Duration::from_secs(60);
    const EXIT: Duration = Duration::from_secs(10);
    const PART: usize = 2;

    // The needles are read from the part the host answers; the name is the one committed.
    let (ids, cell) = cells_needles(PART);
    let names = vec![SENTINEL.to_string()];

    let dir = state_dir("hl-cells");
    clear(&dir);
    let mut host = Host(
        Command::new(BINARY)
            .args(["serve", "cells", "--session"])
            .arg(&dir)
            .env("RUST_LOG", "trace")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the binary spawns"),
    );
    let stdout = drain(host.0.stdout.take().expect("stdout is piped"));
    let stderr = drain(host.0.stderr.take().expect("stderr is piped"));

    let deadline = Instant::now() + READY;
    let hello = loop {
        if let Ok(hello) = attach(&dir) {
            break hello;
        }
        let exited = host.0.try_wait().expect("the host can be waited on");
        assert!(exited.is_none(), "the host exited before it answered");
        assert!(
            Instant::now() < deadline,
            "the host answers within the bound"
        );
        thread::sleep(Duration::from_millis(10));
    };
    assert_eq!(hello.label, "cells");

    // A name committed into a cell of the part, then the part read. Each answer is checked for
    // what it must hold, so the absences read below are of things the host did handle.
    let text = |value: &str| ArgValue::Text(value.to_string());
    let calls = [
        Call {
            verb: "click".to_string(),
            args: vec![("id".to_string(), text(&cell))],
        },
        Call {
            verb: "type".to_string(),
            args: vec![
                ("id".to_string(), text("cell-input")),
                ("text".to_string(), text(SENTINEL)),
            ],
        },
        Call {
            verb: "press".to_string(),
            args: vec![("key".to_string(), text("enter"))],
        },
        Call {
            verb: "snapshot".to_string(),
            args: vec![(
                "part".to_string(),
                ArgValue::Number(i64::try_from(PART).expect("a small part")),
            )],
        },
    ];
    let answers: Vec<String> = calls
        .iter()
        .enumerate()
        .map(|(sent, call_sent)| {
            let answer = call(&dir, call_sent).expect("the host answers the call");
            assert!(answer.accepted, "call {sent} ran");
            answer.json
        })
        .collect();
    let part = &answers[3];
    let ids_answered = ids.iter().filter(|id| part.contains(id.as_str())).count();
    assert!(
        part.contains(&format!(",\"part\":{PART},")) && part.contains(SENTINEL),
        "the answer is the part, holding the committed name"
    );
    assert!(
        ids_answered == ids.len(),
        "the part's answer holds {ids_answered} of {} id needles",
        ids.len()
    );

    stop(&dir).expect("the session stops");
    let deadline = Instant::now() + EXIT;
    let status = loop {
        if let Some(status) = host.0.try_wait().expect("the host can be waited on") {
            break status;
        }
        assert!(Instant::now() < deadline, "the host exits after stop");
        thread::sleep(Duration::from_millis(10));
    };
    let stdout = stdout
        .join()
        .expect("the stdout reader ends")
        .expect("stdout is read to its end");
    let stderr = stderr
        .join()
        .expect("the stderr reader ends")
        .expect("stderr is read to its end");
    let stderr = String::from_utf8_lossy(&stderr);

    // A failure names a kind and a count only.
    assert_eq!(status.code(), Some(0), "the host exits 0 after stop");
    assert!(
        stdout.is_empty(),
        "the host wrote {} bytes to stdout",
        stdout.len()
    );
    assert!(!dir.exists(), "stop leaves no state directory");
    let lines = stamped_lines(&stderr);
    let command_spans = stderr
        .lines()
        .filter(|line| line.contains(" escher_driver ") && line.contains(" span=\"command\""))
        .count();
    assert_eq!(
        command_spans,
        calls.len(),
        "{command_spans} command-span lines for {} calls sent",
        calls.len()
    );
    let (ids_found, names_found) = (found(&stderr, &ids), found(&stderr, &names));
    assert!(
        ids_found == 0 && names_found == 0,
        "{ids_found} of {} id needles and {names_found} of {} name needles found in {lines} \
         stderr lines",
        ids.len(),
        names.len()
    );
}

#[cfg(unix)]
#[test]
fn a_select_list_opened_and_chosen_through_the_host_logs_no_option_at_trace() {
    use std::process::{Command, Stdio};
    use std::thread;
    use std::time::{Duration, Instant};

    use common::{Host, clear, drain, found, option_needles, stamped_lines, state_dir};
    use escher_driver::{ArgValue, Call, attach, call, stop};

    const READY: Duration = Duration::from_secs(60);
    const EXIT: Duration = Duration::from_secs(10);

    let needles = option_needles();
    let dir = state_dir("hl-popup");
    clear(&dir);
    let mut host = Host(
        Command::new(BINARY)
            .args(["serve", "flight-booker", "--session"])
            .arg(&dir)
            .env("RUST_LOG", "trace")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the binary spawns"),
    );
    let stdout = drain(host.0.stdout.take().expect("stdout is piped"));
    let stderr = drain(host.0.stderr.take().expect("stderr is piped"));

    let deadline = Instant::now() + READY;
    while attach(&dir).is_err() {
        let exited = host.0.try_wait().expect("the host can be waited on");
        assert!(exited.is_none(), "the host exited before it answered");
        assert!(
            Instant::now() < deadline,
            "the host answers within the bound"
        );
        thread::sleep(Duration::from_millis(10));
    }

    let id = |value: &str| vec![("id".to_string(), ArgValue::Text(value.to_string()))];
    let key = |value: &str| vec![("key".to_string(), ArgValue::Text(value.to_string()))];
    let calls = [
        ("click", id("flight-type")),
        ("click", id("flight-type-return")),
        ("snapshot", Vec::new()),
        ("click", id("flight-type")),
        ("press", key("escape")),
    ];
    let answers: Vec<String> = calls
        .iter()
        .enumerate()
        .map(|(sent, (verb, args))| {
            let sent_call = Call {
                verb: verb.to_string(),
                args: args.clone(),
            };
            let answer = call(&dir, &sent_call).expect("the host answers the call");
            assert!(answer.accepted, "call {sent} ran");
            answer.json
        })
        .collect();
    assert!(
        answers[0].contains("flight-type-return") && answers[2].contains("return"),
        "the answers hold the options the absences read below are of"
    );

    stop(&dir).expect("the session stops");
    let deadline = Instant::now() + EXIT;
    let status = loop {
        if let Some(status) = host.0.try_wait().expect("the host can be waited on") {
            break status;
        }
        assert!(Instant::now() < deadline, "the host exits after stop");
        thread::sleep(Duration::from_millis(10));
    };
    let stdout = stdout
        .join()
        .expect("the stdout reader ends")
        .expect("stdout is read to its end");
    let stderr = stderr
        .join()
        .expect("the stderr reader ends")
        .expect("stderr is read to its end");
    let stderr = String::from_utf8_lossy(&stderr);

    // A failure names a kind and a count only.
    assert_eq!(status.code(), Some(0), "the host exits 0 after stop");
    assert!(
        stdout.is_empty(),
        "the host wrote {} bytes to stdout",
        stdout.len()
    );
    let command_spans = stderr
        .lines()
        .filter(|line| line.contains(" escher_driver ") && line.contains(" span=\"command\""))
        .count();
    assert_eq!(
        command_spans,
        calls.len(),
        "{command_spans} command-span lines for {} calls sent",
        calls.len()
    );
    let lines = stamped_lines(&stderr);
    let needles_found = found(&stderr, &needles);
    assert!(
        needles_found == 0,
        "{needles_found} of {} option needles found in {lines} stderr lines",
        needles.len()
    );
}

#[cfg(unix)]
#[test]
fn the_order_page_served_at_trace_logs_neither_its_message_nor_its_rule() {
    use std::process::{Command, Stdio};
    use std::thread;
    use std::time::{Duration, Instant};

    use common::{Host, clear, drain, state_dir};
    use escher_driver::{ArgValue, Call, attach, call, stop};
    use seven_guis::tasks::order::{EXPORT_UNBUILT, ORDER_PLACED, QUANTITY_RULE};

    const READY: Duration = Duration::from_secs(60);
    const EXIT: Duration = Duration::from_secs(10);

    let dir = state_dir("hl-order");
    clear(&dir);
    let mut host = Host(
        Command::new(BINARY)
            .args(["serve", "order", "--session"])
            .arg(&dir)
            .env("RUST_LOG", "trace")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the binary spawns"),
    );
    let stdout = drain(host.0.stdout.take().expect("stdout is piped"));
    let stderr = drain(host.0.stderr.take().expect("stderr is piped"));

    let deadline = Instant::now() + READY;
    while attach(&dir).is_err() {
        let exited = host.0.try_wait().expect("the host can be waited on");
        assert!(exited.is_none(), "the host exited before it answered");
        assert!(
            Instant::now() < deadline,
            "the host answers within the bound"
        );
        thread::sleep(Duration::from_millis(10));
    }

    let id = |value: &str| vec![("id".to_string(), ArgValue::Text(value.to_string()))];
    let typed = vec![
        (
            "id".to_string(),
            ArgValue::Text("order-quantity".to_string()),
        ),
        ("text".to_string(), ArgValue::Text("12".to_string())),
    ];
    let calls = [
        ("click", id("order-submit")),
        ("click", id("order-retry")),
        ("type", typed),
        ("click", id("order-submit")),
        ("click", id("order-export")),
    ];
    let answers: Vec<String> = calls
        .iter()
        .enumerate()
        .map(|(sent, (verb, args))| {
            let sent_call = Call {
                verb: verb.to_string(),
                args: args.clone(),
            };
            let answer = call(&dir, &sent_call).expect("the host answers the call");
            assert!(answer.accepted, "call {sent} ran");
            answer.json
        })
        .collect();
    assert!(
        answers[0].contains(QUANTITY_RULE)
            && answers[3].contains(ORDER_PLACED)
            && answers[4].contains(EXPORT_UNBUILT),
        "the answers hold the texts the absences read below are of"
    );

    stop(&dir).expect("the session stops");
    let deadline = Instant::now() + EXIT;
    let status = loop {
        if let Some(status) = host.0.try_wait().expect("the host can be waited on") {
            break status;
        }
        assert!(Instant::now() < deadline, "the host exits after stop");
        thread::sleep(Duration::from_millis(10));
    };
    let stdout = stdout
        .join()
        .expect("the stdout reader ends")
        .expect("stdout is read to its end");
    let stderr = stderr
        .join()
        .expect("the stderr reader ends")
        .expect("stderr is read to its end");
    let stderr = String::from_utf8_lossy(&stderr);

    // A failure names a kind and a count only.
    assert_eq!(status.code(), Some(0), "the host exits 0 after stop");
    assert!(
        stdout.is_empty(),
        "the host wrote {} bytes to stdout",
        stdout.len()
    );
    let logged = stderr.matches(ORDER_PLACED).count();
    assert_eq!(logged, 0, "{logged} lines hold the logged message");
    let ruled = stderr.matches(QUANTITY_RULE).count();
    assert_eq!(ruled, 0, "{ruled} lines hold the quantity rule");
    // std's own hook, which the telemetry hook chains, prints a panic's payload on the line
    // after its `panicked at` line; nothing else may hold it.
    let lines: Vec<&str> = stderr.lines().collect();
    let payloads: Vec<usize> = (0..lines.len())
        .filter(|&at| lines[at].contains(EXPORT_UNBUILT))
        .collect();
    let off_std = payloads
        .iter()
        .filter(|&&at| at == 0 || !lines[at - 1].contains("panicked at"))
        .count();
    assert_eq!(
        payloads.len(),
        1,
        "{} lines hold the payload",
        payloads.len()
    );
    assert_eq!(off_std, 0, "{off_std} payload lines off std's panic line");
}

/// The host's flow at `RUST_LOG=trace` in the state directory `name`, keeping its session as a
/// check beside it when `record` is set.
#[cfg(unix)]
fn host_flow(name: &str, record: bool) {
    use std::process::{Command, Stdio};
    use std::thread;
    use std::time::{Duration, Instant};

    use common::{
        Host, Needles, actions_needles, canvas_needles, clear, drain, found, graph_needles,
        occurrences, recorded_needles, stamped_lines, stand_needles, state_dir, text as dir_text,
    };
    use escher_driver::{ArgValue, Call, attach, call, stop};

    const READY: Duration = Duration::from_secs(60);
    const EXIT: Duration = Duration::from_secs(10);

    // The needles are read from the screen the host serves.
    let Needles { ids, names } = stand_needles(SENTINEL);
    let graph = graph_needles();
    let listed = actions_needles();
    let canvased = canvas_needles();
    assert!(
        ids.iter().any(|id| id == "crud-surname"),
        "the screen's author keys are among the id needles"
    );

    let dir = state_dir(name);
    clear(&dir);
    let kept = state_dir(&format!("{name}-kept"));
    let _ = std::fs::remove_dir_all(&kept);
    let mut serve = Command::new(BINARY);
    serve.args(["serve", "crud", "--session"]).arg(&dir);
    if record {
        serve.arg("--record").arg(&kept);
    }
    let mut host = Host(
        serve
            .env("RUST_LOG", "trace")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the binary spawns"),
    );
    let stdout = drain(host.0.stdout.take().expect("stdout is piped"));
    let stderr = drain(host.0.stderr.take().expect("stderr is piped"));

    let deadline = Instant::now() + READY;
    let hello = loop {
        if let Ok(hello) = attach(&dir) {
            break hello;
        }
        let exited = host.0.try_wait().expect("the host can be waited on");
        assert!(exited.is_none(), "the host exited before it answered");
        assert!(
            Instant::now() < deadline,
            "the host answers within the bound"
        );
        thread::sleep(Duration::from_millis(10));
    };
    assert_eq!(hello.label, "crud");
    assert_eq!(hello.served, 0);

    // Fifteen calls run on the host's own instance (fourteen accepted, one refused). Each answer
    // is checked for what it must hold, so the absences read below are of things the host did
    // handle.
    const NOBODY: &str = "host-log-names-no-element";
    let text = |value: &str| ArgValue::Text(value.to_string());
    let calls: [(Call, bool); 15] = [
        (
            Call {
                verb: "snapshot".to_string(),
                args: Vec::new(),
            },
            true,
        ),
        (
            Call {
                verb: "click".to_string(),
                args: vec![("id".to_string(), text("crud-create"))],
            },
            true,
        ),
        (
            Call {
                verb: "type".to_string(),
                args: vec![
                    ("id".to_string(), text("crud-name")),
                    ("text".to_string(), text(SENTINEL)),
                ],
            },
            true,
        ),
        (
            Call {
                verb: "screenshot".to_string(),
                args: Vec::new(),
            },
            true,
        ),
        (
            Call {
                verb: "screenshot".to_string(),
                args: vec![("id".to_string(), text("crud-list"))],
            },
            true,
        ),
        (
            Call {
                verb: "lint".to_string(),
                args: Vec::new(),
            },
            true,
        ),
        (
            Call {
                verb: "snapshot".to_string(),
                args: vec![("part".to_string(), ArgValue::Number(1))],
            },
            true,
        ),
        (
            Call {
                verb: "graph".to_string(),
                args: Vec::new(),
            },
            true,
        ),
        (
            Call {
                verb: "actions".to_string(),
                args: Vec::new(),
            },
            true,
        ),
        (
            Call {
                verb: "layout".to_string(),
                args: vec![("id".to_string(), text("crud-list"))],
            },
            true,
        ),
        (
            Call {
                verb: "canvas".to_string(),
                args: vec![("id".to_string(), text("crud-list"))],
            },
            true,
        ),
        (
            Call {
                verb: "canvas".to_string(),
                args: vec![
                    ("id".to_string(), text("crud-list")),
                    ("full".to_string(), ArgValue::Flag(true)),
                ],
            },
            true,
        ),
        (
            Call {
                verb: "drag".to_string(),
                args: vec![
                    ("id".to_string(), text("crud-list")),
                    ("dx".to_string(), ArgValue::Number(10)),
                    ("dy".to_string(), ArgValue::Number(10)),
                    ("steps".to_string(), ArgValue::Number(3)),
                ],
            },
            true,
        ),
        (
            Call {
                verb: "drag".to_string(),
                args: vec![
                    ("id".to_string(), text("crud-list")),
                    ("to".to_string(), text("crud-create")),
                    ("steps".to_string(), ArgValue::Number(3)),
                ],
            },
            true,
        ),
        (
            Call {
                verb: "drag".to_string(),
                args: vec![
                    ("id".to_string(), text("crud-list")),
                    ("to".to_string(), text(NOBODY)),
                    ("steps".to_string(), ArgValue::Number(3)),
                ],
            },
            false,
        ),
    ];
    let answers: Vec<String> = calls
        .iter()
        .enumerate()
        .map(|(sent, (call_sent, expected_accepted))| {
            let answer = call(&dir, call_sent).expect("the host answers the call");
            assert_eq!(
                answer.accepted, *expected_accepted,
                "call {sent} acceptance matched expectation"
            );
            answer.json
        })
        .collect();
    let ids_answered = ids
        .iter()
        .filter(|id| answers[0].contains(id.as_str()))
        .count();
    assert!(
        ids_answered == ids.len(),
        "the snapshot's answer holds {ids_answered} of {} id needles",
        ids.len()
    );
    assert!(
        answers[2].contains(SENTINEL),
        "the answer to the type holds the typed text as the control's value"
    );
    // The first 64 characters of each shot's base64: the image as it crosses.
    let images: Vec<String> = answers[3..5]
        .iter()
        .map(|answer| {
            let (_, png) = answer
                .split_once("\"png\":\"")
                .expect("a shot's answer holds its png");
            png.chars().take(64).collect()
        })
        .collect();
    assert!(
        images.iter().all(|image| image.len() == 64),
        "each shot's answer holds an image"
    );
    assert!(
        answers[5].starts_with(r#"{"findings":["#),
        "the lint's answer holds its findings"
    );
    assert!(
        answers[6].ends_with(r#","part":1,"parts":1}"#)
            && ids.iter().all(|id| answers[6].contains(id.as_str())),
        "the part's answer holds the screen as its one part"
    );
    assert!(
        graph
            .iter()
            .all(|needle| answers[7].contains(&format!("\"{needle}\""))),
        "the graph's answer holds its component and state names"
    );
    assert!(
        listed
            .iter()
            .all(|needle| answers[8].contains(&format!("\"{needle}\""))),
        "the actions answer holds its listed ids"
    );
    const LAYOUT_KEYS: [&str; 3] = ["laid_out", "placed", "shifts"];
    assert!(
        answers[9].starts_with(r#"{"id":"crud-list","bounds":{"#)
            && LAYOUT_KEYS
                .iter()
                .all(|key| answers[9].contains(&format!("\"{key}\""))),
        "the layout answer holds its element's reading"
    );
    assert!(
        canvased[..2]
            .iter()
            .chain(&canvased[3..])
            .all(|needle| answers[10].contains(needle.as_str()))
            && answers[11].contains(canvased[2].as_str()),
        "the canvas answers hold their keys and the summary its digest"
    );
    assert!(
        answers[12].starts_with(r#"{"settled":true,"#)
            && answers[13].starts_with(r#"{"settled":true,"#),
        "the drag answers settled"
    );

    stop(&dir).expect("the session stops");

    let deadline = Instant::now() + EXIT;
    let status = loop {
        if let Some(status) = host.0.try_wait().expect("the host can be waited on") {
            break status;
        }
        assert!(Instant::now() < deadline, "the host exits after stop");
        thread::sleep(Duration::from_millis(10));
    };
    let stdout = stdout
        .join()
        .expect("the stdout reader ends")
        .expect("stdout is read to its end");
    let stderr = stderr
        .join()
        .expect("the stderr reader ends")
        .expect("stderr is read to its end");
    let stderr = String::from_utf8_lossy(&stderr);

    // A failure names a kind and a count only: what the host wrote is ids and names, and a
    // failing run's output is kept in logs that outlive it.
    assert_eq!(status.code(), Some(0), "the host exits 0 after stop");
    assert!(
        stdout.is_empty(),
        "the host wrote {} bytes to stdout",
        stdout.len()
    );
    assert!(!dir.exists(), "stop leaves no state directory");

    let lines = stamped_lines(&stderr);

    // One line per call the host ran: the command span, closed, under the driver's target.
    let command_spans = stderr
        .lines()
        .filter(|line| line.contains(" escher_driver ") && line.contains(" span=\"command\""))
        .count();
    assert_eq!(
        command_spans,
        calls.len(),
        "{command_spans} command-span lines for {} calls sent",
        calls.len()
    );

    let (ids_found, names_found) = (found(&stderr, &ids), found(&stderr, &names));
    let graph_found = found(&stderr, &graph);
    let listed_found = found(&stderr, &listed);
    let canvas_found = found(&stderr, &canvased);
    let sentinels = stderr.matches(SENTINEL).count();
    let nobodies = stderr.matches(NOBODY).count();
    let image_bytes = occurrences(&stderr, &images);
    let layout_keys: usize = LAYOUT_KEYS
        .iter()
        .map(|key| stderr.matches(&format!("\"{key}\"")).count())
        .sum();
    let host_leaks = occurrences(
        &stderr,
        &[
            dir_text(&dir).to_string(),
            "session.sock".to_string(),
            "pid=".to_string(),
            "uid=".to_string(),
            "peer_uid".to_string(),
            "euid".to_string(),
        ],
    );
    assert!(
        layout_keys == 0 && host_leaks == 0,
        "{layout_keys} occurrences of a layout answer's key and {host_leaks} uid/pid/path needles \
         found in {lines} stderr lines"
    );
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

    assert!(
        kept.exists() == record,
        "a check is kept exactly when recording"
    );
    if record {
        let recorded = recorded_needles(&kept);
        let recorded_found = found(&stderr, &recorded);
        assert!(
            recorded_found == 0,
            "{recorded_found} of {} recording needles found in {lines} stderr lines",
            recorded.len()
        );
        let _ = std::fs::remove_dir_all(&kept);
    }
}

#[cfg(unix)]
#[test]
fn served_canvas_apps_log_no_virtual_node_id_or_name_at_trace() {
    use std::process::{Command, Stdio};
    use std::thread;
    use std::time::{Duration, Instant};

    use common::{Host, clear, drain, found, stamped_lines, state_dir};
    use escher_driver::{ArgValue, Call, attach, call, stop};

    const READY: Duration = Duration::from_secs(60);

    let text = |value: &str| ArgValue::Text(value.to_string());
    let run_app = |dir_name: &str, app: &str, calls: &[Call], needles: &[&str]| -> Vec<String> {
        let dir = state_dir(dir_name);
        clear(&dir);
        let mut host = Host(
            Command::new(BINARY)
                .args(["serve", app, "--session"])
                .arg(&dir)
                .env("RUST_LOG", "trace")
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .expect("the binary spawns"),
        );
        let stdout = drain(host.0.stdout.take().expect("stdout is piped"));
        let stderr = drain(host.0.stderr.take().expect("stderr is piped"));

        let deadline = Instant::now() + READY;
        while attach(&dir).is_err() {
            let exited = host.0.try_wait().expect("the host can be waited on");
            assert!(
                exited.is_none(),
                "{app}: the host exited before it answered"
            );
            assert!(
                Instant::now() < deadline,
                "{app}: the host answers within the bound"
            );
            thread::sleep(Duration::from_millis(10));
        }

        let answers: Vec<String> = calls
            .iter()
            .enumerate()
            .map(|(sent, call_sent)| {
                let answer = call(&dir, call_sent).expect("the host answers the call");
                assert!(answer.accepted, "{app}: call {sent} ran");
                answer.json
            })
            .collect();

        stop(&dir).expect("the session stops");
        assert_eq!(
            host.exit_code(),
            Some(0),
            "{app}: the host exits 0 after stop"
        );
        let stdout = stdout
            .join()
            .expect("the stdout reader ends")
            .expect("stdout is read to its end");
        let stderr = stderr
            .join()
            .expect("the stderr reader ends")
            .expect("stderr is read to its end");
        let stderr = String::from_utf8_lossy(&stderr);

        assert!(
            stdout.is_empty(),
            "{app}: the host wrote {} bytes to stdout",
            stdout.len()
        );
        assert!(!dir.exists(), "{app}: stop leaves no state directory");
        let lines = stamped_lines(&stderr);
        let command_spans = stderr
            .lines()
            .filter(|line| line.contains(" escher_driver ") && line.contains(" span=\"command\""))
            .count();
        assert_eq!(
            command_spans,
            calls.len(),
            "{app}: {command_spans} command-span lines for {} calls sent",
            calls.len()
        );
        let needle_strings: Vec<String> = needles.iter().map(|s| (*s).to_string()).collect();
        let leaked = found(&stderr, &needle_strings);
        assert!(
            leaked == 0,
            "{app}: {leaked} of {} virtual-node needles found in {lines} stderr lines",
            needle_strings.len()
        );
        answers
    };

    let cd_calls = [
        Call {
            verb: "click".to_string(),
            args: vec![("id".to_string(), text("circle-canvas"))],
        },
        Call {
            verb: "advance".to_string(),
            args: vec![("ms".to_string(), ArgValue::Number(1000))],
        },
        Call {
            verb: "snapshot".to_string(),
            args: Vec::new(),
        },
        Call {
            verb: "click".to_string(),
            args: vec![("id".to_string(), text("circle-canvas///c1"))],
        },
        Call {
            verb: "snapshot".to_string(),
            args: Vec::new(),
        },
        Call {
            verb: "canvas".to_string(),
            args: vec![("id".to_string(), text("circle-canvas"))],
        },
        Call {
            verb: "canvas".to_string(),
            args: vec![
                ("id".to_string(), text("circle-canvas")),
                ("full".to_string(), ArgValue::Flag(true)),
            ],
        },
    ];
    let cd_needles = ["circle-canvas///c1", "Circle 1, 40 px"];
    let cd_answers = run_app("hl-cd", "circle-drawer", &cd_calls, &cd_needles);
    assert!(
        cd_needles.iter().all(|n| cd_answers[4].contains(n))
            && cd_answers[5].starts_with(r#"{"canvas":true,"#)
            && cd_answers[6].starts_with(r#"{"canvas":true,"#),
        "circle-drawer answers hold the virtual-node needles and canvas reads"
    );

    let ng_calls = [
        Call {
            verb: "snapshot".to_string(),
            args: Vec::new(),
        },
        Call {
            verb: "drag".to_string(),
            args: vec![
                ("id".to_string(), text("ng-canvas///port-src-out")),
                ("to".to_string(), text("ng-canvas///port-merge-in-b")),
            ],
        },
        Call {
            verb: "click".to_string(),
            args: vec![("id".to_string(), text("ng-zoom-in"))],
        },
        Call {
            verb: "snapshot".to_string(),
            args: Vec::new(),
        },
        Call {
            verb: "canvas".to_string(),
            args: vec![("id".to_string(), text("ng-canvas"))],
        },
        Call {
            verb: "canvas".to_string(),
            args: vec![
                ("id".to_string(), text("ng-canvas")),
                ("full".to_string(), ArgValue::Flag(true)),
            ],
        },
    ];
    let ng_needles = [
        "ng-canvas///node-src",
        "ng-canvas///port-src-out",
        "ng-canvas///port-merge-in-b",
        "Source node",
        "Source output port",
        "Merge input B port",
    ];
    let ng_answers = run_app("hl-ng", "node-graph", &ng_calls, &ng_needles);
    assert!(
        ng_needles.iter().all(|n| ng_answers[0].contains(n))
            && ng_answers[3].contains("wires=4")
            && ng_answers[4].starts_with(r#"{"canvas":true,"#)
            && ng_answers[5].starts_with(r#"{"canvas":true,"#),
        "node-graph answers hold the virtual-node needles and canvas reads"
    );
}

#[cfg(unix)]
#[test]
fn served_wgpu_scene_logs_no_virtual_node_or_wgpu_chatter_at_trace_and_quiet_default() {
    use std::process::{Command, Stdio};
    use std::thread;
    use std::time::{Duration, Instant};

    use common::{Host, clear, drain, found, stamped_lines, state_dir};
    use escher_driver::{ArgValue, Call, attach, call, stop};

    const READY: Duration = Duration::from_secs(60);

    let adapters = blitz_test_harness::enumerate_headless_adapters(
        blitz_test_harness::BackendMask::PRIMARY,
        blitz_test_harness::DEFAULT_DEVICE_TIMEOUT,
    )
    .expect("adapter enumeration succeeds");
    let has_adapter = !adapters.is_empty();

    let text = |value: &str| ArgValue::Text(value.to_string());
    let calls: [(Call, bool); 8] = [
        (
            Call {
                verb: "snapshot".to_string(),
                args: Vec::new(),
            },
            true,
        ),
        (
            Call {
                verb: "click".to_string(),
                args: vec![("id".to_string(), text("ws-viewport///item-prism"))],
            },
            true,
        ),
        (
            Call {
                verb: "drag".to_string(),
                args: vec![
                    ("id".to_string(), text("ws-viewport///item-beacon")),
                    ("dx".to_string(), ArgValue::Number(24)),
                    ("dy".to_string(), ArgValue::Number(36)),
                ],
            },
            true,
        ),
        (
            Call {
                verb: "click".to_string(),
                args: vec![("id".to_string(), text("ws-zoom-in"))],
            },
            true,
        ),
        (
            Call {
                verb: "click".to_string(),
                args: vec![("id".to_string(), text("ws-toggle-mode"))],
            },
            true,
        ),
        (
            Call {
                verb: "snapshot".to_string(),
                args: Vec::new(),
            },
            true,
        ),
        (
            Call {
                verb: "canvas".to_string(),
                args: vec![("id".to_string(), text("ws-viewport"))],
            },
            has_adapter,
        ),
        (
            Call {
                verb: "screenshot".to_string(),
                args: Vec::new(),
            },
            has_adapter,
        ),
    ];

    let spawn_and_drive = |dir_name: &str, trace: bool| -> (Vec<String>, String) {
        let dir = state_dir(dir_name);
        clear(&dir);
        let mut cmd = Command::new(BINARY);
        cmd.args(["serve", "wgpu-scene", "--session"]).arg(&dir);
        if trace {
            cmd.env("RUST_LOG", "trace");
        } else {
            cmd.env_remove("RUST_LOG");
        }
        let mut host = Host(
            cmd.stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .expect("the binary spawns"),
        );
        let stdout = drain(host.0.stdout.take().expect("stdout is piped"));
        let stderr = drain(host.0.stderr.take().expect("stderr is piped"));

        let deadline = Instant::now() + READY;
        while attach(&dir).is_err() {
            let exited = host.0.try_wait().expect("the host can be waited on");
            assert!(
                exited.is_none(),
                "wgpu-scene host exited before it answered"
            );
            assert!(
                Instant::now() < deadline,
                "wgpu-scene host answers within bound"
            );
            thread::sleep(Duration::from_millis(10));
        }

        let answers: Vec<String> = calls
            .iter()
            .enumerate()
            .map(|(sent, (call_sent, expected_accepted))| {
                let answer = call(&dir, call_sent).expect("the host answers the call");
                assert_eq!(
                    answer.accepted, *expected_accepted,
                    "wgpu-scene call {sent} acceptance matches adapter availability"
                );
                answer.json
            })
            .collect();

        stop(&dir).expect("wgpu-scene session stops");
        assert_eq!(
            host.exit_code(),
            Some(0),
            "wgpu-scene host exits 0 after stop"
        );
        let stdout = stdout
            .join()
            .expect("stdout reader ends")
            .expect("stdout read");
        let stderr = stderr
            .join()
            .expect("stderr reader ends")
            .expect("stderr read");
        assert!(stdout.is_empty(), "wgpu-scene host wrote no stdout");
        assert!(!dir.exists(), "stop removes wgpu-scene state dir");
        (answers, String::from_utf8_lossy(&stderr).into_owned())
    };

    // 1. RUST_LOG=trace: zero virtual-node IDs/names, zero WGPU/naga chatter, zero driver/pixel/path leaks.
    let (answers, trace_stderr) = spawn_and_drive("hl-ws", true);
    let needles = [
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
    ];
    assert!(
        answers[0].contains("ws-viewport///item-beacon")
            && answers[0].contains("Beacon shape")
            && answers[5].contains("mode=dusk"),
        "wgpu-scene answers hold the virtual-node needles and state update"
    );
    let lines = stamped_lines(&trace_stderr);
    let command_spans = trace_stderr
        .lines()
        .filter(|line| line.contains(" escher_driver ") && line.contains(" span=\"command\""))
        .count();
    assert_eq!(
        command_spans,
        calls.len(),
        "wgpu-scene trace stderr records one command span per call"
    );
    let needle_strings: Vec<String> = needles.iter().map(|s| (*s).to_string()).collect();
    let leaked = found(&trace_stderr, &needle_strings);
    assert!(
        leaked == 0,
        "wgpu-scene: {leaked} of {} needles leaked in {lines} stderr lines",
        needle_strings.len()
    );

    // 2. RUST_LOG unset: stderr is strictly empty (0 bytes).
    let (_default_answers, default_stderr) = spawn_and_drive("hl-ws0", false);
    assert!(
        default_stderr.is_empty(),
        "wgpu-scene host wrote {} bytes to stderr with RUST_LOG unset",
        default_stderr.len()
    );
}
