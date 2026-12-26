# Contributing to Escher

Thanks for your interest in contributing to Escher. Escher is an additive fork of [DioxusLabs/blitz](https://github.com/DioxusLabs/blitz); changes to shared rendering/layout engine crates (`blitz-dom`, `blitz-paint`, `blitz-html`, `blitz-shell`, `stylo_taffy`) should stay clean and upstream-friendly whenever possible.

## Prerequisites

All platforms require Rust `1.96.0` or newer (Edition 2024), Python 3, and a C toolchain.

### Linux (Ubuntu / Debian)

```sh
sudo apt-get update
sudo apt-get install build-essential pkg-config python3 libssl-dev libfontconfig1-dev libvulkan1 mesa-vulkan-drivers
```

For windowed desktop builds, also install X11 / Wayland development libraries (`libx11-dev libxcb1-dev libwayland-dev`).

### Linux (Arch)

```sh
sudo pacman -S base-devel pkgconf python openssl fontconfig vulkan-icd-loader vulkan-swrast
```

### macOS

Install Rust via [rustup.rs](https://rustup.rs) and Xcode Command Line Tools (`xcode-select --install`).

### Windows

Install Rust via [rustup.rs](https://rustup.rs), Visual Studio Build Tools (C++ workload), and Python 3.

## Running Local Checks

Every Linux CI leg is defined in `.github/scripts/ci-leg.sh`:

```sh
# Fast pre-push gate (fmt, clippy, workspace tests, CI script checks, embolden check)
bash .github/scripts/ci-leg.sh fast

# Individual legs
bash .github/scripts/ci-leg.sh fmt
bash .github/scripts/ci-leg.sh clippy
bash .github/scripts/ci-leg.sh test
bash .github/scripts/ci-leg.sh a11y
bash .github/scripts/ci-leg.sh wgpu-ci
bash .github/scripts/ci-leg.sh audit
```

To run the headless 7GUIs stand checks via the test contract:

```sh
bash scripts/agent-run.sh boot
bash scripts/agent-run.sh run stand
```

## Updating Capabilities and Schemas

If you change driver verbs, refusal causes, session errors, or CLI/MCP schemas in `packages/escher-driver/`, update `docs/capabilities.md` to match. `.github/scripts/test_capability_statement.py` verifies that the documentation stays synchronized with the schema tables.

## Dependency Licenses

CI enforces dependency licensing via `cargo deny --locked --workspace --all-features check advisories licenses`. See [`docs/licensing.md`](docs/licensing.md) for the allowlist policy, including MPL-2.0 obligations.

## Licensing of Contributions

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in Escher is dual-licensed under `MIT OR Apache-2.0` (and `MPL-2.0` in `packages/stylo_taffy`), without any additional terms or conditions.
