//! Unix host unit tests: staged owner-only socket creation, live vs. stale conflict handling,
//! path-length ceiling, cross-Unix peer-UID authentication, fail-closed rejection invariants,
//! and stop-stream EOF synchronization.

use std::fs::{self, Permissions};
use std::io::{self, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use blitz_test_harness::Harness;
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

use super::imp::{
    answer_until_done_with, bind, create_staging_dir, effective_uid, max_sun_path, peer_uid,
    peer_uid_from_fd, prepare_state_dir, publish_socket_with, verify_peer_uid,
};
use super::{IDLE_EXPIRY, serve};
use crate::wire;
use crate::{Session, SessionError, attach, stop};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

/// A unique, short temporary state directory path cleaned up on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("eh-{}-{}-{seq}", std::process::id(), tag));
        let _ = fs::remove_dir_all(&dir);
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path)
        .expect("path exists")
        .permissions()
        .mode()
        & 0o777
}

fn listing(dir: &Path) -> Vec<String> {
    let mut entries: Vec<String> = fs::read_dir(dir)
        .expect("state directory is readable")
        .map(|entry| {
            entry
                .expect("directory entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    entries.sort();
    entries
}

fn empty_session(label: &str) -> Session {
    Session::start(label, || Harness::from_component(|| Ok(Default::default())))
        .expect("valid session label")
}

/// Minimal `tracing::Subscriber` counting every span and event emitted on the current thread.
struct CountingSubscriber(Arc<AtomicUsize>);

impl Subscriber for CountingSubscriber {
    fn enabled(&self, _metadata: &Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, _span: &Attributes<'_>) -> Id {
        self.0.fetch_add(1, Ordering::Relaxed);
        Id::from_u64(1)
    }

    fn record(&self, _span: &Id, _values: &Record<'_>) {}

    fn record_follows_from(&self, _span: &Id, _follows: &Id) {}

    fn event(&self, _event: &Event<'_>) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }

    fn enter(&self, _span: &Id) {}

    fn exit(&self, _span: &Id) {}
}

#[test]
fn staged_bind_publishes_owner_only_socket_with_no_staging_residue() {
    let dir = TempDir::new("s0");
    assert_eq!(prepare_state_dir(dir.path()), Ok(true));
    assert_eq!(mode(dir.path()), 0o700);
    assert_eq!(prepare_state_dir(dir.path()), Ok(false));

    let socket = dir.path().join(wire::SOCKET_FILE);
    let listener = bind(dir.path(), &socket).expect("staged bind succeeds");
    assert_eq!(mode(&socket), 0o600);
    assert_eq!(listing(dir.path()), vec![wire::SOCKET_FILE.to_string()]);
    drop(listener);

    // Pre-existing `.s0` staging entry is skipped cleanly to `.s1` and cleaned up.
    let dir_skip = TempDir::new("s1");
    assert_eq!(prepare_state_dir(dir_skip.path()), Ok(true));
    fs::create_dir(dir_skip.path().join(".s0")).expect("pre-occupy .s0");
    let socket_skip = dir_skip.path().join(wire::SOCKET_FILE);
    let listener_skip = bind(dir_skip.path(), &socket_skip).expect("skips occupied .s0");
    assert_eq!(mode(&socket_skip), 0o600);
    assert_eq!(
        listing(dir_skip.path()),
        vec![".s0".to_string(), wire::SOCKET_FILE.to_string()]
    );
    drop(listener_skip);

    // An existing state directory open to group or others is refused.
    let dir_open = TempDir::new("op");
    fs::create_dir(dir_open.path()).expect("create open dir");
    fs::set_permissions(dir_open.path(), Permissions::from_mode(0o750)).expect("open to group");
    assert_eq!(
        prepare_state_dir(dir_open.path()),
        Err(SessionError::StateDirNotPrivate)
    );

    // Exhausting all 256 `.s0`..`.sff` staging slots fails cleanly with AlreadyExists.
    let dir_full = TempDir::new("s2");
    assert_eq!(prepare_state_dir(dir_full.path()), Ok(true));
    for slot in 0u8..=u8::MAX {
        fs::create_dir(dir_full.path().join(format!(".s{slot:x}"))).expect("occupy slot");
    }
    assert_eq!(
        create_staging_dir(dir_full.path()),
        Err(SessionError::Io(io::ErrorKind::AlreadyExists))
    );
}

#[test]
fn bind_refuses_live_socket_without_clobbering_it() {
    let dir = TempDir::new("lv");
    assert_eq!(prepare_state_dir(dir.path()), Ok(true));
    let socket = dir.path().join(wire::SOCKET_FILE);

    let live = bind(dir.path(), &socket).expect("initial bind succeeds");
    assert_eq!(mode(&socket), 0o600);

    // A second bind sees the live socket, returns AlreadyRunning, and leaves zero staging residue.
    assert!(matches!(
        bind(dir.path(), &socket),
        Err(SessionError::AlreadyRunning)
    ));
    assert_eq!(listing(dir.path()), vec![wire::SOCKET_FILE.to_string()]);

    // Drain the liveness probe connection made by the refused second `bind`, then verify the
    // original listener still accepts fresh connections on the untouched socket.
    let _probe = live
        .accept()
        .expect("live listener received liveness probe");
    let acceptor = thread::spawn(move || {
        let (mut server, _) = live.accept().expect("live listener accepts");
        server.write_all(b"alive").expect("writes probe");
    });
    let mut client = UnixStream::connect(&socket).expect("connects to live socket");
    let mut buf = Vec::new();
    client.read_to_end(&mut buf).expect("reads probe");
    assert_eq!(buf, b"alive");
    acceptor.join().expect("acceptor finishes");
}

#[test]
fn bind_replaces_stale_socket_with_owner_only_socket() {
    let dir = TempDir::new("st");
    assert_eq!(prepare_state_dir(dir.path()), Ok(true));
    let socket = dir.path().join(wire::SOCKET_FILE);

    // Create a dead socket file with overly broad mode to prove replacement publishes mode 0600.
    let dead = UnixListener::bind(&socket).expect("bind dead socket");
    fs::set_permissions(&socket, Permissions::from_mode(0o644)).expect("set broad mode");
    drop(dead);
    assert_eq!(mode(&socket), 0o644);

    let listener = bind(dir.path(), &socket).expect("replaces stale socket");
    assert_eq!(mode(&socket), 0o600);
    assert_eq!(listing(dir.path()), vec![wire::SOCKET_FILE.to_string()]);

    let acceptor = thread::spawn(move || listener.accept().is_ok());
    assert!(UnixStream::connect(&socket).is_ok());
    assert!(acceptor.join().expect("acceptor finishes"));
}

#[test]
fn bind_enforces_exact_state_dir_too_long_bound() {
    let expected_state_dir_max = if cfg!(target_os = "linux") { 94 } else { 90 };
    let max_state_dir = max_sun_path() - (wire::SOCKET_FILE.len() + 1);
    assert_eq!(max_state_dir, expected_state_dir_max);

    // Exact ceiling succeeds when parent leaves room for the padded directory name.
    let base = std::env::temp_dir();
    let prefix = format!("{}/eh-{}-", base.display(), std::process::id());
    if prefix.len() < max_state_dir {
        let pad = max_state_dir - prefix.len();
        let at_bound = PathBuf::from(format!("{prefix}{}", "b".repeat(pad)));
        assert_eq!(at_bound.as_os_str().as_bytes().len(), max_state_dir);
        let _ = fs::remove_dir_all(&at_bound);
        assert_eq!(prepare_state_dir(&at_bound), Ok(true));
        let socket = at_bound.join(wire::SOCKET_FILE);
        let listener = bind(&at_bound, &socket).expect("path at exact ceiling binds");
        assert_eq!(mode(&socket), 0o600);
        assert_eq!(listing(&at_bound), vec![wire::SOCKET_FILE.to_string()]);
        drop(listener);
        let _ = fs::remove_dir_all(&at_bound);
    }

    // One byte over the ceiling is refused before creating any staging directory.
    let over_bound = PathBuf::from(format!("/{}", "c".repeat(max_state_dir)));
    assert_eq!(over_bound.as_os_str().as_bytes().len(), max_state_dir + 1);
    assert!(matches!(
        bind(&over_bound, &over_bound.join(wire::SOCKET_FILE)),
        Err(SessionError::StateDirTooLong)
    ));

    // `serve` cleans up a newly created state directory when `bind` refuses a too-long path.
    if prefix.len() <= max_state_dir {
        let pad = max_state_dir + 1 - prefix.len();
        let serve_over = PathBuf::from(format!("{prefix}{}", "d".repeat(pad)));
        assert_eq!(serve_over.as_os_str().as_bytes().len(), max_state_dir + 1);
        let _ = fs::remove_dir_all(&serve_over);
        assert_eq!(
            serve(&serve_over, empty_session("counter"), IDLE_EXPIRY),
            Err(SessionError::StateDirTooLong)
        );
        assert!(
            !serve_over.exists(),
            "serve removes a newly created state_dir when bind fails"
        );
    }
}

#[test]
fn peer_uid_reads_effective_uid_and_fails_on_invalid_fd() {
    let (a, b) = UnixStream::pair().expect("unix stream pair opens");
    let expected = effective_uid();
    assert_eq!(peer_uid(&a).expect("peer_uid on a"), expected);
    assert_eq!(peer_uid(&b).expect("peer_uid on b"), expected);

    let err = peer_uid_from_fd(-1).expect_err("invalid fd must fail");
    assert_eq!(err.raw_os_error(), Some(libc::EBADF));
}

#[test]
fn verify_peer_uid_checks_exact_match_and_fails_closed() {
    assert!(verify_peer_uid(Ok(1000), 1000));
    assert!(!verify_peer_uid(Ok(1001), 1000));
    assert!(!verify_peer_uid(
        Err(io::Error::new(io::ErrorKind::PermissionDenied, "denied")),
        1000
    ));
}

#[test]
fn peer_uid_mismatch_is_rejected_without_counting_or_resetting_expiry() {
    let dir = TempDir::new("au");
    assert_eq!(prepare_state_dir(dir.path()), Ok(true));
    let socket = dir.path().join(wire::SOCKET_FILE);
    let listener = bind(dir.path(), &socket).expect("listener binds");

    let expected_uid = effective_uid();
    let other_uid = expected_uid.wrapping_add(1);
    let logged = Arc::new(AtomicUsize::new(0));
    let logged_host = Arc::clone(&logged);

    let host = thread::spawn(move || {
        let mut session = empty_session("counter");
        let subscriber = CountingSubscriber(logged_host);
        let mut attempt = 0usize;
        tracing::subscriber::with_default(subscriber, || {
            answer_until_done_with(
                &listener,
                &mut session,
                IDLE_EXPIRY,
                move |_| {
                    let current = attempt;
                    attempt += 1;
                    match current {
                        0 => Err(io::Error::new(
                            io::ErrorKind::PermissionDenied,
                            "unreadable",
                        )),
                        1 => Ok(other_uid),
                        _ => Ok(expected_uid),
                    }
                },
                expected_uid,
            )
        })
    });

    // Attempt 0 (credential read error) and attempt 1 (UID mismatch): 0 bytes written before
    // drop (clean EOF when no unread request sits in the kernel buffer, or ConnectionReset when
    // unread client bytes are discarded on close).
    for attempt in 0..2 {
        let mut stream = UnixStream::connect(&socket).expect("connects to listener");
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .expect("sets read timeout");
        if attempt == 1 {
            let _ = stream.write_all(b"hello v4\n");
        }
        let mut reply = Vec::new();
        match stream.read_to_end(&mut reply) {
            Ok(0) => {}
            Err(err) if attempt == 1 && err.kind() == io::ErrorKind::ConnectionReset => {}
            other => panic!("unexpected result on rejected attempt {attempt}: {other:?}"),
        }
        assert!(
            reply.is_empty(),
            "rejected attempt {attempt} wrote {} bytes",
            reply.len()
        );
    }

    // Attempt 2 (matching UID): hello observes `served=0` — neither rejection incremented `served`.
    let hello = attach(dir.path()).expect("authorized peer succeeds");
    assert_eq!(hello.label, "counter");
    assert_eq!(hello.served, 0);
    assert_eq!(hello.idle_expiry_s, IDLE_EXPIRY.as_secs());

    // Zero tracing records emitted by rejected connections (no UID/PID/path leak).
    assert_eq!(
        logged.load(Ordering::Relaxed),
        0,
        "peer rejection must emit zero tracing spans or events"
    );

    // Stop cleanly: `answer_until_done_with` writes the reply and returns the still-open stream.
    let mut stop_stream = UnixStream::connect(&socket).expect("connects for stop");
    stop_stream
        .write_all(b"stop v4\n")
        .expect("writes stop request");
    stop_stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .expect("sets read timeout");
    assert_eq!(
        wire::read_line(&stop_stream, wire::MAX_REPLY_BYTES).expect("reads stop reply line"),
        wire::Line::Text("ok v4 stopping".to_string())
    );

    let stop_conn = host
        .join()
        .expect("host thread joins")
        .expect("answer_until_done_with returns Ok");
    assert!(stop_conn.is_some(), "stop returns held stop stream");
    drop(stop_conn);
    let mut trailing = Vec::new();
    assert_eq!(
        stop_stream
            .read_to_end(&mut trailing)
            .expect("reads EOF after stop stream drop"),
        0
    );

    // Verify rejected connections do NOT reset idle expiry.
    let dir_idle = TempDir::new("id");
    assert_eq!(prepare_state_dir(dir_idle.path()), Ok(true));
    let socket_idle = dir_idle.path().join(wire::SOCKET_FILE);
    let listener_idle = bind(dir_idle.path(), &socket_idle).expect("idle listener binds");
    let short_expiry = Duration::from_millis(200);

    let started = Instant::now();
    let idle_host = thread::spawn(move || {
        let mut session = empty_session("counter");
        answer_until_done_with(
            &listener_idle,
            &mut session,
            short_expiry,
            |_| Ok(other_uid),
            expected_uid,
        )
    });

    // Repeatedly connect as a mismatched peer faster than `short_expiry` until the host exits.
    while !idle_host.is_finished() {
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "rejected connections must not keep idle_expiry alive"
        );
        if let Ok(mut stream) = UnixStream::connect(&socket_idle) {
            let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
            let mut buf = Vec::new();
            let _ = stream.read_to_end(&mut buf);
            assert!(buf.is_empty());
        }
        thread::sleep(Duration::from_millis(30));
    }

    let expired = idle_host
        .join()
        .expect("idle host joins")
        .expect("idle expiry returns Ok");
    assert!(expired.is_none(), "idle expiry returns None stop stream");
}

#[test]
fn stop_holds_stream_open_until_socket_and_state_dir_are_removed() {
    let dir = TempDir::new("sf");
    let state_dir = dir.path().to_path_buf();
    let host_dir = state_dir.clone();

    let host = thread::spawn(move || {
        let session = empty_session("counter");
        serve(&host_dir, session, IDLE_EXPIRY)
    });

    let deadline = Instant::now() + Duration::from_secs(5);
    while attach(&state_dir).is_err() {
        assert!(Instant::now() < deadline, "host comes up within bound");
        thread::sleep(Duration::from_millis(10));
    }

    let mut stream = UnixStream::connect(state_dir.join(wire::SOCKET_FILE)).expect("connects");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("sets read timeout");
    stream.write_all(b"stop v4\n").expect("writes stop");

    // Read the reply line and then wait for EOF on the same stream.
    let mut reply_and_rest = Vec::new();
    stream
        .read_to_end(&mut reply_and_rest)
        .expect("reads reply until EOF");
    assert_eq!(reply_and_rest, b"ok v4 stopping\n");
    assert!(
        !state_dir.join(wire::SOCKET_FILE).exists(),
        "socket must be removed before stop stream reaches EOF"
    );
    assert!(
        !state_dir.exists(),
        "state directory must be removed before stop stream reaches EOF"
    );

    assert_eq!(host.join().expect("host joins"), Ok(()));

    // Also verify `client::stop` end-to-end against `serve`.
    let dir2 = TempDir::new("sc");
    let state_dir2 = dir2.path().to_path_buf();
    let host_dir2 = state_dir2.clone();
    let host2 = thread::spawn(move || {
        let session = empty_session("counter");
        serve(&host_dir2, session, IDLE_EXPIRY)
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    while attach(&state_dir2).is_err() {
        assert!(Instant::now() < deadline, "second host comes up");
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(stop(&state_dir2), Ok(()));
    assert!(!state_dir2.exists());
    assert_eq!(host2.join().expect("second host joins"), Ok(()));
}

#[test]
fn create_staging_dir_skips_occupied_slot_and_propagates_non_exists_error() {
    let dir = TempDir::new("cs");
    let missing = dir.path().join("missing");
    assert_eq!(
        create_staging_dir(&missing),
        Err(SessionError::Io(io::ErrorKind::NotFound))
    );

    assert_eq!(prepare_state_dir(dir.path()), Ok(true));
    let occupied = dir.path().join(".s0");
    fs::create_dir(&occupied).expect("occupies slot 0");
    let chosen = create_staging_dir(dir.path()).expect("picks next slot");
    assert_eq!(chosen, dir.path().join(".s1"));
    let _ = fs::remove_dir(&chosen);
    let _ = fs::remove_dir(&occupied);
}

#[test]
fn publish_socket_with_covers_error_mapping_and_retry_race_branches() {
    let staged = Path::new("staged");
    let socket = Path::new("socket");

    // Non-AlreadyExists error on initial hard_link maps directly to SessionError::Io.
    assert_eq!(
        publish_socket_with(
            staged,
            socket,
            |_, _| Err(io::Error::new(io::ErrorKind::PermissionDenied, "denied")),
            |_| panic!("probe must not run"),
            |_| panic!("remove must not run"),
        ),
        Err(SessionError::Io(io::ErrorKind::PermissionDenied))
    );

    // Non-ConnectionRefused probe error after AlreadyExists maps to SessionError::Io without removal.
    assert_eq!(
        publish_socket_with(
            staged,
            socket,
            |_, _| Err(io::Error::new(io::ErrorKind::AlreadyExists, "exists")),
            |_| Err(io::Error::new(io::ErrorKind::PermissionDenied, "denied")),
            |_| panic!("remove must not run"),
        ),
        Err(SessionError::Io(io::ErrorKind::PermissionDenied))
    );

    // Retry race: AlreadyExists on second hard_link + live peer returns AlreadyRunning.
    let mut link_calls = 0usize;
    let mut probe_calls = 0usize;
    let mut removed = false;
    assert_eq!(
        publish_socket_with(
            staged,
            socket,
            |_, _| {
                link_calls += 1;
                Err(io::Error::new(io::ErrorKind::AlreadyExists, "exists"))
            },
            |_| {
                probe_calls += 1;
                if probe_calls == 1 {
                    Err(io::Error::new(io::ErrorKind::ConnectionRefused, "stale"))
                } else {
                    Ok(())
                }
            },
            |_| {
                removed = true;
                Ok(())
            },
        ),
        Err(SessionError::AlreadyRunning)
    );
    assert_eq!((link_calls, probe_calls, removed), (2, 2, true));

    // Retry race: AlreadyExists on second hard_link + failing second probe maps probe error.
    let mut probe_calls = 0usize;
    assert_eq!(
        publish_socket_with(
            staged,
            socket,
            |_, _| Err(io::Error::new(io::ErrorKind::AlreadyExists, "exists")),
            |_| {
                probe_calls += 1;
                if probe_calls == 1 {
                    Err(io::Error::new(io::ErrorKind::ConnectionRefused, "stale"))
                } else {
                    Err(io::Error::new(io::ErrorKind::PermissionDenied, "denied"))
                }
            },
            |_| Ok(()),
        ),
        Err(SessionError::Io(io::ErrorKind::PermissionDenied))
    );
    assert_eq!(probe_calls, 2);

    // Retry hard_link returning non-AlreadyExists maps directly to SessionError::Io.
    let mut link_calls = 0usize;
    assert_eq!(
        publish_socket_with(
            staged,
            socket,
            |_, _| {
                link_calls += 1;
                if link_calls == 1 {
                    Err(io::Error::new(io::ErrorKind::AlreadyExists, "exists"))
                } else {
                    Err(io::Error::new(io::ErrorKind::PermissionDenied, "denied"))
                }
            },
            |_| Err(io::Error::new(io::ErrorKind::ConnectionRefused, "stale")),
            |_| Ok(()),
        ),
        Err(SessionError::Io(io::ErrorKind::PermissionDenied))
    );
    assert_eq!(link_calls, 2);
}
