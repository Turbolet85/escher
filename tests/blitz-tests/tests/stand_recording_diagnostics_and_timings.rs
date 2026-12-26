//! End-to-end stand witnesses for recording cap constants, host-sterile typed `RecordingStop`
//! diagnostics (`matrix#v050-15`), and opt-in in-process per-step engine `StepTimings`
//! (`matrix#v050-16`) across both layout modes (`incremental = false | true`) on `counter`,
//! `circle-drawer`, `node-graph`, and `wgpu-scene`.
//!
//! Covers:
//! - Public `escher_driver::MAX_CHECK_BYTES` (`1_048_576`) and `MAX_CHECK_STEPS` (`400`);
//! - `RecordingStopReason::{StepLimitExceeded, ByteLimitExceeded, WriteFailed}` with sticky
//!   `Session::recording_stop()`, one-shot `Session::recording_failed()`, clean partial check
//!   removal, zero leftover `.tmp` files, foreign file preservation, host-sterile `Display`
//!   (zero host paths, call content, or ESC bytes), zero driver log events, and preserved
//!   CLI/socket/MCP `recording-failed` wire contracts (`SOCKET_DIR = "st-diag"`);
//! - Opt-in `Session::with_step_timings` / `set_step_timings` / `last_step_timings` producing
//!   finite non-negative `settle_ms`, `paint_ms`, `readback_ms` (including live WGPU readback
//!   when an adapter is available and deterministic CPU screenshot readback), `virtual_sync_ms`,
//!   and exact `virtual_nodes` across `counter` (`0`), `circle-drawer` (`0 -> 1`), `node-graph`
//!   (`11`), and `wgpu-scene` (`3`);
//! - Default disabled `last_step_timings() == None`, `VirtualClock` invariance, zero new tracing
//!   span fields or log events, and bit-identical committed check bytes (`counter-cli.json`,
//!   `counter-mcp.json`), newly recorded check bytes, and cross-OS `answer_digest` with timings
//!   disabled versus enabled in both layout modes.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use blitz_test_harness::{BackendMask, Clock, DEFAULT_DEVICE_TIMEOUT, enumerate_headless_adapters};
use escher_driver::{
    ArgValue, Call, Check, MAX_CHECK_BYTES, MAX_CHECK_STEPS, Outcome, RecordingStop,
    RecordingStopReason, Session, StepTimings, answer_digest,
};
use seven_guis::stand::{self, LeanTask};
use tracing::{Event, Id, Metadata, Subscriber, span};

mod session_common;
use session_common::{
    advance, canvas, click, drag_by, hold, lint, press, screenshot, screenshot_of, scroll,
    snapshot, state_dir, wheel,
};

#[cfg(unix)]
use std::ffi::OsString;
#[cfg(unix)]
use std::fs;
#[cfg(unix)]
use std::io;
#[cfg(unix)]
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::process::ExitCode;

#[cfg(unix)]
use escher_driver::SessionError;
#[cfg(unix)]
use session_common::{mcp_tool_result, serve_lines, tool_call};

const COMMITTED_CHECKS: [(&str, &[u8]); 2] = [
    (
        "counter-cli.json",
        include_bytes!("../checks/counter-cli.json"),
    ),
    (
        "counter-mcp.json",
        include_bytes!("../checks/counter-mcp.json"),
    ),
];

fn mode_name(incremental: bool) -> &'static str {
    if incremental { "incremental" } else { "full" }
}

fn hold_circle_drawer(incremental: bool) -> Session {
    Session::start("circle-drawer", move || {
        stand::boot_circle_drawer(stand::options(incremental))
    })
    .expect("circle-drawer is a label")
}

fn hold_node_graph(incremental: bool) -> Session {
    Session::start("node-graph", move || {
        stand::boot_node_graph(stand::options(incremental))
    })
    .expect("node-graph is a label")
}

fn hold_wgpu_scene(incremental: bool) -> Session {
    Session::start("wgpu-scene", move || {
        stand::boot_wgpu_scene(stand::options(incremental))
    })
    .expect("wgpu-scene is a label")
}

#[track_caller]
fn assert_ms_some(value: Option<f64>, context: &str) {
    let ms = value.unwrap_or_else(|| panic!("{context}: expected Some(ms), got None"));
    assert!(
        ms.is_finite() && ms >= 0.0,
        "{context}: expected finite non-negative ms, got {ms}"
    );
}

#[track_caller]
fn assert_stop_sterile(stop: RecordingStop, forbidden_tokens: &[&str], context: &str) {
    let reason = stop.reason.to_string();
    let full = stop.to_string();
    assert!(
        !reason.is_empty() && full.starts_with(&reason),
        "{context}: display must start with reason"
    );
    for text in [&reason, &full] {
        assert!(!text.contains('/'), "{context}: leaked '/' in {text:?}");
        assert!(
            !text.bytes().any(|b| b == 0x1b),
            "{context}: leaked ESC in {text:?}"
        );
        for token in forbidden_tokens {
            assert!(
                !text.contains(token),
                "{context}: leaked forbidden token {token:?} in {text:?}"
            );
        }
    }
}

#[test]
fn public_recording_cap_constants_and_stop_display_are_accessible_and_host_sterile() {
    assert_eq!(MAX_CHECK_STEPS, 400);
    assert_eq!(MAX_CHECK_BYTES, 1_048_576);

    for (idx, stop) in [
        RecordingStop {
            reason: RecordingStopReason::StepLimitExceeded,
            steps: MAX_CHECK_STEPS + 1,
            bytes: 32_768,
        },
        RecordingStop {
            reason: RecordingStopReason::ByteLimitExceeded,
            steps: 12,
            bytes: MAX_CHECK_BYTES + 1,
        },
        RecordingStop {
            reason: RecordingStopReason::WriteFailed(std::io::ErrorKind::AlreadyExists),
            steps: 3,
            bytes: 512,
        },
    ]
    .into_iter()
    .enumerate()
    {
        assert_stop_sterile(
            stop,
            &["check-1", "counter", "tmp", "secret"],
            &format!("sample-{idx}"),
        );
    }
}

#[cfg(not(unix))]
#[test]
fn off_unix_recording_refuses_unsupported_with_no_recording_stop() {
    let (session, _ticks) = hold(LeanTask::Counter, false);
    assert_eq!(session.recording_stop(), None);
    let dir = std::path::Path::new("st-diag-off-unix");
    assert!(matches!(
        session.recording_into(dir),
        Err(escher_driver::SessionError::Unsupported)
    ));
    assert!(!dir.exists());
}

#[cfg(unix)]
fn fresh_dir(name: &str) -> PathBuf {
    let dir = state_dir(name);
    let _ = fs::remove_dir_all(&dir);
    dir
}

#[cfg(unix)]
fn dir_entries(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .expect("directory is readable")
        .map(|entry| {
            entry
                .expect("entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    names.sort();
    names
}

#[cfg(unix)]
#[test]
fn recording_stop_diagnostics_cover_step_byte_and_write_limits_with_clean_cleanup_and_zero_logs() {
    let secret_payload = "diagnostic-content-sentinel-9Xz";
    for incremental in [false, true] {
        let mode = mode_name(incremental);

        // 1. StepLimitExceeded on Counter.
        let step_dir = fresh_dir(&format!("diag-steps-{mode}"));
        let step_dir_str = step_dir.to_string_lossy().into_owned();
        let ((), logs) = escher_telemetry::capture(|| {
            let mut session = hold(LeanTask::Counter, incremental)
                .0
                .recording_into(&step_dir)
                .expect("recording starts");
            let snap = snapshot();
            for step_idx in 1..MAX_CHECK_STEPS {
                assert!(session.run(&snap).is_ok(), "{mode}: step {step_idx} ok");
                assert_eq!(session.recording_stop(), None, "{mode}: step {step_idx}");
                assert!(!session.recording_failed(), "{mode}: step {step_idx}");
            }
            assert!(
                step_dir.join("check-1.json").exists(),
                "{mode}: check exists at cap"
            );
            assert!(
                session.run(&snap).is_ok(),
                "{mode}: overflowing call still runs"
            );
            let stop = session
                .recording_stop()
                .expect("step limit stop diagnostic recorded");
            assert_eq!(stop.reason, RecordingStopReason::StepLimitExceeded);
            assert_eq!(stop.steps, MAX_CHECK_STEPS + 1);
            assert!(stop.bytes > 0 && stop.bytes <= MAX_CHECK_BYTES);
            // Sticky recording_stop vs one-shot recording_failed.
            assert_eq!(session.recording_stop(), Some(stop));
            assert!(session.recording_failed());
            assert!(!session.recording_failed());
            assert_eq!(session.recording_stop(), Some(stop));
            assert_stop_sterile(stop, &[&step_dir_str, "check-1.json", "counter"], mode);
            assert!(
                dir_entries(&step_dir).is_empty(),
                "{mode}: partial check and temp files cleanly removed"
            );
        });
        assert!(logs.is_empty(), "{mode}: step-limit stop emits zero logs");
        let _ = fs::remove_dir_all(&step_dir);

        // 2. ByteLimitExceeded on Cells using snapshot() (~16 KiB per step) plus a sentinel call.
        let byte_dir = fresh_dir(&format!("diag-bytes-{mode}"));
        let byte_dir_str = byte_dir.to_string_lossy().into_owned();
        let ((), logs) = escher_telemetry::capture(|| {
            let mut session = Session::start("cells", move || {
                stand::boot_cells(stand::options(incremental))
            })
            .expect("cells starts")
            .recording_into(&byte_dir)
            .expect("recording starts");
            let _ = session.run(&click(secret_payload));
            let snap = snapshot();
            let mut ran = 1usize;
            while session.recording_stop().is_none() {
                assert!(session.run(&snap).is_ok(), "{mode}: cells snapshot ok");
                ran += 1;
                assert!(
                    ran < MAX_CHECK_STEPS,
                    "{mode}: must hit byte cap before step cap"
                );
            }
            let stop = session.recording_stop().expect("byte limit stop recorded");
            assert_eq!(stop.reason, RecordingStopReason::ByteLimitExceeded);
            assert_eq!(stop.steps, ran + 1);
            assert!(stop.bytes > MAX_CHECK_BYTES);
            assert!(session.recording_failed());
            assert!(!session.recording_failed());
            assert_eq!(session.recording_stop(), Some(stop));
            assert_stop_sterile(
                stop,
                &[&byte_dir_str, secret_payload, "check-1.json", "cells"],
                mode,
            );
            assert!(
                dir_entries(&byte_dir).is_empty(),
                "{mode}: byte-limit stop leaves zero files"
            );
        });
        assert!(logs.is_empty(), "{mode}: byte-limit stop emits zero logs");
        let _ = fs::remove_dir_all(&byte_dir);

        // 3. WriteFailed with foreign file preservation (`.check-1.json.tmp` and `foreign.keep`).
        let write_dir = fresh_dir(&format!("diag-write-{mode}"));
        let write_dir_str = write_dir.to_string_lossy().into_owned();
        let ((), logs) = escher_telemetry::capture(|| {
            let mut session = hold(LeanTask::Counter, incremental)
                .0
                .recording_into(&write_dir)
                .expect("recording starts");
            assert!(session.run(&snapshot()).is_ok());
            fs::write(write_dir.join(".check-1.json.tmp"), "foreign-tmp")
                .expect("foreign tmp written");
            fs::write(write_dir.join("foreign.keep"), "foreign-keep")
                .expect("foreign keep written");
            assert!(session.run(&click("counter-increment")).is_ok());
            let stop = session
                .recording_stop()
                .expect("write failure stop recorded");
            assert_eq!(
                stop.reason,
                RecordingStopReason::WriteFailed(io::ErrorKind::AlreadyExists)
            );
            assert_eq!(stop.steps, 3);
            assert!(stop.bytes > 0);
            assert!(session.recording_failed());
            assert!(!session.recording_failed());
            assert_eq!(session.recording_stop(), Some(stop));
            assert_stop_sterile(stop, &[&write_dir_str, "foreign-tmp", "check-1"], mode);
            assert!(!write_dir.join("check-1.json").exists());
            assert_eq!(
                dir_entries(&write_dir),
                vec![".check-1.json.tmp".to_string(), "foreign.keep".to_string()]
            );
            assert_eq!(
                fs::read_to_string(write_dir.join(".check-1.json.tmp"))
                    .ok()
                    .as_deref(),
                Some("foreign-tmp")
            );
            assert_eq!(
                fs::read_to_string(write_dir.join("foreign.keep"))
                    .ok()
                    .as_deref(),
                Some("foreign-keep")
            );
        });
        assert!(logs.is_empty(), "{mode}: write-fail stop emits zero logs");
        let _ = fs::remove_dir_all(&write_dir);
    }
}

#[cfg(unix)]
const SOCKET_DIR: &str = "st-diag";
#[cfg(unix)]
const SOCKET_REC_DIR: &str = "st-diag-rec";

#[cfg(unix)]
#[test]
#[ignore = "spawned as a socket host by recording_failed_wire_contracts_hold_across_socket_cli_and_mcp"]
fn recording_diag_socket_host() {
    let rec_dir = state_dir(SOCKET_REC_DIR);
    let session = hold(LeanTask::Counter, true)
        .0
        .recording_into(&rec_dir)
        .expect("recording starts");
    escher_driver::serve(&state_dir(SOCKET_DIR), session, Duration::from_secs(60))
        .expect("socket host serves until stopped");
}

#[cfg(unix)]
#[test]
fn recording_failed_wire_contracts_hold_across_socket_cli_and_mcp() {
    // 1. Socket + CLI exit-3 contract.
    let sock_dir = state_dir(SOCKET_DIR);
    let rec_dir = fresh_dir(SOCKET_REC_DIR);
    session_common::clear(&sock_dir);

    let started = escher_driver::start(
        &sock_dir,
        session_common::host_command("recording_diag_socket_host"),
        session_common::READY,
    )
    .expect("socket host starts");
    let mut host = session_common::Host::new(started.child);

    let first = escher_driver::call(&sock_dir, &snapshot()).expect("first call succeeds");
    assert!(first.accepted);
    assert!(rec_dir.join("check-1.json").exists());

    // Block the rewrite temporary path so the next socket call triggers `recording-failed`.
    fs::write(rec_dir.join(".check-1.json.tmp"), "foreign").expect("blocker written");
    let err = escher_driver::call(&sock_dir, &click("counter-increment"))
        .expect_err("wire call reports SessionError::RecordingFailed");
    assert_eq!(err, SessionError::RecordingFailed);
    assert!(!rec_dir.join("check-1.json").exists());
    assert_eq!(
        fs::read_to_string(rec_dir.join(".check-1.json.tmp"))
            .ok()
            .as_deref(),
        Some("foreign")
    );

    // Subsequent call after one-shot recording-failed succeeds normally over the socket.
    let after = escher_driver::call(&sock_dir, &snapshot()).expect("subsequent call succeeds");
    assert!(after.accepted);

    // CLI exits 3 when a recording fails during a CLI command against a live socket.
    assert!(escher_driver::stop(&sock_dir).is_ok());
    assert_eq!(host.exit_code(), Some(0));

    // Re-verify CLI exit 3 via a second recorded host where the CLI itself triggers the failure.
    let _ = fs::remove_dir_all(&rec_dir);
    session_common::clear(&sock_dir);
    let started2 = escher_driver::start(
        &sock_dir,
        session_common::host_command("recording_diag_socket_host"),
        session_common::READY,
    )
    .expect("second socket host starts");
    let mut host2 = session_common::Host::new(started2.child);
    fs::write(rec_dir.join(".check-1.json.tmp"), "foreign-cli").expect("cli blocker written");
    let sock_str = sock_dir.to_string_lossy().into_owned();
    let cli_code = escher_driver::command_line(
        ["snapshot", "--session", sock_str.as_str()]
            .into_iter()
            .map(OsString::from),
        &["counter"],
        |_| Err(SessionError::Unsupported),
    );
    assert_eq!(
        cli_code,
        ExitCode::from(3),
        "CLI must preserve exit 3 on recording-failed"
    );
    assert!(!rec_dir.join("check-1.json").exists());
    assert!(escher_driver::stop(&sock_dir).is_ok());
    assert_eq!(host2.exit_code(), Some(0));
    let _ = fs::remove_dir_all(&rec_dir);

    // 2. MCP `isError: true` + `recording-failed` contract (no leaked stop detail fields).
    let mcp_rec = fresh_dir("diag-mcp-rec");
    let mcp_rec_for_boot = mcp_rec.clone();
    let requests = vec![
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"test","version":"1"}}}"#.to_string(),
        tool_call(2, "start", r#"{"app":"counter"}"#),
        tool_call(3, "snapshot", "{}"),
    ];
    let replies = serve_lines(&requests, &["counter"], move |app| {
        assert_eq!(app, "counter");
        let session = hold(LeanTask::Counter, true)
            .0
            .recording_into(&mcp_rec_for_boot)?;
        fs::write(mcp_rec_for_boot.join(".check-1.json.tmp"), "mcp-foreign")
            .expect("mcp blocker written");
        Ok(session)
    });
    assert_eq!(replies.len(), 3);
    let (is_error, text) = mcp_tool_result(&replies[2]);
    assert!(is_error, "MCP must flag recording-failed as isError");
    assert!(
        text.contains(r#""kind":"recording-failed""#),
        "MCP text must carry fixed recording-failed kind: {text}"
    );
    assert!(
        !text.contains("steps=") && !text.contains("bytes="),
        "MCP wire contract must not add new diagnostic fields: {text}"
    );
    assert!(!mcp_rec.join("check-1.json").exists());
    let _ = fs::remove_dir_all(&mcp_rec);
}

#[test]
fn step_timings_measure_all_phases_and_exact_virtual_nodes_across_stand_apps_in_both_modes() {
    let has_wgpu_adapter =
        !enumerate_headless_adapters(BackendMask::PRIMARY, DEFAULT_DEVICE_TIMEOUT)
            .expect("adapter enumeration succeeds")
            .is_empty();

    for incremental in [false, true] {
        let mode = mode_name(incremental);

        // 1. Counter: 0 virtual nodes; acting -> settle + virtual_sync; screenshot -> paint + readback.
        let mut counter = hold(LeanTask::Counter, incremental).0;
        assert_eq!(counter.last_step_timings(), None);
        assert!(counter.run(&snapshot()).is_ok());
        assert_eq!(
            counter.last_step_timings(),
            None,
            "{mode}: default disabled session leaves last_step_timings None"
        );
        counter.set_step_timings(true);
        let clock_before = counter.harness().clock().now();
        assert!(counter.run(&snapshot()).is_ok());
        let snap_t = counter
            .last_step_timings()
            .expect("counter snapshot timings");
        assert_eq!(snap_t.settle_ms, None);
        assert_eq!(snap_t.paint_ms, None);
        assert_eq!(snap_t.readback_ms, None);
        assert_ms_some(snap_t.virtual_sync_ms, &format!("{mode} counter snapshot"));
        assert_eq!(
            snap_t.virtual_nodes, 0,
            "{mode}: counter has 0 virtual nodes"
        );

        assert!(counter.run(&click("counter-increment")).is_ok());
        let click_t = counter.last_step_timings().expect("counter click timings");
        assert_ms_some(click_t.settle_ms, &format!("{mode} counter click settle"));
        assert_ms_some(
            click_t.virtual_sync_ms,
            &format!("{mode} counter click virtual_sync"),
        );
        assert_eq!(click_t.paint_ms, None);
        assert_eq!(click_t.readback_ms, None);
        assert_eq!(click_t.virtual_nodes, 0);

        assert!(counter.run(&screenshot()).is_ok());
        let shot_t = counter.last_step_timings().expect("counter shot timings");
        assert_eq!(shot_t.settle_ms, None);
        assert_ms_some(shot_t.paint_ms, &format!("{mode} counter shot paint"));
        assert_ms_some(shot_t.readback_ms, &format!("{mode} counter shot readback"));
        assert_eq!(shot_t.virtual_sync_ms, None);
        assert_eq!(shot_t.virtual_nodes, 0);
        assert_eq!(
            counter.harness().clock().now(),
            clock_before,
            "{mode}: non-advance verbs leave VirtualClock invariant with timings enabled"
        );

        assert!(counter.run(&advance(250)).is_ok());
        let adv_t = counter
            .last_step_timings()
            .expect("counter advance timings");
        assert_ms_some(adv_t.settle_ms, &format!("{mode} counter advance settle"));
        assert_eq!(
            counter.harness().clock().now(),
            clock_before + Duration::from_millis(250),
            "{mode}: advance moves VirtualClock by exact requested ms"
        );

        // 2. Circle Drawer: 0 -> 1 virtual node after clicking canvas; lint & canvas record paint_ms.
        let mut cd = hold_circle_drawer(incremental).with_step_timings(true);
        assert!(cd.run(&snapshot()).is_ok());
        let cd_boot = cd.last_step_timings().expect("circle-drawer boot timings");
        assert_eq!(
            cd_boot.virtual_nodes, 0,
            "{mode}: circle-drawer boots with 0 circles"
        );

        assert!(cd.run(&click("circle-canvas")).is_ok());
        let cd_clicked = cd.last_step_timings().expect("circle-drawer click timings");
        assert_ms_some(
            cd_clicked.settle_ms,
            &format!("{mode} circle-drawer settle"),
        );
        assert_ms_some(
            cd_clicked.virtual_sync_ms,
            &format!("{mode} circle-drawer virtual_sync"),
        );
        assert_eq!(
            cd_clicked.virtual_nodes, 1,
            "{mode}: clicking circle-canvas creates 1 virtual node"
        );

        assert!(cd.run(&canvas("circle-canvas")).is_ok());
        let cd_canvas = cd
            .last_step_timings()
            .expect("circle-drawer canvas timings");
        assert_ms_some(
            cd_canvas.paint_ms,
            &format!("{mode} circle-drawer canvas paint"),
        );
        assert_ms_some(
            cd_canvas.virtual_sync_ms,
            &format!("{mode} circle-drawer canvas virtual_sync"),
        );
        assert_eq!(cd_canvas.virtual_nodes, 1);

        assert!(cd.run(&lint()).is_ok());
        let cd_lint = cd.last_step_timings().expect("circle-drawer lint timings");
        assert_ms_some(
            cd_lint.paint_ms,
            &format!("{mode} circle-drawer lint paint"),
        );
        assert_eq!(cd_lint.virtual_nodes, 1);

        // 3. Node Graph: 4 nodes + 7 ports = 11 virtual nodes; drag + canvas + screenshot_of.
        let mut ng = hold_node_graph(incremental).with_step_timings(true);
        assert!(ng.run(&snapshot()).is_ok());
        let ng_boot = ng.last_step_timings().expect("node-graph boot timings");
        assert_eq!(
            ng_boot.virtual_nodes, 11,
            "{mode}: node-graph has 11 active virtual nodes"
        );
        assert!(ng.run(&drag_by("ng-canvas///node-src", 20, 10)).is_ok());
        let ng_drag = ng.last_step_timings().expect("node-graph drag timings");
        assert_ms_some(ng_drag.settle_ms, &format!("{mode} node-graph drag settle"));
        assert_ms_some(
            ng_drag.virtual_sync_ms,
            &format!("{mode} node-graph drag virtual_sync"),
        );
        assert_eq!(ng_drag.virtual_nodes, 11);

        assert!(ng.run(&screenshot_of("ng-canvas")).is_ok());
        let ng_shot = ng.last_step_timings().expect("node-graph shot timings");
        assert_ms_some(ng_shot.paint_ms, &format!("{mode} node-graph shot paint"));
        assert_ms_some(
            ng_shot.readback_ms,
            &format!("{mode} node-graph shot readback"),
        );
        assert_ms_some(
            ng_shot.virtual_sync_ms,
            &format!("{mode} node-graph shot virtual_sync"),
        );
        assert_eq!(ng_shot.virtual_nodes, 11);

        // 4. WGPU Scene: 3 virtual nodes; live WGPU canvas readback when adapter exists.
        let mut ws = hold_wgpu_scene(incremental).with_step_timings(true);
        assert!(ws.run(&snapshot()).is_ok());
        let ws_boot = ws.last_step_timings().expect("wgpu-scene boot timings");
        assert_eq!(
            ws_boot.virtual_nodes, 3,
            "{mode}: wgpu-scene has 3 virtual nodes"
        );

        let ws_canvas_res = ws.run(&canvas("ws-viewport"));
        let ws_canvas_t = ws.last_step_timings().expect("wgpu-scene canvas timings");
        assert_ms_some(
            ws_canvas_t.paint_ms,
            &format!("{mode} wgpu-scene canvas paint"),
        );
        assert_ms_some(
            ws_canvas_t.virtual_sync_ms,
            &format!("{mode} wgpu-scene canvas virtual_sync"),
        );
        assert_eq!(ws_canvas_t.virtual_nodes, 3);
        if has_wgpu_adapter {
            assert!(
                matches!(
                    ws_canvas_res,
                    Ok(Outcome::CanvasSummary { wgpu: Some(_), .. })
                ),
                "{mode}: live WGPU adapter produces WgpuViewportMetadata"
            );
            assert_ms_some(
                ws_canvas_t.readback_ms,
                &format!("{mode} wgpu-scene live WGPU canvas readback"),
            );
        }
    }
}

#[test]
fn step_timings_preserve_committed_checks_recorded_bytes_digests_clock_and_zero_logs() {
    for incremental in [false, true] {
        let mode = mode_name(incremental);

        // 1. Committed Counter checks replay identically with step timings enabled vs disabled.
        for (file, bytes) in COMMITTED_CHECKS {
            let check = Check::from_bytes(bytes).expect("committed check parses");
            let mut off = hold(LeanTask::Counter, incremental).0;
            let mut on = hold(LeanTask::Counter, incremental)
                .0
                .with_step_timings(true);
            let replay_off = check.replay(&mut off);
            let replay_on = check.replay(&mut on);
            assert!(
                replay_off.holds() && replay_on.holds(),
                "{mode} {file}: committed check holds with timings off and on"
            );
            assert_eq!(replay_off.ran(), replay_on.ran());
            assert_eq!(off.last_step_timings(), None);
            assert!(on.last_step_timings().is_some());
            assert_eq!(
                off.harness().clock().now(),
                on.harness().clock().now(),
                "{mode} {file}: VirtualClock identical"
            );
        }

        // 2. Identical multi-verb script produces bit-identical answer_digest, VirtualClock,
        // zero log events, and bit-identical newly recorded check bytes (Unix).
        let calls = [
            snapshot(),
            click("counter-increment"),
            press("tab", false),
            advance(150),
            scroll("counter-increment"),
            wheel(10, 10, None, Some(-40), false, false, false),
            lint(),
            screenshot(),
            screenshot_of("counter-increment"),
            Call {
                verb: "click".to_string(),
                args: vec![("id".to_string(), ArgValue::Text("no-such-id".to_string()))],
            },
        ];

        let mut off = hold(LeanTask::Counter, incremental).0;
        let mut on = hold(LeanTask::Counter, incremental)
            .0
            .with_step_timings(true);

        #[cfg(unix)]
        let (dir_off, dir_on) = (
            fresh_dir(&format!("diag-parity-off-{mode}")),
            fresh_dir(&format!("diag-parity-on-{mode}")),
        );
        #[cfg(unix)]
        {
            off = off.recording_into(&dir_off).expect("off recording starts");
            on = on.recording_into(&dir_on).expect("on recording starts");
        }

        let (timings_seen, logs) = escher_telemetry::capture(|| {
            let mut timings: Vec<StepTimings> = Vec::with_capacity(calls.len());
            for (idx, call) in calls.iter().enumerate() {
                let ans_off = off.run(call);
                let ans_on = on.run(call);
                assert_eq!(
                    answer_digest(&ans_off),
                    answer_digest(&ans_on),
                    "{mode}: step {idx} answer_digest identical with timings off vs on"
                );
                assert_eq!(
                    off.harness().clock().now(),
                    on.harness().clock().now(),
                    "{mode}: step {idx} VirtualClock identical"
                );
                assert_eq!(off.last_step_timings(), None);
                timings.push(
                    on.last_step_timings()
                        .unwrap_or_else(|| panic!("{mode}: step {idx} must record timings")),
                );
            }
            timings
        });
        assert!(logs.is_empty(), "{mode}: timings must emit zero log events");
        assert_eq!(timings_seen.len(), calls.len());

        #[cfg(unix)]
        {
            let bytes_off = fs::read(dir_off.join("check-1.json")).expect("off check exists");
            let bytes_on = fs::read(dir_on.join("check-1.json")).expect("on check exists");
            assert_eq!(
                bytes_off, bytes_on,
                "{mode}: freshly recorded check bytes are bit-identical with timings off vs on"
            );
            let _ = fs::remove_dir_all(&dir_off);
            let _ = fs::remove_dir_all(&dir_on);
        }
    }
}

struct CommandSpanRecorder {
    span_fields: Arc<Mutex<Vec<Vec<String>>>>,
    events: Arc<Mutex<usize>>,
}

impl Subscriber for CommandSpanRecorder {
    fn enabled(&self, _metadata: &Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, span: &span::Attributes<'_>) -> Id {
        if span.metadata().target() == "escher_driver" && span.metadata().name() == "command" {
            let names: Vec<String> = span
                .metadata()
                .fields()
                .iter()
                .map(|field| field.name().to_string())
                .collect();
            self.span_fields.lock().expect("lock").push(names);
        }
        Id::from_u64(1)
    }

    fn record(&self, _span: &Id, _values: &span::Record<'_>) {}
    fn record_follows_from(&self, _span: &Id, _follows: &Id) {}

    fn event(&self, event: &Event<'_>) {
        if event.metadata().target().starts_with("escher_driver") {
            *self.events.lock().expect("lock") += 1;
        }
    }

    fn enter(&self, _span: &Id) {}
    fn exit(&self, _span: &Id) {}
}

#[test]
fn step_timings_add_zero_command_span_fields_and_zero_driver_events() {
    let span_fields = Arc::new(Mutex::new(Vec::new()));
    let events = Arc::new(Mutex::new(0usize));
    let subscriber = CommandSpanRecorder {
        span_fields: Arc::clone(&span_fields),
        events: Arc::clone(&events),
    };
    let expected = [
        "verb", "cause", "settled", "busy", "passes", "added", "removed", "changed",
    ];

    tracing::subscriber::with_default(subscriber, || {
        let mut session = hold(LeanTask::Counter, true).0.with_step_timings(true);
        assert!(session.run(&snapshot()).is_ok());
        assert!(session.run(&click("counter-increment")).is_ok());
        assert!(session.run(&screenshot()).is_ok());
    });

    let recorded = span_fields.lock().expect("lock");
    assert_eq!(recorded.len(), 3, "three command spans recorded");
    for (idx, fields) in recorded.iter().enumerate() {
        let actual: Vec<&str> = fields.iter().map(String::as_str).collect();
        assert_eq!(
            actual, expected,
            "span {idx} must keep exact 8 ratified fields"
        );
    }
    assert_eq!(
        *events.lock().expect("lock"),
        0,
        "zero driver tracing events emitted with step timings active"
    );
}
