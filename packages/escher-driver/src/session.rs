//! The held instance.

use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};

use blitz_test_harness::{Busy, Harness, NotSettled, Settled};
use dioxus_native_dom::DioxusDocument;

use crate::SessionError;
use crate::recording::{Recording, RecordingStop};
use crate::schema::MAX_ID_BYTES;
use crate::timings::StepTimings;

const MAX_LABEL_BYTES: usize = 32;

/// How long an acting step waits for a load in flight to be answered before it returns with
/// the load still outstanding: 5 seconds of wall time, during which no time moves on the held
/// instance.
pub const LOAD_WAIT: Duration = Duration::from_secs(5);

/// The wall time between two settles of a step waiting on a load.
const LOAD_POLL: Duration = Duration::from_millis(10);

/// Settles `harness` ([`Harness::settle`]), and while the only work outstanding is a load in
/// flight, settles it again every [`LOAD_POLL`] until the load is answered or [`LOAD_WAIT`]
/// has passed. Nothing but the settles runs: no time moves and no time step is run.
pub(crate) fn settle_waiting(harness: &mut Harness<DioxusDocument>) -> Result<Settled, NotSettled> {
    settle_within(|| harness.settle(), LOAD_WAIT, LOAD_POLL)
}

/// Calls `settle` until it returns anything but a load in flight, sleeping `poll` between
/// calls, and returns the last load reading once the next poll would pass `bound`.
fn settle_within(
    mut settle: impl FnMut() -> Result<Settled, NotSettled>,
    bound: Duration,
    poll: Duration,
) -> Result<Settled, NotSettled> {
    let mut start: Option<Instant> = None;
    loop {
        let result = settle();
        if !matches!(result, Err(NotSettled { busy: Busy::Loads })) {
            return result;
        }
        let start = *start.get_or_insert_with(Instant::now);
        let Some(left) = bound.checked_sub(start.elapsed()) else {
            return result;
        };
        if left.is_zero() {
            return result;
        }
        std::thread::sleep(poll.min(left));
    }
}

/// Whether `label` is 1 to 32 bytes of `a-z`, `0-9` and `-`.
pub(crate) fn valid_label(label: &str) -> bool {
    (1..=MAX_LABEL_BYTES).contains(&label.len())
        && label
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

/// A caller's way to move its app's own time: handed the held instance and the milliseconds an
/// `advance` moved the instance's clock by.
pub(crate) type TimeStep = Box<dyn FnMut(&mut Harness<DioxusDocument>, u32)>;

/// The most ids a session remembers.
pub(crate) const MAX_SEEN_IDS: usize = 4096;

/// The ids the session's screens have read, as text: what tells an id that named an element
/// earlier from one that never did.
///
/// It holds at most its bound. Reading an id it already holds makes that id the most recently
/// read; past the bound the id read longest ago is forgotten, and reads as one never read. An
/// id longer than [`MAX_ID_BYTES`] is never held: no call can name it, so nothing asks whether
/// it was read.
pub(crate) struct SeenIds {
    bound: usize,
    reads: u64,
    /// Each id with the count of reads at which it was last read.
    last_read: HashMap<String, u64>,
}

impl SeenIds {
    pub(crate) fn with_bound(bound: usize) -> SeenIds {
        SeenIds {
            bound,
            reads: 0,
            last_read: HashMap::new(),
        }
    }

    pub(crate) fn record(&mut self, id: &str) {
        if id.len() > MAX_ID_BYTES {
            return;
        }
        self.reads += 1;
        if let Some(read) = self.last_read.get_mut(id) {
            *read = self.reads;
            return;
        }
        self.last_read.insert(id.to_string(), self.reads);
        if self.last_read.len() > self.bound {
            let oldest = self
                .last_read
                .iter()
                .min_by_key(|(_, read)| **read)
                .map(|(id, _)| id.clone());
            if let Some(oldest) = oldest {
                self.last_read.remove(&oldest);
            }
        }
    }

    pub(crate) fn holds(&self, id: &str) -> bool {
        self.last_read.contains_key(id)
    }
}

/// One headless app instance, held for as long as the session lives.
///
/// The caller boots the instance; the session owns it and hands it out between commands, so
/// what one command leaves is what the next one reads. Dropping the session ends the instance.
/// Anything else the app needs alive beside its instance stays the caller's to hold.
///
/// The session also remembers the ids of the screens it reads to answer a call, as text and up
/// to a bound, for as long as it lives: that is how [`Session::run`] tells an id that named an
/// element earlier from one that never did. Nothing reads that record out of the session.
///
/// A session can also keep itself as a replayable check ([`Session::recording_into`]): each
/// call it answers, written to a file of its caller's directory as the call crossed in, with
/// whether it was accepted, a digest of its answer and the answer itself, a shot's without its
/// pixels. Nothing reads the recording out of the session either.
pub struct Session {
    label: String,
    pub(crate) harness: Harness<DioxusDocument>,
    pub(crate) time: Option<TimeStep>,
    pub(crate) seen: SeenIds,
    pub(crate) recording: Option<Recording>,
    pub(crate) recording_failed: bool,
    pub(crate) recording_stop: Option<RecordingStop>,
    pub(crate) step_timings_enabled: bool,
    pub(crate) last_step_timings: Option<StepTimings>,
}

impl Session {
    /// Starts a session over the instance `boot` returns.
    ///
    /// `label` is the caller's short name for what it boots: 1 to 32 bytes of `a-z`, `0-9` and
    /// `-`. It is checked first, and a label outside that set returns
    /// [`SessionError::InvalidLabel`] without `boot` being called. `boot` then runs once, on
    /// the calling thread.
    pub fn start(
        label: &str,
        boot: impl FnOnce() -> Harness<DioxusDocument>,
    ) -> Result<Session, SessionError> {
        if !valid_label(label) {
            return Err(SessionError::InvalidLabel);
        }
        let mut harness = boot();
        harness.doc.record_reached();
        Ok(Session {
            label: label.to_string(),
            harness,
            time: None,
            seen: SeenIds::with_bound(MAX_SEEN_IDS),
            recording: None,
            recording_failed: false,
            recording_stop: None,
            step_timings_enabled: false,
            last_step_timings: None,
        })
    }

    /// The session, keeping every call [`Session::run`] answers from now on as a replayable
    /// check in `dir`.
    ///
    /// The directory is created owner-only (mode `0700`) when it is absent — its parent must
    /// exist — and refused with [`SessionError::RecordDirNotPrivate`] when it is present and open
    /// to its group or to others. The check is a new file there, `check-{n}.json` with `n` the
    /// smallest from 1 that names no file yet, owner-only (mode `0600`); no file is ever
    /// replaced. It holds one JSON array: first the session's label as the app it was started
    /// on, then one record per call — the call as it crossed in, whether it was accepted, the
    /// [`answer_digest`](crate::answer_digest) of its answer and the answer whole, as the driver
    /// wrote it but for a shot's pixels, masked as on every carrier; the text of a `type` into a
    /// masked control is [`MASKED_STAND_IN`](crate::MASKED_STAND_IN), and
    /// [`Check::replay`](crate::Check::replay) runs a kept check again. The
    /// check is rewritten whole after every call, through a temporary file renamed over it, so
    /// a process that is killed leaves the calls so far.
    ///
    /// When a write fails, or a check would pass 400 records or 1,048,576 bytes, the recording
    /// ends: the check is removed and nothing further is recorded, and
    /// [`Session::recording_failed`] reads true once. The call itself ran.
    ///
    /// Unix only: elsewhere this returns [`SessionError::Unsupported`].
    pub fn recording_into(mut self, dir: &Path) -> Result<Session, SessionError> {
        self.recording = Some(Recording::create(dir, &self.label)?);
        self.recording_failed = false;
        self.recording_stop = None;
        Ok(self)
    }

    /// Whether the session's recording has ended since this was last asked: true once after
    /// the call that ended it, then false.
    pub fn recording_failed(&mut self) -> bool {
        std::mem::take(&mut self.recording_failed)
    }

    /// Host-sterile diagnostic explaining why the session's recording ended, if it has stopped.
    ///
    /// Sticky across reads until a new recording is started via [`Session::recording_into`];
    /// carries only the closed [`RecordingStopReason`](crate::RecordingStopReason) and scalar
    /// record/byte counts.
    pub fn recording_stop(&self) -> Option<RecordingStop> {
        self.recording_stop
    }

    /// Enables or disables opt-in in-process per-step engine phase timings ([`StepTimings`]).
    ///
    /// Disabled by default so [`Session::run`] performs zero timing wall-clock reads when off.
    /// Disabling clears any previously stored [`Session::last_step_timings`] reading.
    pub fn with_step_timings(mut self, enabled: bool) -> Session {
        self.set_step_timings(enabled);
        self
    }

    /// Enables or disables opt-in in-process per-step engine phase timings ([`StepTimings`]) on an
    /// active session.
    ///
    /// Disabling clears any previously stored [`Session::last_step_timings`] reading.
    pub fn set_step_timings(&mut self, enabled: bool) {
        self.step_timings_enabled = enabled;
        if !enabled {
            self.last_step_timings = None;
        }
    }

    /// Per-step engine phase timings captured for the most recent [`Session::run`] call when step
    /// timings are enabled, or `None` when disabled or before any call has run.
    ///
    /// Non-digest diagnostic metadata: never affects outcomes, refusals, `answer_digest`, recorded
    /// checks, CLI/socket/MCP wire payloads, tracing spans, or logs.
    pub fn last_step_timings(&self) -> Option<StepTimings> {
        self.last_step_timings
    }

    /// The session, carrying `step` as its way to move the app's own time.
    ///
    /// The session moves the held instance's clock on every `advance` — the clock the
    /// engine's animations and the overlay scrollbar fade read — whether or not a step was
    /// handed. An app that keeps time in its own units beside that clock needs the step: it is
    /// handed the held instance and the milliseconds the clock just moved by, after the clock
    /// has moved, and moves the app by them.
    pub fn with_time(
        mut self,
        step: impl FnMut(&mut Harness<DioxusDocument>, u32) + 'static,
    ) -> Session {
        self.time = Some(Box::new(step));
        self
    }

    /// The label the session was started with.
    pub fn label(&self) -> &str {
        &self.label
    }

    /// The held instance.
    pub fn harness(&self) -> &Harness<DioxusDocument> {
        &self.harness
    }

    /// The held instance, to drive.
    pub fn harness_mut(&mut self) -> &mut Harness<DioxusDocument> {
        &mut self.harness
    }

    /// Runs `step` on the held instance, then settles it ([`Harness::settle`]): when this
    /// returns `Ok`, everything the step made due is on the screen.
    ///
    /// An instance that does not go quiet returns [`SessionError::NotSettled`] with the class
    /// of work still outstanding. The step is not rolled back: the instance keeps what it did.
    /// A load in flight is waited for up to [`LOAD_WAIT`], settling again as it is answered;
    /// no time moves while it waits — a timer or an animation advances only when the caller
    /// advances it.
    pub fn act(
        &mut self,
        step: impl FnOnce(&mut Harness<DioxusDocument>),
    ) -> Result<Settled, SessionError> {
        step(&mut self.harness);
        settle_waiting(&mut self.harness)
            .map_err(|not_settled| SessionError::NotSettled(not_settled.busy))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_label_of_the_closed_set_is_valid() {
        for label in ["counter", "flight-booker", "a", "7", "-", &"x".repeat(32)] {
            assert!(valid_label(label), "{label:?}");
        }
    }

    #[test]
    fn a_label_outside_the_closed_set_is_refused_before_the_boot_runs() {
        let over_long = "x".repeat(33);
        for label in ["", &over_long, "Counter", "flight booker", "a/b", "é"] {
            let started = Session::start(label, || panic!("the boot ran for a refused label"));
            assert!(
                matches!(started, Err(SessionError::InvalidLabel)),
                "{label:?}"
            );
        }
    }

    #[test]
    fn the_record_holds_the_ids_read_and_forgets_the_one_read_longest_ago() {
        // The ids read, in order, into a record bounded at three, and what it holds after.
        let rows: [(&[&str], &[&str], &[&str]); 6] = [
            (&[], &[], &["a"]),
            (&["a"], &["a"], &["b"]),
            (&["a", "b", "c"], &["a", "b", "c"], &["d"]),
            (&["a", "b", "c", "d"], &["b", "c", "d"], &["a"]),
            (&["a", "b", "c", "a", "d"], &["a", "c", "d"], &["b"]),
            (&["a", "a", "a", "b", "c", "d"], &["b", "c", "d"], &["a"]),
        ];
        assert_eq!(rows.len(), 6);
        for (row, (read, held, forgotten)) in rows.into_iter().enumerate() {
            let mut seen = SeenIds::with_bound(3);
            for id in read {
                seen.record(id);
            }
            assert!(held.iter().all(|id| seen.holds(id)), "row {row}");
            assert!(!forgotten.iter().any(|id| seen.holds(id)), "row {row}");
            assert!(seen.last_read.len() == held.len(), "row {row}");
        }
        assert_eq!(MAX_SEEN_IDS, 4096);
    }

    #[test]
    fn the_record_holds_no_id_longer_than_a_call_can_name() {
        let at_the_bound = "i".repeat(MAX_ID_BYTES);
        let over_long = "i".repeat(MAX_ID_BYTES + 1);
        let mut seen = SeenIds::with_bound(MAX_SEEN_IDS);
        seen.record(&over_long);
        assert!(!seen.holds(&over_long) && seen.last_read.is_empty());
        seen.record(&at_the_bound);
        seen.record(&over_long);
        assert!(seen.holds(&at_the_bound) && !seen.holds(&over_long));
        assert_eq!(seen.last_read.len(), 1);
        assert_eq!(MAX_ID_BYTES, 1024);
    }

    const QUIET: Result<Settled, NotSettled> = Ok(Settled {
        passes: 1,
        animating: false,
    });

    fn busy(busy: Busy) -> Result<Settled, NotSettled> {
        Err(NotSettled { busy })
    }

    /// Settles through [`settle_within`] on the scripted readings, the last repeated: what it
    /// returned, how many settles it took and the wall time it took.
    fn settle_scripted(
        readings: &[Result<Settled, NotSettled>],
        bound: Duration,
    ) -> (Result<Settled, NotSettled>, usize, Duration) {
        let mut settles = 0;
        let start = Instant::now();
        let result = settle_within(
            || {
                settles += 1;
                readings[(settles - 1).min(readings.len() - 1)]
            },
            bound,
            LOAD_POLL,
        );
        (result, settles, start.elapsed())
    }

    #[test]
    fn a_load_answered_inside_the_bound_ends_the_wait_settled() {
        let (result, settles, _) =
            settle_scripted(&[busy(Busy::Loads), busy(Busy::Loads), QUIET], LOAD_WAIT);
        assert_eq!(result, QUIET);
        assert_eq!(settles, 3);
    }

    #[test]
    fn a_load_never_answered_ends_the_wait_at_the_bound() {
        let bound = Duration::from_millis(50);
        let (result, settles, took) = settle_scripted(&[busy(Busy::Loads)], bound);
        assert_eq!(result, busy(Busy::Loads));
        assert!(settles > 1);
        assert!(took >= bound && took < bound + Duration::from_secs(1));
    }

    #[test]
    fn work_other_than_a_load_returns_at_once() {
        for class in [Busy::Render, Busy::Layout] {
            // A sleep only ever comes before another settle: one settle slept none.
            let (result, settles, _) = settle_scripted(&[busy(class)], LOAD_WAIT);
            assert_eq!(result, busy(class));
            assert_eq!(settles, 1);
        }
    }

    #[test]
    fn a_quiet_settle_returns_after_one_settle() {
        let (result, settles, _) = settle_scripted(&[QUIET], LOAD_WAIT);
        assert_eq!(result, QUIET);
        assert_eq!(settles, 1);
        assert_eq!(LOAD_WAIT, Duration::from_secs(5));
    }

    fn empty() -> Session {
        Session::start("counter", || {
            Harness::from_component(|| Ok(Default::default()))
        })
        .expect("the session starts")
    }

    /// A fresh path under the workspace's `target/tmp`, named for the test: nothing is there.
    #[cfg(unix)]
    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/tmp")).join(
            format!("escher-driver-session-{}-{name}", std::process::id()),
        );
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.parent().expect("a parent")).expect("target/tmp is created");
        dir
    }

    #[cfg(not(unix))]
    #[test]
    fn off_unix_a_recording_is_refused_as_unsupported() {
        let dir = Path::new("kept-off-unix");
        assert!(matches!(
            empty().recording_into(dir),
            Err(SessionError::Unsupported)
        ));
        assert!(!dir.exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_recording_directory_open_to_others_is_refused_with_nothing_written() {
        use std::os::unix::fs::PermissionsExt;

        let dir = scratch("open");
        std::fs::create_dir(&dir).expect("the directory is created");
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o750))
            .expect("opened to the group");
        let refused = empty().recording_into(&dir);
        assert!(matches!(refused, Err(SessionError::RecordDirNotPrivate)));
        assert_eq!(std::fs::read_dir(&dir).expect("listed").count(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_recording_that_ends_reads_failed_once() {
        let dir = scratch("ends");
        let mut session = empty().recording_into(&dir).expect("the recording starts");
        let snapshot = crate::Call {
            verb: "snapshot".to_string(),
            args: Vec::new(),
        };
        assert!(session.run(&snapshot).is_ok());
        assert!(!session.recording_failed());
        assert_eq!(session.recording_stop(), None);
        // The rewrite's temporary path taken: the next write fails.
        std::fs::write(dir.join(".check-1.json.tmp"), "").expect("the path is taken");
        assert!(session.run(&snapshot).is_ok());
        let stop = session
            .recording_stop()
            .expect("recording stop diagnostic is recorded");
        assert_eq!(
            stop.reason,
            crate::RecordingStopReason::WriteFailed(std::io::ErrorKind::AlreadyExists)
        );
        assert_eq!(stop.steps, 3);
        assert!(stop.bytes > 0);
        // Sticky across reads while recording_failed stays one-shot.
        assert_eq!(session.recording_stop(), Some(stop));
        assert!(session.recording_failed());
        assert!(!session.recording_failed());
        assert_eq!(session.recording_stop(), Some(stop));
        assert!(!dir.join("check-1.json").exists());
        // Nothing further is recorded, and the file the recording did not create stands.
        std::fs::remove_file(dir.join(".check-1.json.tmp")).expect("the file stood");
        assert!(session.run(&snapshot).is_ok());
        assert!(!session.recording_failed());
        assert_eq!(session.recording_stop(), Some(stop));
        assert_eq!(std::fs::read_dir(&dir).expect("listed").count(), 0);
        // Starting a new recording clears both recording_stop and recording_failed.
        let mut restarted = session
            .recording_into(&dir)
            .expect("a new recording starts cleanly");
        assert_eq!(restarted.recording_stop(), None);
        assert!(!restarted.recording_failed());
        assert!(restarted.run(&snapshot).is_ok());
        assert_eq!(restarted.recording_stop(), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
