# Security Rules

> Full migrated v3 rule archived in `.andromeda/harness/docs/rule-archive-security.md`.

Universal security rules for escher (always loaded — keep lean). Source: `.andromeda/security-plan.md`.

## Secrets
- Secrets live only in GitHub Actions secrets/vars (signing keys, keystores, `WPT_GITHUB_TOKEN`, `GITHUB_TOKEN`); signing material written in CI is removed in an `always()` step, and operator cold-agent runs never read repo secrets.
- Source reads no secrets: allowed env reads are strictly `WPT_DIR`, `PAINT_TREE_BENCH_HTML`, `HOME`, `CARGO_MANIFEST_DIR`, `RUST_LOG`, and `MULTI_DOC_{N,SEQ,FLAT}` (`multi_doc` example only).

## Untrusted Input (Remote Content, Scripts, CLI)
- Remote HTML/CSS/images/fonts/sub-documents are untrusted: enforce recursion caps (`MAX_SUBDOCUMENT_DEPTH = 10`, `MAX_IMPORT_DEPTH = 16`) and discard stale iframe responses by request id.
- `blitz-net` and default `ScriptFetcher` allow `file:` URLs only for a `file:` document or top-level load (`document_may_load` refuses remote/sub-resource `file:` reads, JS `fetch()`, `import`, and `<script src>` before disk I/O).
- Ratified upstream `@font-face` widening (2026-10-10): a `data:` font source with no format hint or URL extension is fetched and sniffed from bytes; HTML parses with scripting disabled and lossy UTF-8 decoding (never panics; CSS respects BOM/`@charset`).
- Accessibility builder reads `aria-selected`, `aria-pressed`, `aria-checked` (five checkable roles only, ratified 2026-10-18), and `aria-invalid` from untrusted document markup safely.

## Surfaces
- No default build exposes a network API, port, or auth; only opt-in `devtools` binds a local CDP TCP server on `127.0.0.1:$BLITZ_CDP_PORT` (unauthenticated, no Origin check).
- The sole default listener is the driver Unix-domain socket `session.sock` inside a caller-owned `0700` state dir (`0600` socket, rejecting group/other-open dirs).
- Driver calls validate up front against the closed 17-verb table (`escher_driver::validate`/`validate_session`; `drag` bounds `Pixels` ±10_000, `Steps` 1..=100, unconditionally refuses `<input type="file">` as `disabled` on `id`/`to` with `actions()` parity).
- Virtual-node `{owner}///{key}` carries canvas nodes and overflowing open `<select>` `{select_id}///thumb` ("Scroll thumb", zero page text/PII, coverage canvas-only; non-finite and zero-track-play thumb drags panic-safe; virtual-node ids and declared names stay out of logs).
- Cold-agent pipe crossings are strictly registered: one spawned model client wired solely to the driver's stdio MCP server (`mcp__escher`, no network port; carries 9 served apps with circle-drawer/node-graph, virtual nodes, canvas, drag and caused text).

## Dependencies
- Run `bash .github/scripts/ci-leg.sh audit` (`cargo-deny` with `deny.toml`) before pushing (not part of local `fast` leg); `deny.toml` enforces advisories and workspace-wide `[licenses]` on every push.
- `Cargo.lock` is committed with zero git dependencies (all crates pinned with crates.io checksums, including Taffy 0.16.0 and parley); all builds pass `--locked`.

## Session Additions
