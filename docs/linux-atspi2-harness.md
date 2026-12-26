# Isolated Linux AT-SPI2 Accessibility Verification Harness

This guide documents how Escher's windowed Linux/Unix builds forward the AccessKit accessibility
tree to AT-SPI2, how headless testing and driver crates stay completely isolated from D-Bus and
AT-SPI2, and how to run a reproducible end-to-end AT-SPI2 verification pass inside a private
display and session bus without modifying the host desktop environment.

## Windowed Unix Adapter Architecture

On Linux and BSD Unix targets (`linux`, `dragonfly`, `freebsd`, `netbsd`, `openbsd`), enabling
the `accessibility` feature on `blitz-shell` activates the target-gated optional `accesskit_xplat`
dependency with both `accesskit_unix` and `async-io` enabled:

```toml
[target.'cfg(any(target_os = "linux", target_os = "dragonfly", target_os = "freebsd", target_os = "netbsd", target_os = "openbsd"))'.dependencies]
accesskit_xplat = { workspace = true, optional = true, features = ["accesskit_unix", "async-io"] }
```

This forwarding applies automatically to windowed crates and binaries built with `accessibility`:

- `blitz-shell` (default features include `accessibility`)
- `dioxus-native` (forwards `blitz-shell/accessibility`)
- `blitz` (optional `accessibility` feature)
- `rdme` and `browser` (with `--features accessibility`)
- `seven_guis_native` (windowed stand binary in `examples/seven_guis`)

When a window is created in `blitz-shell`, `AccessibilityState` constructs an
`accesskit_xplat::Adapter` backed by `accesskit_unix`, pushes initial and updated trees from
`Document::accessibility_tree()` through `update_if_active`, and forwards `WindowEvent::Focused`,
`WindowEvent::Moved`, and `WindowEvent::SurfaceResized` to `set_focus` and `set_window_bounds`.
The unit test `unix_accessibility_adapter_is_non_noop` in `packages/blitz-shell/src/accessibility.rs`
verifies at compile and test time that Unix `accessibility` builds link the live `accesskit_unix`
adapter rather than a zero-sized no-op stub.

### Async Runtime Feature Mutual Exclusion on Unix

`accesskit_unix` spawns background D-Bus tasks on an async executor. In `accesskit_xplat` (`0.2.2`
from crates.io), the `async-io` and `tokio` features are **mutually exclusive** on Unix targets:

- Enabling neither `async-io` nor `tokio` while `accesskit_unix` is active fails compilation with
  `compile_error!("Either \"async-io\" (default) or \"tokio\" feature must be enabled.")`.
- Enabling both `async-io` and `tokio` simultaneously fails compilation with
  `compile_error!("Both \"async-io\" (default) and \"tokio\" features cannot be enabled at the same time.")`.

Because `blitz-shell` forwards `accesskit_xplat` with `["accesskit_unix", "async-io"]`, downstream
Unix applications that depend on `blitz-shell` must not simultaneously enable
`accesskit_xplat/tokio` in the same dependency graph.

## Strict Headless Crate Isolation

Headless driver and test crates never link platform accessibility adapters or touch D-Bus:

- `escher-driver`, `escher-session`, and `blitz-test-harness` link **zero** `accesskit_xplat`,
  `accesskit_unix`, `atspi`, or `zbus` crates.
- Headless crates read **zero** AT-SPI2 or D-Bus environment variables (`AT_SPI_BUS_ADDRESS`,
  `DBUS_SESSION_BUS_ADDRESS`, `NO_AT_BRIDGE`, or similar).
- `wasm32` and non-Unix builds likewise omit `accesskit_unix` and all AT-SPI2/D-Bus crates.

You can verify headless isolation directly from the repository root with locked dependency queries:

```bash
cargo tree --locked -p escher-driver -e normal | grep -E 'accesskit_xplat|accesskit_unix|atspi|zbus' || echo "clean: zero AT-SPI2/D-Bus crates"
cargo tree --locked -p blitz-test-harness -e normal | grep -E 'accesskit_xplat|accesskit_unix|atspi|zbus' || echo "clean: zero AT-SPI2/D-Bus crates"
```

## Prerequisites for Isolated Linux AT-SPI2 E2E Runs

To inspect live AT-SPI2 trees without touching the host desktop session, install:

- An isolated display server: `Xvfb` (X11 virtual framebuffer) or an isolated headless Wayland
  compositor (for example `weston --backend=headless-backend.so` or `cage`).
- D-Bus session wrapper: `dbus-run-session` and `dbus-send` (or `busctl`).
- AT-SPI2 daemons: `at-spi-bus-launcher` and `at-spi2-registryd` (typically provided by the
  distribution's `at-spi2-core` package under `/usr/libexec` or `/usr/lib/at-spi2-core`).
- Python 3 with AT-SPI2 / GObject Introspection bindings (`python3-gi` / `gir1.2-atspi-2.0`) or
  a `zbus`/`atspi` probe client for tree inspection.

## Step-by-Step Isolated Verification Recipe

Every command below runs inside a fresh `dbus-run-session` and private temporary directory so the
host desktop's `DBUS_SESSION_BUS_ADDRESS`, `AT_SPI_BUS_ADDRESS`, `XDG_RUNTIME_DIR`, and desktop
accessibility settings remain untouched.

### 1. Build a Windowed Target

Build `seven_guis_native` (or another windowed `blitz-shell` / `dioxus-native` binary) with the
workspace lockfile:

```bash
cargo build --locked -p seven_guis --bin seven_guis_native
```

### 2. Launch an Isolated Display and Private Session Bus

Run the verification script inside `dbus-run-session` with a dedicated `Xvfb` display, private
`XDG_RUNTIME_DIR`, and an isolated `at-spi-bus-launcher` instance. `dbus-run-session` exports a
private `DBUS_SESSION_BUS_ADDRESS` scoped strictly to its child process tree and terminates its
private `dbus-daemon` automatically on exit.

```bash
#!/usr/bin/env bash
set -euo pipefail

TMP_RUNTIME="$(mktemp -d)"
XVFB_PID=""
ATSPI_PID=""
APP_PID=""

cleanup() {
    for pid in "$APP_PID" "$ATSPI_PID" "$XVFB_PID"; do
        if [[ -n "$pid" ]] && kill -0 "$pid" 2>/dev/null; then
            kill "$pid" 2>/dev/null || true
            wait "$pid" 2>/dev/null || true
        fi
    done
    rm -rf "$TMP_RUNTIME"
}
trap cleanup EXIT

export XDG_RUNTIME_DIR="$TMP_RUNTIME"
chmod 700 "$XDG_RUNTIME_DIR"
unset AT_SPI_BUS_ADDRESS NO_AT_BRIDGE

# 1. Start an isolated virtual X11 display (auto-select a free display number).
DISPLAY_FD_FILE="$TMP_RUNTIME/display.num"
Xvfb -displayfd 3 -screen 0 1024x768x24 3>"$DISPLAY_FD_FILE" &
XVFB_PID=$!
for _ in $(seq 1 50); do
    [[ -s "$DISPLAY_FD_FILE" ]] && break
    sleep 0.1
done
export DISPLAY=":$(tr -d '\r\n' < "$DISPLAY_FD_FILE")"

# 2. Start an isolated AT-SPI2 bus launcher attached only to this private D-Bus session.
ATSPI_LAUNCHER=""
for candidate in \
    /usr/libexec/at-spi-bus-launcher \
    /usr/lib/at-spi2-core/at-spi-bus-launcher \
    /usr/lib/at-spi-bus-launcher; do
    if [[ -x "$candidate" ]]; then
        ATSPI_LAUNCHER="$candidate"
        break
    fi
done
if [[ -z "$ATSPI_LAUNCHER" ]]; then
    echo "at-spi-bus-launcher not found on this machine" >&2
    exit 1
fi

"$ATSPI_LAUNCHER" --launch-immediately &
ATSPI_PID=$!

# 3. Query the isolated AT-SPI2 bus address and enable org.a11y.Status flags on the private bus.
for _ in $(seq 1 50); do
    AT_SPI_BUS_ADDRESS="$(
        dbus-send --session --print-reply=literal \
            --dest=org.a11y.Bus /org/a11y/bus org.a11y.Bus.GetAddress 2>/dev/null \
            | awk '{print $1}'
    )" || true
    [[ -n "${AT_SPI_BUS_ADDRESS:-}" ]] && break
    sleep 0.1
done
export AT_SPI_BUS_ADDRESS

dbus-send --session --print-reply \
    --dest=org.a11y.Bus /org/a11y/bus \
    org.freedesktop.DBus.Properties.Set \
    string:org.a11y.Status string:IsEnabled variant:boolean:true >/dev/null

dbus-send --session --print-reply \
    --dest=org.a11y.Bus /org/a11y/bus \
    org.freedesktop.DBus.Properties.Set \
    string:org.a11y.Status string:ScreenReaderEnabled variant:boolean:true >/dev/null

# 4. Launch the windowed binary against the isolated display and private bus.
./target/debug/seven_guis_native &
APP_PID=$!

# 5. Inspect the live AT-SPI2 tree (see Python inspection snippet below).
python3 inspect_atspi_tree.py

# cleanup trap stops APP_PID, ATSPI_PID, XVFB_PID, and removes TMP_RUNTIME.
```

Run the script wrapped in `dbus-run-session`:

```bash
dbus-run-session -- bash run_isolated_atspi2.sh
```

Because `dbus-run-session` allocates a private session bus and exits once the script finishes,
`org.a11y.Status.IsEnabled` and `ScreenReaderEnabled` are toggled **only** on that ephemeral bus
and never persist to the host desktop or user configuration.

### 3. Query the Live AT-SPI2 Tree

Inside the isolated session, a probe script using PyGObject (`gi.repository.Atspi`) or an AT-SPI2
D-Bus client can walk the live desktop registry and assert on the exposed tree:

```python
import time
import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi


def find_app(timeout_s=10.0):
    deadline = time.monotonic() + timeout_s
    while time.monotonic() < deadline:
        desktop = Atspi.get_desktop(0)
        for i in range(desktop.get_child_count()):
            app = desktop.get_child_at_index(i)
            if app and app.get_child_count() > 0:
                return app
        time.sleep(0.1)
    raise RuntimeError("No active AT-SPI2 application window registered before timeout")


def walk(node, out):
    role = node.get_role_name()
    name = node.get_name() or ""
    states = sorted(s.value_nick for s in node.get_state_set().get_states())
    extents = None
    try:
        comp = node.get_component_iface()
        if comp is not None:
            rect = comp.get_extents(Atspi.CoordType.WINDOW)
            extents = (rect.x, rect.y, rect.width, rect.height)
    except Exception:
        pass
    attrs = node.get_attributes() or {}
    val = None
    try:
        val_iface = node.get_value_iface()
        if val_iface is not None:
            val = (
                val_iface.get_current_value(),
                val_iface.get_minimum_value(),
                val_iface.get_maximum_value(),
            )
    except Exception:
        pass
    out.append((role, name, extents, states, attrs, val))
    for i in range(node.get_child_count()):
        child = node.get_child_at_index(i)
        if child is not None:
            walk(child, out)


app = find_app()
nodes = []
walk(app, nodes)
assert nodes, "Expected non-empty AT-SPI2 node tree"
print(f"Inspected {len(nodes)} AT-SPI2 nodes for {app.get_name()}")
```

With this probe (and synthetic keyboard/pointer events via `xdotool` on the isolated `Xvfb`
display, or app-driven transitions), verify each accessibility surface exposed by Escher:

- **Roles and accessible names:** Native HTML-AAM and explicit `role` mappings, `<label>` and
  `aria-label`/`aria-labelledby` names, and merged custom-widget canvas virtual nodes.
- **Logical bounds:** Finite non-degenerate window-space coordinates matching laid-out elements,
  scrolled containers, transforms, and open `<select>` options/scroll thumbs.
- **States:** `enabled`, `focusable`, `focused`, `checked`, `pressed`, `selected`, `invalid-entry`,
  and `busy` (`aria-busy="true"`).
- **ARIA live regions and numeric ranges:** `aria-live` (`off`/`polite`/`assertive`) exposed via
  object attributes, and `aria-valuenow`/`aria-valuemin`/`aria-valuemax` exposed via the AT-SPI2
  Value interface on range roles (`spinbutton`, `slider`, `progressbar`, `scrollbar`, `meter`).
- **Contextual landmarks:** Top-level `<header>`/`<footer>` mapped to landmark roles
  (`banner`/`contentinfo`) while nested ones remain section headers/footers, and author-named
  `<section>` promoted to `region`.
- **Active descendant and focus transitions:** `aria-activedescendant` target resolution on non-select
  containers, engine-managed highlight on open `<select>` popups, and live focus state updates
  across Tab navigation and programmatic focus changes.

### 4. Clean Teardown

When the probe finishes (or fails), the `EXIT` trap sends `SIGTERM` to the windowed binary,
`at-spi-bus-launcher` (which shuts down `at-spi2-registryd`), and `Xvfb`, waits for each child to
reap, and removes the temporary `XDG_RUNTIME_DIR`. `dbus-run-session` then closes the private
session bus, leaving zero lingering processes, sockets, or desktop setting changes.

## Platform Boundaries and Why Live AT-SPI2 Stays Outside `stand-repeat`

Headless CI legs (`ci-leg.sh stand-repeat` and `ci-leg.sh a11y`) validate the full AccessKit
`TreeUpdate` structure, bounds, roles, ARIA properties, contextual landmarks, virtual nodes,
keyboard navigation, programmatic focus transitions, and contrast deterministically in-process
without a display server or D-Bus daemon. Live AT-SPI2 verification is intentionally run in an
isolated Linux session rather than inside headless `stand-repeat` because:

1. Headless driver and test crates (`escher-driver`, `escher-session`, `blitz-test-harness`) must
   remain strictly free of `accesskit_xplat`, `accesskit_unix`, `atspi`, and `zbus` dependencies
   and must never read ambient display or D-Bus environment variables.
2. Live AT-SPI2 requires a real windowing surface (`Xvfb` or Wayland) and external OS daemons
   (`dbus-daemon`, `at-spi-bus-launcher`, `at-spi2-registryd`) that are Linux/Unix-specific and
   introduce asynchronous IPC startup outside the deterministic `VirtualClock` contract.
3. Other platforms carry their own upstream adapter boundaries: macOS uses `accesskit_macos`
   (NSAccessibility), Windows uses `accesskit_windows` (UI Automation), and Android uses
   `accesskit_android`; `set_focus` and `set_window_bounds` behavior on non-Unix adapters follows
   the underlying `accesskit_xplat` platform implementation.
