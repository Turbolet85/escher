//! Off unix a recording is refused as `Unsupported`, its directory never created. A child module
//! of `recording`, so its test keeps its `recording::off_unix_tests` path.

use std::ffi::OsString;
use std::process::ExitCode;

use blitz_test_harness::Harness;

use super::*;
use crate::Session;

#[test]
fn off_unix_a_recording_is_refused_as_unsupported() {
    const RECORD_DIR: &str = "kept-off-unix";
    const STATE_DIR: &str = "state-off-unix";

    let dir = Path::new(RECORD_DIR);
    let state = Path::new(STATE_DIR);
    assert_eq!(
        (crate::MAX_CHECK_STEPS, crate::MAX_CHECK_BYTES),
        (400, 1_048_576)
    );
    let sample_stop = crate::RecordingStop {
        reason: crate::RecordingStopReason::WriteFailed(std::io::ErrorKind::Unsupported),
        steps: 2,
        bytes: 64,
    };
    let sample_display = sample_stop.to_string();
    assert!(!sample_display.contains('/') && !sample_display.bytes().any(|b| b == 0x1b));

    let session = Session::start("counter", || {
        Harness::from_component(|| Ok(Default::default()))
    })
    .expect("session starts");
    assert_eq!(session.recording_stop(), None);
    assert!(matches!(
        session.recording_into(dir),
        Err(SessionError::Unsupported)
    ));

    assert!(matches!(prepare_dir(dir), Err(SessionError::Unsupported)));
    assert!(matches!(
        Recording::create(dir, "counter"),
        Err(SessionError::Unsupported)
    ));
    assert!(!dir.exists());

    let apps = ["counter"];

    let start_code = crate::command_line(
        [
            "start",
            "counter",
            "--session",
            STATE_DIR,
            "--record",
            RECORD_DIR,
        ]
        .into_iter()
        .map(OsString::from),
        &apps,
        |_| Err(SessionError::Unsupported),
    );
    assert_eq!(start_code, ExitCode::from(3));

    let mcp_code = crate::command_line(
        ["mcp", "--record", RECORD_DIR]
            .into_iter()
            .map(OsString::from),
        &apps,
        |_| Err(SessionError::Unsupported),
    );
    assert_eq!(mcp_code, ExitCode::from(3));

    let mut serve_booted = false;
    let serve_code = crate::command_line(
        [
            "serve",
            "counter",
            "--session",
            STATE_DIR,
            "--record",
            RECORD_DIR,
        ]
        .into_iter()
        .map(OsString::from),
        &apps,
        |app| {
            serve_booted = true;
            Session::start(app, || Harness::from_component(|| Ok(Default::default())))
        },
    );
    assert!(serve_booted);
    assert_eq!(serve_code, ExitCode::from(3));

    assert!(!dir.exists());
    assert!(!state.exists());
}
