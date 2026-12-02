---
paths:
  - "packages/debug_timer/**"
  - "**/telemetry/**"
  - "**/tracing/**"
  - "**/logging/**"
  - "**/*telemetry*.rs"
  - "**/*tracing*.rs"
  - "**/*logging*.rs"
  - "**/panic*.rs"
---
# Observability Rules

> Full migrated v3 rule archived in `.andromeda/harness/docs/rule-archive-observability.md`.



Path-scoped rules for telemetry, logging and timing code. Source: `.andromeda/obs-plan.md` (obs tier 0).

## Logging (as built)
- **escher binaries:** install `escher_telemetry::init(escher_telemetry::service_identity!())` at start (today the two binaries of seven_guis — `seven_guis_native`, before `launch`, and the session host `escher-session` (its command line...
- **Engine and upstream crates:** `tracing` 0.1 events compiled only with each crate's `tracing` cargo feature; every call site is `#[cfg(feature = "tracing")]` with a `#[cfg(not(feature = "tracing"))] let _ = …;` fallback — keep the gat...
- The `tracing` feature forwards down the crate chain (dioxus-native → dioxus-native-dom, blitz-shell, blitz-dom, blitz-html, blitz-net); `blitz` turns it on by default, `blitz-vibey-script` does not.
- Upstream subscribers: `tracing_subscriber::fmt::init()` (stdout) in the apps under `tracing`; `tracing_wasm` on wasm; the WPT runner uses the `log` facade with `env_logger`.
- JS console output goes to the `log` crate at debug level, target `js_console`, keeping stdout/stderr clean; embedders drain JS errors with `take_js_errors` (≤256 retained between drains) and JS messages with `take_messages`.
- Panics: escher-telemetry's hook logs one ERROR at target `escher_telemetry::panic` (`panic.payload` redacted) and chains the previous hook; WASM builds install `console_error_panic_hook` (a workspace dependency) as their panic hook. A...
- Two spans exist, both escher-driver's, built by hand with `tracing::info_span!` at INFO under the target `escher_driver`: the command span — every call handed to `escher_driver::Session::run` leaves one, name `command`, its eight field...
- The agent-run test contract (`scripts/agent-run.sh`) writes JSON-line harness events to stdout and `target/agent-run/events.jsonl` — harness metadata, not a telemetry sink and not escher's line format; its rules live in `.andromeda/har...
- The cold-agent pipe (`scripts/cold-agent.sh`) writes JSON-line run events (`run.start`, `run.end`, `status`, `cleanup`) to stdout, `run.start` and `run.end` also appended to `target/cold-agent/events.jsonl` — counts, booleans, closed w...

## Timing
- Phase timing is opt-in: `log-phase-times` (→ `debug_timer/enable`) and `log-frame-times`; `debug_timer` swaps in a zero-cost dummy when `enable` is off and prints to stdout when on.

## PII
- escher's sink applies an allowlist of targets in the formatter (obs-plan §8): engine targets (`blitz*`, `dioxus_native*`, `stylo_taffy`, `accesskit_xplat`, `debug_timer`, `js_console`) print only `node_id` · `status` · `waiting_nodes`...
- The upstream apps' `fmt::init()` and the WPT runner's `env_logger` still log URLs, attribute values, text-node contents and outer HTML as-is.

## Not yet measured — owned by the working route
- Nothing is left here of the windowed `seven_guis_native` — no command reaches it, and its stderr by level as a workspace-wide build makes it is measured since 2026-10-14-quality-gates, on the host's display, with 0 needles (`cargo test...
- Opt-in OTel export (`otel-sdk-install`) is out of escher 0.1.0 (the founder, 2026-10-06): add no OTel crate, egress or `OTEL_EXPORTER_OTLP_HEADERS` credential path; the transport and credential path are undecided — residual `res-fzitzz...


## Session Additions
