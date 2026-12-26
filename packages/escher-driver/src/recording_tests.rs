//! Drives a session recording and its kept check: the answer's digest, the records kept and read
//! back, a masked `type`'s stand-in, the owner-only check and directory, the bound and the failed
//! write that end a recording, and the strict reader's grammar and bounds. A child module of
//! `recording`, so it reads the module's private items and its tests keep their
//! `recording::tests` paths.

use std::fs;
use std::os::unix::fs::PermissionsExt;

use dioxus_native_dom::SnapshotDiff;

use super::*;
use crate::actions::{ActionNode, VerbReading};
use crate::lint::{Bounds, Defect, Finding, Reason};
use dioxus_native_dom::{GraphNode, UiGraph};

/// A fresh path under the workspace's `target/tmp`, named for the test: nothing is there.
fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/tmp")).join(format!(
        "escher-driver-recording-{}-{name}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.parent().expect("a parent")).expect("target/tmp is created");
    dir
}

fn text(value: &str) -> ArgValue {
    ArgValue::Text(value.to_string())
}

fn call(verb: &str, args: &[(&str, ArgValue)]) -> Call {
    Call {
        verb: verb.to_string(),
        args: args
            .iter()
            .map(|(name, value)| (name.to_string(), value.clone()))
            .collect(),
    }
}

fn acted() -> Result<Outcome, Refusal> {
    Ok(Outcome::Acted {
        settled: true,
        busy: None,
        diff: SnapshotDiff {
            added: Vec::new(),
            removed: Vec::new(),
            changed: Vec::new(),
        },
        caused: Vec::new(),
        caused_past: Vec::new(),
    })
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path)
        .expect("the path is there")
        .permissions()
        .mode()
        & 0o777
}

#[test]
fn the_digest_is_fnv_1a_64_of_the_written_answer() {
    let rows: [(&[u8], u64); 3] = [
        (b"", 0xcbf2_9ce4_8422_2325),
        (b"a", 0xaf63_dc4c_8601_ec8c),
        (b"foobar", 0x8594_4171_f739_67e8),
    ];
    assert_eq!(rows.len(), 3);
    for (row, (bytes, digest)) in rows.into_iter().enumerate() {
        assert!(fnv1a(bytes) == digest, "row {row}");
    }
    assert_eq!(hex(fnv1a(b"")), "cbf29ce484222325");
    assert_eq!(hex(0), "0000000000000000");
    let refused = Err(Refusal::new(Cause::NotFound));
    assert_eq!(
        answer_digest(&refused),
        fnv1a(Refusal::new(Cause::NotFound).to_json().as_bytes())
    );
    let shown = Ok(Outcome::Screen {
        text: "Button \"Go\" id=\"go\"\n".to_string(),
    });
    let written = Outcome::Screen {
        text: "Button \"Go\" id=\"go\"\n".to_string(),
    }
    .to_json();
    assert_eq!(answer_digest(&shown), fnv1a(written.as_bytes()));
    assert!(answer_digest(&shown) != answer_digest(&refused));
}

#[test]
fn a_recording_reads_back_as_the_calls_it_kept() {
    let dir = scratch("round-trip");
    let mut recording = Recording::create(&dir, "counter").expect("the recording starts");
    let not_found = Err(Refusal::new(Cause::NotFound));
    let calls = [
        (call("snapshot", &[]), false, acted()),
        (call("click", &[("id", text("increment"))]), false, acted()),
        (
            call(
                "type",
                &[("text", text("Ada \"L\"\n")), ("id", text("who"))],
            ),
            false,
            acted(),
        ),
        (
            call(
                "press",
                &[("shift", ArgValue::Flag(true)), ("key", text("tab"))],
            ),
            false,
            acted(),
        ),
        (
            call("advance", &[("ms", ArgValue::Number(250))]),
            false,
            acted(),
        ),
        (
            call("advance", &[("ms", ArgValue::Number(-1))]),
            false,
            acted(),
        ),
        (call("scroll", &[("id", text("row-14"))]), false, acted()),
        (
            call("screenshot", &[]),
            false,
            Ok(Outcome::Shot {
                width: 2,
                height: 1,
                png: b"foobar".to_vec(),
            }),
        ),
        (
            call("lint", &[]),
            false,
            Ok(Outcome::Linted {
                findings: vec![Finding {
                    id: "go".to_string(),
                    defect: Defect::ZeroSize,
                    bounds: Bounds {
                        x: 8.0,
                        y: 8.0,
                        width: 0.0,
                        height: 0.0,
                    },
                    reason: Reason::ZeroSize,
                }],
            }),
        ),
        (
            call("graph", &[]),
            false,
            Ok(Outcome::Graphed {
                graph: UiGraph {
                    nodes: vec![GraphNode {
                        id: "go".to_string(),
                        owner: None,
                        component: Some("Counter".to_string()),
                        handlers: Vec::new(),
                        reads: vec!["count".to_string()],
                    }],
                    states: Vec::new(),
                },
            }),
        ),
        (
            call("actions", &[]),
            false,
            Ok(Outcome::Actions {
                nodes: vec![ActionNode {
                    id: "go".to_string(),
                    owner: None,
                    keyed: true,
                    verbs: vec![
                        VerbReading {
                            verb: "click",
                            cause: None,
                        },
                        VerbReading {
                            verb: "scroll",
                            cause: Some(Cause::OffScreen),
                        },
                    ],
                }],
            }),
        ),
        (
            call("layout", &[("id", text("go"))]),
            false,
            Ok(Outcome::Layout {
                explanation: crate::layout::unexplained(
                    "go",
                    Bounds {
                        x: 8.0,
                        y: 8.0,
                        width: 40.0,
                        height: 20.0,
                    },
                ),
            }),
        ),
        (
            call("graph", &[("part", ArgValue::Number(2))]),
            false,
            Ok(Outcome::GraphPart {
                graph: UiGraph {
                    nodes: vec![GraphNode {
                        id: "row-24".to_string(),
                        owner: None,
                        component: Some("Cells".to_string()),
                        handlers: Vec::new(),
                        reads: Vec::new(),
                    }],
                    states: Vec::new(),
                },
                part: 2,
                parts: 30,
            }),
        ),
        (
            call(
                "canvas",
                &[
                    ("id", text("circle-canvas")),
                    ("full", ArgValue::Flag(false)),
                ],
            ),
            false,
            Ok(Outcome::CanvasSummary {
                canvas: true,
                width: 300.0,
                height: 180.5,
                kinds: [0, 1, 0, 1, 2, 2, 2, 0],
                depth: 1,
                digest: 0x0123_4567_89ab_cdef,
                wgpu: None,
            }),
        ),
        (
            call(
                "press",
                &[
                    ("alt", ArgValue::Flag(true)),
                    ("ctrl", ArgValue::Flag(true)),
                    ("key", text("arrow-down")),
                ],
            ),
            false,
            acted(),
        ),
        (
            call("drag", &[("to", text("drop")), ("id", text("thumb"))]),
            false,
            acted(),
        ),
        (
            call(
                "drag",
                &[
                    ("steps", ArgValue::Number(4)),
                    ("dy", ArgValue::Number(30)),
                    ("dx", ArgValue::Number(-15)),
                    ("id", text("thumb")),
                ],
            ),
            false,
            acted(),
        ),
        (
            call(
                "wheel",
                &[
                    ("alt", ArgValue::Flag(true)),
                    ("dy", ArgValue::Number(-120)),
                    ("dx", ArgValue::Number(15)),
                    ("y", ArgValue::Number(80)),
                    ("x", ArgValue::Number(120)),
                ],
            ),
            false,
            acted(),
        ),
        (
            call("click", &[("id", ArgValue::Number(7))]),
            false,
            not_found,
        ),
    ];
    assert_eq!(calls.len(), 19);
    for (row, (call, masked, answer)) in calls.iter().enumerate() {
        assert!(recording.record(call, *masked, answer).is_ok(), "row {row}");
    }
    let file = dir.join("check-1.json");
    let bytes = fs::read(&file).expect("the check is written");
    let check = Check::from_bytes(&bytes).expect("the check reads back");
    assert_eq!(check.app(), "counter");
    assert_eq!(check.steps().len(), calls.len());
    for (row, (step, (call, _, answer))) in check.steps().iter().zip(&calls).enumerate() {
        // A call's arguments are kept whole; the file writes them in the schema's order (the
        // text below), and the reader's JSON object gives them back by name.
        let mut ordered = call.args.clone();
        ordered.sort_by(|(left, _), (right, _)| left.cmp(right));
        let mut read = step.call().args.clone();
        read.sort_by(|(left, _), (right, _)| left.cmp(right));
        assert!(step.call().verb == call.verb, "row {row}");
        assert!(read == ordered, "row {row}");
        assert!(step.accepted() == answer.is_ok(), "row {row}");
        assert!(step.digest() == answer_digest(answer), "row {row}");
        assert!(!step.masked(), "row {row}");
        let line: Value = serde_json::from_str(&kept_line(answer)).expect("a line of JSON");
        assert!(step.answer() == &line, "row {row}");
    }
    let shot = check.steps()[7].answer();
    assert_eq!(check.steps()[7].call().verb, "screenshot");
    assert!(shot.get("png").is_none());
    assert_eq!(shot.as_object().map(Map::len), Some(2));
    assert!(shot["width"] == 2 && shot["height"] == 1);
    assert!(check.steps()[7].digest() == answer_digest(&calls[7].2));
    // A lint's findings are kept whole.
    assert_eq!(check.steps()[8].call().verb, "lint");
    assert!(check.steps()[8].answer()["findings"][0]["defect"] == "zero-size");
    // A graph is kept whole.
    assert_eq!(check.steps()[9].call().verb, "graph");
    assert!(check.steps()[9].answer()["nodes"][0]["component"] == "Counter");
    assert!(check.steps()[9].answer()["states"] == Value::Array(Vec::new()));
    // An actions answer is kept whole.
    assert_eq!(check.steps()[10].call().verb, "actions");
    assert!(check.steps()[10].answer()["nodes"][0]["verbs"][1]["cause"] == "off-screen");
    assert!(
        check.steps()[10].answer()["nodes"][0]["verbs"][0]
            .get("cause")
            .is_none()
    );
    // A layout answer is kept whole.
    assert_eq!(check.steps()[11].call().verb, "layout");
    assert!(check.steps()[11].answer()["placed"]["by"] == "unexplained");
    assert!(check.steps()[11].answer()["width"]["px"] == 40.0);
    // A graph part is kept whole, its part and part count beside its nodes.
    assert_eq!(check.steps()[12].call().verb, "graph");
    assert!(check.steps()[12].call().args == vec![("part".to_string(), ArgValue::Number(2))]);
    assert!(check.steps()[12].answer()["nodes"][0]["id"] == "row-24");
    assert!(check.steps()[12].answer()["part"] == 2 && check.steps()[12].answer()["parts"] == 30);
    // A canvas answer is kept whole: its counts and digest, never a command's text.
    assert_eq!(check.steps()[13].call().verb, "canvas");
    assert!(check.steps()[13].answer()["kinds"]["glyphs"] == 2);
    assert!(check.steps()[13].answer()["digest"] == "0123456789abcdef");
    let text = String::from_utf8(bytes).expect("the check is text");
    assert!(text.contains(
        r#"{"tool":"canvas","arguments":{"id":"circle-canvas","full":false},"accepted":true,"digest":""#
    ));
    assert!(text.starts_with(
        "[\n{\"tool\":\"start\",\"arguments\":{\"app\":\"counter\"},\"format\":1},\n"
    ));
    assert!(text.contains(
        r#"{"tool":"press","arguments":{"key":"tab","shift":true},"accepted":true,"digest":""#
    ));
    // A press's flags are kept in the schema's order: key, shift, ctrl, then alt.
    assert!(text.contains(
        r#"{"tool":"press","arguments":{"key":"arrow-down","ctrl":true,"alt":true},"accepted":true,"digest":""#
    ));
    assert!(text.contains(
        r#"{"tool":"drag","arguments":{"id":"thumb","to":"drop"},"accepted":true,"digest":""#
    ));
    assert!(text.contains(
        r#"{"tool":"drag","arguments":{"id":"thumb","dx":-15,"dy":30,"steps":4},"accepted":true,"digest":""#
    ));
    assert!(text.contains(
        r#"{"tool":"wheel","arguments":{"x":120,"y":80,"dx":15,"dy":-120,"alt":true},"accepted":true,"digest":""#
    ));
    assert!(text.contains(r#"{"tool":"graph","arguments":{"part":2},"accepted":true,"digest":""#));
    assert!(text.ends_with("}\n]\n"));
    assert!(!text.contains(r#""png""#) && !text.contains("Zm9vYmFy"));
    assert_eq!(text.lines().count(), calls.len() + 3);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_masked_type_keeps_the_stand_in_and_nothing_of_the_text() {
    let dir = scratch("masked");
    let secret = "synthetic-pw-9Kx";
    let mut recording = Recording::create(&dir, "login").expect("the recording starts");
    let typed = call("type", &[("id", text("password")), ("text", text(secret))]);
    assert!(recording.record(&typed, true, &acted()).is_ok());
    // Only a `type` is masked.
    assert!(
        recording
            .record(&call("click", &[("id", text("go"))]), true, &acted())
            .is_ok()
    );
    let bytes = fs::read(dir.join("check-1.json")).expect("the check is written");
    let written = String::from_utf8(bytes.clone()).expect("the check is text");
    assert!(!written.contains(secret));
    assert!(written.contains(&format!(
        r#"{{"tool":"type","arguments":{{"id":"password","text":"{MASKED_STAND_IN}"}},"masked":true,"accepted":true,"digest":""#
    )));
    // A secret of another length leaves the same bytes: no length is kept.
    let other = scratch("masked-other");
    let mut recording = Recording::create(&other, "login").expect("the recording starts");
    let longer = call(
        "type",
        &[("id", text("password")), ("text", text(&secret.repeat(3)))],
    );
    assert!(recording.record(&longer, true, &acted()).is_ok());
    assert!(
        recording
            .record(&call("click", &[("id", text("go"))]), true, &acted())
            .is_ok()
    );
    assert_eq!(
        fs::read(other.join("check-1.json")).ok(),
        Some(bytes.clone())
    );
    let _ = fs::remove_dir_all(&other);
    let check = Check::from_bytes(&bytes).expect("the check reads back");
    let [masked, clicked] = check.steps() else {
        panic!("two steps are kept");
    };
    assert!(masked.masked() && !clicked.masked());
    assert_eq!(
        masked.call().args,
        vec![
            ("id".to_string(), text("password")),
            ("text".to_string(), text(MASKED_STAND_IN))
        ]
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_masked_press_keeps_the_stand_in_for_accepted_and_refused_calls() {
    let dir = scratch("masked-press");
    let mut recording = Recording::create(&dir, "login").expect("the recording starts");
    let accepted = call("press", &[("key", text("Q"))]);
    let refused = call("press", &[("key", text("secret-word"))]);
    let malformed = Err(Refusal::malformed(crate::Fault::OutOfBound("key")));
    assert!(recording.record(&accepted, true, &acted()).is_ok());
    assert!(recording.record(&refused, true, &malformed).is_ok());
    // A `wheel` is never masked even if the caller passes masked=true.
    let wheeled = call(
        "wheel",
        &[
            ("x", ArgValue::Number(10)),
            ("y", ArgValue::Number(20)),
            ("dy", ArgValue::Number(-40)),
        ],
    );
    assert!(recording.record(&wheeled, true, &acted()).is_ok());
    let bytes = fs::read(dir.join("check-1.json")).expect("the check is written");
    let written = String::from_utf8(bytes.clone()).expect("the check is text");
    assert!(!written.contains("\"Q\"") && !written.contains("secret-word"));
    assert!(written.contains(&format!(
        r#"{{"tool":"press","arguments":{{"key":"{MASKED_KEY_STAND_IN}"}},"masked":true,"accepted":true,"digest":""#
    )));
    assert!(written.contains(&format!(
        r#"{{"tool":"press","arguments":{{"key":"{MASKED_STAND_IN}"}},"masked":true,"accepted":false,"digest":""#
    )));
    let check = Check::from_bytes(&bytes).expect("the check reads back");
    let [step_ok, step_err, step_wheel] = check.steps() else {
        panic!("three steps are kept");
    };
    assert!(step_ok.masked() && step_ok.accepted());
    assert_eq!(
        step_ok.call().args,
        vec![("key".to_string(), text(MASKED_KEY_STAND_IN))]
    );
    assert!(step_err.masked() && !step_err.accepted());
    assert_eq!(
        step_err.call().args,
        vec![("key".to_string(), text(MASKED_STAND_IN))]
    );
    assert!(!step_wheel.masked() && step_wheel.accepted());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_call_no_record_can_spell_is_not_kept() {
    let dir = scratch("unkept");
    let mut recording = Recording::create(&dir, "counter").expect("the recording starts");
    let rows = [
        call("capture", &[]),
        call("start", &[("app", text("counter"))]),
        call("stop", &[]),
        call("help", &[]),
        call("click", &[("target", text("save"))]),
        call("click", &[("id", text("a")), ("id", text("b"))]),
    ];
    assert_eq!(rows.len(), 6);
    let refused = Err(Refusal::new(Cause::UnknownVerb));
    for (row, unkept) in rows.iter().enumerate() {
        assert!(
            recording.record(unkept, false, &refused).is_ok(),
            "row {row}"
        );
    }
    let bytes = fs::read(dir.join("check-1.json")).expect("the check is written");
    let check = Check::from_bytes(&bytes).expect("the check reads back");
    assert!(check.steps().is_empty());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn the_check_and_its_directory_are_owner_only_and_no_file_is_replaced() {
    let dir = scratch("modes");
    fs::create_dir(&dir).expect("the directory is created");
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).expect("made private");
    fs::write(dir.join("check-1.json"), "kept").expect("a file of another session");
    fs::write(dir.join("check-3.json"), "kept").expect("a file of another session");
    let mut recording = Recording::create(&dir, "counter").expect("the recording starts");
    let file = dir.join("check-2.json");
    assert_eq!(mode(&file), 0o600);
    assert!(
        recording
            .record(&call("snapshot", &[]), false, &acted())
            .is_ok()
    );
    // The rewrite went through its temporary file, which is gone, and kept the mode.
    assert_eq!(mode(&file), 0o600);
    assert!(!dir.join(".check-2.json.tmp").exists());
    assert_eq!(
        fs::read_to_string(dir.join("check-1.json")).ok().as_deref(),
        Some("kept")
    );
    assert_eq!(
        fs::read_to_string(dir.join("check-3.json")).ok().as_deref(),
        Some("kept")
    );
    let next = Recording::create(&dir, "counter").expect("a second recording starts");
    assert!(dir.join("check-4.json").exists());
    drop((recording, next));

    let created = scratch("created");
    let _recording = Recording::create(&created, "counter").expect("the recording starts");
    assert_eq!(mode(&created), 0o700);
    assert_eq!(mode(&created.join("check-1.json")), 0o600);

    let open = scratch("open");
    fs::create_dir(&open).expect("the directory is created");
    for open_mode in [0o750, 0o705, 0o777] {
        fs::set_permissions(&open, fs::Permissions::from_mode(open_mode)).expect("opened");
        assert!(matches!(
            Recording::create(&open, "counter"),
            Err(SessionError::RecordDirNotPrivate)
        ));
        assert_eq!(fs::read_dir(&open).expect("listed").count(), 0);
    }
    for dir in [dir, created, open] {
        let _ = fs::remove_dir_all(&dir);
    }
}

#[test]
fn a_recording_that_would_pass_its_bound_or_cannot_write_ends_and_removes_its_check() {
    let dir = scratch("bound");
    let mut recording = Recording::create(&dir, "counter").expect("the recording starts");
    let snapshot = call("snapshot", &[]);
    for row in 1..MAX_CHECK_STEPS {
        assert!(
            recording.record(&snapshot, false, &acted()).is_ok(),
            "row {row}"
        );
    }
    let file = dir.join("check-1.json");
    let bytes = fs::read(&file).expect("the check is written");
    assert_eq!(
        Check::from_bytes(&bytes).map(|check| check.steps().len()),
        Ok(MAX_CHECK_STEPS - 1)
    );
    let step_stop = recording
        .record(&snapshot, false, &acted())
        .expect_err("step limit triggers stop");
    assert_eq!(step_stop.reason, RecordingStopReason::StepLimitExceeded);
    assert_eq!(step_stop.steps, MAX_CHECK_STEPS + 1);
    assert!(step_stop.bytes > bytes.len() && step_stop.bytes <= MAX_CHECK_BYTES);
    assert!(!file.exists());
    assert_eq!(fs::read_dir(&dir).expect("listed").count(), 0);

    let blocked = scratch("blocked");
    let mut recording = Recording::create(&blocked, "counter").expect("the recording starts");
    fs::write(blocked.join(".check-1.json.tmp"), "kept").expect("the temporary path is taken");
    let write_stop = recording
        .record(&snapshot, false, &acted())
        .expect_err("write failure triggers stop");
    assert_eq!(
        write_stop.reason,
        RecordingStopReason::WriteFailed(io::ErrorKind::AlreadyExists)
    );
    assert_eq!(write_stop.steps, 2);
    assert!(write_stop.bytes > 0 && write_stop.bytes <= MAX_CHECK_BYTES);
    // The check is gone, and the file the recording did not create is left as it was.
    assert!(!blocked.join("check-1.json").exists());
    assert_eq!(
        fs::read_to_string(blocked.join(".check-1.json.tmp"))
            .ok()
            .as_deref(),
        Some("kept")
    );
    assert_eq!(fs::read_dir(&blocked).expect("listed").count(), 1);

    let wide = scratch("wide");
    let mut recording = Recording::create(&wide, "counter").expect("the recording starts");
    let widest = call(
        "type",
        &[
            ("id", text(&"i".repeat(1024))),
            ("text", text(&"\n".repeat(4096))),
        ],
    );
    let mut kept = 0;
    let byte_stop = loop {
        match recording.record(&widest, false, &acted()) {
            Ok(()) => kept += 1,
            Err(stop) => break stop,
        }
    };
    assert!(kept > 0 && kept < MAX_CHECK_STEPS);
    assert_eq!(byte_stop.reason, RecordingStopReason::ByteLimitExceeded);
    assert_eq!(byte_stop.steps, kept + 2);
    assert!(byte_stop.bytes > MAX_CHECK_BYTES);
    assert_eq!(fs::read_dir(&wide).expect("listed").count(), 0);

    // Every RecordingStop and RecordingStopReason Display string is non-empty and host-sterile.
    for stop in [step_stop, write_stop, byte_stop] {
        let reason_text = stop.reason.to_string();
        let stop_text = stop.to_string();
        assert!(!reason_text.is_empty() && !stop_text.is_empty());
        assert!(stop_text.starts_with(&reason_text));
        assert!(stop_text.contains(&format!("steps={}", stop.steps)));
        assert!(stop_text.contains(&format!("bytes={}", stop.bytes)));
        for text in [reason_text, stop_text] {
            assert!(
                !text.contains('/'),
                "stop text must not contain '/': {text}"
            );
            assert!(
                !text.bytes().any(|b| b == 0x1b),
                "stop text must not contain ESC: {text}"
            );
            assert!(
                !text.contains("check-1") && !text.contains("counter"),
                "stop text must not leak filenames or app content: {text}"
            );
        }
    }

    for dir in [dir, blocked, wide] {
        let _ = fs::remove_dir_all(&dir);
    }
}

const OPENING: &str = r#"{"tool":"start","arguments":{"app":"counter"}}"#;
const CLICK: &str = r#"{"tool":"click","arguments":{"id":"save"},"accepted":true,"digest":"0123456789abcdef","answer":{"settled":true,"added":[],"removed":[],"changed":[]}}"#;
/// [`CLICK`] without its answer.
const UNANSWERED: &str =
    r#"{"tool":"click","arguments":{"id":"save"},"accepted":true,"digest":"0123456789abcdef"}"#;

fn check(records: &[&str]) -> Vec<u8> {
    format!("[{}]", records.join(",")).into_bytes()
}

#[test]
fn a_check_in_the_grammar_is_read() {
    let rows = [
        check(&[OPENING]),
        check(&[OPENING, CLICK]),
        check(&[
            OPENING,
            r#"{"digest":"ffffffffffffffff","accepted":false,"arguments":{"text":"masked","id":"p"},"masked":true,"tool":"type","answer":{}}"#,
        ]),
        check(&[
            OPENING,
            r#"{"tool":"advance","arguments":{"ms":0},"accepted":false,"digest":"0000000000000000","answer":{}}"#,
        ]),
        check(&[
            OPENING,
            r#"{"tool":"screenshot","arguments":{},"accepted":true,"digest":"0123456789abcdef","answer":{}}"#,
        ]),
        format!(" [ {OPENING} ,\n {CLICK} ] \n").into_bytes(),
        check(&[
            OPENING,
            r#"{"answer":{"text":"Button \"Go\" id=\"go\"\n"},"digest":"0123456789abcdef","accepted":true,"arguments":{},"tool":"snapshot"}"#,
        ]),
        check(&[
            OPENING,
            r#"{"tool":"click","arguments":{"id":"x"},"accepted":false,"digest":"0123456789abcdef","answer":{"refused":{"cause":"not-found"}}}"#,
        ]),
        check(&[
            OPENING,
            r#"{"tool":"canvas","arguments":{"id":"c","full":true,"part":2},"accepted":true,"digest":"0123456789abcdef","answer":{"canvas":true,"text":"","fonts":[],"images":[],"part":2,"parts":3}}"#,
        ]),
        check(&[
            OPENING,
            r#"{"tool":"drag","arguments":{"id":"thumb","dx":-10,"dy":20,"steps":5},"accepted":true,"digest":"0123456789abcdef","answer":{"settled":true,"added":[],"removed":[],"changed":[]}}"#,
        ]),
        check(&[
            OPENING,
            r#"{"tool":"press","arguments":{"key":"*","alt":true},"masked":true,"accepted":true,"digest":"0123456789abcdef","answer":{"settled":true,"added":[],"removed":[],"changed":[]}}"#,
        ]),
        check(&[
            OPENING,
            r#"{"tool":"wheel","arguments":{"x":10,"y":20,"dx":0,"dy":-60,"shift":true},"accepted":true,"digest":"0123456789abcdef","answer":{"settled":true,"added":[],"removed":[],"changed":[]}}"#,
        ]),
    ];
    assert_eq!(rows.len(), 12);
    for (row, bytes) in rows.iter().enumerate() {
        assert!(Check::from_bytes(bytes).is_ok(), "row {row}");
    }
    let read = Check::from_bytes(&rows[2]).expect("read");
    let [step] = read.steps() else {
        panic!("one step");
    };
    assert!(step.masked() && !step.accepted() && step.digest() == u64::MAX);
}

#[test]
fn a_check_outside_the_grammar_is_refused_as_malformed() {
    let step = |record: &str| check(&[OPENING, record]);
    let rows = [
        b"".to_vec(),
        b"nope".to_vec(),
        b"{}".to_vec(),
        b"[]".to_vec(),
        format!("[{OPENING}").into_bytes(),
        check(&[CLICK]),
        check(&[r#"{"tool":"start","arguments":{"app":7}}"#]),
        check(&[r#"{"tool":"start","arguments":{"app":"Counter"}}"#]),
        check(&[r#"{"tool":"start","arguments":{"app":"counter","id":"x"}}"#]),
        check(&[r#"{"tool":"start","arguments":{"app":"counter"},"accepted":true}"#]),
        check(&[r#"{"tool":"start"}"#]),
        check(&[r#""start""#]),
        step(
            r#"{"tool":"stop","arguments":{},"accepted":true,"digest":"0123456789abcdef","answer":{}}"#,
        ),
        step(
            r#"{"tool":"capture","arguments":{},"accepted":true,"digest":"0123456789abcdef","answer":{}}"#,
        ),
        step(
            r#"{"tool":7,"arguments":{},"accepted":true,"digest":"0123456789abcdef","answer":{}}"#,
        ),
        step(r#"{"arguments":{},"accepted":true,"digest":"0123456789abcdef","answer":{}}"#),
        step(UNANSWERED),
        step(
            r#"{"tool":"click","arguments":{"id":"save"},"accepted":true,"digest":"0123456789abcdef","answer":"x"}"#,
        ),
        step(
            r#"{"tool":"click","arguments":{"id":"save"},"accepted":true,"digest":"0123456789abcdef","answer":7}"#,
        ),
        step(
            r#"{"tool":"click","arguments":{"id":"save"},"accepted":true,"digest":"0123456789abcdef","answer":[]}"#,
        ),
        step(
            r#"{"tool":"click","arguments":{"id":"save"},"accepted":true,"digest":"0123456789abcdef","answer":null}"#,
        ),
        step(
            r#"{"tool":"click","arguments":{"id":"save"},"accepted":true,"digest":"0123456789abcdef","answer":{},"answers":{}}"#,
        ),
        step(
            r#"{"tool":"click","arguments":{"target":"save"},"accepted":true,"digest":"0123456789abcdef","answer":{}}"#,
        ),
        step(
            r#"{"tool":"click","arguments":{"id":null},"accepted":true,"digest":"0123456789abcdef","answer":{}}"#,
        ),
        step(
            r#"{"tool":"click","arguments":{"id":["save"]},"accepted":true,"digest":"0123456789abcdef","answer":{}}"#,
        ),
        step(
            r#"{"tool":"advance","arguments":{"ms":1.5},"accepted":true,"digest":"0123456789abcdef","answer":{}}"#,
        ),
        step(
            r#"{"tool":"click","arguments":[],"accepted":true,"digest":"0123456789abcdef","answer":{}}"#,
        ),
        step(
            r#"{"tool":"click","arguments":{"id":"save"},"digest":"0123456789abcdef","answer":{}}"#,
        ),
        step(
            r#"{"tool":"click","arguments":{"id":"save"},"accepted":"true","digest":"0123456789abcdef","answer":{}}"#,
        ),
        step(r#"{"tool":"click","arguments":{"id":"save"},"accepted":true,"answer":{}}"#),
        step(
            r#"{"tool":"click","arguments":{"id":"save"},"accepted":true,"digest":"0123456789abcde","answer":{}}"#,
        ),
        step(
            r#"{"tool":"click","arguments":{"id":"save"},"accepted":true,"digest":"0123456789abcdef0","answer":{}}"#,
        ),
        step(
            r#"{"tool":"click","arguments":{"id":"save"},"accepted":true,"digest":"0123456789ABCDEF","answer":{}}"#,
        ),
        step(
            r#"{"tool":"click","arguments":{"id":"save"},"accepted":true,"digest":"0123456789abcdeg","answer":{}}"#,
        ),
        step(
            r#"{"tool":"click","arguments":{"id":"save"},"accepted":true,"digest":7,"answer":{}}"#,
        ),
        step(
            r#"{"tool":"click","arguments":{"id":"save"},"masked":true,"accepted":true,"digest":"0123456789abcdef","answer":{}}"#,
        ),
        step(
            r#"{"tool":"type","arguments":{"id":"p","text":"masked"},"masked":false,"accepted":true,"digest":"0123456789abcdef","answer":{}}"#,
        ),
        step(
            r#"{"tool":"type","arguments":{"id":"p","text":"masked"},"masked":"true","accepted":true,"digest":"0123456789abcdef","answer":{}}"#,
        ),
        step(
            r#"{"tool":"press","arguments":{"key":"*"},"masked":false,"accepted":true,"digest":"0123456789abcdef","answer":{}}"#,
        ),
        step(
            r#"{"tool":"wheel","arguments":{"x":10,"y":20,"dy":-40},"masked":true,"accepted":true,"digest":"0123456789abcdef","answer":{}}"#,
        ),
        step(r#""click""#),
        check(&[OPENING, CLICK, "null"]),
    ];
    assert_eq!(rows.len(), 42);
    for (row, bytes) in rows.iter().enumerate() {
        assert!(
            Check::from_bytes(bytes) == Err(Refusal::new(Cause::Malformed)),
            "row {row}"
        );
    }
}

#[test]
fn the_opening_record_states_the_format_and_a_check_without_one_reads_as_format_one() {
    assert_eq!(CHECK_FORMAT, 1);
    assert_eq!(
        opening("counter"),
        r#"{"tool":"start","arguments":{"app":"counter"},"format":1}"#
    );
    // The opening record written, the one written before the format was stated, and the keys
    // in another order.
    let rows = [
        check(&[&opening("counter"), CLICK]),
        check(&[OPENING, CLICK]),
        check(&[r#"{"format":1,"arguments":{"app":"counter"},"tool":"start"}"#]),
    ];
    assert_eq!(rows.len(), 3);
    for (row, bytes) in rows.iter().enumerate() {
        let read = Check::from_bytes(bytes);
        assert!(read.as_ref().map(Check::app) == Ok("counter"), "row {row}");
    }
}

#[test]
fn a_format_other_than_the_whole_number_one_is_refused_as_malformed() {
    let rows = [
        r#"{"tool":"start","arguments":{"app":"counter"},"format":2}"#,
        r#"{"tool":"start","arguments":{"app":"counter"},"format":"1"}"#,
        r#"{"tool":"start","arguments":{"app":"counter"},"format":-1}"#,
        r#"{"tool":"start","arguments":{"app":"counter"},"format":1.5}"#,
        r#"{"tool":"start","arguments":{"app":"counter"},"format":1.0}"#,
        r#"{"tool":"start","arguments":{"app":"counter"},"format":0}"#,
        r#"{"tool":"start","arguments":{"app":"counter"},"format":null}"#,
        r#"{"tool":"start","arguments":{"app":"counter"},"format":true}"#,
    ];
    assert_eq!(rows.len(), 8);
    for (row, opening) in rows.into_iter().enumerate() {
        assert!(
            Check::from_bytes(&check(&[opening, CLICK])) == Err(Refusal::new(Cause::Malformed)),
            "row {row}"
        );
    }
}

/// A verb of two targets, built here and held by no table: what a drag would be.
const TWO_TARGETS: VerbSpec = VerbSpec {
    name: "two-targets",
    level: Level::Instance,
    help: "",
    args: &[
        schema::ArgSpec {
            name: "from",
            kind: ArgKind::Id,
            required: true,
            help: "",
        },
        schema::ArgSpec {
            name: "to",
            kind: ArgKind::Id,
            required: true,
            help: "",
        },
    ],
    fields: &[],
};

#[test]
fn a_step_of_a_verb_with_two_targets_is_written_and_read_back_in_schema_order() {
    static VERB: VerbSpec = TWO_TARGETS;
    // The call as it crossed in, its second target first.
    let crossed = call(
        "two-targets",
        &[("to", text("drop")), ("from", text("drag"))],
    );
    let record = record_of(&VERB, &crossed, false, &acted());
    assert!(
        record.starts_with(r#"{"tool":"two-targets","arguments":{"from":"drag","to":"drop"},"#)
    );
    let value: Value = serde_json::from_str(&record).expect("a record of JSON");
    let arguments = object_of(&value["arguments"], &["from", "to"]).expect("the two targets");
    let read = call_of(&VERB, arguments).expect("the call its arguments spell");
    assert_eq!(
        read.args,
        vec![
            ("from".to_string(), text("drag")),
            ("to".to_string(), text("drop"))
        ]
    );
    assert_eq!(read.verb, "two-targets");
}

#[test]
fn a_check_at_its_bounds_is_read_and_one_past_them_is_refused() {
    let mut records = vec![OPENING; 1];
    records.extend(std::iter::repeat_n(CLICK, MAX_CHECK_STEPS - 1));
    assert_eq!(records.len(), 400);
    let at_steps = check(&records);
    assert!(at_steps.len() <= MAX_CHECK_BYTES);
    assert_eq!(
        Check::from_bytes(&at_steps).map(|read| read.steps().len()),
        Ok(399)
    );
    records.push(CLICK);
    assert_eq!(
        Check::from_bytes(&check(&records)),
        Err(Refusal::new(Cause::Malformed))
    );

    let mut at_bytes = check(&[OPENING, CLICK]);
    at_bytes.resize(MAX_CHECK_BYTES, b' ');
    assert_eq!(at_bytes.len(), 1_048_576);
    assert!(Check::from_bytes(&at_bytes).is_ok());
    at_bytes.push(b' ');
    assert_eq!(
        Check::from_bytes(&at_bytes),
        Err(Refusal::new(Cause::Malformed))
    );
    assert_eq!((MAX_CHECK_STEPS, MAX_CHECK_BYTES), (400, 1_048_576));
}

#[test]
fn wgpu_canvas_shot_refusal_and_caused_record_host_sterile_and_pixel_free() {
    use blitz_test_harness::{
        AdapterClass, AdapterSummary, BackendKind, OffscreenFormat, RenderPassStats,
        WgpuViewportMetadata,
    };
    use escher_telemetry::{Source, Text};

    use crate::{Caused, CausedKind, CausedLevel};

    let dir = scratch("wgpu-round-trip");
    let mut recording = Recording::create(&dir, "wgpu-app").expect("the recording starts");

    let meta = WgpuViewportMetadata::from_frame(
        AdapterSummary {
            class: AdapterClass::Software,
            backend: BackendKind::Vulkan,
        },
        OffscreenFormat::Rgba8Unorm,
        160,
        120,
        2,
        RenderPassStats::new(1, 3),
        true,
    );
    let wgpu_canvas = Ok(Outcome::CanvasSummary {
        canvas: true,
        width: 160.0,
        height: 120.0,
        kinds: [0, 0, 0, 0, 0, 1, 0, 0],
        depth: 0,
        digest: 0x0a1b_2c3d_4e5f_6071,
        wgpu: Some(meta),
    });
    let plain_canvas = Ok(Outcome::CanvasSummary {
        canvas: true,
        width: 80.0,
        height: 60.0,
        kinds: [1, 0, 0, 0, 0, 0, 0, 0],
        depth: 0,
        digest: 0x1122_3344_5566_7788,
        wgpu: None,
    });
    let png_bytes = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR-wgpu-pixel-sentinel-rgba".to_vec();
    let wgpu_shot = Ok(Outcome::Shot {
        width: 160,
        height: 120,
        png: png_bytes,
    });
    let render_failed = Err(Refusal::new(Cause::RenderFailed));
    let wgpu_caused_acted = Ok(Outcome::Acted {
        settled: true,
        busy: None,
        diff: SnapshotDiff {
            added: Vec::new(),
            removed: Vec::new(),
            changed: Vec::new(),
        },
        caused: vec![Caused {
            kind: CausedKind::Log,
            level: CausedLevel::Error,
            source: Some(Source::Engine),
            target: Some("wgpu".to_string()),
            message: Text {
                text: "wgpu shader compilation error".to_string(),
                cut: 0,
            },
            file: None,
            line: None,
            column: None,
            boundary: None,
            chain: Vec::new(),
            chain_past: 0,
            fields: Vec::new(),
            fields_past: 0,
            id: Some("wgpu-vp///node-alpha".to_string()),
            owner: Some("wgpu-vp".to_string()),
            event: Some("click".to_string()),
        }],
        caused_past: Vec::new(),
    });

    let calls = [
        (
            call(
                "canvas",
                &[("full", ArgValue::Flag(false)), ("id", text("wgpu-vp"))],
            ),
            wgpu_canvas,
        ),
        (call("canvas", &[("id", text("plain-2d"))]), plain_canvas),
        (call("screenshot", &[("id", text("wgpu-vp"))]), wgpu_shot),
        (call("canvas", &[("id", text("wgpu-fatal"))]), render_failed),
        (
            call("click", &[("id", text("wgpu-vp///node-alpha"))]),
            wgpu_caused_acted,
        ),
    ];
    assert_eq!(calls.len(), 5);
    for (row, (c, answer)) in calls.iter().enumerate() {
        assert!(recording.record(c, false, answer).is_ok(), "row {row}");
    }

    let file = dir.join("check-1.json");
    assert_eq!(mode(&dir), 0o700);
    assert_eq!(mode(&file), 0o600);
    let bytes = fs::read(&file).expect("the check is written");
    let check = Check::from_bytes(&bytes).expect("the check reads back");
    assert_eq!(check.app(), "wgpu-app");
    assert_eq!(check.steps().len(), calls.len());

    // Step 0: WGPU canvas summary retains closed metadata and schema argument order (`id`, `full`).
    let step0 = &check.steps()[0];
    assert!(step0.accepted());
    assert_eq!(step0.digest(), answer_digest(&calls[0].1));
    assert_eq!(step0.answer()["wgpu"]["adapter"], "software");
    assert_eq!(step0.answer()["wgpu"]["backend"], "vulkan");
    assert_eq!(step0.answer()["wgpu"]["format"], "rgba8-unorm");
    assert_eq!(step0.answer()["wgpu"]["width"], 160);
    assert_eq!(step0.answer()["wgpu"]["height"], 120);
    assert_eq!(step0.answer()["wgpu"]["frames"], 2);
    assert_eq!(step0.answer()["wgpu"]["passes"], 1);
    assert_eq!(step0.answer()["wgpu"]["draws"], 3);
    assert_eq!(step0.answer()["wgpu"]["non_blank"], true);

    // Step 1: 2D canvas carries no `wgpu` key.
    assert!(check.steps()[1].answer().get("wgpu").is_none());

    // Step 2: screenshot strips pixels and base64 while keeping dimensions and answer digest.
    let step2 = &check.steps()[2];
    assert!(step2.accepted());
    assert_eq!(step2.digest(), answer_digest(&calls[2].1));
    assert_eq!(step2.answer().as_object().map(Map::len), Some(2));
    assert_eq!(step2.answer()["width"], 160);
    assert_eq!(step2.answer()["height"], 120);
    assert!(step2.answer().get("png").is_none());

    // Step 3: closed `render-failed` refusal recorded as `accepted: false`.
    let step3 = &check.steps()[3];
    assert!(!step3.accepted());
    assert_eq!(step3.digest(), answer_digest(&calls[3].1));
    assert_eq!(step3.answer()["refused"]["cause"], "render-failed");

    // Step 4: scrubbed WGPU `caused` item kept with `file` absent and closed fields intact.
    let step4 = &check.steps()[4];
    assert!(step4.accepted());
    assert_eq!(step4.digest(), answer_digest(&calls[4].1));
    assert_eq!(step4.answer()["caused"][0]["kind"], "log");
    assert_eq!(step4.answer()["caused"][0]["level"], "error");
    assert_eq!(step4.answer()["caused"][0]["source"], "engine");
    assert_eq!(step4.answer()["caused"][0]["target"], "wgpu");
    assert!(step4.answer()["caused"][0].get("file").is_none());

    let written = String::from_utf8(bytes).expect("the check is utf8");
    assert!(written.contains(
        r#"{"tool":"canvas","arguments":{"id":"wgpu-vp","full":false},"accepted":true,"digest":""#
    ));
    for forbidden in [
        r#""png""#,
        "iVBORw0KGgo",
        "wgpu-pixel-sentinel",
        "NVIDIA",
        "AMD",
        "Intel",
        "llvmpipe",
        "Mesa",
        "/home/",
        "/usr/",
    ] {
        assert!(
            !written.contains(forbidden),
            "kept check leaked forbidden token {forbidden:?}"
        );
    }

    let _ = fs::remove_dir_all(&dir);
}
