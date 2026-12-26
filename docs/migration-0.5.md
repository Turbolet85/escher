# Migrating Downstream Applications Across Escher 0.5.0–0.5.2

This guide summarizes the consumer-facing API, build, CSS, accessibility, and driver changes
introduced across Escher `0.5.0`, `0.5.1`, and `0.5.2`. For the full capability matrix and stated
limits, see [`docs/capabilities.md`](capabilities.md); for isolated Linux AT-SPI2 verification, see
[`docs/linux-atspi2-harness.md`](linux-atspi2-harness.md).

## Upgrading to 0.5.0

### Unix `accesskit_xplat` `async-io` feature unification

On Linux and BSD Unix targets (`linux`, `dragonfly`, `freebsd`, `netbsd`, `openbsd`), enabling
`blitz-shell/accessibility` automatically activates `accesskit_xplat` with
`["accesskit_unix", "async-io"]`. Because `async-io` and `tokio` are mutually exclusive features in
`accesskit_xplat` on Unix targets, downstream applications depending on `blitz-shell` or
`dioxus-native` must not also enable `accesskit_xplat/tokio` in the same dependency graph.

Headless driver and test crates (`escher-driver`, `escher-session`, `blitz-test-harness`) and
`wasm32` builds stay strictly isolated with zero `accesskit_xplat`, `accesskit_unix`, `atspi`, or
`zbus` linkage and zero AT-SPI2 or D-Bus environment-variable reads.

### `UiEvent` struct wrapper

`blitz_traits::events::UiEvent` wraps a timestamp alongside its variant payload instead of being a
bare event enum:

```rust
UiEvent { timestamp: Timestamp, data: UiEventData }
```

Construct events with `UiEvent::new(timestamp, data)` or `UiEvent::untimed(data)`, and match on
`event.data` (`UiEventData`) in event handlers and custom widgets.

### `HarnessOptions` defaults and `prefers-reduced-motion`

Initialize `blitz_test_harness::HarnessOptions` with functional record update (`..Default::default()`)
so new fields do not break struct literals. Defaults set `width: 800`, `height: 600`, `scale: 1.0`,
`color_scheme: ColorScheme::Light`, `prefers_reduced_motion: false`, `font_ctx: None`, and
`incremental: None`. Call `Harness::set_prefers_reduced_motion(bool)` to toggle the
`prefers-reduced-motion` CSS media query dynamically without any ambient OS or environment-variable
reads.

### Verified CSS `outline-offset` support (and `:focus` vs `:focus-visible`)

Escher `0.5.0+` paints CSS `outline-offset` accurately — positive offsets, negative offsets,
clamped negative offsets, patterned styles (`solid`, `dashed`, `dotted`), and non-painted
`outline-style: auto` / `none` — across DPR `1.0` and `2.0` and both full (`incremental = false`)
and incremental (`incremental = true`) layout modes. This behavior is pinned by the three headless
CPU pixel-readback tests in `tests/blitz-tests/tests/outline_offset_painted.rs`:

- `positive_outline_offset_shifts_ring_outward_across_scales_and_layout_modes`
- `negative_and_clamped_outline_offset_stay_inside_border_box`
- `patterned_and_hidden_outline_styles_render_distinctly_across_layout_modes`

**Selector boundary:** `:focus` and `:focus-within` match focused elements and their ancestors,
while `:focus-visible` always returns `false` (`packages/blitz-dom/src/stylo/dom.rs`). Downstream
applications can safely retire `box-shadow` focus-ring workarounds by styling `:focus` with
`outline` and `outline-offset` rather than relying on `:focus-visible`.

### Opt-in `escher-telemetry/env-filter`

`escher-telemetry` sets `default = []`. Default `escher-telemetry` and `escher-driver` library
builds use programmatic `LevelFilter::WARN` and read zero environment variables (ignoring
`RUST_LOG`). Native binaries that want `RUST_LOG` filtering opt in explicitly via the
`escher-telemetry/env-filter` Cargo feature.

### Driver, wire `v4`, recording, diagnostics, and engine ergonomics

- **Eighteenth driver verb `wheel` & extended `press`:** `wheel` dispatches logical viewport
  `(x, y)` wheel deltas (`dx`, `dy` in `-10,000..=10,000`) with optional `shift`/`ctrl`/`alt`.
  `press` accepts single non-control Unicode characters (`Key::Character(char)`) and `--alt`,
  recording presses into focused masked controls as `*` (`MASKED_KEY_STAND_IN`) with
  `"masked": true`.
- **Consumer trait/DOM ergonomics:** `blitz_traits` re-exports `Code`, `Key`, `Location`,
  `Modifiers`, `NamedKey`, and `PointerId`/`BlitzPointerId`; `Node::try_final_layout` provides
  non-panicking layout reads; `ElementData::attr_str` provides zero-allocation attribute lookup.
- **Socket wire `v4`:** local Unix sockets speak wire `v4`, explicitly refusing `v3` clients,
  emitting zero host PIDs in handshakes/status, synchronizing shutdown on stop-stream EOF, staging
  `0700`/`0600` permissions without `umask(2)`, and authenticating peer UID via
  `SO_PEERCRED`/`getpeereid`.
- **Recording caps, timings, inline WGPU diagnostics, and cross-adapter replay:**
  `escher_driver::MAX_CHECK_BYTES` (`1_048_576`) and `escher_driver::MAX_CHECK_STEPS` (`400`) are
  public constants alongside sticky host-sterile `RecordingStop` / `RecordingStopReason`;
  in-process callers can enable non-digest `StepTimings` via `Session::with_step_timings`;
  `Cause::RenderFailed` refusals carry optional inline bounded scrubbed diagnostics; and
  `Check::replay_cross_adapter` provides opt-in pixel-free `BoundedTolerance` replay against
  out-of-band reference rasters or PNGs.

## Upgrading to 0.5.1

### Dioxus `<div id="main">` mount root

`DioxusDocument::new` now mounts applications inside a synthetic `<div id="main">`
(`Role::GenericContainer`) instead of `<main id="main">` (`Role::Main`):

- **HTML-AAM 1.0 contextual landmarks:** top-level `<header>` and `<footer>` elements inside a
  Dioxus application now promote to `Role::Banner` and `Role::ContentInfo`, while nested
  `<header>`/`<footer>` elements inside an app-authored `<main>`, `<article>`, `<aside>`, `<nav>`,
  or `<section>` remain `Role::Header` and `Role::Footer`. Explicit `role` attributes always take
  precedence.
- **Stylesheet migration:** downstream stylesheets that targeted the mount container using a bare
  `main` selector should switch to `#main` (or render an explicit `<main>` landmark inside the
  app).
- **Unfocused keyboard routing preserved:** unfocused `KeyDown`/`KeyUp` events continue to route to
  the active non-`inert` single non-metadata root child under `#main`, witnessed by
  `dioxus_mount_root_generic_container_promotes_landmarks_and_preserves_unfocused_keys` in
  `tests/blitz-tests/tests/accessibility_aria_live_ranges_landmarks.rs`.

## Upgrading to 0.5.2

### Upstream Blitz sync (`5a130bcb4`)

- **Lockstep crate & dependency versions:** workspace crates bump to `0.3.0-beta.8`, `parley_web`
  moves to `0.2.0`, `taffy` upgrades to `0.17.0` (`grid_lanes`), and `accesskit_xplat` switches
  from the removed vendored `packages/accesskit_xplat/` tree (and `accesskit_android 0.9.1`) to
  crates.io `accesskit_xplat 0.2.2` (pinned off `0.2.3`/`accesskit_ios 0.3.0`).
- **Optional default `winit` feature in `dioxus-native`:** `dioxus-native` makes its default
  `winit` feature optional for downstream embedders that supply their own windowing shell.
- **Event & selection API updates:** resize events rename to `BlitzWindowResizeEvent` /
  `DomEventData::WindowResize`, and `NativeSelectionData::selection()` returns
  `Option<&BlitzSelectEvent>`.
- **Viewport-coordinate DOM queries:** `BaseDocument::hit`, `hit_with_scrollbar`, `set_hover_to`,
  `select_list_hit`, and `select_list_thumb_hit` take logical viewport coordinates.
- **Iframe navigation security (`document_may_load`):** `document_may_load` gates `file:` URLs
  across all iframe navigation targets (`_self`, `_parent`, `_top`, `_blank`, named targets, and
  nested `srcdoc`), keeping `document_url` private and taking `NewTabRequests` in
  `BrowserNavProvider::for_document`.
- **Accessibility, password paste, and CSS/event additions:** `<input type="image">` maps to
  `Role::Button`; password paste emits the ordered event sequence
  `["paste", "beforeinput", "input", "selectionchange"]`; and upstream CSS/event support adds
  `clip-path: inset(... round ...)`, `font-kerning`, `@font-face unicode-range`, IME composition
  events, `selectionchange`/`selectstart`, image `load`/`error`, `WindowFocus`/`WindowBlur`, and
  device-pixel snapping.

### Rust `1.100.1` manifest and warning hygiene

- Root `Cargo.toml` defines an empty `[workspace.lints]` section inherited via
  `[lints] workspace = true` in root `blitz-examples` and all 27 workspace members, clearing
  `missing_lints_inheritance` under Rust `1.100.1` and downstream Edition 2024 path consumers while
  leaving `packages/blitz-dom/clippy.toml` unchanged.
- `anyrender_tiny_skia` moved from root `[workspace.dependencies]` into the excluded
  `wpt/runner/Cargo.toml`, and `examples/wasm_hello/Cargo.toml` dependencies are gated under
  `[target.'cfg(target_arch = "wasm32")'.dependencies]`.
- Workspace builds remain warning-free across `rustc 1.100.1`, stable, `wasm32`, and MSRV `1.96.0`
  with zero `Cargo.lock` churn.

### Automatic interactive custom-widget redraw scheduling

Forwarding any mapped interactive `UiEvent` (`PointerDown`, `PointerMove`, `PointerUp`,
`PointerCancel`, `PointerLeave`, `Wheel`, `KeyDown`, `KeyUp`, `Ime`, `AppleStandardKeybinding`,
`DragOver`, `DragLeave`, `Drop`) to `Widget::handle_event` now automatically calls
`shell_provider.request_redraw()`.

- No changes are needed to `Widget::handle_event(&mut self, &UiEvent)`, widgets do not need to
  override `Widget::requires_redraw() -> true`, and interactive redraws do not force Dioxus VDOM
  re-renders.
- Idle widgets emit zero continuous redraws, zero `VirtualClock` steps, and zero spurious
  `changed_nodes` marks.
- Open `<select>` popups, visible overlay scrollbars (`opacity > 0`), and active scrollbar or
  select-thumb drags (including `PointerLeave`) bypass widget forwarding and redraw (witness:
  `custom_widget_redraw`).

### HTML table section/row bounds propagation and `Session::lint()` `rowspan > 1` exemption

- `TableContext` tracks `TableRowGroup` slices (visual order `0..3`, including empty groups) and
  `TableCell::rowspan`, wires `layout_parent` to `TableRoot` without inserting rows or sections
  into `layout_children`, propagates finite disjoint row tracks and contiguous row-group unions
  from Taffy `DetailedGridInfo` on `RunMode::PerformLayout` (falling back to `Layout::new()` when
  empty or non-finite), rounds structural nodes in both default (`round.rs`) and writing-mode
  (`writing_mode.rs`) pipelines, resolves structural transforms (`resolve.rs`), and tightens
  `collect_table_cells` `display:none` gating to `display.is_none()` so `display:contents`
  collects child rows.
- `BaseDocument::table_cell_spans_row_or_section(a, b)` exempts only in-flow `rowspan > 1` cell
  intersections against their spanned rows and non-empty sections in `Session::lint()` overlap
  checks while keeping cell-vs-cell, shifted `rowspan=1`, row-vs-row, intra-cell, external-overlay
  `Overlap`, `ZeroSize`, and `Clipped` detection intact.
- `visibility: collapse`/`hidden`, `display: none`, and `inert` exclusions remain active;
  `display: contents`, pre-layout, and chained f64-overflowing transforms
  (`scale: 1e38; transform: scale(1e38)`) omit AccessKit bounds via `finite_accesskit_rect` (while
  single f32 `scale(1e38) translate(1e38px, 1e38px)` clamps to finite `~1e39` in Stylo).
  Witnesses: `table_section_bounds_and_lint`,
  `incremental_oracle::table_section_and_row_bounds_match_across_mutations`.

### Active modal overlay `Defect::Overlap` exemption

- `dioxus_native_dom::is_dialog_role` (re-exported under `feature = "accessibility"`) matches
  `Role::Dialog` and `Role::AlertDialog` (`role="dialog"`, `role="alertdialog"`, `<dialog open>`).
- `Session::lint()` / `lint` skips `Defect::Overlap` only between entries whose innermost active
  modal overlay subtree roots differ. Eligibility requires a visible entry, `is_dialog_role`,
  strict ASCII-trimmed lowercase `aria-modal="true"` (via `str::trim_ascii`, rejecting
  uppercase/mixed-case, non-ASCII whitespace, `"false"`, empty/missing, `"true false"`, and large
  untrusted strings without panicking), and no `hidden`, `inert`, or ASCII-trimmed
  `aria-hidden="true"` on self or any DOM ancestor; unresolved `NodeId`s fail closed.
- An eligible dialog promotes its overlay root to its highest visible, non-hidden, non-inert,
  non-`html`/non-`body`, dedicated single-child (`SnapshotNode` `children.len() == 1`) ancestor
  with computed `position: fixed`, so whitespace text nodes do not defeat scrim promotion while
  multi-child fixed application shells stay unpromoted.
- Intra-modal overlaps, non-modal fixed overlays, non-dialog `aria-modal` elements,
  hidden/inert/zero-size dialogs, and all non-overlap defects (`Clipped`, `Truncated`, `OffScreen`,
  `Contrast`, `ZeroSize`) stay enforced, with wire `v4` and driver schemas unchanged (witness:
  `stand_act_popup`).

### Adapter-intersected 4K-capped headless WGPU device limits

- `HeadlessWgpuContext::select` with `required_limits: None` upgrades from
  `wgpu::Limits::downlevel_defaults()` to adapter-intersected limits capped at
  `MAX_HEADLESS_TEXTURE_DIMENSION` (`4096`, matching `offscreen_wgpu::MAX_OFFSCREEN_DIMENSION`),
  keeping `downlevel_defaults` as the floor, native-only limits at `0`, and `max_buffer_size`
  headroom retained.
- `HeadlessWgpuOptions` keeps its exact 6 `pub` fields unchanged (source-compatible with FRU and
  exhaustive struct literals) and adds builder methods `with_adapter_intersected_limits()` and
  `with_required_limits()`.
- New `blitz_test_harness` exports provide programmatic floor/desired control:
  `LimitNegotiation` (`Default`, `up_to_4k`, `require_4k`, `with_floor`,
  `with_floor_and_desired`, `validate`), `negotiate_adapter_limits()`, `validate_limit_floor()`,
  `default_headless_desired_limits()`, `MAX_HEADLESS_TEXTURE_DIMENSION`, and
  `HeadlessWgpuContext::select_with_limits()` (rejecting conflicting `Some(required_limits)` with
  `InvalidConfig`).
- `HeadlessWgpuError` remains a closed 5-variant enum (`InvalidConfig`, `NoAdapter`,
  `DeviceRequestFailed`, `TimedOut`, `PollFailed`). `HeadlessWgpuOptions` `Debug` and
  `LimitNegotiation` `Debug`/`Display` are host-sterile, with zero environment-variable reads,
  panics, `unsafe`, or new telemetry span fields (witnesses: `harness_wgpu_limits`,
  `ci_linux_4k_limits_lavapipe_strict`, `harness_wgpu_cross_os`).
