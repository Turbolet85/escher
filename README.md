# Escher

**Pure-Rust HTML + CSS + WGPU desktop UI framework built on [Blitz](https://github.com/DioxusLabs/blitz): zero TypeScript or WebView split, one unified code graph across core and UI, and headless CLI/MCP verification built in.**

[![CI](https://github.com/Turbolet85/escher/actions/workflows/ci.yml/badge.svg)](https://github.com/Turbolet85/escher/actions/workflows/ci.yml)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](LICENSE-MIT)
[![Rust 1.96+](https://img.shields.io/badge/rust-1.96%2B-black.svg)](Cargo.toml)

Escher is an additive fork of Blitz for building native Rust desktop and 2D/WGPU canvas applications without a JavaScript runtime, IPC bridge, or external WebDriver. Core logic and UI stay in one Rust workspace, and both humans and AI agents can inspect, drive, lint, record, and replay screens headlessly over CLI or stdio MCP with zero display server.

<p align="center">
  <img src="assets/viola-showcase.png" alt="Viola Studio — a native Rust and WGPU node-graph desktop application built on Escher" width="100%">
  <br>
  <em>Viola Studio: a native Rust + WGPU node-graph desktop studio built on Escher.</em>
</p>

---

## Why Escher

Escher exists for three concrete engineering reasons:

1. **Real HTML + CSS desktop UI in pure Rust (zero TypeScript, zero JS runtime, zero WebView split).**
   Desktop frameworks usually force either custom immediate-mode widgets or a split Rust-core plus TypeScript/Electron/WebView stack. Built on Blitz (Stylo CSS, Taffy 0.17 layout, Parley text shaping, Vello/AnyRender painting), Escher renders real HTML/CSS and native WGPU viewports strictly in Rust.
2. **One unified code graph across core and UI.**
   When the UI lives in TypeScript behind an IPC bridge, static analysis, refactoring, and AI agents hit a blind wall between core logic and UI handlers. Keeping core and UI in one Rust workspace, and exposing live component, handler, and state edges through `escher-session graph` and `actions`, lets developers and agents trace real edges end-to-end.
3. **Real headless verification out of the box.**
   Display-free UI testing is hard to bolt on after the fact. Escher builds deterministic verification directly into the runtime:
   - **Stable element identity:** Four-tier deterministic IDs (HTML `id`, keyed component path, component path, document path) persisted across re-renders, remounts, and restarts, carried into AccessKit `author_id` / AT-SPI2 trees.
   - **18-tool driver over CLI & MCP:** One-shot JSON commands via `escher-session` (exit codes `0/1/2/3`, peer-UID-authenticated Unix socket wire `v4`) or persistent stdio MCP via `escher-session mcp`, self-described by `help`.
   - **Semantic snapshots, diffs, UI graph & layout explanations:** Paged semantic trees (`snapshot --part`), exact action diffs, component/handler/state graphs (`graph`), pre-flight actionability (`actions`), and CSS placement/sizing reasons (`layout`).
   - **Visual & layout defect linting:** `lint` detects `overlap`, `clipped`, `truncated`, `off-screen`, `zero-size`, and WCAG `contrast` defects without mutating state, including HTML `<table>` `rowspan` bounds and active `aria-modal="true"` modal overlays.
   - **Headless 2D canvas & 4K WGPU viewports:** Canvas draw-command inspection (`canvas --full`), interactive virtual nodes (`{owner}///{key}`), `drag` / `wheel` pan & zoom, adapter-intersected 4K (`4096`) offscreen RGBA8 readback, and host-sterile error scrubbing (`escher-wgpu-scrub`).
   - **Deterministic replay:** One virtual clock (`advance --ms`), seeded randomness, bundled DejaVu Sans fonts, and owner-only checks (`Check::replay`, `Check::replay_cross_adapter`).

---

## 30-Second Quickstart (CLI & MCP)

### Prerequisites
- Rust `1.96.0` or newer (Edition 2024)
- Linux: `libfontconfig1-dev` (Debian/Ubuntu) or `fontconfig` (Arch), plus `libvulkan1 mesa-vulkan-drivers` for software Lavapipe WGPU tests

### Use Escher in Your Rust Project (`Cargo.toml`)

Escher installs via pinned Git tags so its additive fork crates never shadow upstream `DioxusLabs/blitz` crate names on crates.io:

```toml
[dependencies]
dioxus-native = { git = "https://github.com/Turbolet85/escher", tag = "v0.5.2" }
escher-driver = { git = "https://github.com/Turbolet85/escher", tag = "v0.5.2" }

[dev-dependencies]
blitz-test-harness = { git = "https://github.com/Turbolet85/escher", tag = "v0.5.2" }
```

### Drive an app headlessly from the CLI (zero display)

```sh
git clone https://github.com/Turbolet85/escher.git && cd escher
cargo build --release --locked -p seven_guis --bin escher-session

target/release/escher-session start counter --session demo
target/release/escher-session snapshot --session demo
target/release/escher-session click --id counter-increment --session demo
target/release/escher-session lint --session demo
target/release/escher-session stop --session demo
```

Each call prints one line of JSON to stdout and returns a deterministic exit status (`0` accepted, `1` refused with cause + remedy, `2` usage error, `3` session error).

### Connect any MCP client

Configure your MCP client to spawn `escher-session mcp` over stdio — it exposes the eighteen driver commands as tools, returning screenshots as native MCP `image` blocks:

```json
{
  "mcpServers": {
    "escher": {
      "command": "target/release/escher-session",
      "args": ["mcp"]
    }
  }
}
```

### Run the windowed 7GUIs demo stand

```sh
cargo run --release --locked -p seven_guis --bin seven_guis_native
```

Built-in stand apps served by `escher-session`: `counter`, `flight-booker`, `timer`, `crud`, `cells`, `load`, `order`, `circle-drawer`, `node-graph`, and `wgpu-scene`.

---

## Architecture

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/architecture-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="assets/architecture-light.svg">
  <img alt="Escher layered architecture built on Blitz, Stylo, Taffy, Parley, Vello, WGPU, and AccessKit" src="assets/architecture-dark.svg" width="100%">
</picture>

| Layer | Crates | Responsibility |
|---|---|---|
| **Agent Driver & Carriers** | `escher-driver`, `escher-telemetry`, `escher-wgpu-scrub` | 18-verb state machine, CLI / Unix socket wire `v4` / MCP stdio, visual lint, recording/replay, host-sterile scrubbing |
| **Headless Harness** | `blitz-test-harness` | Unified `VirtualClock`, bundled fonts, offscreen CPU + WGPU RGBA8 readback, 4K adapter-intersected limits, cross-adapter pixel verification |
| **Reactive DOM & Identity** | `dioxus-native`, `dioxus-native-dom` | Dioxus VDOM bridge, 4-tier stable IDs, UI graph & handler coverage, AccessKit tree + single-path virtual-node merge |
| **Engine Core (Blitz)** | `blitz-dom`, `blitz-paint`, `blitz-html`, `blitz-shell`, `stylo_taffy`, `parley_web` | Stylo CSS cascade, Taffy layout (`0.17`), Parley text shaping, Vello/AnyRender painting, Winit/AccessKit platform shell |

---

## Driver Verbs (18 Tools)

| Category | Verbs |
|---|---|
| **Observe & Inspect** | `snapshot`, `screenshot`, `lint`, `graph`, `actions`, `layout`, `canvas` |
| **Act & Advance** | `click`, `type`, `press`, `drag`, `wheel`, `scroll`, `advance` |
| **Session & Schema** | `start`, `status`, `stop`, `help` |

Run `escher-session help` (or call the MCP `help` tool) for the authoritative JSON specification of every verb, argument bound, refusal cause (`unknown-verb`, `malformed`, `not-found`, `stale`, `disabled`, `covered`, `off-screen`, `fonts-unavailable`, `render-failed`), and session error.

---

## Verification & Capabilities Summary

| Capability | What Escher Proves | Witness |
|---|---|---|
| **Unified UI graph & actionability** | Live component/handler/state write & read graph (`graph`), pre-flight actionability (`actions`), and CSS layout explanation (`layout`) | `stand_graph`, `stand_actions`, `stand_layout` |
| **2D canvas inspection & virtual nodes** | Draw-command dumps (`canvas --full`), declared virtual nodes (`{owner}///{key}`) in AccessKit/snapshot/lint, `drag` & `wheel` pan/zoom | `stand_canvas_commands`, `stand_node_graph`, `stand_pan_zoom` |
| **Display-free 4K WGPU viewports** | Adapter-intersected `4096` device limits, CSS-stacking RGBA8 readback, Lavapipe / Metal / DX12 WARP parity, host-sterile `escher-wgpu-scrub` | `harness_wgpu_limits`, `harness_wgpu_cross_os`, `stand_wgpu_scene` |
| **6-defect visual & layout lint** | Detects `overlap`, `clipped`, `truncated`, `off-screen`, `zero-size`, and WCAG `contrast`, including HTML `<table>` `rowspan` & `aria-modal="true"` | `stand_lint`, `table_section_bounds_and_lint`, `stand_act_popup` |
| **Determinism & replay** | One `VirtualClock`, seeded randomness, bundled DejaVu Sans fonts, strict `Check::replay` and opt-in `Check::replay_cross_adapter` | `stand_screenshot_repeat`, `stand_cross_os_readings`, `stand_replay` |
| **Accessibility tier-0 checks** | 31 test suites covering WCAG SC 2.1.1 (keyboard), SC 1.4.3 (contrast), SC 2.4.3 (focus order), and Unix `accesskit_unix` forwarding | `.github/scripts/ci-leg.sh a11y` |
| **Cold-agent MCP evaluation** | Fresh agent given only the 18 MCP tools solved all 10 stand apps cleanly against a `<= 5%` wrong-call bar | [`docs/capabilities.md`](docs/capabilities.md) |

---

## Built on Blitz — Upstream Attribution

Escher is an additive fork of [**Blitz**](https://github.com/DioxusLabs/blitz), the modular native HTML/CSS engine by **DioxusLabs** and its contributors. Escher tracks upstream continuously (synced cleanly through upstream commit `5a130bcb4`, with upstream PR `#2018` submitted).

Full credit for the core rendering, styling, layout, text, and accessibility stack goes to the upstream authors and communities behind:
- **[DioxusLabs / Blitz](https://github.com/DioxusLabs/blitz)** & **[Dioxus](https://github.com/DioxusLabs/dioxus)**
- **[Servo / Stylo](https://github.com/servo/stylo)** & **[html5ever](https://github.com/servo/html5ever)**
- **[Taffy](https://github.com/DioxusLabs/taffy)**
- **[Linebender / Parley, Vello, AnyRender](https://github.com/linebender)**
- **[wgpu](https://github.com/gfx-rs/wgpu)** & **[AccessKit](https://github.com/AccessKit/accesskit)**

---

## Documentation & Honest Limits

- [**Capabilities & Stated Limits (`docs/capabilities.md`)**](docs/capabilities.md) — Complete, test-verified matrix of what Escher proves, what is pinned as a limit, and what is unmeasured (e.g., Unix-only socket/recording carrier, `:focus-visible` always false, RGBA8 offscreen WGPU scope, live screen-reader runs unmeasured in CI).
- [**Migration Guide (`docs/migration-0.5.md`)**](docs/migration-0.5.md) — Downstream upgrade notes across `0.5.0`, `0.5.1`, and `0.5.2`.
- [**Isolated Linux AT-SPI2 Harness (`docs/linux-atspi2-harness.md`)**](docs/linux-atspi2-harness.md) — Reproducible D-Bus / Xvfb / AT-SPI2 verification recipe.
- [**Changelog (`CHANGELOG.md`)**](CHANGELOG.md) · [**Contributing (`CONTRIBUTING.md`)**](CONTRIBUTING.md) · [**Security (`SECURITY.md`)**](SECURITY.md)

---

## License

Escher is dual-licensed under `MIT OR Apache-2.0` (see [`LICENSE-MIT`](LICENSE-MIT) and [`LICENSE-APACHE`](LICENSE-APACHE)). `packages/stylo_taffy` is additionally licensed under `MPL-2.0`.
