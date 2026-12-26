//! Unwind-safe thread-local phase-timing capture for render, readback, and settle work.
//!
//! When no [`capture_phase_timings`] scope is active on the calling thread, [`phase_timing_now`]
//! returns `None` without touching any system clock and all `record_*` helpers are no-ops.

use std::cell::RefCell;
use std::time::{Duration, Instant};

/// Accumulated wall-clock phase timings captured inside one [`capture_phase_timings`] scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PhaseTimings {
    /// Cumulative wall time spent settling the document during the captured scope.
    pub settle: Option<Duration>,
    /// Cumulative wall time spent painting/rasterizing during the captured scope, excluding any
    /// nested readback duration.
    pub paint: Option<Duration>,
    /// Cumulative wall time spent in GPU staging-buffer readback, CPU RGBA compositing/cropping,
    /// or PNG encoding during the captured scope.
    pub readback: Option<Duration>,
}

thread_local! {
    static PHASE_TIMINGS_STACK: RefCell<Vec<PhaseTimings>> = const { RefCell::new(Vec::new()) };
}

struct PhaseTimingsScopeGuard {
    depth: usize,
}

impl PhaseTimingsScopeGuard {
    fn push() -> Self {
        let depth = PHASE_TIMINGS_STACK.with(|stack| {
            let mut stack = stack.borrow_mut();
            stack.push(PhaseTimings::default());
            stack.len()
        });
        Self { depth }
    }

    fn finish(self) -> PhaseTimings {
        let captured = PHASE_TIMINGS_STACK.with(|stack| {
            let mut stack = stack.borrow_mut();
            stack.truncate(self.depth);
            stack.pop().unwrap_or_default()
        });
        std::mem::forget(self);
        captured
    }
}

impl Drop for PhaseTimingsScopeGuard {
    fn drop(&mut self) {
        let _ = PHASE_TIMINGS_STACK.try_with(|stack| {
            if let Ok(mut stack) = stack.try_borrow_mut() {
                stack.truncate(self.depth.saturating_sub(1));
            }
        });
    }
}

fn add_duration(slot: &mut Option<Duration>, delta: Duration) {
    *slot = Some(slot.unwrap_or_default().saturating_add(delta));
}

fn record_phase(update: impl FnOnce(&mut PhaseTimings)) {
    let _ = PHASE_TIMINGS_STACK.try_with(|stack| {
        if let Ok(mut stack) = stack.try_borrow_mut()
            && let Some(frame) = stack.last_mut()
        {
            update(frame);
        }
    });
}

/// Runs `f` inside an unwind-safe thread-local phase-timing scope and returns its value alongside
/// the accumulated [`PhaseTimings`].
pub fn capture_phase_timings<T>(f: impl FnOnce() -> T) -> (T, PhaseTimings) {
    let guard = PhaseTimingsScopeGuard::push();
    let value = f();
    (value, guard.finish())
}

/// Returns `true` when a [`capture_phase_timings`] scope is active on the current thread.
pub fn is_phase_timing_active() -> bool {
    let mut active = false;
    let _ = PHASE_TIMINGS_STACK.try_with(|stack| {
        if let Ok(stack) = stack.try_borrow() {
            active = !stack.is_empty();
        }
    });
    active
}

/// Returns `Some(Instant::now())` strictly when a [`capture_phase_timings`] scope is active on
/// the current thread, performing zero clock reads when inactive.
pub fn phase_timing_now() -> Option<Instant> {
    is_phase_timing_active().then(Instant::now)
}

/// Adds `duration` to the innermost active scope's `settle` timing, if any.
pub fn record_settle_phase(duration: Duration) {
    record_phase(|frame| add_duration(&mut frame.settle, duration));
}

/// Adds `duration` to the innermost active scope's `paint` timing, if any.
pub fn record_paint_phase(duration: Duration) {
    record_phase(|frame| add_duration(&mut frame.paint, duration));
}

/// Adds `duration` to the innermost active scope's `readback` timing, if any.
pub fn record_readback_phase(duration: Duration) {
    record_phase(|frame| add_duration(&mut frame.readback, duration));
}

/// Returns the cumulative `readback` duration recorded so far in the innermost active scope, or
/// [`Duration::ZERO`] when inactive.
pub fn current_readback_phase() -> Duration {
    let mut total = Duration::ZERO;
    let _ = PHASE_TIMINGS_STACK.try_with(|stack| {
        if let Ok(stack) = stack.try_borrow()
            && let Some(frame) = stack.last()
        {
            total = frame.readback.unwrap_or_default();
        }
    });
    total
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inactive_scope_performs_no_clock_reads_and_ignores_records() {
        assert!(!is_phase_timing_active());
        assert!(phase_timing_now().is_none());
        assert_eq!(current_readback_phase(), Duration::ZERO);

        record_settle_phase(Duration::from_millis(10));
        record_paint_phase(Duration::from_millis(20));
        record_readback_phase(Duration::from_millis(30));

        assert!(!is_phase_timing_active());
        assert_eq!(current_readback_phase(), Duration::ZERO);
    }

    #[test]
    fn active_scope_accumulates_all_three_phases_and_tracks_current_readback() {
        let (answer, timings) = capture_phase_timings(|| {
            assert!(is_phase_timing_active());
            assert!(phase_timing_now().is_some());
            assert_eq!(current_readback_phase(), Duration::ZERO);

            record_settle_phase(Duration::from_millis(3));
            record_settle_phase(Duration::from_millis(2));
            record_paint_phase(Duration::from_millis(7));
            record_readback_phase(Duration::from_millis(4));
            assert_eq!(current_readback_phase(), Duration::from_millis(4));
            record_readback_phase(Duration::from_millis(5));
            assert_eq!(current_readback_phase(), Duration::from_millis(9));
            42
        });

        assert_eq!(answer, 42);
        assert!(!is_phase_timing_active());
        assert_eq!(
            timings,
            PhaseTimings {
                settle: Some(Duration::from_millis(5)),
                paint: Some(Duration::from_millis(7)),
                readback: Some(Duration::from_millis(9)),
            }
        );
    }

    #[test]
    fn nested_and_unwinding_scopes_preserve_outer_state_and_clean_up() {
        let ((), outer) = capture_phase_timings(|| {
            record_paint_phase(Duration::from_millis(11));
            let ((), inner) = capture_phase_timings(|| {
                assert_eq!(current_readback_phase(), Duration::ZERO);
                record_readback_phase(Duration::from_millis(6));
                assert_eq!(current_readback_phase(), Duration::from_millis(6));
            });
            assert_eq!(
                inner,
                PhaseTimings {
                    settle: None,
                    paint: None,
                    readback: Some(Duration::from_millis(6)),
                }
            );
            assert_eq!(current_readback_phase(), Duration::ZERO);

            let unwound = std::panic::catch_unwind(|| {
                capture_phase_timings(|| {
                    record_settle_phase(Duration::from_millis(99));
                    panic!("intentional unwind inside nested phase timing scope");
                })
            });
            assert!(unwound.is_err());
            assert!(is_phase_timing_active());
            record_settle_phase(Duration::from_millis(2));
        });

        assert!(!is_phase_timing_active());
        assert_eq!(
            outer,
            PhaseTimings {
                settle: Some(Duration::from_millis(2)),
                paint: Some(Duration::from_millis(11)),
                readback: None,
            }
        );

        let top_unwound = std::panic::catch_unwind(|| {
            capture_phase_timings(|| {
                assert!(is_phase_timing_active());
                panic!("intentional unwind inside top-level phase timing scope");
            })
        });
        assert!(top_unwound.is_err());
        assert!(!is_phase_timing_active());
    }
}
