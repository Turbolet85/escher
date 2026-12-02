# escher

<!-- GENERATED:setup:project start -->
## Project
escher is a fork of Blitz, a Rust library workspace for an HTML/CSS engine (high-level APIs for rendering HTML, a core DOM abstraction whose primary entry point is `BaseDocument`, a `Docu...
Stack: `rust` (exact versions live in project manifests).
Full migrated guide archived in `.andromeda/harness/docs/migrated-agents-full.md`.
<!-- GENERATED:setup:project end -->

<!-- GENERATED:setup:commands start -->
## Commands
- Build: `cargo build --workspace`
- Test: `cargo test --workspace`
- Lint: `cargo clippy --workspace --all-targets -- -D warnings`
- Typecheck: `cargo check --workspace --all-targets`
<!-- GENERATED:setup:commands end -->

<!-- GENERATED:setup:invariants start -->
## Critical Invariants
- Secrets live only in GitHub Actions secrets and vars — never in source, fixtures, events or committed evidence; never commit `.env*`
- The driver session's Unix socket is the one listener of every default build (the opt-in devtools feature's CDP server on 127.0.0.1 aside): a new socket, port, IPC endpoint or...
- No panic path on untrusted input — a driver call's arguments — refuse it as a typed value, never `unwrap` · `expect` · `panic!` · `unreachable!`
- `NodeId` is versioned: a dropped node's id stops resolving instead of aliasing a reused slot — a stale id resolves to none on lookup, never a panic
- No content in a log field: `url` · `href` · `src` · `html` · `text` · `value` · `attrs` · `path` · `request` · `error` · `password` · `panic.payload` print `[redacted]` on `es...
- Every build, test and CI cargo leg, and every cargo run of the build-directory sweep, passes `--locked` against the committed `Cargo.lock` (`fmt` and `examples/wasm_hello` asi...
- The workspace takes no git dependency — every crate a crates.io registry version with its checksum in the lockfile
- Incremental and non-incremental layout must produce identical layouts after any sequence of mutations — the `incremental_oracle` holds them to it
<!-- GENERATED:setup:invariants end -->

<!-- GENERATED:setup:pointer-table start -->
## Where to Look
| Topic | Location |
|---|---|
| Session handoff | `.andromeda/handoff.md` |
| Master route | `.andromeda/master-route.md` |
| Project config | `.andromeda/harness/project.toml` |
| Domain rules (Tier 2) | `.andromeda/harness/rules/` |
| Reference docs (Tier 3) | `.andromeda/harness/docs/` |
| Migrated full guide | `.andromeda/harness/docs/migrated-agents-full.md` |
| Code graph | `scripts/code-graph.py` |
<!-- GENERATED:setup:pointer-table end -->

<!-- USER:product-learnings start -->
## Product Learnings
- 2026-10-05: This checkout carries an `upstream` remote (DioxusLabs/blitz) and no `gh repo set-default`, so a bare `gh run` / `gh cache` / `gh api` call reads upstream — on eve...
- 2026-10-10: A per-crate `cargo clippy -p {crate} -- -D warnings` is not the lint leg and reads red in blitz-dom outside any change (its `file-input` feature is off) — lint wit...
- 2026-10-10: At a wrap's route-resolve every open finding the chunk report leaves unowned — a defect, a CI gap, a bound that does not hold, a measured fact, an open question —...
- 2026-10-10: At a wrap's Validate a boundary widening is never resolved without a halt, even when the founder's answer is already recorded or relayed — stop on one card that ci...
- 2026-10-13: Write a founder's word only as he gave it — his chosen label verbatim, in its own script (Cyrillic stays Cyrillic) — never a relay's transliteration of it, in any...
- 2026-10-16: A wrap holds its chunk's tree from P1 to its commit — an edit to a file the scope read counts (`.gitignore` included) made after P1 moves the new-text listing and...
- 2026-10-18: The operator pass's pre-CI commit, a merge commit included, takes exactly the subject `chore({marker}): operator pre-CI commit…` with nothing between the scope and...
- 2026-10-24: Since the masters were split into bodies and `.andromeda/{doc}-detail/` category files, `cascade.py sweep` (cascade v1.16), `cascade.py leaves`' leaf deltas and `c...
- 2026-11-14: Fire `/andromeda-implement` only once the plan's P5 card holds the operator's recorded word — the chunk's capability claim is phase P5.4's, so a run ahead of it ha...
- 2026-11-16: Never push to answer a CI red while that run is still going — a push cancels it and hides its later reds (`ci.py conclusion` stops at the first failed check); wait...
<!-- USER:product-learnings end -->
