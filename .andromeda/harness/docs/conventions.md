# Project Conventions

_Extracted from the architecture master `doc:architecture` (the records store) §Conventions. Detail that does not fit AGENTS.md's budget._

## File & directory naming
- Crates under `packages/`, apps under `apps/`, example crates under `examples/{name}/`, root examples as `examples/*.rs`; integration tests one file per behaviour in `tests/blitz-tests/tests/` (blitz-vibey-script keeping its own integration tests in its own `tests/` directory), each its own test target — upstream's single-binary `tests/all.rs` stays in the manifest at `test = false`, never built, pinned by `BlitzTestsTargetsTest` — with the stand checks' shared tables and helpers stated once in `tests/blitz-tests/tests/common/mod.rs`, and what the checks that hold a `Session` share in a second such module, `tests/blitz-tests/tests/session_common/mod.rs`, and the fixture boot and hold, the fixture pages more than one check reads and the held network stand-in `HeldNet` in a third, `tests/blitz-tests/tests/fixtures/mod.rs`, read by `mod fixtures;` — a page with one reader staying in its check's file (none of the three a test target); the two committed kept checks `stand_replay` replays sit in `tests/blitz-tests/checks/`.
- Modules, files and examples open with a `//!` doc, examples saying what they demonstrate, and public items carry `///` — the driver crate opens every file with `//!`, while upstream engine modules and examples largely open without it and some upstream public items carry no `///`.
- Paint rendering is split one module per concern (`blitz-paint/src/render/*`).

## Variable & identifier naming
- Standard Rust casing. No-op implementations are prefixed `Dummy` (`DummyNetProvider`, …); internal JS natives are prefixed `__blitz_`.
- Consuming builder methods named `with_*` / `without_*` (`with_virtual_time`, `without_timer_thread`), except blitz-traits' `Request` builders, named by their field: `signal` and `initiator`.
- Stylo and Parley types are aliased under `stylo` / `parley` modules.
- `#[non_exhaustive]` on extensible public structs (`NavigationOptions`, `Request`).

## Manifests
- Dependencies declared once in `[workspace.dependencies]` and consumed as `{ workspace = true }` (the WPT runner's direct `mimalloc` dependency excepted); dependency groups separated by comment headers.
- The in-repo engine crates (blitz-dom, blitz-html, blitz-net, blitz-paint, blitz-vibey-script, blitz-shell, blitz-vibey-cdp-server, blitz-traits, stylo_taffy, dioxus-native, dioxus-native-dom, accesskit_xplat) are declared with `default-features = false`, the other in-repo crates without it — except `seven_guis`, which keeps its default renderer feature (dioxus-native refuses to compile with none); package metadata inherited with `*.workspace = true`.
- App and example crates, blitz-tests, blitz-test-harness, escher-telemetry, escher-driver, blitz-vibey-script (since 2026-10-13-upstream-sync-polish-and-ship) and wpt set `publish = false`, rdme `publish = true`; docs.rs builds with all features and `doc_cfg` under `docsrs`.

## Visibility
- Crate internals are `pub(crate)` / `pub(super)`; the slotmap key is used only at the storage boundary — public APIs use `NodeId`. blitz-dom builds a network `Request` only through its one crate-private constructor, which stamps the loading document as the request's initiator (guarded by blitz-dom's clippy `disallowed-methods` rule on `Request::get`, one local expect of the lint at that constructor).

## Feature gating
- Optional capabilities are Cargo features forwarded across crates (each dioxus-native feature forwards to the same-named blitz feature; `accessibility` also to dioxus-native-dom's, which gates its own `accessibility_tree` override and its `snapshot`, `snapshot_diff`, `snapshot_text`, `actionable` and `graph` modules, its `signal_registry`, `reached`, `seed` and `boundary` modules ungated, so an app registers state whatever its features and the reached record compiles on the wasm build that leaves `accessibility` off). The workspace takes both Dioxus crates with `default-features = false`, so a feature is on only where a crate names it or depends on a crate that names it — escher-driver names dioxus-native-dom's `accessibility`, which reaches both seven_guis binaries through that edge.
- In the engine and upstream crates `tracing` is gated per call site with a `#[cfg(not(feature = "tracing"))] let _ = …;` fallback; escher-telemetry (no `[features]`) emits its startup and panic events ungated, and escher-driver takes `tracing` with no feature for its spans — the `command` span and, since 2026-10-10-mcp-surface, the `tool_call` span, the parent of `command` on an MCP tool call — built by hand with `tracing::info_span!` (no `#[instrument]`); an app crate that logs takes `tracing` itself as a workspace dependency, since dioxus-native's prelude re-exports no tracing.
- Desktop-only code gated by the repeated cfg list windows / macos / linux / dragonfly / freebsd / netbsd / openbsd.

## Error handling
- Fallible APIs return typed results (`Result<_, CssomError>`, `Result<_, ParseError>`, `Result<Resource, String>`); error types are enums with `Display` and `From` per wrapped error; a file that glob-imports the `dioxus_native` prelude spells a two-parameter result as `std::result::Result`, since on Android the glob brings manganis's one-parameter `Result` alias, a failure only the CI Android job sees.
- Mutex locks recover from poisoning with `unwrap_or_else(|err| err.into_inner())`.
- `clippy::expect_used` / `clippy::unwrap_used` allowed only locally, next to a justification. Examples may fail with `unwrap`/`expect`/`panic!`.

## Unsafe and borrowing
- `unsafe` blocks carry an `allow unsafe_code` or `// SAFETY:` comment; upstream engine code holds unannotated blocks (a node's tree pointer, stylo data, the taffy conversion, layout), and escher's own crates hold no `unsafe`.
- Borrow conflicts are worked around by taking a child list or layout out and restoring it, and, on the Dioxus bridge, by rendering the vdom into a crate-private `MutationBuffer` with the document's `RefCell` unborrowed, then borrowing the document once and replaying the buffer through one `MutationWriter`; let-chains in `if` conditions are used.

## DOM API patterns
- Mutations go through `DocumentMutator`, which flushes deferred work on `Drop`; take a Stylo snapshot before attribute mutation of in-document nodes.
- Engine and user-agent events are queued on the document and dispatched by the event driver's flush of pending events, never through a callback passed to the producer; queued events for dropped nodes are discarded.
- Repeated regexes live in `LazyLock<Regex>` or are compiled per worker.

## Known gaps and markers
- Gaps marked `TODO` / `FIXME`; ordering-sensitive blocks marked `WARNING: DO NOT REORDER`; sections delimited with `// === … ===`.
- Spec URLs are cited above or next to implementations; constants carry a rationale doc comment.

## Lints
- `cargo fmt --all --check` and `cargo clippy --workspace --locked -- -D warnings` — then, only when that line is green and since 2026-10-14-quality-gates, upstream's own blitz-dom line `cargo clippy -p blitz-dom --no-default-features --features svg,woff,accessibility,system-fonts,file-input,custom-widget --all-targets --locked -- -D warnings` — each run as its `.github/scripts/ci-leg.sh` leg; `clippy::collapsible_if` allowed crate-wide in browser, blitz-dom, blitz-html, blitz-paint, blitz-vibey-script; `clippy::module_inception` in blitz-dom's node module; other allows are local, ideally with a reason; rustdoc warnings are errors workflow-wide, over every library crate.

## Logging
See `.andromeda/harness/rules/observability.md` for enforcement; this doc carries the conventions.

## Testing
See `.andromeda/harness/rules/testing.md` (authoring) and `.andromeda/harness/rules/verification-harness.md` (the `Harness` driver).

## Apps and examples
- Binaries set `windows_subsystem = "windows"` outside tests; Android entry `#[unsafe(no_mangle)] pub fn android_main`.
- Dioxus examples: `fn main() { dioxus_native::launch(app); }`, `fn app() -> Element`, `#[component]`, state via `use_signal` / `use_store` / `use_memo` — seven_guis' tasks register each signal through `tasks::use_graph_signal(name, writers, init)` (`use_signal` left to the stand shell's `active` and `stand.rs`'s `linked`), their writers built by the `const fn` `tasks::writes(id, event)` and written `const { &[…] }` or as a `const` item, since a bare `&[writes(..)]` is not promoted to `'static` and errors `E0716`; example CSS in `const CSS: &str` raw strings.

## Cross-references
- Architecture: `doc:architecture` (the records store) · directory layout: §Infrastructure Patterns · gotchas: `.andromeda/harness/docs/gotchas.md` · per-crate notes: `.andromeda/harness/docs/services/`.
