---
paths:
  - "tests/**"
  - "**/tests/**"
  - "wpt/runner/src/test_runners/**"
  - ".github/scripts/test_*.py"
---
# Testing Rules

> Full migrated v3 rule archived in `.andromeda/harness/docs/rule-archive-testing.md`.

Path-scoped rules for test files. Source: `.andromeda/test-plan.md` §2 §4 §5 §7 §8 and arch §Conventions.

## Framework & Conventions
- **Unit & Integration:** Rust built-in harness (`#[cfg(test)] mod tests` or sibling `*_tests.rs` via `#[path]`); integration files in `tests/blitz-tests/tests/*.rs` share helpers from `tests/common/mod.rs` and open with a `//!` doc citing behaviour/upstream URLs.
- **Headless E2E & CI scripts:** `blitz_test_harness::Harness` over `HtmlDocument`/`DioxusDocument` (never self-wake a waiting render task); CI scripts via `python3 -m unittest discover -s .github/scripts` (one `TestCase` per function).
- **Assertions:** No mocking, property-test, or snapshot crates (`blitz-tests` uses `test-that` only). Use snake_case names, `#[track_caller]` on helpers, assert fixture precondition before behaviour, and pin focus target explicitly.
- **Refactors:** Renaming a test sweeps all string-literal references (including requirement witnesses), and verb-count or CI-leg changes update every matching witness.

## Determinism & Fixtures
- Build documents with `HtmlDocument::from_html` + fixed `DocumentConfig` viewport (`800×600` or `400×300`, scale `1.0`, `ColorScheme::Light`) and `HtmlProvider`, then `resolve(0.0)`.
- Run pipeline scenarios in both layout modes (`for incremental in [false, true]`); drive pure-restyle paths through `:hover` rather than attribute mutation (which masks under-damaging bugs).
- Randomized stress uses a seeded LCG, never an unseeded RNG; harness-built documents advance time strictly through `VirtualClock` (`tick`/`advance_time`) and set `HarnessOptions.font_ctx`/`.incremental` explicitly.
- Pre-existing font-dependent `eprintln!` skips are a known gap, not a pattern to copy; stand checks boot through `seven_guis::stand::boot`.
- Inline HTML constants or shared `rsx!` fixtures in `tests/fixtures/mod.rs` (controlled `<select>` when moving choice); `blitz-dom` unit tests build DOM via `DocumentMutator` (never `blitz-html`).
- Committed Counter recordings under `tests/blitz-tests/checks/` (`counter-cli.json`, `counter-mcp.json`) are replayed via `stand_replay` (`Check::replay`) and verified in `seven_guis` `recording`.

## Running Tests & Coverage
- **Targeted / Workspace:** `cargo test -p blitz-tests --test {name}`, `cargo test -p {crate}`, or `cargo test --workspace --locked` (`bash .github/scripts/ci-leg.sh test`); full command index in `.andromeda/harness/docs/commands.md`.
- **Agent-driven & Pre-push:** `bash scripts/agent-run.sh boot` (`run stand|all|session|{name}`); pre-push fast leg via `bash .github/scripts/ci-leg.sh fast` (fmt -> clippy -> test -> ci-scripts -> embolden).
- **Cold-agent pipe (operator host only, never CI):** `bash scripts/cold-agent.sh run stand` after `cargo build --locked -p seven_guis --bin escher-session`; ignored benchmarks via `--release -- --ignored --nocapture`.
- **Coverage floors:** `bash .github/scripts/ci-leg.sh coverage` (`cargo-llvm-cov`) enforces per-crate line floors (`escher-driver` 97%, `dioxus-native-dom` 83%, `blitz-test-harness`, etc.; perf budget §10 unset; hosts assert exit 0 after stop & <=5s daemon .profraw flush).

## Session Additions
- Stand integration files named stand_*.rs are auto-discovered by test, stand-repeat, and agent-run.sh run stand; keep new stand tests out of ci-leg.sh's a11y leg unless testing WCAG/ARIA contracts (which requires lockstep STAND_REPEAT_NAMED and a11y count updates).
- Keep SOCKET_DIR short (<= 8 bytes, e.g. "st-drag", "st-pz") in stand integration tests that open Unix sockets under std::env::temp_dir() so macOS runners stay within the 104-byte Unix sun_path limit.
- Bare BaseDocument::new unit tests in blitz-dom load no UA stylesheet, so elements under CSS transforms or overflow must declare explicit display: block; or transforms will not apply to non-atomic inline boxes.
