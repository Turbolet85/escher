//! Opt-in pixel-free cross-adapter [`PixelComparisonMode::BoundedTolerance`] replay for kept
//! [`Check`] files. Kept checks stay pixel-free (`CHECK_FORMAT = 1`) and strict [`Check::replay`]
//! stays unchanged; only `wgpu.adapter` on accepted `canvas` summaries may vary across adapters.

use std::collections::BTreeMap;
use std::error::Error;
use std::fmt;

use blitz_test_harness::{
    AdapterSummary, MAX_OFFSCREEN_DIMENSION, MAX_READBACK_BYTES, PixelComparisonMode,
    PixelComparisonReport, PixelTolerance, PixelVerifyError, Raster, validate_raster,
    verify_bounded_tolerance,
};
use serde_json::Value;

use crate::execute::Outcome;
use crate::image::decode_rgba_png;
use crate::recording::{Check, Step, kept_line};
use crate::refusal::Refusal;
use crate::replay::{Change, REFUSED, change_of, diff_keys};
use crate::{schema, session::Session};

/// Closed, pixel-free, path-free error returned when untrusted inputs to
/// [`CrossAdapterReplayOptions`] or [`Check::replay_cross_adapter`] fail validation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrossAdapterReplayError {
    /// Untrusted tolerance, reference raster/PNG, or actual screenshot failed validation.
    PixelVerify(PixelVerifyError),
    /// A reference step index was out of bounds or did not name an accepted `screenshot` step.
    InvalidReferenceStep {
        /// Zero-based step index supplied in [`CrossAdapterReplayOptions`].
        step: usize,
    },
}

impl From<PixelVerifyError> for CrossAdapterReplayError {
    fn from(error: PixelVerifyError) -> Self {
        Self::PixelVerify(error)
    }
}

impl fmt::Display for CrossAdapterReplayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PixelVerify(error) => fmt::Display::fmt(error, f),
            Self::InvalidReferenceStep { step } => {
                write!(
                    f,
                    "reference step {step} is not an accepted screenshot step"
                )
            }
        }
    }
}

impl Error for CrossAdapterReplayError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::PixelVerify(error) => Some(error),
            Self::InvalidReferenceStep { .. } => None,
        }
    }
}

/// Configuration and out-of-band screenshot references for [`Check::replay_cross_adapter`].
#[derive(Clone, PartialEq)]
pub struct CrossAdapterReplayOptions {
    tolerance: PixelTolerance,
    references: BTreeMap<usize, Raster>,
}

impl Default for CrossAdapterReplayOptions {
    fn default() -> Self {
        Self::new(PixelTolerance::cross_adapter_default())
    }
}

impl CrossAdapterReplayOptions {
    /// Creates options enforcing `tolerance` with no out-of-band screenshot references yet.
    pub fn new(tolerance: PixelTolerance) -> Self {
        Self {
            tolerance,
            references: BTreeMap::new(),
        }
    }

    /// Configured bounded pixel tolerance.
    pub const fn tolerance(&self) -> PixelTolerance {
        self.tolerance
    }

    /// Number of out-of-band screenshot references configured.
    pub fn reference_count(&self) -> usize {
        self.references.len()
    }

    /// Attaches an out-of-band reference [`Raster`] for the 0-based screenshot step `step`.
    pub fn with_reference_raster(mut self, step: usize, raster: Raster) -> Self {
        self.references.insert(step, raster);
        self
    }

    /// Decodes an out-of-band 8-bit RGBA PNG under bounded limits and attaches it for `step`.
    pub fn with_reference_png(
        mut self,
        step: usize,
        png_bytes: &[u8],
    ) -> Result<Self, CrossAdapterReplayError> {
        let max_bytes = usize::try_from(MAX_READBACK_BYTES).unwrap_or(usize::MAX);
        let raster = decode_rgba_png(png_bytes, MAX_OFFSCREEN_DIMENSION, max_bytes)?;
        self.references.insert(step, raster);
        Ok(self)
    }
}

impl fmt::Debug for CrossAdapterReplayOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let dims: Vec<(usize, u32, u32)> = self
            .references
            .iter()
            .map(|(&step, r)| (step, r.width, r.height))
            .collect();
        f.debug_struct("CrossAdapterReplayOptions")
            .field("tolerance", &self.tolerance)
            .field("references", &dims)
            .finish()
    }
}

/// Pixel-free verification report for one referenced `screenshot` step during cross-adapter replay.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CrossAdapterStepReport {
    step: usize,
    report: PixelComparisonReport,
}

impl CrossAdapterStepReport {
    /// Zero-based step index of the compared screenshot step.
    pub const fn step(&self) -> usize {
        self.step
    }

    /// Pixel-free bounded comparison metrics and SHA-256 digests for this step.
    pub const fn report(&self) -> PixelComparisonReport {
        self.report
    }
}

impl fmt::Display for CrossAdapterStepReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "step={} {}", self.step, self.report)
    }
}

/// Outcome of replaying a [`Check`] under opt-in cross-adapter [`PixelComparisonMode::BoundedTolerance`].
#[derive(Debug, Clone, PartialEq)]
pub struct CrossAdapterReplay {
    another_app: bool,
    ran: usize,
    change: Option<Change>,
    pixel_failure: Option<CrossAdapterStepReport>,
    pixel_reports: Vec<CrossAdapterStepReport>,
}

impl CrossAdapterReplay {
    fn empty(another_app: bool) -> Self {
        Self {
            another_app,
            ran: 0,
            change: None,
            pixel_failure: None,
            pixel_reports: Vec::new(),
        }
    }

    /// Whether the replay ran on the check's app and every semantic, metadata, and pixel check held.
    pub fn holds(&self) -> bool {
        !self.another_app && self.change.is_none() && self.pixel_failure.is_none()
    }

    /// Whether the session belonged to a different app than the check, so no step ran.
    pub fn another_app(&self) -> bool {
        self.another_app
    }

    /// Number of steps executed, including the first diverging step if any.
    pub fn ran(&self) -> usize {
        self.ran
    }

    /// First semantic, refusal, `caused`, or non-adapter metadata divergence encountered, if any.
    pub fn change(&self) -> Option<&Change> {
        self.change.as_ref()
    }

    /// First referenced screenshot step that exceeded [`PixelTolerance`], if any.
    pub fn pixel_failure(&self) -> Option<&CrossAdapterStepReport> {
        self.pixel_failure.as_ref()
    }

    /// Pixel-free comparison reports collected for every referenced screenshot step that ran.
    pub fn pixel_reports(&self) -> &[CrossAdapterStepReport] {
        &self.pixel_reports
    }

    /// Verification discipline applied by this replay (`BoundedTolerance`).
    pub const fn mode(&self) -> PixelComparisonMode {
        PixelComparisonMode::BoundedTolerance
    }
}

fn preflight_validate(
    check: &Check,
    options: &CrossAdapterReplayOptions,
) -> Result<(), CrossAdapterReplayError> {
    options.tolerance.validate()?;
    for (&step_index, raster) in &options.references {
        let valid_step = check
            .steps()
            .get(step_index)
            .is_some_and(|s| s.accepted() && s.call().verb == schema::SCREENSHOT.name);
        if !valid_step {
            return Err(CrossAdapterReplayError::InvalidReferenceStep { step: step_index });
        }
        let _pixels = validate_raster(raster)?;
    }
    Ok(())
}

fn wgpu_equal_ignoring_adapter(then_wgpu: &Value, now_wgpu: &Value) -> bool {
    let (Some(lhs), Some(rhs)) = (then_wgpu.as_object(), now_wgpu.as_object()) else {
        return false;
    };
    lhs.len() == rhs.len()
        && lhs.get("adapter").is_some_and(Value::is_string)
        && rhs.get("adapter").is_some_and(Value::is_string)
        && lhs
            .iter()
            .all(|(key, val)| key == "adapter" || rhs.get(key) == Some(val))
}

fn canvas_values_match_cross_adapter(then: &Value, now: &Value) -> bool {
    let (Some(lhs), Some(rhs)) = (then.as_object(), now.as_object()) else {
        return false;
    };
    lhs.len() == rhs.len()
        && lhs.iter().all(|(key, lval)| match rhs.get(key) {
            Some(rval) if key == "wgpu" => wgpu_equal_ignoring_adapter(lval, rval),
            Some(rval) => lval == rval,
            None => false,
        })
}

fn canvas_diff_keys_cross_adapter(then: &Value, now: Option<&Value>) -> Vec<&'static str> {
    let Some(now) = now else {
        return diff_keys(schema::CANVAS.name, then, None);
    };
    schema::CANVAS
        .fields
        .iter()
        .map(|field| field.name)
        .chain([REFUSED])
        .filter(|&key| match (key, then.get(key), now.get(key)) {
            ("wgpu", Some(lhs), Some(rhs)) => !wgpu_equal_ignoring_adapter(lhs, rhs),
            (_, lhs, rhs) => lhs != rhs,
        })
        .collect()
}

fn cross_adapter_change_of(
    index: usize,
    step: &Step,
    answer: &Result<Outcome, Refusal>,
) -> Option<Change> {
    if step.call().verb != schema::CANVAS.name || !step.accepted() || answer.is_err() {
        return change_of(index, step, answer);
    }
    let now: Option<Value> = serde_json::from_str(&kept_line(answer)).ok();
    let then = step.answer();
    if now
        .as_ref()
        .is_some_and(|n| n == then || canvas_values_match_cross_adapter(then, n))
    {
        return None;
    }
    let keys = canvas_diff_keys_cross_adapter(then, now.as_ref());
    Some(Change::new(index, true, true, keys))
}

fn verify_step_shot(
    step: usize,
    reference: &Raster,
    png: &[u8],
    tolerance: PixelTolerance,
    adapter: Option<AdapterSummary>,
) -> Result<CrossAdapterStepReport, CrossAdapterReplayError> {
    let max_bytes = usize::try_from(MAX_READBACK_BYTES).unwrap_or(usize::MAX);
    let actual = decode_rgba_png(png, MAX_OFFSCREEN_DIMENSION, max_bytes)?;
    let report = verify_bounded_tolerance(reference, &actual, tolerance, adapter)?;
    Ok(CrossAdapterStepReport { step, report })
}

impl Check {
    /// Replays this check on `session` under opt-in [`PixelComparisonMode::BoundedTolerance`]
    /// using out-of-band screenshot references, tolerating only `wgpu.adapter` on `canvas`
    /// summaries while validating `options` pre-flight.
    pub fn replay_cross_adapter(
        &self,
        session: &mut Session,
        options: &CrossAdapterReplayOptions,
    ) -> Result<CrossAdapterReplay, CrossAdapterReplayError> {
        preflight_validate(self, options)?;
        if session.label() != self.app() {
            return Ok(CrossAdapterReplay::empty(true));
        }

        let mut out = CrossAdapterReplay::empty(false);
        let mut last_adapter = None;
        for (index, step) in self.steps().iter().enumerate() {
            let answer = session.run(step.call());
            out.ran += 1;
            if let Ok(Outcome::CanvasSummary { wgpu: Some(m), .. }) = &answer {
                last_adapter = Some(AdapterSummary {
                    class: m.adapter,
                    backend: m.backend,
                });
            }
            if let Some(diff) = cross_adapter_change_of(index, step, &answer) {
                out.change = Some(diff);
                break;
            }
            if let Some(reference) = options.references.get(&index)
                && let Ok(Outcome::Shot { png, .. }) = &answer
            {
                let rep = verify_step_shot(index, reference, png, options.tolerance, last_adapter)?;
                out.pixel_reports.push(rep);
                if !rep.report.passed {
                    out.pixel_failure = Some(rep);
                    break;
                }
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
#[path = "cross_adapter_replay_tests.rs"]
mod tests;
