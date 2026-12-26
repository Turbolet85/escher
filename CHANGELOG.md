# Changelog

All notable changes to Escher are documented in this file.

## [0.5.2] - 2026-12-26

First public open-source release of Escher, synced cleanly through upstream [DioxusLabs/blitz](https://github.com/DioxusLabs/blitz) commit `5a130bcb4`.

### Highlights (0.5.1 - 0.5.2)
- **Upstream Blitz sync (`5a130bcb4`):** lockstep `0.3.0-beta.8` workspace crates, `parley_web 0.2.0`, `taffy 0.17.0` (`grid_lanes`), crates.io `accesskit_xplat 0.2.2`, optional `winit` feature in `dioxus-native`, `BlitzWindowResizeEvent` / `DomEventData::WindowResize`, `NativeSelectionData::selection()`, viewport-coordinate hit/hover/select-list APIs, `document_may_load` iframe `file:` navigation guards across all targets, `<input type="image">` mapped to `Role::Button`, and ordered password paste events.
- **Dioxus `<div id="main">` mount root (`0.5.1`):** switched synthetic mount root to `<div id="main">` so top-level `<header>` and `<footer>` elements promote to HTML-AAM `Banner` and `ContentInfo` landmarks while preserving unfocused keyboard routing.
- **Automatic interactive custom-widget redraws:** forwarding mapped interactive `UiEvent`s to `Widget::handle_event` now automatically schedules `shell_provider.request_redraw()` without forcing Dioxus VDOM re-renders or emitting idle redraws.
- **HTML table bounds & visual lint accuracy:** propagated finite table section and row bounds from Taffy `DetailedGridInfo`, added in-flow `rowspan > 1` `Session::lint()` overlap exemption (`BaseDocument::table_cell_spans_row_or_section`), and added active modal overlay `Defect::Overlap` exemption (`dioxus_native_dom::is_dialog_role` + strict `aria-modal="true"`).
- **Adapter-intersected 4K-capped headless WGPU limits:** upgraded `HeadlessWgpuContext::select` (`required_limits: None`) from `downlevel_defaults` to adapter-intersected limits capped at `4096` (`MAX_HEADLESS_TEXTURE_DIMENSION`), adding `LimitNegotiation` and `HeadlessWgpuContext::select_with_limits()` while keeping `HeadlessWgpuError` closed at 5 variants.
- **Manifest & compiler hygiene:** `[workspace.lints]` inherited across all workspace crates, `wasm32`-gated `wasm_hello` dependencies, zero warnings across stable, `wasm32`, and MSRV `1.96.0`.
- **Consumer migration guide:** added [`docs/migration-0.5.md`](docs/migration-0.5.md) covering `0.5.0` through `0.5.2`.

### Earlier Milestones Included in v0.5.2

#### 0.5.0 — Security, Accessibility, Extended Interaction & Cross-Adapter Replay
- Local Unix socket wire `v4`: zero-PID handshakes, explicit `v3` refusal, stop-stream EOF sync, staged `0700`/`0600` creation without `umask(2)`, and kernel peer-UID authentication (`SO_PEERCRED` / `getpeereid`).
- Zero-environment-variable default library builds for `escher-telemetry` and `escher-driver` (`RUST_LOG` strictly opt-in via `escher-telemetry/env-filter`).
- Automatic Unix `accesskit_unix` adapter forwarding on windowed `blitz-shell`/`dioxus-native` builds with strict headless crate isolation, `prefers-reduced-motion`, finite AccessKit bounds, single-path virtual-node merging, ARIA live/range/landmark mappings, deferred programmatic DOM focus/blur events, and [`docs/linux-atspi2-harness.md`](docs/linux-atspi2-harness.md).
- Eighteenth driver verb `wheel`, extended single-character `press` with `--alt` and masked-control recording (`*`), owner-scoped `<object onclick>` canvas coverage attribution, public recording caps (`MAX_CHECK_BYTES`, `MAX_CHECK_STEPS`) with sticky `RecordingStop`, opt-in non-digest `StepTimings`, inline bounded scrubbed WGPU diagnostics on `Cause::RenderFailed`, and opt-in `Check::replay_cross_adapter`.

#### 0.4.5 — Display-Free Headless WGPU Viewports
- Display-free `HeadlessWgpuContext` adapter selection with bounded waits and bounded offscreen RGBA8 readback.
- CSS-stacking WGPU viewport composition under DPR, clipping, transforms, and password masking.
- Zero-dependency `escher-wgpu-scrub` host-sterile diagnostic scrubbing, read-only `canvas --id` `wgpu` metadata, WGPU virtual nodes, pixel-free recording/replay, `wgpu-scene` stand app, and cross-OS WGPU CI (Linux Lavapipe, macOS Metal, Windows DX12 WARP).

#### 0.4.0 — Headless 2D Canvas, Virtual Nodes & Pan/Zoom
- Rust custom-widget headless painting with bundled fonts and cross-OS canvas raster parity.
- Canvas draw-command inspection (`canvas --id`, `--full`, `--part`), canvas label truncation linting, declared virtual nodes (`{owner}///{key}`) in snapshot/AccessKit/actions/graph/layout/lint.
- Pointer `drag`, select-list scroll-thumb drag, transform-aware pan/zoom, `circle-drawer` canvas migration, and `node-graph` stand app.

#### 0.3.0 — UI Graph, Actionability, Layout Explanation & Exploration
- `graph` (components, handlers, registered state writes/reads, paged `--part`), `actions` (pre-flight actionability discovery), `layout` (CSS placement and sizing explanation), and `escher-session coverage`.
- Seeded randomness, bundled DejaVu Sans fonts for cross-OS reading parity, fixture states (`Session::reach`), breadth-first `explore`, `Harness::from_component_alone`, and structured action error/panic/log reporting (`caused`).

#### 0.2.0 — Determinism, Replay & Visual Lint
- Unified `VirtualClock` (`advance --ms`), owner-only session recording and strict replay (`Check::replay`).
- Visual defect linting (`lint`: overlap, clipped, truncated, off-screen, zero-size, contrast), `snapshot --part` pagination, `<select>` driving by id, and bounded `LOAD_WAIT` (5 s).

#### 0.1.0 — Core Agent-First Harness on Blitz
- Four-tier stable element identities carried into AccessKit `author_id`, semantic screen snapshots and exact action diffs, settled acting verbs with structured refusals, `escher-session` CLI + stdio MCP server + self-describing `help` JSON, and display-free headless screenshots on the 7GUIs demo stand.
