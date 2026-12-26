//! The host side: one process serving one [`Session`] until it is stopped or has been idle for
//! its expiry.

use std::path::Path;
use std::time::Duration;

use crate::{Session, SessionError};

/// How long a host a command line starts serves without a request before it stops by itself:
/// 30 minutes.
pub const IDLE_EXPIRY: Duration = Duration::from_secs(1800);

/// Hosts `session` in `state_dir` until a `stop` request arrives, or until no request has been
/// answered for `idle_expiry`.
///
/// The state directory is created owner-only (mode `0700`) when it is absent — its parent must
/// exist — and refused with [`SessionError::StateDirNotPrivate`] when it is present and open to
/// its group or to others. The session answers on the Unix-domain socket `session.sock` inside
/// it (a `UnixListener`, staged in a private `0700` subdirectory and published at mode `0600`
/// without mutating the process file-creation mask), one connection at a time, on the calling
/// thread: the thread that owns the instance. Every accepted connection is verified against the
/// host's effective UID before any bytes are read or written; mismatched or unreadable peers are
/// dropped silently without counting toward `served` or resetting `idle_expiry`. A socket file no
/// process answers on is replaced; one a process answers on is [`SessionError::AlreadyRunning`].
///
/// A connection carries one request. `hello` and `stop` are the lifecycle's. A call is run on
/// the session through [`Session::run`] and nothing else, and answered with its outcome or its
/// refusal as one line of JSON; a call whose answer is longer than the socket carries, or that
/// ended the session's recording ([`Session::recording_failed`]), is told so in place of the
/// answer, and what it did stands. A request outside the protocol, or
/// longer than it admits, is refused and runs nothing, and so does a connection that breaks
/// before its request is whole.
///
/// Each answered request starts the idle count again. On `stop`, the host keeps the client's
/// connection open until the session and listener are dropped and the socket file and state
/// directory are removed, so the client observes EOF only after cleanup finishes. When the idle
/// count runs out the host ends the same way: the session is dropped and the socket file and the
/// state directory are removed. Nothing else is ever deleted: the directory is removed only when
/// it is empty.
///
/// Unix only: elsewhere this returns [`SessionError::Unsupported`].
pub fn serve(
    state_dir: &Path,
    session: Session,
    idle_expiry: Duration,
) -> Result<(), SessionError> {
    imp::serve(state_dir, session, idle_expiry)
}

#[cfg(unix)]
mod imp {
    use std::fs::{self, DirBuilder, Permissions};
    use std::io::{self, Write};
    use std::os::fd::{AsRawFd, RawFd};
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::{Path, PathBuf};
    use std::thread;
    use std::time::{Duration, Instant};

    use crate::wire::{self, Line, Reply, Request};
    use crate::{Session, SessionError};

    /// How often an idle host looks for a connection.
    const POLL: Duration = Duration::from_millis(25);

    pub(super) fn serve(
        state_dir: &Path,
        mut session: Session,
        idle_expiry: Duration,
    ) -> Result<(), SessionError> {
        let created = prepare_state_dir(state_dir)?;
        let socket = state_dir.join(wire::SOCKET_FILE);
        let listener = match bind(state_dir, &socket) {
            Ok(listener) => listener,
            Err(error) => {
                if created {
                    let _ = fs::remove_dir(state_dir);
                }
                return Err(error);
            }
        };

        let served = answer_until_done(&listener, &mut session, idle_expiry);
        let (outcome, _stop_stream) = match served {
            Ok(stop_stream) => (Ok(()), stop_stream),
            Err(error) => (Err(error), None),
        };

        drop(session);
        drop(listener);
        let removed = fs::remove_file(&socket).map_err(io_error);
        let _ = fs::remove_dir(state_dir);
        drop(_stop_stream);
        outcome.and(removed)
    }

    fn io_error(error: io::Error) -> SessionError {
        SessionError::Io(error.kind())
    }

    /// Maximum byte length of a Unix-domain socket path, excluding its trailing NUL byte.
    pub(super) fn max_sun_path() -> usize {
        // SAFETY: `libc::sockaddr_un` is a C POD struct for which all-zero bytes are valid.
        let addr: libc::sockaddr_un = unsafe { std::mem::zeroed() };
        addr.sun_path.len() - 1
    }

    /// Whether this call created the directory.
    pub(super) fn prepare_state_dir(state_dir: &Path) -> Result<bool, SessionError> {
        match DirBuilder::new().mode(0o700).create(state_dir) {
            Ok(()) => Ok(true),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                let mode = fs::metadata(state_dir)
                    .map_err(io_error)?
                    .permissions()
                    .mode();
                if mode & 0o077 == 0 {
                    Ok(false)
                } else {
                    Err(SessionError::StateDirNotPrivate)
                }
            }
            Err(error) => Err(io_error(error)),
        }
    }

    /// Removes the transient staging link and directory on both success and error returns.
    struct StagingGuard {
        dir: PathBuf,
        socket: PathBuf,
    }

    impl Drop for StagingGuard {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.socket);
            let _ = fs::remove_dir(&self.dir);
        }
    }

    pub(super) fn create_staging_dir(state_dir: &Path) -> Result<PathBuf, SessionError> {
        for slot in 0u8..=u8::MAX {
            let candidate = state_dir.join(format!(".s{slot:x}"));
            match DirBuilder::new().mode(0o700).create(&candidate) {
                Ok(()) => return Ok(candidate),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(io_error(error)),
            }
        }
        Err(SessionError::Io(io::ErrorKind::AlreadyExists))
    }

    pub(super) fn bind(state_dir: &Path, socket: &Path) -> Result<UnixListener, SessionError> {
        if socket.as_os_str().as_bytes().len() > max_sun_path() {
            return Err(SessionError::StateDirTooLong);
        }
        let staging_dir = create_staging_dir(state_dir)?;
        let staged_socket = staging_dir.join("s");
        let _guard = StagingGuard {
            dir: staging_dir,
            socket: staged_socket.clone(),
        };
        let listener = UnixListener::bind(&staged_socket).map_err(io_error)?;
        fs::set_permissions(&staged_socket, Permissions::from_mode(0o600)).map_err(io_error)?;
        publish_socket(&staged_socket, socket)?;
        Ok(listener)
    }

    /// Publishes `staged` at `socket` via `hard_link`, refusing live listeners and replacing
    /// dead (`ConnectionRefused`) sockets without clobbering a live socket.
    fn publish_socket(staged: &Path, socket: &Path) -> Result<(), SessionError> {
        publish_socket_with(
            staged,
            socket,
            |src, dst| fs::hard_link(src, dst),
            |path| UnixStream::connect(path).map(|_| ()),
            |path| fs::remove_file(path),
        )
    }

    pub(super) fn publish_socket_with<L, C, R>(
        staged: &Path,
        socket: &Path,
        mut hard_link: L,
        mut probe_connect: C,
        mut remove_file: R,
    ) -> Result<(), SessionError>
    where
        L: FnMut(&Path, &Path) -> io::Result<()>,
        C: FnMut(&Path) -> io::Result<()>,
        R: FnMut(&Path) -> io::Result<()>,
    {
        match hard_link(staged, socket) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                match probe_connect(socket) {
                    Ok(()) => Err(SessionError::AlreadyRunning),
                    Err(probe) if probe.kind() == io::ErrorKind::ConnectionRefused => {
                        remove_file(socket).map_err(io_error)?;
                        match hard_link(staged, socket) {
                            Ok(()) => Ok(()),
                            Err(retry) if retry.kind() == io::ErrorKind::AlreadyExists => {
                                probe_connect(socket)
                                    .map(|()| SessionError::AlreadyRunning)
                                    .map_or_else(|e| Err(io_error(e)), Err)
                            }
                            Err(retry) => Err(io_error(retry)),
                        }
                    }
                    Err(probe) => Err(io_error(probe)),
                }
            }
            Err(error) => Err(io_error(error)),
        }
    }

    #[cfg(any(target_os = "linux", target_os = "android"))]
    pub(super) fn peer_uid_from_fd(fd: RawFd) -> io::Result<u32> {
        let mut cred = libc::ucred {
            pid: 0,
            uid: 0,
            gid: 0,
        };
        let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
        // SAFETY: `cred` is initialized and writable for `len` bytes (`size_of::<libc::ucred>()`);
        // `getsockopt(SO_PEERCRED)` writes at most `len` bytes and updates `len` on return.
        let rc = unsafe {
            libc::getsockopt(
                fd,
                libc::SOL_SOCKET,
                libc::SO_PEERCRED,
                (&mut cred as *mut libc::ucred).cast::<libc::c_void>(),
                &mut len,
            )
        };
        if rc != 0 {
            return Err(io::Error::last_os_error());
        }
        if usize::try_from(len).ok() != Some(std::mem::size_of::<libc::ucred>()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "incomplete peer credentials",
            ));
        }
        Ok(cred.uid)
    }

    #[cfg(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly"
    ))]
    pub(super) fn peer_uid_from_fd(fd: RawFd) -> io::Result<u32> {
        let mut euid: libc::uid_t = 0;
        let mut egid: libc::gid_t = 0;
        // SAFETY: `euid` and `egid` are valid writable out-pointers for `getpeereid`.
        let rc = unsafe { libc::getpeereid(fd, &mut euid, &mut egid) };
        if rc != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(euid)
    }

    #[cfg(not(any(
        target_os = "linux",
        target_os = "android",
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly"
    )))]
    pub(super) fn peer_uid_from_fd(_fd: RawFd) -> io::Result<u32> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "peer credentials unsupported",
        ))
    }

    pub(super) fn peer_uid(stream: &UnixStream) -> io::Result<u32> {
        peer_uid_from_fd(stream.as_raw_fd())
    }

    pub(super) fn effective_uid() -> u32 {
        // SAFETY: `geteuid` has no preconditions and is always safe to call.
        unsafe { libc::geteuid() }
    }

    pub(super) fn verify_peer_uid(peer: io::Result<u32>, expected: u32) -> bool {
        matches!(peer, Ok(uid) if uid == expected)
    }

    /// Answers connections until a `stop` arrives or none has been answered for `idle_expiry`.
    fn answer_until_done(
        listener: &UnixListener,
        session: &mut Session,
        idle_expiry: Duration,
    ) -> Result<Option<UnixStream>, SessionError> {
        answer_until_done_with(listener, session, idle_expiry, peer_uid, effective_uid())
    }

    pub(super) fn answer_until_done_with<F>(
        listener: &UnixListener,
        session: &mut Session,
        idle_expiry: Duration,
        mut read_peer_uid: F,
        expected_uid: u32,
    ) -> Result<Option<UnixStream>, SessionError>
    where
        F: FnMut(&UnixStream) -> io::Result<u32>,
    {
        listener.set_nonblocking(true).map_err(io_error)?;
        let mut served: u64 = 0;
        let mut last_answer = Instant::now();
        loop {
            let mut stream = match listener.accept() {
                Ok((stream, _)) => stream,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    if last_answer.elapsed() >= idle_expiry {
                        return Ok(None);
                    }
                    thread::sleep(POLL);
                    continue;
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(io_error(error)),
            };
            if !verify_peer_uid(read_peer_uid(&stream), expected_uid) {
                drop(stream);
                continue;
            }
            // A connection that breaks is not answered: it neither counts nor restarts the
            // expiry.
            if let Ok(stop) = answer(&mut stream, session, served, idle_expiry) {
                served += 1;
                last_answer = Instant::now();
                if stop {
                    return Ok(Some(stream));
                }
            }
        }
    }

    /// Answers one connection: whether it carried a `stop`.
    fn answer(
        stream: &mut UnixStream,
        session: &mut Session,
        served: u64,
        idle_expiry: Duration,
    ) -> io::Result<bool> {
        // A stream accepted off a non-blocking listener is non-blocking itself on some
        // platforms; its reads and writes wait, each under its bound.
        stream.set_nonblocking(false)?;
        stream.set_read_timeout(Some(wire::IO_BOUND))?;
        stream.set_write_timeout(Some(wire::IO_BOUND))?;
        let parsed = match wire::read_line(&*stream, wire::MAX_REQUEST_BYTES)? {
            Line::Text(line) => Request::parse(&line),
            Line::TooLong => Err(Reply::RefusedMalformed),
            Line::Unterminated => return Err(io::ErrorKind::UnexpectedEof.into()),
        };
        let (reply, stop) = match parsed {
            Ok(Request::Hello) => (
                Reply::Hello {
                    label: session.label().to_string(),
                    served,
                    idle_expiry_s: idle_expiry.as_secs(),
                },
                false,
            ),
            Ok(Request::Stop) => (Reply::Stopping, true),
            Ok(Request::Call(call)) => {
                let answer = session.run(&call);
                let reply = if session.recording_failed() {
                    Reply::RecordingFailed
                } else {
                    match answer {
                        Ok(outcome) => wire::frame(true, outcome.to_json()),
                        Err(refusal) => wire::frame(false, refusal.to_json()),
                    }
                };
                (reply, false)
            }
            Err(refusal) => (refusal, false),
        };
        stream.write_all(reply.encode().as_bytes())?;
        Ok(stop)
    }
}

#[cfg(all(test, unix))]
#[path = "host_tests.rs"]
mod tests;

#[cfg(not(unix))]
mod imp {
    use std::path::Path;
    use std::time::Duration;

    use crate::{Session, SessionError};

    pub(super) fn serve(
        _state_dir: &Path,
        _session: Session,
        _idle_expiry: Duration,
    ) -> Result<(), SessionError> {
        Err(SessionError::Unsupported)
    }
}
