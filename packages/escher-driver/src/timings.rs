//! Opt-in in-process per-step engine phase timings for [`Session::run`](crate::Session::run).
//!
//! Kept strictly in process alongside [`Session`](crate::Session) so non-deterministic wall
//! timings never cross CLI/socket/MCP wire schemas, `answer_digest`, recorded checks, tracing
//! spans, or log records.

use std::time::Duration;

use blitz_test_harness::capture_phase_timings;
use dioxus_native_dom::capture_virtual_sync_stats;
use tracing::Span;

use crate::command::Call;
use crate::execute::Outcome;
use crate::refusal::Refusal;
use crate::session::Session;

/// Non-digest wall-clock phase breakdown recorded for one [`Session::run`] step when
/// [`Session::with_step_timings`] or [`Session::set_step_timings`] is enabled.
///
/// Each optional millisecond field is `Some` when that phase executed during the step and `None`
/// otherwise. `virtual_nodes` reports the exact active virtual-node count on the document for the
/// step.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StepTimings {
    /// Wall time spent settling the document during an acting step, in milliseconds.
    pub settle_ms: Option<f64>,
    /// Wall time spent painting/rasterizing during `screenshot`, `canvas`, or `lint`, in
    /// milliseconds (excluding nested GPU readback).
    pub paint_ms: Option<f64>,
    /// Wall time spent in WGPU staging-buffer readback, CPU RGBA compositing/cropping, or PNG
    /// encoding, in milliseconds.
    pub readback_ms: Option<f64>,
    /// Wall time spent validating, overlaying, and merging virtual nodes, in milliseconds.
    pub virtual_sync_ms: Option<f64>,
    /// Exact number of active virtual nodes on the document for this step.
    pub virtual_nodes: usize,
}

fn duration_ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1_000.0
}

impl Session {
    /// Executes `call` inside active phase-timing and virtual-sync capture scopes, storing the
    /// resulting [`StepTimings`] on `self.last_step_timings`.
    pub(crate) fn run_timed(
        &mut self,
        call: &Call,
        span: &Span,
        masked: &mut bool,
    ) -> Result<Outcome, Refusal> {
        let ((result, sync), phases) = capture_phase_timings(|| {
            capture_virtual_sync_stats(|| self.execute(call, span, masked))
        });
        let virtual_nodes = if sync.synced {
            sync.merged_nodes
        } else {
            self.harness.doc.virtual_node_count()
        };
        self.last_step_timings = Some(StepTimings {
            settle_ms: phases.settle.map(duration_ms),
            paint_ms: phases.paint.map(duration_ms),
            readback_ms: phases.readback.map(duration_ms),
            virtual_sync_ms: sync.synced.then(|| duration_ms(sync.duration)),
            virtual_nodes,
        });
        result
    }
}

#[cfg(test)]
mod tests {
    use blitz_test_harness::{
        Harness, Raster, RasterViewportSource, WgpuViewportOptions, WgpuViewportWidget,
    };

    use crate::{ArgValue, Call, Session, answer_digest};

    fn boot_session() -> Session {
        Session::start("timings-unit", || {
            Harness::from_component(|| Ok(Default::default()))
        })
        .expect("session starts")
    }

    fn call(verb: &str, args: &[(&str, ArgValue)]) -> Call {
        Call {
            verb: verb.to_string(),
            args: args
                .iter()
                .map(|(k, v)| (k.to_string(), v.clone()))
                .collect(),
        }
    }

    fn assert_non_negative(value: Option<f64>, label: &str) {
        assert!(
            value.is_some_and(|ms| ms.is_finite() && ms >= 0.0),
            "{label} invalid: {value:?}"
        );
    }

    #[test]
    fn duration_ms_converts_duration_to_exact_milliseconds() {
        assert_eq!(
            super::duration_ms(std::time::Duration::from_millis(25)),
            25.0
        );
        assert_eq!(
            super::duration_ms(std::time::Duration::from_micros(1_500)),
            1.5
        );
    }

    #[test]
    fn step_timings_reports_virtual_nodes_when_sync_phase_did_not_run() {
        let mut session = boot_session().with_step_timings(true);
        let body_id = session
            .harness()
            .base()
            .find_body_node()
            .expect("body node")
            .id;
        let options: String = (0..25)
            .map(|i| format!("<option value=\"{i}\">Option {i}</option>"))
            .collect();
        let html = format!(
            "<select id=\"overflow-select\" style=\"display: block; width: 120px; height: 24px;\">{options}</select>"
        );
        session
            .harness_mut()
            .base_mut()
            .mutate()
            .set_inner_html(body_id, &html);
        session.harness_mut().pump();

        assert!(session.run(&call("snapshot", &[])).is_ok());
        assert!(
            session
                .run(&call(
                    "click",
                    &[("id", ArgValue::Text("overflow-select".to_string()))]
                ))
                .is_ok()
        );
        assert!(
            session.harness().doc.virtual_node_count() > 0,
            "open overflowing select must expose a scroll-thumb virtual node"
        );

        let refused = session.run(&call("unknown-verb", &[]));
        assert!(refused.is_err());
        let timings = session
            .last_step_timings()
            .expect("refusal still records step timings");
        assert_eq!(timings.virtual_sync_ms, None);
        assert!(
            timings.virtual_nodes > 0,
            "fallback virtual_node_count must report active virtual nodes when sync did not run"
        );
    }

    #[test]
    fn step_timings_are_opt_in_and_clear_when_disabled() {
        let mut session = boot_session();
        assert_eq!(session.last_step_timings(), None);

        let snap = call("snapshot", &[]);
        let off_answer = session.run(&snap);
        assert!(off_answer.is_ok());
        assert_eq!(session.last_step_timings(), None);

        session.set_step_timings(true);
        let on_answer = session.run(&snap);
        assert_eq!(answer_digest(&on_answer), answer_digest(&off_answer));
        let timings = session
            .last_step_timings()
            .expect("snapshot records timings");
        assert_eq!(timings.settle_ms, None);
        assert_eq!(timings.paint_ms, None);
        assert_eq!(timings.readback_ms, None);
        assert_non_negative(timings.virtual_sync_ms, "snapshot virtual_sync_ms");
        assert_eq!(timings.virtual_nodes, 0);

        session.set_step_timings(false);
        assert_eq!(session.last_step_timings(), None);
        assert!(session.run(&snap).is_ok());
        assert_eq!(session.last_step_timings(), None);
    }

    #[test]
    fn step_timings_cover_acting_screenshot_canvas_and_non_sync_paths_without_logs() {
        let mut session = boot_session().with_step_timings(true);

        let ((), logs) = escher_telemetry::capture(|| {
            // Acting verb (`advance`): settle_ms and virtual_sync_ms are populated.
            let adv_res = session.run(&call("advance", &[("ms", ArgValue::Number(16))]));
            assert!(adv_res.is_ok());
            let adv_t = session.last_step_timings().expect("advance timings");
            assert_non_negative(adv_t.settle_ms, "advance settle_ms");
            assert_eq!(adv_t.paint_ms, None);
            assert_eq!(adv_t.readback_ms, None);
            assert_non_negative(adv_t.virtual_sync_ms, "advance virtual_sync_ms");
            assert_eq!(adv_t.virtual_nodes, 0);

            // Validation refusal runs no sync phase yet reports virtual_nodes via fallback count.
            let bad_res = session.run(&call("unknown-verb", &[]));
            assert!(bad_res.is_err());
            let bad_t = session.last_step_timings().expect("refusal timings");
            assert_eq!(bad_t.settle_ms, None);
            assert_eq!(bad_t.paint_ms, None);
            assert_eq!(bad_t.readback_ms, None);
            assert_eq!(bad_t.virtual_sync_ms, None);
            assert_eq!(bad_t.virtual_nodes, 0);

            if session.harness().base().can_paint_text() {
                // Full-screen screenshot: paint_ms + readback_ms populated; virtual_sync_ms is None.
                let shot_res = session.run(&call("screenshot", &[]));
                assert!(shot_res.is_ok());
                let shot_t = session.last_step_timings().expect("screenshot timings");
                assert_eq!(shot_t.settle_ms, None);
                assert_non_negative(shot_t.paint_ms, "screenshot paint_ms");
                assert_non_negative(shot_t.readback_ms, "screenshot readback_ms");
                assert_eq!(shot_t.virtual_sync_ms, None);
                assert_eq!(shot_t.virtual_nodes, 0);

                // Mount a raster viewport widget on root so `canvas` exercises paint timing too.
                let root_id = session.harness().base().root_element().id;
                let source = RasterViewportSource::new(|w, h, _, _| {
                    Ok(Raster {
                        width: w,
                        height: h,
                        rgba: vec![255u8; (w * h * 4) as usize],
                    })
                });
                let widget = WgpuViewportWidget::new(source, WgpuViewportOptions::default());
                session
                    .harness_mut()
                    .base_mut()
                    .set_custom_widget(root_id, Box::new(widget));

                let snap = session.harness().doc.snapshot();
                if let Some(first) = snap.nodes().next() {
                    let canvas_res =
                        session.run(&call("canvas", &[("id", ArgValue::Text(first.id.clone()))]));
                    assert!(canvas_res.is_ok());
                    let canvas_t = session.last_step_timings().expect("canvas timings");
                    assert_non_negative(canvas_t.virtual_sync_ms, "canvas virtual_sync_ms");
                }
            }
        });
        assert!(logs.is_empty(), "step timings must emit zero log records");
    }
}
