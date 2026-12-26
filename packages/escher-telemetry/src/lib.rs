//! Telemetry bootstrap for escher binaries.
//!
//! One call — [`init`] (or [`init_with_writer`]) — installs a process-wide [`tracing`] subscriber
//! that:
//!
//! - writes to **stderr**, never stdout (stdout belongs to the driver CLI's JSON and MCP's stdio);
//! - writes one line per printed event and one per closed span — a span writes nothing when it
//!   is created, entered or exited, and its line carries its name as `span`, its own fields and
//!   the sink's timing of it as `time.busy` and `time.idle`;
//! - stamps every line with the binary's [`ServiceIdentity`] as `service.name` / `service.version`;
//! - redacts user content through an allowlist applied in the formatter: records from engine
//!   targets ([`ENGINE_TARGET_PREFIXES`]) print only their [`SAFE_FIELDS`], and records from
//!   escher's own targets ([`ESCHER_TARGET_PREFIXES`]) print every field not named in
//!   [`CONTENT_FIELDS`] — a closed span's fields are judged as an event's are;
//! - drops every event and every span from a target outside those two sets — nothing is written
//!   for it, at any level and whatever `RUST_LOG` names: the sink prints no record it has no
//!   scrub rule for;
//! - bridges `log`-facade records into the same formatter, each judged by the target it was
//!   logged under;
//! - logs every panic as an error event, then chains the previously installed panic hook.
//!
//! By default the sink uses a programmatic `warn` level filter and reads no environment
//! variables. Enabling the opt-in `env-filter` feature reads `RUST_LOG` instead and falls back to
//! `warn` when unset or invalid. The level filter applies to the sink alone: the same subscriber
//! holds a [`CaptureLayer`], which sees every level and prints nothing, for [`capture()`]'s
//! per-step records and panics.

#![deny(missing_docs)]

pub mod capture;
mod format;
mod panic;
mod wgpu_scrub;

use std::fmt;
use std::io;
use std::sync::{Mutex, OnceLock};

use tracing_log::AsLog;
#[cfg(feature = "env-filter")]
use tracing_subscriber::EnvFilter;
use tracing_subscriber::Layer;
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::fmt::format::FmtSpan;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::registry::LookupSpan;

pub use capture::{
    CAPTURED_LEVELS, CaptureLayer, Captured, FIELDS_KEPT, FRAMEWORK_TARGET_PREFIXES, KeptField,
    Panic, RECORDS_KEPT, Record, Source, TEXT_CUT, Text, capture,
};
pub use format::{
    CONTENT_FIELDS, ENGINE_TARGET_PREFIXES, ESCHER_TARGET_PREFIXES, REDACTED, SAFE_FIELDS,
};
pub use wgpu_scrub::WGPU_TARGET_PREFIXES;

/// The identity of the binary that installs the subscriber, printed on every line.
///
/// The keys are the OpenTelemetry resource keys `service.name` and `service.version`. Build it
/// with [`service_identity!`] so the values come from the binary's own manifest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ServiceIdentity {
    /// The service name — the binary's package name.
    pub name: &'static str,
    /// The service version — the binary's package version.
    pub version: &'static str,
}

/// Expands to the [`ServiceIdentity`] of the crate it is invoked in, read from its
/// `CARGO_PKG_NAME` and `CARGO_PKG_VERSION`.
#[macro_export]
macro_rules! service_identity {
    () => {
        $crate::ServiceIdentity {
            name: env!("CARGO_PKG_NAME"),
            version: env!("CARGO_PKG_VERSION"),
        }
    };
}

/// What a successful init call did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InitOutcome {
    /// This call installed the subscriber, the `log` bridge and the panic hook.
    Installed,
    /// An earlier call already installed them; nothing was changed.
    AlreadyInstalled,
}

/// Why an init call installed nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InitError {
    /// A global `tracing` subscriber or a `log` logger was already installed by someone else.
    ForeignSubscriber,
}

impl fmt::Display for InitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            InitError::ForeignSubscriber => {
                f.write_str("a global tracing subscriber or log logger is already installed")
            }
        }
    }
}

impl std::error::Error for InitError {}

static INSTALLED: OnceLock<ServiceIdentity> = OnceLock::new();
static INIT_LOCK: Mutex<()> = Mutex::new(());

/// The sink's one layer: [`format::EscherFormat`] prints each event and each closed span — the
/// layer reports a span's close and nothing earlier of it — and [`format::SpanFields`] stores a
/// span's fields until then.
fn sink_layer<S, W>(
    identity: ServiceIdentity,
    writer: W,
) -> tracing_subscriber::fmt::Layer<S, format::SpanFields, format::EscherFormat, W>
where
    S: tracing::Subscriber + for<'a> LookupSpan<'a>,
    W: for<'w> MakeWriter<'w> + 'static,
{
    tracing_subscriber::fmt::layer()
        .with_span_events(FmtSpan::CLOSE)
        .fmt_fields(format::SpanFields)
        .event_format(format::EscherFormat::new(identity))
        .with_ansi(false)
        .with_writer(writer)
}

/// The sink's one subscriber over `writer`, printing from `level` up, and the [`CaptureLayer`]
/// beside it — what [`init_with_writer`] installs, built without installing it, for a caller
/// that sets it as a scoped default (`tracing::dispatcher::with_default`).
pub fn subscriber<W>(
    identity: ServiceIdentity,
    writer: W,
    level: tracing::level_filters::LevelFilter,
) -> impl tracing::Subscriber + Send + Sync + 'static
where
    W: for<'w> MakeWriter<'w> + Send + Sync + 'static,
{
    filtered_subscriber(identity, writer, level)
}

/// The one subscriber: the sink's layer under `filter`, and the [`CaptureLayer`] unfiltered.
fn filtered_subscriber<W, F>(
    identity: ServiceIdentity,
    writer: W,
    filter: F,
) -> impl tracing::Subscriber + Send + Sync + 'static
where
    W: for<'w> MakeWriter<'w> + Send + Sync + 'static,
    F: tracing_subscriber::layer::Filter<tracing_subscriber::Registry> + Send + Sync + 'static,
{
    tracing_subscriber::registry()
        .with(sink_layer(identity, writer).with_filter(filter))
        .with(CaptureLayer)
}

/// Installs the telemetry bootstrap with stderr as its sink.
///
/// Uses a programmatic `warn` level filter by default without reading environment variables; with
/// the `env-filter` feature enabled, parses `RUST_LOG` and falls back to `warn` when unset or
/// invalid.
///
/// Idempotent: a second call returns [`InitOutcome::AlreadyInstalled`] and changes nothing.
pub fn init(identity: ServiceIdentity) -> Result<InitOutcome, InitError> {
    init_with_writer(identity, io::stderr)
}

/// Installs the telemetry bootstrap with `writer` as its sink — for tests, or a caller that
/// names a file it opened.
///
/// Uses a programmatic `warn` level filter by default without reading environment variables; with
/// the `env-filter` feature enabled, parses `RUST_LOG` and falls back to `warn` when unset or
/// invalid.
///
/// Idempotent: a second call returns [`InitOutcome::AlreadyInstalled`] without touching the
/// subscriber, the sink or the panic hook.
pub fn init_with_writer<W>(identity: ServiceIdentity, writer: W) -> Result<InitOutcome, InitError>
where
    W: for<'w> MakeWriter<'w> + Send + Sync + 'static,
{
    let _guard = INIT_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if INSTALLED.get().is_some() {
        return Ok(InitOutcome::AlreadyInstalled);
    }
    if tracing::dispatcher::has_been_set() {
        return Err(InitError::ForeignSubscriber);
    }

    #[cfg(feature = "env-filter")]
    let (subscriber, max_level) = {
        let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("warn"));
        let max_level = filter
            .max_level_hint()
            .unwrap_or(tracing::level_filters::LevelFilter::TRACE);
        (filtered_subscriber(identity, writer, filter), max_level)
    };
    #[cfg(not(feature = "env-filter"))]
    let (subscriber, max_level) = {
        let filter = tracing::level_filters::LevelFilter::WARN;
        (filtered_subscriber(identity, writer, filter), filter)
    };

    tracing_log::LogTracer::builder()
        .with_max_level(max_level.as_log())
        .init()
        .map_err(|_| InitError::ForeignSubscriber)?;
    tracing::subscriber::set_global_default(subscriber)
        .map_err(|_| InitError::ForeignSubscriber)?;

    let _ = INSTALLED.set(identity);
    panic::install();
    tracing::info!(target: "escher_telemetry", "telemetry installed");
    Ok(InitOutcome::Installed)
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    const INFO_SENTINEL: &str = "ESCHER-PROBE-INFO-11a0";
    const DEBUG_SENTINEL: &str = "ESCHER-PROBE-DEBUG-22b1";
    const TRACE_SENTINEL: &str = "ESCHER-PROBE-TRACE-33c2";
    const VALUE_SENTINEL: &str = "ESCHER-PROBE-VALUE-44d3";
    const SAFE_MARKER: &str = "safe-probe-marker";
    const ENGINE_SENTINEL: &str = "ESCHER-PROBE-ENGINE-55e4";
    const APP_VALUE_SENTINEL: &str = "ESCHER-PROBE-APP-VAL-66f5";
    const APP_MSG_SENTINEL: &str = "ESCHER-PROBE-APP-MSG-7706";
    const WGPU_PATH_SENTINEL: &str = "/usr/lib/libvulkan_probe_8817.so.1";
    const WGPU_WARN_SENTINEL: &str = "ESCHER-PROBE-WGPU-WARN-9928";
    const WGPU_BRIDGED_SENTINEL: &str = "ESCHER-PROBE-WGPU-LOG-aa39";
    const NAGA_SENTINEL: &str = "ESCHER-PROBE-NAGA-bb4a";
    const THIRD_PARTY_SENTINEL: &str = "ESCHER-PROBE-THIRD-cc5b";

    const SCRUBBED_AND_DROPPED_SENTINELS: &[&str] = &[
        VALUE_SENTINEL,
        ENGINE_SENTINEL,
        APP_VALUE_SENTINEL,
        APP_MSG_SENTINEL,
        WGPU_PATH_SENTINEL,
        "libvulkan_probe_8817",
        WGPU_WARN_SENTINEL,
        WGPU_BRIDGED_SENTINEL,
        NAGA_SENTINEL,
        THIRD_PARTY_SENTINEL,
        "app_probe",
        "wgpu_core",
        "wgpu::hal",
        "naga::valid",
        "third_party::crate",
    ];

    const ALL_SENTINELS: &[&str] = &[
        INFO_SENTINEL,
        DEBUG_SENTINEL,
        TRACE_SENTINEL,
        VALUE_SENTINEL,
        SAFE_MARKER,
        ENGINE_SENTINEL,
        APP_VALUE_SENTINEL,
        APP_MSG_SENTINEL,
        WGPU_PATH_SENTINEL,
        WGPU_WARN_SENTINEL,
        WGPU_BRIDGED_SENTINEL,
        NAGA_SENTINEL,
        THIRD_PARTY_SENTINEL,
    ];

    fn run_child_probe() {
        crate::init(crate::service_identity!()).unwrap();
        let ((), captured) = crate::capture(|| {
            tracing::info!(target: "escher_telemetry_probe", "probe info {INFO_SENTINEL}");
            tracing::debug!(target: "escher_telemetry_probe", "probe debug {DEBUG_SENTINEL}");
            tracing::trace!(target: "escher_telemetry_probe", "probe trace {TRACE_SENTINEL}");
            {
                let span = tracing::info_span!(
                    target: "escher_driver",
                    "command",
                    verb = "click",
                    value = VALUE_SENTINEL,
                );
                let _entered = span.enter();
            }
            tracing::warn!(
                target: "escher_telemetry_probe",
                value = VALUE_SENTINEL,
                marker = SAFE_MARKER,
                "escher warn emitted"
            );
            tracing::warn!(
                target: "blitz_dom::mutator",
                node_id = 7u64,
                "engine warn {ENGINE_SENTINEL}"
            );
            tracing::warn!(
                target: "app_probe",
                value = APP_VALUE_SENTINEL,
                "app warn {APP_MSG_SENTINEL}"
            );
            tracing::info!(
                target: "app_probe",
                value = APP_VALUE_SENTINEL,
                "app info {APP_MSG_SENTINEL}"
            );
            tracing::debug!(
                target: "app_probe",
                value = APP_VALUE_SENTINEL,
                "app debug {APP_MSG_SENTINEL}"
            );
            tracing::trace!(
                target: "app_probe",
                value = APP_VALUE_SENTINEL,
                "app trace {APP_MSG_SENTINEL}"
            );
            tracing::error!(
                target: "wgpu_core::instance",
                "driver load failed at {WGPU_PATH_SENTINEL}"
            );
            tracing::warn!(
                target: "wgpu_core::instance",
                "wgpu warn {WGPU_WARN_SENTINEL}"
            );
            tracing::warn!(target: "naga::valid", "naga warn {NAGA_SENTINEL}");
            tracing::warn!(
                target: "third_party::crate",
                "third party warn {THIRD_PARTY_SENTINEL}"
            );
            tracing_log::log::warn!(
                target: "wgpu::hal",
                "bridged wgpu warn {WGPU_BRIDGED_SENTINEL}"
            );
        });

        let app_records: Vec<_> = captured
            .records()
            .iter()
            .filter(|record| record.target == "app_probe")
            .collect();
        let app_levels: Vec<_> = app_records.iter().map(|record| record.level).collect();
        assert_eq!(
            app_levels,
            vec![
                tracing::Level::WARN,
                tracing::Level::INFO,
                tracing::Level::DEBUG,
                tracing::Level::TRACE,
            ],
            "CaptureLayer must admit app_probe across all levels"
        );
        for record in app_records {
            assert_eq!(record.source, crate::Source::App);
            let value_field = record
                .fields
                .iter()
                .find(|field| field.name == "value")
                .expect("app_probe record must keep value field name");
            assert_eq!(value_field.value.text, crate::REDACTED);
            assert!(!value_field.value.text.contains(APP_VALUE_SENTINEL));
        }

        let engine_records: Vec<_> = captured
            .records()
            .iter()
            .filter(|record| record.target == "blitz_dom::mutator")
            .collect();
        assert_eq!(engine_records.len(), 1);
        assert_eq!(engine_records[0].source, crate::Source::Engine);
        assert_eq!(engine_records[0].level, tracing::Level::WARN);

        assert_eq!(captured.wgpu_records().len(), 1);
        let wgpu_record = &captured.wgpu_records()[0];
        assert_eq!(wgpu_record.target, "wgpu_core::instance");
        assert_eq!(wgpu_record.level, tracing::Level::ERROR);
        assert!(wgpu_record.message.text.contains("[path]"));
        assert!(!wgpu_record.message.text.contains(WGPU_PATH_SENTINEL));
        assert!(!wgpu_record.message.text.contains("libvulkan_probe_8817"));
    }

    fn assert_warn_only_output(stdout: &str, stderr: &str) {
        for sentinel in ALL_SENTINELS {
            assert!(
                !stdout.contains(sentinel),
                "stdout leaked {sentinel}:\n{stdout}"
            );
        }
        assert!(
            !stdout.contains("service.name="),
            "stdout leaked telemetry line:\n{stdout}"
        );

        let lines: Vec<&str> = stderr.lines().collect();
        assert_eq!(
            lines.len(),
            2,
            "expected exactly 2 warn lines on stderr:\n{stderr}"
        );

        for forbidden in [
            " INFO ",
            " DEBUG ",
            " TRACE ",
            "telemetry installed",
            "span=\"command\"",
        ] {
            assert!(
                !stderr.contains(forbidden),
                "stderr contained {forbidden:?}:\n{stderr}"
            );
        }
        for sentinel in [INFO_SENTINEL, DEBUG_SENTINEL, TRACE_SENTINEL] {
            assert!(
                !stderr.contains(sentinel),
                "stderr leaked {sentinel}:\n{stderr}"
            );
        }
        for forbidden in SCRUBBED_AND_DROPPED_SENTINELS {
            assert!(
                !stderr.contains(forbidden),
                "stderr leaked {forbidden:?}:\n{stderr}"
            );
        }

        assert!(
            lines[0].contains(" WARN escher_telemetry_probe "),
            "{stderr}"
        );
        assert!(lines[0].contains("value=[redacted]"), "{stderr}");
        assert!(
            lines[0].contains(&format!("marker={SAFE_MARKER:?}")),
            "{stderr}"
        );
        assert!(lines[0].contains("escher warn emitted"), "{stderr}");

        assert!(lines[1].contains(" WARN blitz_dom::mutator "), "{stderr}");
        assert!(lines[1].contains("node_id=7"), "{stderr}");
        assert!(lines[1].contains("message=[redacted]"), "{stderr}");
    }

    #[test]
    fn service_identity_reads_the_invoking_crate() {
        let identity = crate::service_identity!();
        assert_eq!(identity.name, "escher-telemetry");
        assert_eq!(identity.version, env!("CARGO_PKG_VERSION"));
    }

    #[cfg(not(feature = "env-filter"))]
    #[test]
    fn default_build_ignores_rust_log_trace_and_keeps_scrubbing_and_capture() {
        let output = Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "tests::child_default_build_init_emits",
                "--nocapture",
            ])
            .env("RUST_LOG", "trace")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.success(),
            "child failed\nstdout:\n{stdout}\nstderr:\n{stderr}"
        );
        assert_warn_only_output(&stdout, &stderr);
    }

    #[cfg(not(feature = "env-filter"))]
    #[test]
    #[ignore = "spawned as a child process by default_build_ignores_rust_log_trace_and_keeps_scrubbing_and_capture"]
    fn child_default_build_init_emits() {
        run_child_probe();
    }

    #[cfg(feature = "env-filter")]
    #[test]
    fn env_filter_build_honors_rust_log_trace_while_preserving_scrubbing() {
        let output = Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "tests::child_env_filter_init_emits",
                "--nocapture",
            ])
            .env("RUST_LOG", "trace")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.success(),
            "child failed\nstdout:\n{stdout}\nstderr:\n{stderr}"
        );

        for sentinel in ALL_SENTINELS {
            assert!(
                !stdout.contains(sentinel),
                "stdout leaked {sentinel}:\n{stdout}"
            );
        }
        assert!(
            !stdout.contains("service.name="),
            "stdout leaked telemetry line:\n{stdout}"
        );

        for forbidden in SCRUBBED_AND_DROPPED_SENTINELS {
            assert!(
                !stderr.contains(forbidden),
                "stderr leaked {forbidden:?}:\n{stderr}"
            );
        }

        let lines: Vec<&str> = stderr.lines().collect();
        assert_eq!(
            lines.len(),
            7,
            "expected 7 allowlisted lines on stderr:\n{stderr}"
        );

        assert!(lines[0].contains(" INFO escher_telemetry "), "{stderr}");
        assert!(lines[0].contains("telemetry installed"), "{stderr}");

        assert!(
            lines[1].contains(" INFO escher_telemetry_probe "),
            "{stderr}"
        );
        assert!(lines[1].contains(INFO_SENTINEL), "{stderr}");

        assert!(
            lines[2].contains(" DEBUG escher_telemetry_probe "),
            "{stderr}"
        );
        assert!(lines[2].contains(DEBUG_SENTINEL), "{stderr}");

        assert!(
            lines[3].contains(" TRACE escher_telemetry_probe "),
            "{stderr}"
        );
        assert!(lines[3].contains(TRACE_SENTINEL), "{stderr}");

        assert!(lines[4].contains(" INFO escher_driver "), "{stderr}");
        assert!(lines[4].contains("span=\"command\""), "{stderr}");
        assert!(lines[4].contains("verb=\"click\""), "{stderr}");
        assert!(lines[4].contains("value=[redacted]"), "{stderr}");
        assert!(lines[4].contains("message=\"close\""), "{stderr}");
        assert!(lines[4].contains("time.busy="), "{stderr}");
        assert!(lines[4].contains("time.idle="), "{stderr}");

        assert!(
            lines[5].contains(" WARN escher_telemetry_probe "),
            "{stderr}"
        );
        assert!(lines[5].contains("value=[redacted]"), "{stderr}");
        assert!(
            lines[5].contains(&format!("marker={SAFE_MARKER:?}")),
            "{stderr}"
        );
        assert!(lines[5].contains("escher warn emitted"), "{stderr}");

        assert!(lines[6].contains(" WARN blitz_dom::mutator "), "{stderr}");
        assert!(lines[6].contains("node_id=7"), "{stderr}");
        assert!(lines[6].contains("message=[redacted]"), "{stderr}");
    }

    #[cfg(feature = "env-filter")]
    #[test]
    fn env_filter_build_falls_back_to_warn_when_rust_log_unset_or_invalid() {
        const INVALID_DIRECTIVE: &str = "escher_telemetry[unclosed";
        assert!(
            crate::EnvFilter::try_new(INVALID_DIRECTIVE).is_err(),
            "INVALID_DIRECTIVE must fail EnvFilter parsing"
        );

        let unset = Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "tests::child_env_filter_init_emits",
                "--nocapture",
            ])
            .env_remove("RUST_LOG")
            .output()
            .unwrap();
        let unset_stdout = String::from_utf8_lossy(&unset.stdout);
        let unset_stderr = String::from_utf8_lossy(&unset.stderr);
        assert!(
            unset.status.success(),
            "unset child failed\nstdout:\n{unset_stdout}\nstderr:\n{unset_stderr}"
        );
        assert_warn_only_output(&unset_stdout, &unset_stderr);

        let invalid = Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "tests::child_env_filter_init_emits",
                "--nocapture",
            ])
            .env("RUST_LOG", INVALID_DIRECTIVE)
            .output()
            .unwrap();
        let invalid_stdout = String::from_utf8_lossy(&invalid.stdout);
        let invalid_stderr = String::from_utf8_lossy(&invalid.stderr);
        assert!(
            invalid.status.success(),
            "invalid child failed\nstdout:\n{invalid_stdout}\nstderr:\n{invalid_stderr}"
        );
        assert_warn_only_output(&invalid_stdout, &invalid_stderr);
    }

    #[cfg(feature = "env-filter")]
    #[test]
    #[ignore = "spawned as a child process by env_filter_build tests"]
    fn child_env_filter_init_emits() {
        run_child_probe();
    }
}
