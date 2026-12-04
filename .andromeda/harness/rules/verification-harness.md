---
paths:
  - "scripts/agent-run.*"
  - "scripts/cold-agent.*"
  - "packages/blitz-test-harness/**"
  - "tests/blitz-tests/tests/harness_*.rs"
---
# Verification Harness Rules

> Full migrated v3 rule archived in `.andromeda/harness/docs/rule-archive-verification-harness.md`.

Path-scoped rules for the agent-driven verification harness. Source: `.andromeda/test-plan.md` §3.

## Agent-Run Contract (`scripts/agent-run.sh`)
- Run from repo root: `bash scripts/agent-run.sh boot`, then `run stand|all|session|{name}` (`{name}` matches `^[a-z0-9_]+$` in `tests/blitz-tests/tests/{name}.rs`; empty `run stand` exits `1`).
- Exit grammar across all verbs: `0` pass, `1` build/test failure or empty run (cargo `0` with no parsed test line is never a pass), `2` usage error, `3` unmet precondition (not booted).
- Stdout is JSON lines only (`boot`, `run.start`, `test`, `run.end`, `status`, `cleanup`) emitted by Python `json`, never bash string building; libtest pretty lines are parsed and tested via `.github/scripts/test_agent_run.py`.
- State lives only in `target/agent-run/{status.json,events.jsonl,run.log}` (no daemon, PID, socket, port, or env var); fixtures are compiled into targets by `boot` with nothing seeded on disk.

## Cold-Agent Pipe (`scripts/cold-agent.sh`)
- Run from repo root: `bash scripts/cold-agent.sh run stand` (`status`, `logs`, `cleanup`; `run counter` is a usage error; same `0/1/2/3` exit grammar as `agent-run`).
- `run` launches one isolated live model session from an anonymous `mktemp -d` dir containing only an `mcp.json` registering stdio `escher` with one fixed 9-app stand prompt (incl. Circle Drawer, Node Graph) naming no slug or stand/canvas/virtual-node id.
- Verdict (`target/cold-agent/verdict.json`) is `passed` only on positive evidence (exit `0`, isolated `mcp__escher__*`, `counts_agree`, 9 apps, `canvas`/`drag`/`virtual_node_acts`/`caused_by_kind`, replayed check); state in `target/cold-agent/` (`record/` `0700`, unprinted).

## In-Process `Harness` (`packages/blitz-test-harness`)
- Constructors: `from_html`, `from_html_with`, `from_component`, `from_vdom`, and `from_component_alone` (single component under anonymous root); headless stand boots via `seven_guis::stand::{boot,boot_timer,boot_alone}`.
- `pump` polls without a waker at `VirtualClock` time (`tick(dt)` ignores negative/non-finite `dt`; `advance_time(Duration)` advances exact duration then pumps).
- `settle` repeats until quiescent returning `Settled { passes, animating }` or `NotSettled { busy }` (`Loads`, `Render`, `Layout`).
- `dispatch_recorded` targets `BaseDocument` directly and bypasses Dioxus `VirtualDom` forwarding — use input helpers for Dioxus behaviour.
- Pointer helpers (`click`/`tap`/`pointer_event`) set `page == screen == client` (preserving `select_popup`); `Harness::drag` computes scroll-adjusted `client`/`screen` (`page - viewport_scroll`) per step with `pump()` and `buttons=None` on `PointerUp`.
- `key_event` uses `Code::Unidentified` and sets text only for pressed character keys.
- `HarnessOptions` defaults: `800×600`, scale `1`, light scheme, no `font_ctx` (system fonts), no `incremental` override, always `HtmlProvider`; `into_config` injects `VirtualClock`.
- `dom_string()` emits stable one-node-per-line geometry (`<div #box .a .b> @ (20,10) 100x50`); `screenshot()` and `screenshot_rect(PixelRect)` provide headless rendering capture.

## Session Additions
