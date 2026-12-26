# Security Policy

## Supported Versions

Security fixes apply to the latest `0.5.x` release line on `main`.

## Reporting a Vulnerability

Please do **not** open a public GitHub issue for security vulnerabilities.

Instead, report vulnerabilities via GitHub Private Vulnerability Reporting (Security Advisories) on `Turbolet85/escher`, or by email to `turbolet85@gmail.com`. Include:
- Affected crate(s) and version / commit SHA
- Minimal reproduction steps or test case
- Impact assessment (e.g., local privilege boundary, scrubbing bypass, path traversal, panic/DoS)

You should receive an acknowledgement within 72 hours.

## Trust Boundaries & Hardening Guarantees

Escher is designed to run headlessly inside developer workstations, CI runners, and AI-agent harnesses with explicit security boundaries:

1. **MCP stdio carrier (`escher-session mcp`):**
   - Speaks newline-delimited JSON-RPC 2.0 on `stdin`/`stdout` only; opens no listening socket or network port.
   - Trust boundary is the parent MCP client process holding stdio.
2. **Local Unix socket carrier (`escher-session start` / `call` / `stop`, wire `v4`):**
   - Refuses legacy `v3` clients and emits zero host PIDs in handshakes or status replies.
   - Creates `0700` state directories and `0600` sockets via staged zero-window hard-linking without mutating process `umask(2)`.
   - Enforces cross-Unix kernel peer-UID authentication (`SO_PEERCRED` / `getpeereid` checked against `geteuid()`), silently dropping mismatched peers.
3. **Host-sterile diagnostics & telemetry (`escher-wgpu-scrub`, `escher-telemetry`):**
   - Default library builds of `escher-telemetry` and `escher-driver` read zero environment variables (`RUST_LOG` is strictly opt-in via `escher-telemetry/env-filter`).
   - Driver spans (`command`, `tool_call`) record only closed enums, booleans, and counts; never element IDs, typed text, keys, coordinates, or pixel bytes.
   - WGPU diagnostics are scrubbed through `escher-wgpu-scrub` to strip ANSI/control bytes, host/driver paths, vendor/renderer identifiers, shader source, and internal handles, capped at 1,024 bytes per item and 16 items per step.
   - Password inputs are painted masked in headless screenshots and recorded as fixed stand-ins (`"masked"` / `"*"`) in checks.
4. **Iframe navigation security:**
   - `document_may_load` blocks unauthorized `file:` URL navigation across iframe targets (`_self`, `_parent`, `_top`, `_blank`, named targets, and nested `srcdoc`).
5. **Known limits:**
   - See [`docs/capabilities.md`](docs/capabilities.md) for full stated limits, including unscrubbed upstream browser app loggers and `file:` URL handling when custom navigation providers are omitted.
