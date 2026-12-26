//! What an acting step caused, one item per record: each handler panic with its payload and
//! location, each error a boundary of the app took with its message and cause chain, and each
//! record the step logged — the app's at every level, the UI framework's and the engine's at
//! `warn` and above — with its source, target, message, location and fields, each tied to the
//! first handler the step's dispatches reached.
//!
//! The text is what escher-telemetry's capture kept: a field named in the answer's own set, the
//! sink's content set without `error`, reads `[redacted]`, a field named `error` crosses as its
//! author wrote it, and each text is cut at [`escher_telemetry::TEXT_CUT`] bytes with the bytes cut said. An
//! answer keeps at most [`CAUSED_KEPT`] items and counts the rest by kind and source.

use blitz_test_harness::{WgpuCapturedDiagnostics, WgpuDiagnostic};
use dioxus_native_dom::{Boundary, BoundaryMark, DioxusDocument, GraphNode, ReachedHandler};
use escher_telemetry::{Captured, KeptField, Record, Source, Text};
use tracing::Level;

/// The items an acting answer keeps at most; the rest are counted in its `caused_past`. At most
/// 2 records crossed one measured step.
pub const CAUSED_KEPT: usize = 16;

/// The links of an error's cause chain an item keeps at most; the rest are counted. The longest
/// measured chain held 3.
pub const CHAIN_KEPT: usize = 8;

/// What an item of an acting answer's `caused` is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CausedKind {
    /// A handler panicked during the step.
    Panic,
    /// A handler returned an error that reached one of the app's error boundaries.
    Error,
    /// The app, or the UI framework or the engine at `warn` or `error`, logged a record.
    Log,
}

impl CausedKind {
    /// Every kind, in the order an answer lists them.
    pub const ALL: [CausedKind; 3] = [CausedKind::Panic, CausedKind::Error, CausedKind::Log];

    /// The kind's closed word.
    pub fn name(self) -> &'static str {
        match self {
            CausedKind::Panic => "panic",
            CausedKind::Error => "error",
            CausedKind::Log => "log",
        }
    }
}

/// The level of an item of an acting answer's `caused`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CausedLevel {
    /// `error`.
    Error,
    /// `warn`.
    Warn,
    /// `info`.
    Info,
    /// `debug`.
    Debug,
    /// `trace`.
    Trace,
}

impl CausedLevel {
    /// Every level, in the order an answer lists them.
    pub const ALL: [CausedLevel; 5] = [
        CausedLevel::Error,
        CausedLevel::Warn,
        CausedLevel::Info,
        CausedLevel::Debug,
        CausedLevel::Trace,
    ];

    /// The level's closed word.
    pub fn name(self) -> &'static str {
        match self {
            CausedLevel::Error => "error",
            CausedLevel::Warn => "warn",
            CausedLevel::Info => "info",
            CausedLevel::Debug => "debug",
            CausedLevel::Trace => "trace",
        }
    }

    fn of(level: Level) -> CausedLevel {
        match level {
            Level::ERROR => CausedLevel::Error,
            Level::WARN => CausedLevel::Warn,
            Level::INFO => CausedLevel::Info,
            Level::DEBUG => CausedLevel::Debug,
            Level::TRACE => CausedLevel::Trace,
        }
    }
}

/// The closed word of a boundary.
pub fn boundary_word(boundary: Boundary) -> &'static str {
    match boundary {
        Boundary::Root => "root",
        Boundary::Own => "own",
    }
}

/// One thing an acting step caused, tied to the handler it ran under.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caused {
    /// What it is.
    pub kind: CausedKind,
    /// Its level: `error` for a panic and an error.
    pub level: CausedLevel,
    /// A log record's source; `None` for a panic and an error.
    pub source: Option<Source>,
    /// A log record's target; `None` for a panic and an error.
    pub target: Option<String>,
    /// A panic's payload, an error's top line or a record's message.
    pub message: Text,
    /// The file it happened in, as the compiler wrote it, where known.
    pub file: Option<String>,
    /// Its line, where known.
    pub line: Option<u32>,
    /// Its column, where known.
    pub column: Option<u32>,
    /// The boundary that took an error; `None` for any other kind.
    pub boundary: Option<Boundary>,
    /// An error's causes after its top line, at most [`CHAIN_KEPT`].
    pub chain: Vec<Text>,
    /// The causes past [`CHAIN_KEPT`].
    pub chain_past: u32,
    /// A log record's fields, a content-named one's value `[redacted]` and one named `error`
    /// kept as written.
    pub fields: Vec<KeptField>,
    /// A log record's fields past the bound.
    pub fields_past: u32,
    /// The stable id of the element carrying the first handler the step reached; `None` when
    /// the step reached none.
    pub id: Option<String>,
    /// That element's owner id, as the UI graph reads it; `None` where it has none.
    pub owner: Option<String>,
    /// That handler's event name, without its `on`.
    pub event: Option<String>,
}

/// The items of one kind and source past [`CAUSED_KEPT`], or past the capture's own bound.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CausedPast {
    /// Their kind.
    pub kind: CausedKind,
    /// Their source, for log records; `None` for panics and errors.
    pub source: Option<Source>,
    /// How many.
    pub count: u32,
}

/// What the run path saw of one step.
pub(crate) struct StepReading {
    /// The panics caught around the step and its settle.
    pub(crate) panics: u32,
    /// The marks of every error boundary before the step.
    pub(crate) marks_before: Vec<BoundaryMark>,
    /// The records and panics the step and its settle caused.
    pub(crate) captured: Captured,
    /// Scrubbed WGPU diagnostics captured via the harness during the step and its settle.
    pub(crate) wgpu: WgpuCapturedDiagnostics,
    /// The handlers the step's dispatches reached, in first-reached order.
    pub(crate) reached: Vec<ReachedHandler>,
}

fn item(kind: CausedKind, level: CausedLevel, message: Text) -> Caused {
    Caused {
        kind,
        level,
        source: None,
        target: None,
        message,
        file: None,
        line: None,
        column: None,
        boundary: None,
        chain: Vec::new(),
        chain_past: 0,
        fields: Vec::new(),
        fields_past: 0,
        id: None,
        owner: None,
        event: None,
    }
}

fn add_past(past: &mut Vec<CausedPast>, kind: CausedKind, source: Option<Source>, count: u32) {
    if count == 0 {
        return;
    }
    match past
        .iter_mut()
        .find(|entry| entry.kind == kind && entry.source == source)
    {
        Some(entry) => entry.count = entry.count.saturating_add(count),
        None => past.push(CausedPast {
            kind,
            source,
            count,
        }),
    }
}

fn record_item(record: &Record) -> Caused {
    let mut logged = item(
        CausedKind::Log,
        CausedLevel::of(record.level),
        record.message.clone(),
    );
    logged.source = Some(record.source);
    logged.target = Some(record.target.clone());
    logged.file.clone_from(&record.file);
    logged.line = record.line;
    logged.fields.clone_from(&record.fields);
    logged.fields_past = record.fields_past;
    logged
}

fn wgpu_item(diag: WgpuDiagnostic) -> Caused {
    let mut logged = item(
        CausedKind::Log,
        CausedLevel::Error,
        Text {
            text: diag.message,
            cut: diag.cut,
        },
    );
    logged.source = Some(Source::Engine);
    logged.target = Some("wgpu".to_string());
    logged.fields.push(KeptField {
        name: "kind".to_string(),
        value: Text::cut(diag.kind.as_str().to_string()),
    });
    if let Some(reason) = diag.reason {
        logged.fields.push(KeptField {
            name: "reason".to_string(),
            value: Text::cut(reason.as_str().to_string()),
        });
    }
    logged
}

fn collect_panics(
    captured: &Captured,
    panics: u32,
    items: &mut Vec<Caused>,
    past: &mut Vec<CausedPast>,
) {
    for panic in captured.panics() {
        let mut panicked = item(CausedKind::Panic, CausedLevel::Error, panic.payload.clone());
        panicked.file.clone_from(&panic.file);
        panicked.line = panic.line;
        panicked.column = panic.column;
        items.push(panicked);
    }
    let seen = u32::try_from(captured.panics().len())
        .unwrap_or(u32::MAX)
        .saturating_add(captured.panics_past());
    for _ in seen..panics {
        items.push(item(
            CausedKind::Panic,
            CausedLevel::Error,
            Text::cut("<payload unread>".to_string()),
        ));
    }
    add_past(past, CausedKind::Panic, None, captured.panics_past());
}

fn collect_boundary_errors(
    doc: &DioxusDocument,
    marks_before: &[BoundaryMark],
    items: &mut Vec<Caused>,
) {
    for mark in doc.boundary_marks() {
        if marks_before.contains(&mark) {
            continue;
        }
        let error = mark.read();
        let mut errored = item(
            CausedKind::Error,
            CausedLevel::Error,
            Text::cut(error.message),
        );
        errored.boundary = Some(error.boundary);
        let links = error.chain.len();
        errored.chain = error
            .chain
            .into_iter()
            .take(CHAIN_KEPT)
            .map(Text::cut)
            .collect();
        errored.chain_past = u32::try_from(links.saturating_sub(CHAIN_KEPT)).unwrap_or(u32::MAX);
        items.push(errored);
    }
}

fn collect_wgpu_items(
    captured: &Captured,
    wgpu: WgpuCapturedDiagnostics,
    items: &mut Vec<Caused>,
) -> u32 {
    // Cross-carrier deduplication: when the harness captured WGPU diagnostics directly, skip
    // bridged `LogTracer` WGPU records and their overflow so `escher-session`, in-process
    // `Session`, and `Check::replay` stay byte-identical even past 16 items.
    if !wgpu.is_empty() {
        for diag in wgpu.items {
            items.push(wgpu_item(diag));
        }
        wgpu.dropped
    } else {
        for record in captured.wgpu_records() {
            items.push(record_item(record));
        }
        captured.wgpu_records_past()
    }
}

fn attach_first_handler_with_nodes(
    nodes: &[GraphNode],
    reached: Vec<ReachedHandler>,
    items: &mut [Caused],
) {
    let handler = reached.into_iter().next();
    let owner = handler.as_ref().and_then(|handler| {
        nodes
            .iter()
            .find(|node| node.id == handler.id)
            .and_then(|node| node.owner.clone())
    });
    let (id, event) = match handler {
        Some(ReachedHandler { id, event }) => (Some(id), Some(event)),
        None => (None, None),
    };
    for entry in items {
        entry.id.clone_from(&id);
        entry.owner.clone_from(&owner);
        entry.event.clone_from(&event);
    }
}

fn attach_first_handler(doc: &DioxusDocument, reached: Vec<ReachedHandler>, items: &mut [Caused]) {
    attach_first_handler_with_nodes(&doc.graph().nodes, reached, items);
}

/// The items of `reading` — its panics, the errors new in a boundary since its marks, then its
/// records and scrubbed WGPU diagnostics — the first [`CAUSED_KEPT`] kept and the rest counted,
/// each tied to the first handler reached, its owner read from `doc`'s UI graph.
pub(crate) fn caused(doc: &DioxusDocument, reading: StepReading) -> (Vec<Caused>, Vec<CausedPast>) {
    let StepReading {
        panics,
        marks_before,
        captured,
        wgpu,
        reached,
    } = reading;
    let mut items: Vec<Caused> = Vec::new();
    let mut past: Vec<CausedPast> = Vec::new();

    collect_panics(&captured, panics, &mut items, &mut past);
    collect_boundary_errors(doc, &marks_before, &mut items);

    for record in captured.records() {
        items.push(record_item(record));
    }

    let wgpu_past = collect_wgpu_items(&captured, wgpu, &mut items);

    for dropped in items.split_off(CAUSED_KEPT.min(items.len())) {
        add_past(&mut past, dropped.kind, dropped.source, 1);
    }
    for source in Source::ALL {
        add_past(
            &mut past,
            CausedKind::Log,
            Some(source),
            captured.records_past(source),
        );
    }
    add_past(&mut past, CausedKind::Log, Some(Source::Engine), wgpu_past);

    if items.is_empty() && past.is_empty() {
        return (items, past);
    }
    attach_first_handler(doc, reached, &mut items);
    (items, past)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_kind_level_and_boundary_reads_as_its_closed_word() {
        let kinds = [
            (CausedKind::Panic, "panic"),
            (CausedKind::Error, "error"),
            (CausedKind::Log, "log"),
        ];
        assert_eq!(kinds.len(), 3);
        for (row, (kind, word)) in kinds.iter().enumerate() {
            assert!(CausedKind::ALL[row] == *kind, "row {row}");
            assert!(kind.name() == *word, "row {row}");
        }
        let levels = [
            (CausedLevel::Error, Level::ERROR, "error"),
            (CausedLevel::Warn, Level::WARN, "warn"),
            (CausedLevel::Info, Level::INFO, "info"),
            (CausedLevel::Debug, Level::DEBUG, "debug"),
            (CausedLevel::Trace, Level::TRACE, "trace"),
        ];
        assert_eq!(levels.len(), 5);
        for (row, (level, tracing_level, word)) in levels.iter().enumerate() {
            assert!(CausedLevel::ALL[row] == *level, "row {row}");
            assert!(CausedLevel::of(*tracing_level) == *level, "row {row}");
            assert!(level.name() == *word, "row {row}");
            assert!(
                escher_telemetry::CAPTURED_LEVELS[row] == *tracing_level,
                "row {row}"
            );
        }
        assert_eq!(boundary_word(Boundary::Root), "root");
        assert_eq!(boundary_word(Boundary::Own), "own");
    }

    #[test]
    fn past_counts_add_up_by_kind_and_source() {
        let mut past = Vec::new();
        add_past(&mut past, CausedKind::Log, Some(Source::App), 2);
        add_past(&mut past, CausedKind::Panic, None, 0);
        add_past(&mut past, CausedKind::Log, Some(Source::Engine), 1);
        add_past(&mut past, CausedKind::Log, Some(Source::App), 3);
        add_past(&mut past, CausedKind::Panic, None, 1);
        let expected = [
            (CausedKind::Log, Some(Source::App), 5),
            (CausedKind::Log, Some(Source::Engine), 1),
            (CausedKind::Panic, None, 1),
        ];
        assert_eq!(expected.len(), 3);
        let read: Vec<_> = past
            .iter()
            .map(|entry| (entry.kind, entry.source, entry.count))
            .collect();
        assert_eq!(read, expected);
    }

    #[test]
    fn wgpu_diagnostics_convert_deduplicate_against_bridged_records_and_count_overflow() {
        use blitz_test_harness::{Harness, WgpuDeviceLostReason, WgpuFailureKind};

        let harness = Harness::from_component(|| Ok(Default::default()));

        // Case 1: Harness captured 20 WGPU diagnostics (16 kept + 4 dropped) while LogTracer also
        // bridged 20 `wgpu_core` ERROR records (16 kept + 4 past) alongside 1 app log.
        let emit_app = || tracing::warn!(target: "stand_app", "app warning");
        let ((), bridged_capture) = escher_telemetry::capture(|| {
            emit_app();
            for idx in 0..20 {
                tracing::error!(target: "wgpu_core::device", "bridged error {idx}");
            }
        });
        let ((), plain_capture) = escher_telemetry::capture(emit_app);

        let mut harness_wgpu = WgpuCapturedDiagnostics::default();
        harness_wgpu.push(WgpuDiagnostic::from_device_lost(
            WgpuDeviceLostReason::Destroyed,
            "Device destroyed at /home/u/a.rs:1:1",
        ));
        for idx in 1..20 {
            harness_wgpu.push(WgpuDiagnostic::from_validation_text(&format!(
                "In Device::create_shader_module: shader error {idx}"
            )));
        }
        assert_eq!(harness_wgpu.items.len(), CAUSED_KEPT);
        assert_eq!(harness_wgpu.dropped, 4);

        let (bridged_items, bridged_past) = caused(
            &harness.doc,
            StepReading {
                panics: 0,
                marks_before: Vec::new(),
                captured: bridged_capture,
                wgpu: harness_wgpu.clone(),
                reached: vec![ReachedHandler {
                    id: "btn".to_string(),
                    event: "click".to_string(),
                }],
            },
        );
        let (plain_items, plain_past) = caused(
            &harness.doc,
            StepReading {
                panics: 0,
                marks_before: Vec::new(),
                captured: plain_capture,
                wgpu: harness_wgpu,
                reached: vec![ReachedHandler {
                    id: "btn".to_string(),
                    event: "click".to_string(),
                }],
            },
        );

        // Byte-identical across bridged LogTracer and in-process Session!
        assert_eq!(bridged_items, plain_items);
        assert_eq!(bridged_past, plain_past);
        assert_eq!(bridged_items.len(), CAUSED_KEPT);
        assert_eq!(bridged_items[0].target.as_deref(), Some("stand_app"));
        assert_eq!(bridged_items[1].target.as_deref(), Some("wgpu"));
        assert_eq!(bridged_items[1].source, Some(Source::Engine));
        assert_eq!(bridged_items[1].level, CausedLevel::Error);
        assert_eq!(bridged_items[1].file, None);
        assert_eq!(bridged_items[1].line, None);
        assert_eq!(bridged_items[1].id.as_deref(), Some("btn"));
        assert_eq!(bridged_items[1].event.as_deref(), Some("click"));
        assert_eq!(bridged_items[1].fields[0].name, "kind");
        assert_eq!(
            bridged_items[1].fields[0].value.text,
            WgpuFailureKind::DeviceLost.as_str()
        );
        assert_eq!(bridged_items[1].fields[1].name, "reason");
        assert_eq!(bridged_items[1].fields[1].value.text, "destroyed");
        // 1 app + 16 harness wgpu -> 1 dropped from split_off + 4 dropped in harness = 5 engine past.
        assert_eq!(
            bridged_past,
            vec![CausedPast {
                kind: CausedKind::Log,
                source: Some(Source::Engine),
                count: 5,
            }]
        );

        // Case 2: Standalone `wgpu_core` ERROR logs outside harness capture still surface cleanly.
        let ((), standalone_capture) = escher_telemetry::capture(|| {
            for idx in 0..18 {
                tracing::error!(
                    target: "wgpu_core::device",
                    "Standalone error {idx} at /home/alice/x.rs:4:1"
                );
            }
        });
        let (standalone_items, standalone_past) = caused(
            &harness.doc,
            StepReading {
                panics: 0,
                marks_before: Vec::new(),
                captured: standalone_capture,
                wgpu: WgpuCapturedDiagnostics::default(),
                reached: Vec::new(),
            },
        );
        assert_eq!(standalone_items.len(), CAUSED_KEPT);
        assert_eq!(standalone_items[0].source, Some(Source::Engine));
        assert_eq!(
            standalone_items[0].target.as_deref(),
            Some("wgpu_core::device")
        );
        assert_eq!(standalone_items[0].file, None);
        assert!(!standalone_items[0].message.text.contains("/home/alice"));
        assert_eq!(
            standalone_past,
            vec![CausedPast {
                kind: CausedKind::Log,
                source: Some(Source::Engine),
                count: 2,
            }]
        );
    }

    #[test]
    fn attach_first_handler_resolves_matching_owner_across_multiple_graph_nodes() {
        let nodes = vec![
            GraphNode {
                id: "opt-a".to_string(),
                owner: Some("sel-a".to_string()),
                component: None,
                handlers: Vec::new(),
                reads: Vec::new(),
            },
            GraphNode {
                id: "opt-b".to_string(),
                owner: Some("sel-b".to_string()),
                component: None,
                handlers: Vec::new(),
                reads: Vec::new(),
            },
            GraphNode {
                id: "plain-btn".to_string(),
                owner: None,
                component: None,
                handlers: Vec::new(),
                reads: Vec::new(),
            },
        ];

        let mut items = vec![item(
            CausedKind::Log,
            CausedLevel::Warn,
            Text::cut("notice".to_string()),
        )];

        attach_first_handler_with_nodes(
            &nodes,
            vec![ReachedHandler {
                id: "opt-a".to_string(),
                event: "change".to_string(),
            }],
            &mut items,
        );
        assert_eq!(items[0].id.as_deref(), Some("opt-a"));
        assert_eq!(items[0].owner.as_deref(), Some("sel-a"));
        assert_eq!(items[0].event.as_deref(), Some("change"));

        attach_first_handler_with_nodes(
            &nodes,
            vec![ReachedHandler {
                id: "opt-b".to_string(),
                event: "click".to_string(),
            }],
            &mut items,
        );
        assert_eq!(items[0].id.as_deref(), Some("opt-b"));
        assert_eq!(items[0].owner.as_deref(), Some("sel-b"));
        assert_eq!(items[0].event.as_deref(), Some("click"));

        attach_first_handler_with_nodes(
            &nodes,
            vec![ReachedHandler {
                id: "plain-btn".to_string(),
                event: "click".to_string(),
            }],
            &mut items,
        );
        assert_eq!(items[0].id.as_deref(), Some("plain-btn"));
        assert_eq!(items[0].owner, None);
        assert_eq!(items[0].event.as_deref(), Some("click"));

        attach_first_handler_with_nodes(
            &nodes,
            vec![ReachedHandler {
                id: "unknown-id".to_string(),
                event: "focus".to_string(),
            }],
            &mut items,
        );
        assert_eq!(items[0].id.as_deref(), Some("unknown-id"));
        assert_eq!(items[0].owner, None);
        assert_eq!(items[0].event.as_deref(), Some("focus"));
    }
}
