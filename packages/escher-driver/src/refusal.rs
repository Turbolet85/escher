//! How the driver says no: a closed set of causes, each with a fixed remedy.

use std::fmt;

use blitz_test_harness::{
    WgpuCapturedDiagnostics, WgpuDiagnostic, WgpuFailureKind, scrub_wgpu_message,
};

/// Why the driver refuses a call.
///
/// Every text of a cause is a fixed string: none carries an id, a name, a value or a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cause {
    /// The call names no verb of the verb set.
    UnknownVerb,
    /// The call's arguments are not the ones the verb's schema states.
    Malformed,
    /// No element on the screen reads the id.
    NotFound,
    /// The id read an element earlier in this session and no element reads it now.
    Stale,
    /// The element carries the `disabled` attribute, which the snapshot reads as not enabled.
    Disabled,
    /// Another element is hit at the point the action would land. An option of a closed select
    /// lies under it: click the select first, then the option. A box clipped on one axis
    /// stops a hit at its whole padding box, so an element lying outside it along the axis it
    /// does not clip can read covered though it shows; a box with no width or no height is hit
    /// at its centre on the element that holds it, so it can read covered though nothing covers
    /// it.
    Covered,
    /// The element lies outside the viewport, or outside the visible part of a scrolling box
    /// that holds it. Under a rotation a box's visible part reads as the bounding box of its
    /// rotated padding box, so an element in a corner it does not show can read in view.
    OffScreen,
    /// The app this session holds has no font it can paint text with.
    FontsUnavailable,
    /// A custom viewport widget failed to render its frame.
    RenderFailed,
}

/// Every [`Cause`], in the set's order.
pub const CAUSES: [Cause; 9] = [
    Cause::UnknownVerb,
    Cause::Malformed,
    Cause::NotFound,
    Cause::Stale,
    Cause::Disabled,
    Cause::Covered,
    Cause::OffScreen,
    Cause::FontsUnavailable,
    Cause::RenderFailed,
];

impl Cause {
    /// The cause's name: lowercase words joined by hyphens.
    pub const fn name(self) -> &'static str {
        match self {
            Cause::UnknownVerb => "unknown-verb",
            Cause::Malformed => "malformed",
            Cause::NotFound => "not-found",
            Cause::Stale => "stale",
            Cause::Disabled => "disabled",
            Cause::Covered => "covered",
            Cause::OffScreen => "off-screen",
            Cause::FontsUnavailable => "fonts-unavailable",
            Cause::RenderFailed => "render-failed",
        }
    }

    /// What the cause means, in one sentence.
    pub const fn meaning(self) -> &'static str {
        match self {
            Cause::UnknownVerb => "the call names no verb of the verb set",
            Cause::Malformed => "the call's arguments are not the ones the verb's schema states",
            Cause::NotFound => {
                "no element on the screen reads the id, or the id names a node a canvas declares, \
                 which only `click`, `drag` and `layout` take"
            }
            Cause::Stale => {
                "the id read an element earlier in this session and no element reads it now"
            }
            Cause::Disabled => {
                "the element carries the `disabled` attribute, which the snapshot reads as not \
                 enabled"
            }
            Cause::Covered => {
                "another element is hit at the point the action would land; an option of a closed \
                 select lies under it: click the select first, then the option; a box clipped on \
                 one axis stops a hit at its whole padding box, so an element lying outside it \
                 along the axis it does not clip can read `covered` though it shows; a box with no \
                 width or no height is hit at its centre on the element that holds it, so it can \
                 read `covered` though nothing covers it; a node a canvas declares reads covered by an \
                 element over its region's centre, or by a node its canvas declares later whose \
                 region holds that centre — a region is the bounding box its canvas declares, so \
                 a later corner covers where the shape it paints does not"
            }
            Cause::OffScreen => {
                "the element lies outside the viewport, or outside the visible part of a \
                 scrolling box that holds it; under a rotation a box's visible part reads as the \
                 bounding box of its rotated padding box, so an element in a corner it does not \
                 show can read in view"
            }
            Cause::FontsUnavailable => {
                "the app this session holds has no font it can paint text with"
            }
            Cause::RenderFailed => "a viewport failed to render its frame",
        }
    }

    /// What the caller does next.
    pub const fn remedy(self) -> &'static str {
        match self {
            Cause::UnknownVerb => "use a verb the verb list names",
            Cause::Malformed => {
                "pass exactly the arguments the verb's schema names, each of the kind and within \
                 the bound it states"
            }
            Cause::NotFound => "take a snapshot and use an id it lists",
            Cause::Stale => {
                "the screen changed since the id was read: take a new snapshot and act on what it \
                 lists"
            }
            Cause::Disabled => {
                "the control is disabled: change the state that disables it, then act again"
            }
            Cause::Covered => {
                "another element covers this one: act on the covering element or dismiss it first"
            }
            Cause::OffScreen => {
                "the element is out of view: bring it into view with `scroll`, then act again"
            }
            Cause::FontsUnavailable => "boot the app with a font it can decode",
            Cause::RenderFailed => {
                "fix the viewport's shader, pipeline, or graphics device error, then take the \
                 screenshot again"
            }
        }
    }
}

impl fmt::Display for Cause {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Which rule of a verb's schema a malformed call broke.
///
/// A variant that names an argument holds the schema's own name for it, never a name or a
/// value the call supplied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    /// An argument the schema requires is missing.
    Missing(&'static str),
    /// An argument the schema does not name was passed.
    Unnamed,
    /// An argument was passed twice.
    Repeated(&'static str),
    /// An argument's value is not of its kind.
    WrongKind(&'static str),
    /// An argument's value is outside its bound.
    OutOfBound(&'static str),
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Fault::Missing(name) => write!(f, "the required argument `{name}` is missing"),
            Fault::Unnamed => f.write_str("an argument the schema does not name was passed"),
            Fault::Repeated(name) => write!(f, "the argument `{name}` was passed twice"),
            Fault::WrongKind(name) => write!(f, "the value of `{name}` is not of its kind"),
            Fault::OutOfBound(name) => write!(f, "the value of `{name}` is outside its bound"),
        }
    }
}

/// A call the driver refused: its [`Cause`], for a malformed call the [`Fault`], and exclusively
/// for [`Cause::RenderFailed`] any scrubbed, bounded WGPU diagnostics captured during the failed
/// render.
///
/// It holds nothing of the call: the caller has the verb and the arguments it sent. Every cause
/// other than [`Cause::RenderFailed`] carries only fixed static strings of the schema.
#[derive(Clone, PartialEq, Eq)]
pub struct Refusal {
    cause: Cause,
    fault: Option<Fault>,
    diagnostics: Option<WgpuCapturedDiagnostics>,
}

fn sanitize_wgpu_diagnostic(diag: WgpuDiagnostic) -> WgpuDiagnostic {
    let (scrubbed, added_cut) = scrub_wgpu_message(&diag.message);
    let message = if scrubbed.is_empty() {
        diag.kind.summary().to_string()
    } else {
        scrubbed
    };
    let reason = match diag.kind {
        WgpuFailureKind::DeviceLost => diag.reason,
        _ => None,
    };
    WgpuDiagnostic {
        kind: diag.kind,
        reason,
        message,
        cut: diag.cut.saturating_add(added_cut),
    }
}

impl Refusal {
    /// A refusal for `cause`, with no fault and no attached diagnostics.
    pub const fn new(cause: Cause) -> Refusal {
        Refusal {
            cause,
            fault: None,
            diagnostics: None,
        }
    }

    /// A refusal of a malformed call, naming the rule it broke.
    pub const fn malformed(fault: Fault) -> Refusal {
        Refusal {
            cause: Cause::Malformed,
            fault: Some(fault),
            diagnostics: None,
        }
    }

    /// A [`Cause::RenderFailed`] refusal carrying scrubbed, bounded WGPU diagnostics.
    ///
    /// Every diagnostic message is defensively re-scrubbed and capped at
    /// [`WGPU_DIAGNOSTIC_MAX_BYTES`](crate::WGPU_DIAGNOSTIC_MAX_BYTES), kept items are capped at
    /// [`WGPU_DIAGNOSTICS_KEPT`](crate::WGPU_DIAGNOSTICS_KEPT) with overflow counted in
    /// [`diagnostics_past`](Self::diagnostics_past), and empty diagnostics yield the same value
    /// as `Refusal::new(Cause::RenderFailed)`.
    pub fn render_failed(diagnostics: WgpuCapturedDiagnostics) -> Refusal {
        let mut clean = WgpuCapturedDiagnostics::default();
        for item in diagnostics.items {
            clean.push(sanitize_wgpu_diagnostic(item));
        }
        clean.dropped = clean.dropped.saturating_add(diagnostics.dropped);
        let stored = (!clean.is_empty()).then_some(clean);
        Refusal {
            cause: Cause::RenderFailed,
            fault: None,
            diagnostics: stored,
        }
    }

    /// Builds a [`Cause::RenderFailed`] refusal from captured diagnostics, falling back to a
    /// single fixed summary for `kind` when no richer diagnostic was recorded.
    pub(crate) fn render_failed_from_kind(
        kind: WgpuFailureKind,
        mut diagnostics: WgpuCapturedDiagnostics,
    ) -> Refusal {
        if diagnostics.is_empty() {
            diagnostics.push(WgpuDiagnostic::from_kind(kind));
        }
        Self::render_failed(diagnostics)
    }

    /// Why the call was refused.
    pub const fn cause(&self) -> Cause {
        self.cause
    }

    /// The rule a malformed call broke; `None` for every other cause.
    pub const fn fault(&self) -> Option<Fault> {
        self.fault
    }

    /// Scrubbed WGPU diagnostics attached to a [`Cause::RenderFailed`] refusal; empty for every
    /// other cause and for bare `Refusal::new(Cause::RenderFailed)`.
    pub fn diagnostics(&self) -> &[WgpuDiagnostic] {
        self.diagnostics
            .as_ref()
            .map_or(&[], |captured| captured.items.as_slice())
    }

    /// Count of WGPU diagnostics dropped past [`WGPU_DIAGNOSTICS_KEPT`](crate::WGPU_DIAGNOSTICS_KEPT)
    /// on a [`Cause::RenderFailed`] refusal; `0` for every other cause.
    pub fn diagnostics_past(&self) -> u32 {
        self.diagnostics
            .as_ref()
            .map_or(0, |captured| captured.dropped)
    }
}

impl fmt::Debug for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Refusal")
            .field("cause", &self.cause)
            .field("fault", &self.fault)
            .field("diagnostics", &self.diagnostics)
            .finish()
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = self.cause.name();
        let remedy = self.cause.remedy();
        match self.fault {
            Some(fault) => write!(f, "{name} ({fault}): {remedy}"),
            None => write!(f, "{name}: {remedy}"),
        }
    }
}

impl std::error::Error for Refusal {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_nine_causes_are_named_in_order() {
        let names = [
            "unknown-verb",
            "malformed",
            "not-found",
            "stale",
            "disabled",
            "covered",
            "off-screen",
            "fonts-unavailable",
            "render-failed",
        ];
        assert_eq!(CAUSES.len(), 9);
        assert_eq!(CAUSES.map(Cause::name), names);
        for (cause, name) in CAUSES.into_iter().zip(names) {
            assert_eq!(cause.to_string(), name);
        }
    }

    #[test]
    fn each_cause_states_its_meaning_and_its_remedy() {
        let rows = [
            (
                "unknown-verb",
                "the call names no verb of the verb set",
                "use a verb the verb list names",
            ),
            (
                "malformed",
                "the call's arguments are not the ones the verb's schema states",
                "pass exactly the arguments the verb's schema names, each of the kind and within \
                 the bound it states",
            ),
            (
                "not-found",
                "no element on the screen reads the id, or the id names a node a canvas declares, \
                 which only `click`, `drag` and `layout` take",
                "take a snapshot and use an id it lists",
            ),
            (
                "stale",
                "the id read an element earlier in this session and no element reads it now",
                "the screen changed since the id was read: take a new snapshot and act on what it \
                 lists",
            ),
            (
                "disabled",
                "the element carries the `disabled` attribute, which the snapshot reads as not \
                 enabled",
                "the control is disabled: change the state that disables it, then act again",
            ),
            (
                "covered",
                "another element is hit at the point the action would land; an option of a closed \
                 select lies under it: click the select first, then the option; a box clipped on \
                 one axis stops a hit at its whole padding box, so an element lying outside it \
                 along the axis it does not clip can read `covered` though it shows; a box with no \
                 width or no height is hit at its centre on the element that holds it, so it can \
                 read `covered` though nothing covers it; a node a canvas declares reads covered by an \
                 element over its region's centre, or by a node its canvas declares later whose \
                 region holds that centre — a region is the bounding box its canvas declares, so \
                 a later corner covers where the shape it paints does not",
                "another element covers this one: act on the covering element or dismiss it first",
            ),
            (
                "off-screen",
                "the element lies outside the viewport, or outside the visible part of a \
                 scrolling box that holds it; under a rotation a box's visible part reads as the \
                 bounding box of its rotated padding box, so an element in a corner it does not \
                 show can read in view",
                "the element is out of view: bring it into view with `scroll`, then act again",
            ),
            (
                "fonts-unavailable",
                "the app this session holds has no font it can paint text with",
                "boot the app with a font it can decode",
            ),
            (
                "render-failed",
                "a viewport failed to render its frame",
                "fix the viewport's shader, pipeline, or graphics device error, then take the \
                 screenshot again",
            ),
        ];
        assert_eq!(rows.len(), 9);
        assert_eq!(CAUSES.len(), rows.len());
        for (cause, (name, meaning, remedy)) in CAUSES.into_iter().zip(rows) {
            assert_eq!(cause.name(), name);
            assert_eq!(cause.meaning(), meaning, "{name}");
            assert_eq!(cause.remedy(), remedy, "{name}");
        }
        for (index, cause) in CAUSES.into_iter().enumerate() {
            let name = cause.name();
            assert!(!cause.meaning().is_empty(), "{name}");
            assert!(!cause.remedy().is_empty(), "{name}");
            for text in [name, cause.meaning(), cause.remedy()] {
                assert!(!text.contains('/'), "{name}");
            }
            for other in CAUSES.into_iter().skip(index + 1) {
                assert_ne!(name, other.name());
                assert_ne!(cause.remedy(), other.remedy(), "{name}");
            }
        }
    }

    #[test]
    fn a_refusal_reads_as_its_cause_then_its_remedy() {
        let faults = [
            Fault::Missing("id"),
            Fault::Unnamed,
            Fault::Repeated("id"),
            Fault::WrongKind("id"),
            Fault::OutOfBound("id"),
        ];
        let refusals: Vec<Refusal> = CAUSES
            .into_iter()
            .map(Refusal::new)
            .chain(faults.into_iter().map(Refusal::malformed))
            .collect();
        assert_eq!(refusals.len(), 14);
        for refusal in &refusals {
            let text = refusal.to_string();
            let name = refusal.cause().name();
            assert!(!text.is_empty(), "{name}");
            assert!(text.starts_with(name), "{name}");
            assert!(text.ends_with(refusal.cause().remedy()), "{name}");
            assert!(!text.contains('/'), "{name}");
            let _: &dyn std::error::Error = refusal;
        }
        for cause in CAUSES {
            assert_eq!(Refusal::new(cause).cause(), cause);
            assert_eq!(Refusal::new(cause).fault(), None);
        }
        for fault in faults {
            let refusal = Refusal::malformed(fault);
            assert_eq!(refusal.cause(), Cause::Malformed);
            assert_eq!(refusal.fault(), Some(fault));
            assert!(refusal.diagnostics().is_empty());
            assert_eq!(refusal.diagnostics_past(), 0);
            assert!(refusal.to_string().contains(&fault.to_string()));
        }
    }

    #[test]
    fn render_failed_sanitizes_bounds_and_keeps_debug_and_display_sterile() {
        use blitz_test_harness::{
            WGPU_DIAGNOSTIC_MAX_BYTES, WGPU_DIAGNOSTICS_KEPT, WgpuDeviceLostReason,
        };

        // Empty captured diagnostics equal bare Refusal::new(Cause::RenderFailed).
        let empty = Refusal::render_failed(WgpuCapturedDiagnostics::default());
        assert_eq!(empty, Refusal::new(Cause::RenderFailed));
        assert!(empty.diagnostics().is_empty());
        assert_eq!(empty.diagnostics_past(), 0);
        assert!(format!("{empty:?}").contains("diagnostics: None"));

        // Every other refusal cause carries zero diagnostics and fixed text.
        for cause in CAUSES {
            let r = Refusal::new(cause);
            assert!(r.diagnostics().is_empty(), "{cause}");
            assert_eq!(r.diagnostics_past(), 0, "{cause}");
        }

        // Dirty diagnostics are defensively re-scrubbed, truncated, bounded at 16 + dropped,
        // and fallback to kind.summary() when scrubbing empties the text.
        let mut raw = WgpuCapturedDiagnostics::default();
        raw.items.push(WgpuDiagnostic {
            kind: WgpuFailureKind::ShaderCompilation,
            reason: Some(WgpuDeviceLostReason::Destroyed),
            message: format!(
                "\x1b[31mNVIDIA llvmpipe at /home/alice/s.rs:1:1 label \"secret-lbl\" Id(4, 2) \
                 0xdeadbeef\n@vertex fn secret() {{}}\n{}\x1b[0m",
                "bad-type ".repeat(200)
            ),
            cut: 3,
        });
        raw.items.push(WgpuDiagnostic {
            kind: WgpuFailureKind::DeviceLost,
            reason: Some(WgpuDeviceLostReason::Destroyed),
            message: "\x1b[31m\x1b[0m\n@fragment fn only_source() {}".to_string(),
            cut: 0,
        });
        for idx in 0..20usize {
            raw.items.push(WgpuDiagnostic {
                kind: WgpuFailureKind::Validation,
                reason: None,
                message: format!("validation detail {idx}"),
                cut: 0,
            });
        }
        raw.dropped = 5;

        let refusal = Refusal::render_failed(raw);
        assert_eq!(refusal.cause(), Cause::RenderFailed);
        assert_eq!(refusal.fault(), None);
        assert_eq!(refusal.diagnostics().len(), WGPU_DIAGNOSTICS_KEPT);
        // 22 input items -> 16 kept + 6 overflow + 5 existing dropped = 11.
        assert_eq!(refusal.diagnostics_past(), 11);

        let first = &refusal.diagnostics()[0];
        assert_eq!(first.kind, WgpuFailureKind::ShaderCompilation);
        assert_eq!(first.reason, None, "non-DeviceLost strips stale reason");
        assert!(first.message.len() <= WGPU_DIAGNOSTIC_MAX_BYTES);
        assert!(first.cut > 3);
        for forbidden in [
            "\x1b",
            "NVIDIA",
            "llvmpipe",
            "/home/alice",
            "secret-lbl",
            "Id(4",
            "0xdeadbeef",
            "@vertex",
        ] {
            assert!(!first.message.contains(forbidden), "{forbidden}");
        }

        let second = &refusal.diagnostics()[1];
        assert_eq!(second.kind, WgpuFailureKind::DeviceLost);
        assert_eq!(second.reason, Some(WgpuDeviceLostReason::Destroyed));
        assert_eq!(second.message, WgpuFailureKind::DeviceLost.summary());

        // Sterile Debug reports counts only — never message text.
        let dbg = format!("{refusal:?}");
        assert!(dbg.contains("RenderFailed"));
        assert!(dbg.contains("items: 16"));
        assert!(dbg.contains("dropped: 11"));
        assert!(!dbg.contains("bad-type"));
        assert!(!dbg.contains("validation detail"));

        // Display stays fixed static text without slashes or diagnostic messages.
        let disp = refusal.to_string();
        assert_eq!(disp, Refusal::new(Cause::RenderFailed).to_string());
        assert!(!disp.contains('/'));
        assert!(!disp.contains("bad-type"));

        // Fallback helper populates a summary when empty and preserves captured items when non-empty.
        let fallback = Refusal::render_failed_from_kind(
            WgpuFailureKind::PipelineValidation,
            WgpuCapturedDiagnostics::default(),
        );
        assert_eq!(fallback.diagnostics().len(), 1);
        assert_eq!(
            fallback.diagnostics()[0],
            WgpuDiagnostic::from_kind(WgpuFailureKind::PipelineValidation)
        );
        let mut custom = WgpuCapturedDiagnostics::default();
        custom.push(WgpuDiagnostic::from_validation_text(
            "In Device::create_render_pipeline: target mismatch",
        ));
        let preserved =
            Refusal::render_failed_from_kind(WgpuFailureKind::Validation, custom.clone());
        assert_eq!(preserved.diagnostics(), custom.items.as_slice());
    }
}
