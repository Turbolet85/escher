# Session Learnings

_This file is curated by `/wrap-session`. Learnings captured here are too detailed or specific for AGENTS.md but worth preserving as reference material for future sessions._

_Entries are added in reverse chronological order (newest first). Each entry has an ISO date, short title, and body._

_This file is entirely wrap-session's territory. `/setup-project` creates it if missing but NEVER regenerates it. Manual edits are preserved across all Andromeda skill runs._

---

## 2026-11-26 — The engine focuses a custom-widget element on pointer down
blitz-dom's widget arm focuses a focusable element that carries a custom widget when a pointer goes down on it, so a click on a canvas focuses it within the click's own settled step — blur and focusout on the prior node, then focus and focusin on the canvas — with no focus call by the app. A `set_focus` an app writes in its canvas's click handler guards nothing: removed, its case stays green. Pin the focus by behaviour (the focus readings after a click), never by a call the engine already makes.

Where it applies: an app widget painted from Rust that takes keys after a click — Circle Drawer's canvas, a later canvas sample.

---

## 2026-11-25 — A decision resting on a fork's answer carries the trade the forks file measured
At a wrap's Validate, check 7's fit reader reads a proposed decision row whose `rule` only restates what the code does — a field's type, a mark the read does not write — and whose `why` is empty as code retold (`not_master` type 4), even when the row records a fork's answer the plan expected. The reason exists: the chunk's `evidence/founder-forks.md` measured each option's cost. Raise such a decision as your own operation with the chosen option's trade in its `why` (what the rejected option would have cost), then fit reads it as a choice.

---

## 2026-11-25 — `gate.py control` names a libtest unit case by its bare function name
`gate.py control` matches a control's case against the test runner's names by suffix (`::{case}`), so a case inside a library's `#[cfg(test)] mod tests` is named by its bare function name, never its `module::tests::` path; the controls of a unit entry then read `holds` with the case named as written.

---

## 2026-11-25 — A delegate's answer-card confirm names the founder's answer only where its resolved line does
At a wrap's Validate, `rec.py rows-land` writes each landed operation's sidecar entry Why from the proposer's `because:` and from its disposition line's `· resolved: …` text. So a row resolved through an answer card that a delegate confirmed — the founder away — carries only the delegate's confirm into its sidecar, and the founder's own answer that the card covers is named nowhere in the entry.

Where a directive asks each entry to give his label and its source, write them into every resolved line after the authority's first `: ` (for example `«Confirm all 7 (Recommended)», confirming the operation inside the founder's own F1 A «…» (inputs#I{n})`). Then read every entry whole in the `rows-land` dry run before the landing.

---

## 2026-11-22 — A lock move is proven by a locked build, not by the audit leg
The audit leg reads `Cargo.lock` against advisories and licences alone, so a lock the workspace cannot compile on reads `advisories ok, licenses ok`. A `cargo update -p url` meant to close one advisory also re-resolved two `syn` edges, and the lock it wrote failed to build `bindgen` — measured only at implement, because the plan's lock move had been measured by the audit leg alone.

Measure every lock move — a targeted `cargo update`, an upstream sync's take — by `cargo build --workspace --locked --all-targets` (or a leg that builds the workspace) as well as by the audit leg, and read the lock's diff for edges beyond the packages meant to move.

Extended 2026-11-23: `cargo update -p cookie --precise 0.18.3` re-resolved the same two `syn` edges (`bindgen`, `cssparser-macros` 3.0.6 → 2.0.119), so on this lock a targeted `cargo update -p` is not a lock-only move. A patch bump of one crate is made by editing its `version` and `checksum` lines alone, then read by `git diff --numstat -- Cargo.lock`, a `--locked` build and the audit leg.

---

## 2026-11-22 — The fork's share of a function is read against upstream's text, not by blame
The Epoch 2 boundary audit split its 94 functions over cognitive 15 by `git blame` at HEAD and named 8 «the fork's». All 8 were upstream-authored: the upstream syncs land as the fork's own commits («operator pre-CI commit»), so blame names the fork for lines it took unchanged — five of the 8 were byte-identical to upstream at `547d7514b`, and the other three read upstream's own score. Blame also missed the fork's real growth inside upstream bodies, where the fork's lines are a minority: comparing each function's score with the same file and name at the last synced upstream rev (rust-code-analysis-cli on `git show {rev}:{path}`) found 13 carrying fork-added complexity, `build_accessibility_node` at 50 against upstream's 19. Measure the fork's share by that comparison, never by blame.

---

## 2026-11-22 — CI's toolchain moves the build directory's layout
The CI runners took rustc 1.100.0 while the dev host stayed on cargo 1.99.0. On Cargo 1.100 a target package's build directory is `target/{triple}/debug/build/{package}/{hash}/` and a build script's printed output is `…/{hash}/run/stdout`; Cargo 1.99 keeps `build/{package}-{hash}/output`. The matrix witness of 2026-11-21-dependency-and-ci-debts, pinned to the 1.99 glob, read red on all four non-linux rows twice (CI#44965103559, CI#44967824760) before it read the build tree by content (CI#44971052397).

Any check that reads a build script's output — or any other path under `target/` — reads it by content or by a search that names no layout, and prints what it found, so the first CI run on a newer toolchain measures the layout instead of failing on a guess.

---

## 2026-11-21 — Iterate new code's lints on the clippy leg, not on `fast`
`bash .github/scripts/ci-leg.sh fast` stops at the first clippy run that reads red. Two lints in two targets of new code
(one in a library module, one in its unit test) then cost two full `fast` firings, each rebuilding up to clippy again.
When a change adds code, run `bash .github/scripts/ci-leg.sh clippy` alone until it reads clean, then fire `fast` once.

---

## 2026-11-20 — A cargo-mutants `--output` written into a chunk's evidence carries host paths that hygiene refuses
cargo-mutants writes its run record into the `--output` directory's `mutants.out/`. `debug.log`, the `log/` directory
and `outcomes.json` there hold absolute host paths (the workspace root, the home dir). So when that directory is a
chunk's `evidence/`, `gate.py hygiene` refuses those files and `rec.py land` lands nothing.

The outcome lists carry no path: `caught.txt`, `missed.txt`, `timeout.txt`, `unviable.txt`, `mutants.json`,
`lock.json` and `diff/`. Keep them in evidence, quote the run's summary line in the pass record, and MOVE the three
raw records under the gitignored `target/` (deleting nothing) before landing. The alternative is to point `--output`
outside evidence and copy the outcome lists in.

Any later mutation run written into evidence meets the same refusal.

---

## 2026-11-20 — A `#[path]` test child not named `*_tests.rs` is counted in its crate's coverage reading
The coverage leg leaves a unit-test file out of a crate's line reading by its name: a `#[path]` test module in a
`*_tests.rs` sibling is no record of the reading, but a child of that test module under any other name (a
`json_tests/fixtures.rs` holding fixture builders) is counted like source, so moving test code into it raises the
crate's figure with no product line changed.

Where it applies: any split that moves test helpers or fixtures out of a test module into a file of their own. Forecast
the crate's coverage reading with that file counted, or name the file `*_tests.rs` where it should stay out of the
reading.

---

## 2026-11-20 — A child `mod` inside a `#[path]`-loaded test file resolves as from a `mod.rs`
A test module loaded with `#[path = "x_tests.rs"]` is read as if it were a `mod.rs`, so a plain `mod fixtures;` inside
it looks for `fixtures.rs` beside it, not under `x_tests/`. Declare such a child with its own `#[path =
"x_tests/fixtures.rs"]`.

Where it applies: any out-of-line test module that gains a child module of its own.

---

## 2026-11-20 — A harness copy staged in the chunk folder reads unlanded until the folder is landed
A plan that changes a harness render (`.andromeda/harness/docs/*`, a rule file, AGENTS.md) by editing a copy and landing it with `rec.py harness land --file` puts that copy somewhere; put in the chunk's `evidence/` folder, it is a chunk file the store has not yet taken, so `rec.py check --no-heal` reads `check: 1 failure(s)` with `unlanded: {marker}/evidence/{file}` even though the render itself agrees with its journal. A gate entry that asserts `check: clean` after such a land is therefore order-dependent on `rec.py land --chunk {marker}`, which implement schedules after its gates: either stage the copy outside the chunk folder (the run dir or the scratchpad), or land the chunk folder before the check entry fires, and say which in the plan.

---

## 2026-11-18 — On android the native prelude's glob shadows `Result`
An app crate that imports `dioxus_native::prelude::*` gets, on `aarch64-linux-android` alone, manganis' one-parameter alias `Result<T>` (its error fixed to a JNI error) in scope through that glob, so a two-argument `Result<(), E>` written in the app — a handler's return type, say — fails to compile there (E0107, then E0277 and E0308 downstream), while the linux, windows and macOS builds never see the alias and the dev host has no android target to check it. Spell `std::result::Result` in any crate that globs the native prelude; CI's `Test (android)` job is the only witness.

---

## 2026-11-17 — A rename sweep reaches harness renders and misses forms its probe does not spell
A rename carried by a script over `git grep`'s hits (an upstream sync renaming a cargo feature) writes every tracked file that names the old word, `.andromeda/harness/docs/*` and AGENTS.md among them — files rendered from the store, which `write-guard.sh` protects only against the Edit and Write tools. Such a write leaves the render differing from its journal: reconcile it away (`rec.py render --family harness --reconcile`) and land each page through `rec.py harness land`, or keep harness renders out of the script's file list from the start. Separately, an anchored probe pattern for the old name (its quoted and `-`/`_`-joined spellings) can read clean while a bracketed choice list (`[a|b|old]`) and the name written as two plain words in prose still hold it: after the probe, grep the bare old word once and dispose of each hit — and write neither the probe's pattern nor the old name into any file the probe scans, this entry included.

---

## 2026-11-17 — A plan's CI wait is set from the last measured CI wall
A plan's `ci.py conclusion --wait {s}` entry is a bound, not a verdict: when the run outlasts it the read prints `verdict: in progress` with the oldest job still running, which is neither green nor red, and the operator pass has to fire the read again once the run completes. The CI wall grows as checks are added (the `Stand checks repeated` job, which runs every `stand_*` target three times, is the oldest job at the bound), so a wait copied from an earlier plan falls behind. Set the next plan's wait above the latest measured wall the previous operator pass recorded (its `ci.py conclusion` line prints `wall {n} s`), with margin, rather than carrying the old figure forward.

## 2026-11-16 — Rustdoc runs only in the doc leg
The `fast` leg runs no rustdoc, and a chunk's gate block holds a `doc` entry only if its plan writes one. So a broken intra-doc link passes every local gate and reads red only in CI's Documentation job, under `-D rustdoc::broken-intra-doc-links`, which `-D warnings` implies. One case: a link naming both a function and a module of the same name (`[`capture`]`). A change to a crate's doc comments or intra-doc links runs `bash .github/scripts/ci-leg.sh doc` before the push, and a plan that edits them lists that leg as a gate entry. To make such a link unambiguous, name the function as `[`capture()`]`.

---

## 2026-11-16 — Reproduce a CI red on the host before fixing it
When a CI job reads red on a check that is green locally, first reproduce the red on the dev host by forcing the order or condition the job hit, in a temporary test that is removed afterwards. Then fix the cause where it lives, and prove the fix against the same forced reproduction. Never add a timing sleep or a retry. The reproduction also tests a proposed fix before it lands. On escher it showed that rebuilding tracing-core's interest cache at the recorder still read red: the `never` was cached after the rebuild. Registering the capture's dispatchers before the recorder read green.

---

## 2026-11-14 — A libtest name filter is a substring match
`cargo test -p {crate} -- {module}::tests` selects every test whose path CONTAINS that string, so a filter for `history::tests` also runs `browser_history::tests`. A gate entry that means one module either passes `--exact` with full test paths, or runs the whole crate and asserts the names it expects (`contains … ok` atoms), as the browser crate's unit entry does. A pass count read off a substring filter counts the neighbour module's tests too.

---

## 2026-11-14 — A provider that needs a Dioxus runtime, read out after the rebuild
A provider whose construction needs a live Dioxus runtime (`Store::new_maybe_sync`, `consume_context`) can't be built in a plain `#[test]`. Build it inside a small component run by a `VirtualDom`. Have the component write what it observed into a `thread_local!`, and assert on that after `rebuild_in_place`, rather than asserting inside the component, where a failed assert is a render-time panic. The browser app's navigation-provider tests use this form. A call site that runs only inside a launched runtime (`make_doc_config`'s wiring) is still reached by no unit test, so state it as a limit.

---

## 2026-11-14 — A sweep alternative `cursive` matches «recursive»
A pattern alternative written as a bare word stem matches inside longer words: `cursive` in a `cascade.py sweep` pattern for the font families hit «recursive» in four of the families pattern's ten standing master rows (architecture `decision/session-state-dir-removal` and three security-plan rows), each a false hit to be dispositioned by hand. Word-bound such an alternative (`\bcursive\b`) or expect those rows; the same holds for any family or keyword that is a suffix of a common word.

---

## 2026-11-14 — A `gate.py control` controls file: a `run` holding a newline takes a `'''` literal
A controls file is TOML: a `run` command that spans lines must be written as a multi-line literal `'''…'''`. A single-quoted `'…'` literal holding a newline is not TOML, and the tool refuses the whole file before anything runs (measured at 2026-11-14-bundled-fonts: the first `control-1.toml` refused, re-written with `'''` and re-fired).

---

## 2026-11-14 — A clippy lint's `#[expect]` is checked by the clippy leg alone
`#[expect(clippy::disallowed_methods, reason = "…")]` reads nothing under a plain `cargo build` or `cargo test`: rustc does not check the expectation of a clippy lint without clippy, so a stale `expect` (one whose lint no longer fires) and a missing one both pass every non-clippy gate. Only the workspace clippy leg (`ci-leg.sh clippy`, inside `fast` and CI) fulfils or breaks it. A crate-level `clippy.toml` (escher's first, `packages/blitz-dom/clippy.toml`, banning `Request::get` outside `stamped_request`) is read by `cargo clippy -p {crate}` from the crate's own directory, and upstream's blitz-dom has none — an upstream sync that adds a `Request::get` call in blitz-dom reads green until the clippy leg runs. Prove such a guard by a control with the `expect` removed (measured at 2026-11-13-local-files-for-local-documents: `error: use of a disallowed method blitz_traits::net::Request::get`, exit 101).

---

## 2026-11-13 — A master row's `verified` evidence cites lines no sweep re-points
Since the masters became rows, a row holds no line citation in its text, so a site-sweep pattern on `path.rs:N` never fires its control over them and reads nothing. But a row's `verified` metadata (`rec.py get` prints it under the cells) still quotes `at: {path}:{lines}` evidence from the tree it was verified on. Neither the citation sweep nor the cascade sweep reads that cell, so a chunk that moves code those lines name leaves the evidence pointing at the old lines with no tool flagging it. When a chunk restructures a file, read the rows its change-pattern hits with `rec.py get` and check their `verified` coordinates by hand; the report names any that moved. Extended 2026-11-15: the cell quotes values too, not only lines — a lockfile checksum a lock-only crate move changes — and no row operation rewrites it, so a stale quote found by hand is named in the report and the wrap's record until a re-verification of the masters rewrites the cell.

---

## 2026-11-13 — A CI job cancelled for runner capacity reads red until re-run
A GitHub-hosted job the runner pool never picks up ends `cancelled` with «The job was not acquired by Runner of type hosted» and no step run; the CI reader counts it red, the same as a failure. It is no verdict on the tree: re-run that job, and read the verdict again — the reader takes the run's latest attempt. A red read whose one non-green job ran no step is this case first.

---

## 2026-11-04 — `rec.py runs --file {name} --show` prints every run's file of that name
`rec.py runs --root . --file 'p5-card-{k}.md' --show` matches by file name across every run, sealed runs included, so a chunk's own phase card comes back beside every earlier phase's card of the same name — at escher's 2026-11-04 wrap, 246 KB of output for one card. A chunk's own card is read in its open phase run dir (`.andromeda/runs/{…}-phase/`), or, once that run is sealed, the call is narrowed to that run by `--kind '{its run name}'` (a glob over a run's name) beside `--file … --show`.

---

## 2026-10-31 — A classifier that dies twice on the output-token limit is answered yes, by hand
A Haiku · max classifier can spend its whole output-token limit on one listing and die with no file, and its retry can do
the same, each death costing over half an hour. The letter's second failure halts. A `yes` only sends an entity to the
strong reader, so all-`yes` loses nothing: the operator ruled that the answer file is written by hand, class `stale`, each
clause saying no classifier answered, the second death and the word, and read through `detail.py answered` and `fanout.py
check`. The batch's false-yes figure then reads high for that reason.

Where it applies: a classifier that fails twice with no file, on the operator's word at that halt.

---

## 2026-10-31 — A count pattern misses the form "`N` tests"
A site sweep's count pattern shaped `{target}.{0,4}\(?N\b` reads `` `inert_subtree` (4) `` and misses "`N` tests in both
layout modes" further along a long line, so a master's count can stand outside the pattern that names it. A bare `\b676\b`
also matches citation digits (18 of 19 hits on one pattern were digits), and `synthesi[sz]` read a harness's input synthesis
at 7 of 9 hits. Write the wording of the sentence beside the name token, read a long line's offsets through `cascade.py
window`, and keep the detectors' own sweeps as the control.

Where it applies: P1's site sweep over test counts and any pattern naming a bare number or a common verb.

---

## 2026-10-27 — `fanout-results.md`'s lines are a grammar fanout.py parses, not prose
The wrap's Validate dispositions in `fanout-results.md` are the apply batch's input, read by `fanout.py`'s own patterns: each proposal file's heading is its bare file name alone on a line (`fanout-architecture.md`, never `### fanout-architecture.md` — a decorated heading leaves every disposition under it unread, and the render refuses with `no disposition line`), and an item main raises is aimed at the first `.andromeda/…md` path its line names, else at the master's body. A raised item that names a category file by its bare name (`conventions.md:27`) passes the render and lands on the body.

Where it applies: every raised item at a wrap's Validate. Name each target by its full `.andromeda/{doc}-detail/{slug}.md` path, one target file per item, and split an item that spans files. A render is refused again once it exists, except as `--respawn` or `--fresh`, so check the lines before the first render.

---

## 2026-10-27 — A phase P5 control that plants a home-dir path trips hygiene at the operator pass
A phase P5 control script that plants a host-path literal to prove a `/home/` probe reads red (a literal like
`/home/someone/x`) lands in the committed run dir, and `gate.py hygiene` P1 refuses it at the operator pass, costing a
respell and a re-fire there. Plant the control's literal in a form hygiene does not read as a host path — a
placeholder such as `/home/<user>/x` keeps the probe red and the run dir clean — from the first write.
Extended 2026-11-18: where hygiene still meets such a planted path, rewrite it to the `<user>` form and name it in
the card, without asking — the operator's standing ruling for this project.
Extended 2026-11-20: an evidence script that names the project root as a bare string literal reads P1 `in-root` too,
and `gate.py respell` refuses a bare root — have the script derive the root from its own path from the first write.
Extended 2026-11-19: the same `<user>` form holds for every control record a phase or implement run writes or quotes,
an outcome file included, not only a phase P5 control.

Where it applies: every control a phase P5 writes into `.andromeda/runs/*-phase/` whose subject is a host-path probe.

---

## 2026-10-25 — A sweep pattern's negated class must not exclude the dot the masters' paths carry
A cascade sweep pattern that bounds its window with a negated class such as `[^;.]{0,300}` (to stop at a clause end)
cannot cross a backticked path — `` `.andromeda/residuals.md` `` holds a dot — so a clause like «owned by a
`.andromeda/residuals.md` line (target: next)» never matches, its known-positive control reads unfired, and
`cascade.py sweep` refuses the call. Bound the window by `;` alone (`[^;]{0,300}`) or by a plain count, and keep the
control on a line whose clause holds a path.

Where it applies: every `cascade-patterns.toml` and `report-patterns.toml` a wrap writes for a claim worded inside
master clauses that cite files.

---

## 2026-10-25 — The session hooks write the handoff in the middle of a wrap
The harness's own hooks append to `.andromeda/handoff.md` while a wrap runs — the Stop hook rewrites its
`## Session End Status` line, and an auto-compaction appends an `## AUTO-COMPACT` block — so a P2 snapshot pair that
spans either shows `M .andromeda/handoff.md` beside the agents' files, and the path check stops on it. Before
asking the operator to rule, diff the handoff between the pair's two trees: a hunk that is only those hook blocks is the
harness's write, not an agent's; name it in the batch note and leave the file for P6's rewrite.

Where it applies: every snapshot pair of wrap P2 (and phase P2), above all one that spans a context compaction.

---

## 2026-10-25 — An agent's hand-back is its return
Under Agent spawns the hand-back message is both the agent's return and the session's wake; the task-notification
that follows it starts nothing (the overseer's ruling, F342). Count running = spawned − returned by hand-backs, and
take a batch's after snapshot once every hand-back has arrived, without waiting for the notifications behind them.

Where it applies: the pacing and the path check of every fan-out batch (wrap P2, phase P2, consolidation).

---

## 2026-10-20 — Read a capability's acceptance against the plan's steps before writing its test
When the verification matrix's acceptance for a capability names more than the plan step that satisfies it — an
acceptance reading «the same walk through `serve_mcp`» while the step names two calls — the acceptance is the contract.
Compare the two before writing the satisfying test, not after its first green run: a gap found after green costs a
full re-run of the gate block.

Where it applies: implement, at the step that writes a claimed capability's satisfying test.

---

## 2026-10-20 — A case-blind sweep pattern turns a code token into its plain-word homonym
A site-sweep pattern written `ignore_case = true` that holds a code token alongside its prose wording (`\bVERBS\b`
beside «eleven verbs») matches every plain word the token spells, so a table-name alternative becomes a sweep of
every mention of the word, and its standing figure counts rows that never name the table. Put a code token in a
case-sensitive pattern of its own, and keep `ignore_case` for the prose wording alone.

Where it applies: P1's site sweep and P2's cascade sweep, whenever a moved fact is named both by an identifier and by
an ordinary word.

---

## 2026-10-20 — A write-set probe must allow the files a new enum variant's exhaustive matches live in
A plan gate that asserts "no tracked file changed outside the write set" (a `git diff --name-only` filtered by an
alternation of allowed paths) reads red when a step adds an enum variant: every exhaustive `match` on that enum gains
an arm, and those files are often outside the step's own list. A must-fail control that plants some other file never
exercises this companion. When a step adds a variant to a public enum, list the files holding its exhaustive matches
(search for `match` on the enum's name) in the probe's alternation, or record them as companions in the scope record
before the gate runs.

Where it applies: phase P4/P5 when a plan's Test Commands carry a write-set probe, and implement when such a probe
reads red on a file that holds only a new match arm.

---

## 2026-10-20 — escher-driver names no engine type, so a driver type cannot hold one
escher-driver depends on blitz-test-harness, dioxus-native-dom, `tracing`, `serde_json` and `png` and on neither blitz-dom nor stylo, so a type it exports cannot carry blitz-dom's `BoundingRect` or read stylo's `Contain` or `Overflow` without a manifest and lockfile change. A plan that types a driver field with an engine type, or reads a computed style as an engine enum inside the driver, should first read the crate's `[dependencies]`. If the manifest is out of scope, the driver holds its own rectangle and reads computed styles through `BaseDocument::resolved_style_value` as closed keyword sets.

Where it applies: phase planning and implement steps that add a public escher-driver type built from engine data.

---

## 2026-10-20 — A count stated in more than one form needs every form in its sweep pattern
The masters state one reader count several ways on the same line: `25 readers`, `by 25 checks`, `by 25`, and in words, `twenty-five checks`. A sweep pattern for the digits beside one noun misses the other forms. A site that matched only on the path beside the count then reads as a path citation, and the count stays stale. Write the pattern for a moved count with every form: the digits before each noun the masters use, `by N`, and the number in words. Extended 2026-10-20: spell the count as the masters do, never as a gate prints it — `99 passed` is a test runner's line, while the masters say `99 unit tests`.

Where it applies: P1's site sweep and P2's cascade sweep, whenever a chunk moves a shared module's reader count or any count the masters also spell out.

---

## 2026-10-19 — A new name that is a prefix of the name it replaced counts the old sites
When a chunk renames a symbol to a shorter name that the old one begins with (`HeldNet` replacing `HeldNetProvider`), a bare grep or sweep pattern for the new name also matches every surviving site of the old one, and a count reads the retired name's sites as the new one's. Bound the new name at its end (`HeldNet\b`) and sweep the old name as its own alternative, so each site is counted once and as what it is.

---

## 2026-10-19 — An evidence time is read, never estimated
A time written into chunk evidence (a run's start or end, a stamp beside a reading) is copied from a recorded event's own stamp or from `date -u` at the moment of writing. An estimated time ahead of the clock is refused by the stamp-ahead hook, and one behind it still misdates the reading.

---

## 2026-10-19 — Provenance is counted by class and span, not by the words beside it
[corrected 2026-10-20: under classify v1.3 an in-line edit beside a standing provenance parenthesis read provenance 0
on every master this wrap edited]
`classify.py check --mode standing` (v1.3) counts a provenance span — a chunk marker as a stamp, a date, a chunk named
by reference, who ruled, what a value was — by its class and span over the whole file: it is new only when the file
adds it more often than it removes it, whatever words stand beside it. An in-line edit next to a standing parenthesis
(a value changed in place, a clause added before it) leaves the parenthesis standing and reads nothing new. Two things
still fail the arm: a new marker, date or who-ruled written anywhere in the body, and a row "cleared" by deleting
standing text, which never clears it. Write the new truth without provenance and put the ratification, the date and
the old value in the sidecar entry.

---

## 2026-10-18 — An atomic read-modify-write that builds on the MSRV and on the host toolchain
`AtomicU64::fetch_update` reads as deprecated on the dev host's toolchain ("renamed to `try_update`"), so under clippy's `-D warnings` it fails the lint leg, while `try_update` is newer than the workspace's MSRV (1.91) and fails the MSRV build. Write the update as a hand `compare_exchange_weak` loop — load, compute, `compare_exchange_weak(current, next, …)`, retry on `Err(actual)` — which builds clean on both; blitz-dom's `VirtualClock::advance` is written that way, its saturating add pinned by a unit test.

---

## 2026-10-18 — A count the plan names may stand in no master
A plan's baseline count is often taken from the previous chunk's gate log or CI run, and that chunk's wrap may never have written it to a master — a wrap that carries counts without re-reading the tallies leaves the masters on an older figure. A site sweep for the plan's own numbers then finds nothing. Before amending a tally, sweep for the masters' latest recorded reading, move the record from that figure, and name the reading in between as skipped.

---

## 2026-10-18 — A sweep pattern's clause in a master's stock wording widens it past its fact
A site-sweep pattern built from a fact's wording can carry a clause the masters also use as stock phrasing for unrelated facts: a CARRY pattern's `observed absent` clause matched 71 unrelated «observed absent» lines across five masters, and a `0 high` alternative matched «600 high». The pattern's count then measures the phrase, not the fact, and every extra row costs a disposition. Anchor such a clause to the fact's own name token (`observed absent: a test naming the builder's merged`) or drop it — a bare stock phrase belongs in no pattern.

---

## 2026-10-17 — A leaf comparer cannot see a count its group's sources do not state
`cascade.py leaves` groups a leaf by the masters its provenance names, and the comparer it spawns is told that a
statement no source states is not its own. `.andromeda/harness/docs/services/escher-driver.md` names architecture alone, yet it
restates test-plan §1's per-file unit-test counts for escher-driver (`73 unit tests (… mcp_tests.rs 11 …)`). A wrap
that moves those counts amends test-plan, and the escher-driver leaf's comparer, reading architecture, raises
nothing. The stale count shows up only as the step-2 sweep's `leaf` row on that file.

Where it applies: a wrap that moves a per-crate test count. Dispose the sweep's `leaf` rows on
`services/escher-driver.md` by hand, and on any other services leaf that restates test-plan text, because no comparer
reaches them. A count pattern that carries the leaf's own spelling (the backticked file names) finds the rows.

---

## 2026-10-16 — Moving Rust items between modules strands two kinds of import
Splitting a module along its seams leaves two imports behind that the compiler only reports one at a time. An import
whose only use is an intra-doc link (`[`VERBS`]` in a doc comment) reads as `unused_imports` to rustc, so clippy
`-D warnings` fails on it, while dropping it breaks the link under rustdoc `-D warnings` — name the target by path
instead (`[`VERBS`](schema::VERBS)`, `[`NAME`](super::NAME)`), or keep the import only where code uses it. And a
`#[cfg(test)]` child module reaches its parent's private `use` imports through `use super::*`: when the code that
needed an import moves out, the parent stops importing it and the tests lose it too, moved item or not — the test
module then names it with its own `use` line.

Where it applies: any split of a Rust file into child or sibling modules, and any test module moved out of line
through `#[path]`; plan the test file's own `use` lines for every name the parent no longer imports, not only for the
moved items.

---

## 2026-10-15 — A saved `cargo build` capture in a run dir holds the project root
A phase or implement step that saves a `cargo build` run's output into its run dir commits the project root's absolute path: cargo's `Compiling {crate} v{version} ({root}/{path})` lines name it. `gate.py hygiene` refuses the file as an in-root host path. Because the path is under the root, `gate.py respell` fixes it, dropping the root prefix and nothing else, and the respell is recorded. Where it applies: any build or test capture kept as evidence. Keep the raw capture in the session scratchpad with its figures in a record, or respell it before the hygiene read. Extended 2026-11-20: a jscpd duplication report written into the chunk's evidence with `--absolute` holds the same in-root paths in its `jscpd-report.json`, and the same `gate.py respell` fixes it before the hygiene read, the report still reading the same figures.

---

## 2026-10-15 — In a master sweep, `flake` reads Nix and `repeated` reads everything
A site-sweep pattern for the flakiness budget built on `flake` matches the Nix `flake` / `flake.nix` sites of the masters — 13 of 14 standing rows at the 2026-10-14-quality-gates wrap — and one built on `repeated` matched 11 master rows, none about the stand-repeat leg. Spell the budget by `flakiness` or `zero-failure`, and the leg by its name `stand-repeat`, and disposition every row that is left.

Where it applies: P1's site sweep and P2's cascade sweep over the masters, whenever a chunk touches the flakiness budget or a repeated run.

---

## 2026-10-15 — `git fetch upstream main` moves FETCH_HEAD; read upstream's head live
`git fetch upstream main` prints `main -> FETCH_HEAD`, which says nothing about whether `upstream/main` names upstream's current head. Before a record states that upstream stands at a commit, read it live with `git ls-remote upstream refs/heads/main` and compare it with `upstream/main` (at 2026-10-14-quality-gates both read `e72650a6`).

Where it applies: a merge-surface read, an upstream-sync take-up, or any claim about upstream's `main` that a later sync will rely on.

---

## 2026-10-14 — An operator gate entry's output survives a context clear; a bare-fired one does not
`gate.py run --operator {n}` writes each entry's whole output to `$TMPDIR/andromeda-gate/{marker}/run-{UTC}/{n}.log`, outside the session and the repository, and that log outlives a pause-clear of the window. So an operator entry whose printed result was lost with the window can be read back from there instead of re-run. An operator entry the operator fires bare — `gate.py hygiene`, say — leaves no such log, and its result then rests only on the word of whoever saw it.

Where it applies: resuming a chunk after a clear. Look in that directory before calling an operator entry's output lost. For an entry whose result must survive, fire it through `gate.py run --operator` rather than bare. Extended 2026-10-18: an earlier wrap's gate log in that directory is also a per-target baseline — pairing its `test result:` lines against a new run's attributes a moved tally to the one target that moved.

---

## 2026-10-13 — An added-line census reads inline test modules too
A plan's security census over the chunk's added engine lines (`git diff … | grep -c '\.expect\('` and its kin) counts every added line, including the `#[cfg(test)]` module inside a source file. A `.expect(…)` in a new inline test therefore reddens the census though no engine line carries one. In inline test modules write `let Some(x) = … else { panic!(…) };` (or an assertion) instead of `.expect`. Then the census reads 0 without a carve-out, and the plans' own note — inline test modules use assertions — holds.

---

## 2026-10-13 — obs-plan words its silent-check census "installs no subscriber"
The census of checks that install no subscriber, read no env var and print nothing (obs-plan §3, the stand bullet) is never called a "silent census" in the master. A site-sweep pattern built on the plan's shorthand "silent census" finds no master row and is refused as an unfired control (`cascade.py sweep` exit 3). Sweep the master's own wording, `installs no subscriber`.

---

## 2026-10-13 — A phase control that reads a scratchpad file lands a host temp path in the run dir
A phase or implement control that records the command it ran, where that command reads a file in the session's scratchpad under the OS temp dir, writes the absolute host path into the committed run dir. `gate.py hygiene` refuses it (`· tmp`), and `gate.py respell` cannot fix it because the path is not under the project root, so the operator pass has to mask it by hand.

Where it applies: authoring a control. Point the recorded command at a file inside the run dir, or record it with the temp prefix already written as `$TMPDIR/…`, so the hygiene read stays clean.

---

## 2026-10-13 — `gate.py run … --operator {n} --dry-run` writes the run dir's gate trail
A dry run of an operator entry is not read-only: it appends to the run dir's `gate-{marker}.json` trail. Once that trail is tracked (after the operator pass's pre-CI commit), a dry run fired before the push entry dirties the tree, and the push entry's own `git diff --quiet` guard then fails. Set the trail aside before the dry run and restore it before the push entry runs, or skip the dry run once the trail is tracked (as measured at escher-0.1.0/chunks/2026-10-12-headless-screenshot/evidence/operator-pass.md, entry 20).

Where it applies: an operator pass whose plan carries a push entry guarded by `git diff --quiet`. Extended 2026-11-26: a real firing of that push entry through `gate.py run --operator` writes the committed trail too, before its own guard reads the tree, so the guard reads red on the tool's write — commit the dirty bookkeeping first and fire the push entry by hand, bare.

---

## 2026-10-13 — The token `screenshot` in the masters mostly names something other than the driver's verb
Before 2026-10-12-headless-screenshot the masters held `screenshot` 32 times, 31 of them the upstream `examples/screenshot.rs` example, the browser's `capture` (`blitz-screenshot-<unix-secs>`) or the `screenshot` Cargo feature. A grep or sweep pattern for the verb reads all of them as the verb. Key a pattern on the verb's own context (`` `screenshot` `` beside `verb`, `--id`, `Outcome::Shot`, `fonts-unavailable`) and disposition every row that names the example, the capture or the feature as a true claim sharing the token (as measured at escher-0.1.0/chunks/2026-10-12-headless-screenshot/report.md, Counts).

Where it applies: a site sweep or a cascade sweep for the `screenshot` verb, its counts or its result fields.

---

## 2026-10-12 — `cascade.py sweep --pattern` is a list option
`--pattern` is a list option: `--pattern A B C` runs the three named patterns, and so does `--pattern A --pattern B --pattern C` — a repeated `--pattern` adds to its list (cascade v1.37) [corrected 2026-11-23: a P1 re-fire with eight repeated `--pattern` flags printed `total (8 patterns)`; the flag kept only the last one in an older stamp]. A re-fire that should run only the patterns whose control never fired names each of them. Read the count line of each pattern the listing prints before trusting a re-fire: the number of patterns run is in its `total (N patterns)` line.

Where it applies: a wrap's P1 site sweep and P2 step-2 sweep, whenever only part of a patterns file is re-fired.

---

## 2026-10-12 — A sweep pattern for a bare count also matches a citation's digits
A pattern for a count such as `\b805\b` matches every master citation whose range holds the same digits (`render.rs:805-812`), so the sweep lists a true claim beside the count it was written for. Anchor a count pattern on the words that state it (`805 passed`, `805 · 0 · 11`, `over 170 result lines`) rather than on the bare number, and when a bare number cannot be avoided, read every row it prints before dispositioning any as the count.

Where it applies: writing `report-patterns.toml` and `cascade-patterns.toml` for a moved test count, re-export count or line count.

Extended 2026-10-19: a count pattern keyed on a target's name followed by a number (`recording\W{0,3}\d+`) also matches a chunk marker that ends in that word followed by a history count («…2026-10-19-session-recording, 73 until…»), so read every row before counting it.

Extended 2026-10-25: a count alternative with no leading word boundary (`6 (test )?files`) also matches inside a longer number or a slice name («the 17 listed s06 files», «86 files»), so open every count alternative with `\b`.

---

## 2026-10-11 — `gh api` refuses a job's log that holds terminal escapes
A CI job log read through `gh api repos/{owner}/{repo}/actions/jobs/{id}/logs` is refused when its text carries terminal escape sequences — and a runner's log usually does (coloured cargo and rustup output) — unless the call passes `--allow-escape-sequences`. Read a failed job's log with that flag (still with `-R` on the fork, per the Tier 1 note), and read the step's failure from the text, never from the refusal: the refusal says nothing about the job.

---

## 2026-10-10 — A grep for a struct literal cannot tell a spread from a full literal
`grep 'TypeName {'` lists every site that opens a literal of a struct and says nothing about how each one closes. A literal that ends with `..base()` or `..Default::default()` compiles unchanged when the struct gains a field; a full literal does not. A sweep that counts the hits and reads them as "closes with a spread, no change needed" is a forecast: before a plan says a set of literals compiles unchanged after a field is added, each hit is read to its closing brace, or the claim is left to the compiler and said so.

Where it applies: any research or plan step that sizes the fallout of a new struct field from a grep — the snapshot model's state struct is the measured case.

---

## 2026-10-10 — A green test run prints no figure the test only formats into its failure message
A size, a count or a list that a test computes and puts only inside an assertion's message never reaches the log of a passing run: the entry's log holds the test's `ok` line and nothing else. A plan that says a reading "is taken from the listed entries' logs" needs an entry that prints the figure on success — or names the instrument that does (a kept measurement script, a one-shot restored mutation that makes the assertion fail and show its message, a run of the binary by hand).

Where it applies: authoring a plan's readings and its Test Commands block — name the producer of every figure the report must state before the gates run.

---

## 2026-10-10 — An Edit that cuts the tail off a line takes the line's terminator with it
On a one-entry-per-line file — the working route, a master record — an Edit whose replacement is empty and whose matched text runs to the end of its line also removes the newline after it, so the next line is joined onto the entry: on the route that is the `↓` separator, and the file still reads plausibly by eye. The route tool says it (`UNPARSED: … entry line carrying ↓ inside it`) and the file is one line short of the count the edit should leave. When cutting freight off the end of a line, carry the newline and the head of the next line in both strings of the Edit, and after any such cut re-run `route.py markerless` and compare the line count before going on.

---

## 2026-10-10 — A hand re-point of a citation can match a longer citation that starts the same
At a wrap's citation sweep a master citation is re-pointed by an anchored replace of its own text, and a citation such as `tests/common/mod.rs:1-4` is also the head of `tests/common/mod.rs:1-40`: a replace keyed on the bare citation matches both, and under replace-all it would write the longer one's digits into a range nobody read. Anchor the replace on the citation plus the character that closes it — `)` or `;` — and after any replace-all search the file for the new text followed by a digit before moving on. The same holds for a single number: `host.rs:35` heads `host.rs:350`.

---

## 2026-10-09 — In the jobs API a step's seconds and conclusion do not say whether a guarded command ran
A workflow step written `a || b` reads `success` whether `b` ran or not, and where `a` succeeds it reads 0 s. So a count of "the steps that call the script" is not a count of the jobs that ran it: the ci-scripts job's PyYAML guard calls the install script only where `import yaml` fails, and on a runner image that already carries PyYAML the script is never reached. What says whether a command ran is the job log — the command's own output is there or it is not.

Finding the step in the jobs listing has its own trap: a `run:` step has no name of its own, so the API names it `Run {the command}` — select it by a word of its command, and an action step by its `name`. Where a plan or a record states how many jobs ran something, take the number from the logs, and name a guarded call separately.

---

## 2026-10-07 — `tracing-subscriber`'s fmt layer: what a span's close record carries, and the builder's order
Read from the locked `tracing` 0.1 and `tracing-subscriber` 0.3 while building a sink that prints closed spans; each of these cost a rework before it was known.

The builder's order is fixed by its types: `with_span_events` exists only while the layer still holds the stock event formatter, so it is called before `event_format`; and when the event formatter is implemented for one field formatter only, `fmt_fields` comes before `event_format` too. The layer's record of a span closing is an event that carries the span's own metadata (`is_span()` reads true) with the span as its explicit parent, and its own fields are `message`, `time.busy` and `time.idle`. A span's fields reach the field formatter without the span's target, so a formatter that judges a field by target has to store the fields and judge them when the close record arrives; the default `add_fields` also puts a space between two recordings, which a stored form has to override.

Two spellings follow from how a value is recorded: a `&str` recorded on a span or an event prints Debug-quoted and a `format_args!` message prints bare, hence `message="close"` on a span's line beside a bare message on an event's. And the span macros take field names as literal tokens, so a `const` table cannot name them: a macro that takes the list once and emits both the span and the table is how the names are stated in one place.

---

## 2026-10-07 — A fork CI run with one job still open is not green, and how to read and re-run a hung job
A run is the witness of a gate only when its conclusion reads `verdict: green`. A run whose other jobs all read `success` while one is still open reads `in progress`, however long it has stood: fifteen of sixteen is not the acceptance, and it is never recorded as one.

`ci.py conclusion --wait` names the oldest running job and its age, not the step that job is in, so a hang looks the same as a slow build until the bound fires. When a wait returns `in progress` with no failed job, read the open job's steps (`gh run view {run} -R {fork} --json jobs`) before waiting again: a step that normally takes seconds and has stood for minutes is the hang. `gh run cancel {run}` on a run whose only open job is the hung one keeps every concluded job's result, and `gh run rerun {run} --job {databaseId}` then re-runs that job alone as a new attempt of the same run, which the conclusion read counts as one run on the same commit. Bound the re-runs before starting: stop after a second hang in the same step.

A job log fetched with `gh run view --log` carries its colour codes as literal text — `^[[1m` between `Running` and the test target's path — not as escape bytes, so a parser that strips ANSI escapes leaves them in and a pattern anchored on `Running tests/` finds nothing. Extended 2026-10-10: the Windows job prints the path with a backslash, `tests\{name}.rs`, so a `/`-only pattern misses that job even with the colour codes handled — count cargo lines in a CI log only with a pattern that has first matched a known positive from that same log, such as the bare target name.

---

## 2026-10-07 — `$TMPDIR` is unset in the Bash tool's shell on this host
A redirect to `$TMPDIR/x.log` expands to `/x.log` and fails with "Permission denied", and the command before it in the pipeline still runs — its exit then reads as a failure of the thing being measured. Write scratch output to the session's scratchpad directory by its full path. The gate tool's printed `$TMPDIR/andromeda-gate/…` names the OS temp dir (`tempfile.gettempdir()`), not the shell variable.

---

## 2026-10-07 — A per-crate `cargo clippy` is not the CI lint leg
`cargo clippy -p {crate} -- -D warnings`, with or without `--all-targets`, builds blitz-dom under that one crate's feature set, and a crate that does not turn on blitz-dom's `file-input` feature gets a `needless_return` in blitz-dom's library code: the `return` stands just before a block gated on that feature, so with the feature off it is the function's last statement. The CI form, `cargo clippy --workspace --locked -- -D warnings`, unifies features across the workspace, turns `file-input` on and is green — an upstream lint that is nobody's red. To lint a chunk's new code the way CI will, run the leg itself (`bash .github/scripts/ci-leg.sh clippy`, or `fast`); for a quick compile check of one crate use `cargo test -p {crate} --locked`. A per-crate clippy run is a different check, and its failure says nothing about the gate. [corrected 2026-10-07: the cause is the feature set, not `--all-targets` or test code — the same red reads without `--all-targets`, and blitz-dom alone lints clean with `file-input` on]

---

## 2026-10-07 — A sed or grep address that ends at an item's name also selects every item whose name opens with it
A gate that lifts one function or constant out of a file by its opening line — `sed -n '/^fn controls/,/^}/p'` — lifts every item whose name starts the same way: the table `controls` and the test `controls_lie_inside_the_viewport` both match, and the comparison built on it reads red on a correct tree. Close the name with the character that follows it in the source (`fn controls(`, `const INPUT_NAMES:`), and sweep the file for other items opening with the same word before trusting the address. A control built with the same open address proves nothing here: it carries the extra item on both sides and compares equal, so plant the control's difference in the item the gate is for and check that the gate's line count is the item's own.

---

## 2026-10-07 — `str::escape_debug` and `{:?}` on a `str` do not escape alike
Both escape a `"`, a backslash, a line break and a tab, so they read as interchangeable — but `escape_debug` also backslash-escapes an apostrophe (`it's` becomes `it\'s`) and leaves a combining mark in mid-string bare, while the `Debug` form (`{:?}`) writes the apostrophe as it is and escapes the mark. Text that an agent or a person reads — the snapshot's text form, a diff, a CLI's output — wants the `Debug` form.

When a plan names one of the two and its research names the other, nothing has been decided yet: run both on a string holding an apostrophe before writing the code, and say in the plan which one the design means.

See: `.andromeda/harness/docs/services/dioxus-native-dom.md` (the snapshot text bullet)

---

## 2026-10-06 — A case-insensitive grep for an upper-case acronym matches inside ordinary words
A licence or protocol acronym searched with `grep -i` matches inside common words: `-i 'MPL'` hits every "example", so a per-master site count reads dozens where the acronym itself occurs once or not at all. Sweep for an acronym case-sensitively with word boundaries (`grep -E '\bMPL\b'`), and when an `-i` count looks large, read a few hits before trusting it.

---

## 2026-10-06 — Committed run-dir and evidence text must not spell a host temp path, even as prose
The hygiene read (`gate.py hygiene`) refuses any committed run-dir or evidence file whose text holds an absolute host path, and a temp-dir path counts even inside an explanatory sentence: a phase extract that named the Claude Code session's temp-folder prefix literally, to say the README must not contain it, was refused at the pre-CI commit. When such a file has to talk about a host path, describe it in words ("the session temp-dir prefix") or write it repo-relative, and run the hygiene read before the commit.

---

## 2026-10-06 — A presentation guard that diffs grepped source lines must strip leading whitespace
A gate that proves "no class / style / author-id change" by grepping those lines from the base and the working tree and diffing them reads RED on a re-nest alone: un-nesting an element by one level shifts its `class:` line's indentation while the expression stays byte-identical. The guard's intent is the attribute text, not the indentation — so pipe both grepped sides through `sed 's/^[[:space:]]*//'` before the diff (a CSS-block comparison, whose indentation is content, stays exact). When authoring the guard, add a re-nest control beside the changed-value controls.

---

## 2026-10-06 — Inside a Bash tool call `grep` is ugrep, and a long bounded repetition can print nothing
Inside a Bash tool call `grep` is a shell function that runs Claude Code's embedded ugrep; the host's own `/usr/bin/grep` is GNU grep, and `command grep` reaches it [corrected 2026-10-07: this entry said the host's grep is ugrep — measured, `type grep` reads "grep is a function", bare `grep --version` reads ugrep 7.8.4, `command grep --version` and `/usr/bin/grep --version` read GNU grep 3.12]. A pattern carrying a long bounded repetition — a context window like `.{0,200}` around the match — exceeds ugrep's complexity limit: the error goes to stderr, and in a call that pipes or alternates several patterns stdout stays empty, which reads exactly like zero hits. Two site sweeps over the masters returned nothing that way while the same patterns in Python found four sites. For a site sweep or an absence claim, use Python's `re` (print a window around `match.start()`), or keep ugrep patterns free of long `{m,n}` counts, and read stderr before trusting an empty result.

---

## 2026-10-06 — A grep hit seen through a clipped view is not read
The `.andromeda/` masters carry lines of 1–5 KB, so a grep row viewed through `cut -c1-N`, `head -c` or a truncating tool shows a few hundred characters of a line whose fact may sit thousands of characters further in. A report that calls such a hit "unrelated" or claims "no master states X" from the clipped view is guessing; the hit is read at its match offset (a script printing a window around `match.start()`, or `cascade.py window --at`) before it is dispositioned. Absence and caught-all claims carry the full hit list, each row with its offset and its disposition.

---

## 2026-10-06 — Grepping `agent-run` also finds the cold-agent marker and "agent-runnable"
A fixed-string grep or sweep pattern `agent-run` matches inside the chunk marker `cold-agent-run-pipe` (every evidence path and sidecar citation under it) and the prose word "agent-runnable". So a hit count of the agent-run contract's sites overcounts. Anchor the pattern on the contract's own forms (`scripts/agent-run`, `target/agent-run`, `agent-run contract`) or read every row before counting it as a site.

Extended 2026-10-27: a file-citation pattern on a bare file name (`lint\.rs:\d+`) also matches every citation of a file whose name ends in it (`stand_lint.rs:`), so anchor it on the path's directory (`src/lint\.rs:`).

---

## 2026-10-06 — A probe's write-up claims only what the probe read
A probe that reads an attribute and a selector match says nothing about a third consumer of the same attribute. blitz-dom reads `disabled` two ways — presence for the element state, `:disabled` and click targeting, a parsed bool for focusability — so a probe that saw `disabled="false"` match `:disabled` did not show the control leaving the focus order, yet the evidence file, the implement report, the operator question and the regression test's doc comment all said it did; two drift detectors reading the cited source caught it at the wrap. When a write-up names a mechanism, either the probe measures it or the sentence cites the code line that decides it — and a claim about one consumer of an attribute is not a claim about the others.

---

## 2026-10-06 — The rustfmt write hook leaves a crate root unformatted when its module files do not exist yet
The PostToolUse hook formats each file as it is written, but rustfmt resolves `mod` declarations: a new crate's `lib.rs` written before its `format.rs` / `panic.rs` exist fails to resolve its modules and is left as written, while the module files written after it are formatted. The miss surfaces only at the `fast` leg's `cargo fmt --check`. When creating a crate, write the module files first, or run `cargo fmt -p {crate}` once the burst of writes is done. Extended 2026-10-06: an edit made through a Bash script (`python`, `sed`) never fires the hook at all — write Rust through the Write/Edit tools, or run `cargo fmt --all` after a scripted edit.

---

## 2026-10-06 — The Bash guard's heredoc arm reads a payload's prose too
The guard's `cat`/`tee`-heredoc match is a token match over the whole command text, so a heredoc PIPED into a tool — an evolve append, an inline python script — is refused when its payload's prose quotes the guarded shell form: the record's text trips it, not the command. When a payload must mention the guarded form, describe it in words instead of quoting it. The two guard rules themselves — a heredoc with a file target, a `cd` that moves the working directory — are in `.andromeda/harness/rules/host-linux.md`. [corrected 2026-10-10: trimmed to the one fact the host rule file lacks — that file has carried both rules on every turn since 2026-10-07, and the match over payload prose read true in the guard's source on 2026-10-09]

---

## 2026-10-05 — A chunk that moves cited source lines stales the masters' file:line citations
The spec masters cite code as `file:line` throughout. A chunk that inserts or removes lines in a cited file — a profile stanza in `Cargo.toml`, a guard in a workflow, a rewritten `ci.yml` — leaves every citation past the edit pointing at the wrong line, and no drift detector sees it: the detectors read the chunk report alone, and the report carries no map of moved lines. The first such chunk on escher left 114 stale citations across five masters.

The wrap's citation sweep owns the repair: it opens the wrap's reconcile phase, re-points the digits of every citation whose cited line moved, and lists each row it leaves to a read — which is read at the cited lines and dispositioned before the drift fan-out. Re-point no citation by hand outside a row the sweep lists. [corrected 2026-10-10: this entry told a wrap to grep the masters and re-point by hand — the sweep, first written on escher at the 2026-10-09-audit-corrections-agent-surfaces wrap, does it at every chunk wrap]

---

## 2026-10-05 — Count from the listing you just read, never from the plan's forecast
A plan's implementation notes often predict a count ("one cache per compiling job, 6 + 4 = 10"). When an evidence record states the measured figure, take it from the tool output read at that moment and count it there; a number carried over from the plan's forecast survives into the record looking measured. On escher the operator-pass evidence first recorded the plan's 10 caches where `gh cache list` listed 11 + 1, caught only when the report re-counted the listing. If the measurement disagrees with the forecast, record both and name the forecast as disproved.

---

## 2026-10-05 — A secret probe over a record that quotes the probe matches itself
A credential or secret grep run over an evidence record (`grep -ciE 'token=|password=|…'` expecting `0`) counts its own pattern when that record lists the probe's command verbatim — a self-match, never a leaked secret. A plan that asks the record to copy "every gate run verbatim" and also runs a secret probe over the same record is jointly unsatisfiable for the probe's own line.

When a record must name such a probe, cite where its command lives (the plan's Test Commands entry) instead of copying the pattern; when authoring a plan, keep the probe's pattern out of the files it scans. Read the hit before treating a non-zero count as a leak.

---

## Entry format

Each entry follows this structure:

```
## {ISO-date} — {short title}
{1-3 paragraphs describing what was learned, why it matters, and where it applies. Reference specific files or documented decisions when relevant.}

See: `.andromeda/harness/docs/services/{service}.md` (or similar cross-reference)
```

## Tier classification

This file is **Tier 3 — on-demand**. Claude reads it when explicitly needed (debugging, planning, reviewing patterns), not at session start.

Other tiers:
- **Tier 1** (always loaded) — universal safety rules in `AGENTS.md` `USER:session-learnings` section (critical, short)
- **Tier 2** (path-triggered) — directives in `.andromeda/harness/rules/*.md` `## Session Additions` sections (loaded when matching files touched)
- **Tier 3** (on-demand) — this file (detailed reference, lazy-read)

wrap-session classifies each learning into its tier automatically during curation (per its curation-tier-decision contract).

## Promotion

When this file grows beyond ~200 lines, `/wrap-session` suggests promoting some entries to topic-specific files (e.g., `.andromeda/harness/docs/services/{service}.md` if the learning is about a specific service). Promotion is a user action, not automatic — wrap-session never moves entries without approval.

## Demotion from AGENTS.md

If `AGENTS.md` `USER:session-learnings` section gets too large (≥ 180 lines total AGENTS.md), wrap-session suggests promoting old Tier 1 entries down to this file (Tier 3) to keep AGENTS.md within size budget. This is also a user action.

## Overflow from `.andromeda/harness/rules/a11y.md`
- 2026-10-06: On the dev host the AT-SPI bus reads `IsEnabled` false, so AccessKit's `update_if_active` never runs the tree build in a windowed boot — a windowed smoke proves the boot only; prove tree output headlessly through `Document::accessibility_tree`, and leave the bus flag alone (the operator's desktop state).

## Overflow from `.andromeda/harness/rules/host-linux.md`
- 2026-10-13: `escher-session` refuses a state directory whose socket path passes 94 bytes (`state-dir-too-long`, exit 3), and the session scratchpad's absolute path is already over it — give a manual driver run a relative `target/tmp/{name}` directory, as the session checks do. Extended 2026-11-13: `gate.py control`'s clone root under `~/.cache/andromeda-control/` passes it too, so `fast` reads red in place there — control a `.github/scripts` change by a narrower entry or a hand control.
- 2026-10-20: A whole-tree `grep -rn` from the repository root walks `target/` and runs past the Bash tool's 120 s limit — search tracked files with `git grep`, which answers at once. Extended 2026-11-18: `git grep` reads tracked files alone, so a count taken before a new file is committed misses it — add `--untracked`. Extended 2026-11-24: with no pathspec it also reads the store's `.andromeda/db/log/*.ndjson` journals and the docs, which name tokens in prose (104 KB of hits for a test name with 0 in code) — a claim about code takes `-- packages tests examples`.
- 2026-10-27: `rerere.enabled` is on for this checkout, so a cherry-pick's conflict resolutions land in the shared `.git/rr-cache` and replay on later picks — run every trial or take cherry-pick of an upstream sync as `git -c rerere.enabled=false cherry-pick …`. Extended 2026-11-19: `git apply --3way` during a merge records rerere preimages too — run it under the same `-c rerere.enabled=false`, and clear what it left with `git rerere clear`.
- 2026-11-08: A Python edit script that writes a backslash-escaped quote (`\"`) into Rust source carries it in a raw string `r'…'`, or the edit goes through the Edit tool — a plain Python string turns `\"` into `"` with no error, so a Rust `r#"…"#` expectation changes silently and its test reads red.

## Overflow from `.andromeda/harness/rules/observability.md`
- 2026-10-06: With the workspace's tracing 0.1.44, `tracing::error!(target: "…", a.b = x, "msg")` does not parse dotted field names (local macro ambiguity) and rejects string-literal keys — write `tracing::event!(target: "…", tracing::Level::ERROR, { a.b = x }, "msg")`.

## Overflow from `.andromeda/harness/rules/security.md`
- 2026-10-15: A listener or env read that only a test makes — served by no binary, reached by no caller — is no crossing and not the founder's call, yet it is registered as test-only in arch §Occupied Resources and the security plan's environment values before it lands, as `PAINT_TREE_BENCH_HTML` and `CARGO_TARGET_TMPDIR` are (the operator's answer, 2026-10-15).

## Overflow from `.andromeda/harness/rules/testing.md`
- 2026-10-06: In a `.github/scripts` unittest file, never give a helper method a `test_` prefix — `unittest` collects it as a test case; name helpers without it and check the run's `Ran N tests` against the cases written.
- 2026-10-09: In a hand mutation control, save the file's bytes before the mutation, restore by writing them back and compare sha256 — a restore made by a second edit can miss without an error — and run the restore check before taking the green reading, never after.
- 2026-10-09: Count the result lines of a red `cargo test` run only under `--no-fail-fast` — by default cargo stops at the first failing target, so a red run prints fewer result lines than a green one and the two counts are not comparable.
- 2026-10-31: `harness.center_of` on an inline element reads no box, so a pointer helper built on it misses — read the element's client rect instead.
- 2026-10-31: `git grep -l -F 'mod fixtures;'` over `tests/blitz-tests/tests/*.rs` reads one more than the checks, each shared module's doc comment naming the line — count declarers anchored, `-E '^mod fixtures;'`.
- 2026-11-01: When a take extends a trait with a defaulted method, sweep the trait's implementers for a wrapper: the default compiles through it silently and swallows the fix, and no gate reads that.
- 2026-11-01: A probe of a panic can read green because its input never reaches the path: assert the fixture's precondition first, in each case (focus by `Tab`, where a click does not focus the control).
- 2026-11-14: To plant a panicking handler in a Dioxus fixture, write a plain function that panics and pass it by name — an `onclick` closure whose whole body is `panic!` has type `!`, which fails `SpawnIfAsync` and does not compile.
- 2026-11-16: `rust-code-analysis-cli` names its per-file output by the file's basename, so two measured files of one name (`blitz-dom/src/layout_reason.rs` and the blitz-tests target `layout_reason.rs`) overwrite each other — key the complexity measure on each file's full path.
- 2026-11-19: A check written over a path just measured pins the measured value, never the value the path should give — a check asserting the expected behaviour reads red against the measurement; record the surprise beside the check and pin the literal.
- 2026-11-21: A kept check read back by `Check::from_bytes` gives each call's arguments in name order (serde_json's map), not the schema order the file writes — compare read-back arguments by name, and pin the file's order from its text.
- 2026-10-06: Never drive a stand or harness check with a deleting or other platform-bound key through the harness's `press` — the editor's `Key::Backspace` arm is compiled out on macOS (the delete arrives there as an Apple standard key binding, which `press` does not send; `Harness::apple_keybinding` does, and the driver's `press backspace` adds it on macOS), so a bare press does nothing on the macOS CI leg while the Linux host reads green; prove a state change with clicks and typed characters — the one deleting-key check is `stand_act_keys`, through the driver — and read the `#[cfg]` lines above a `match` arm before trusting a grep hit of it on every platform. [corrected 2026-10-07: the harness synthesizes the binding since `apple_keybinding`, and the driver's backspace deletes on the macOS CI leg]
- 2026-10-07: In a hand-built blitz-dom unit test create elements with `qual_name!("div", html)` — the one-argument `qual_name!("div")` gives an element in no namespace, which the default stylesheet's type selectors do not match, so `body` and `div` lay out inline and a fixture that needs block layout (an anonymous block, a box with a height) builds none without failing; assert the layout condition the test rests on before the behaviour.
- 2026-10-10: A script that attributes `cargo test` results to a test target runs cargo with stderr merged into stdout and parses the one stream — `Running tests/{name}.rs` is stderr and the `test … ok|FAILED` lines stdout, so two captured streams attribute nothing; print one mutation's per-target table before the full batch.
- 2026-10-10: Before calling a standing check unaffected by a change to data it could pin — a row of `escher_driver::VERBS`, what a verb does to a control — search `tests/` and `examples/*/tests/` for the table's name and for the call builders (`type_into`, `click`, `press`): a check that reads the table back or pins the old behaviour is on no plan's files-to-modify list and turns red at the first full gate pass. Extended 2026-10-18: search the owning crate's own `src/` too — an inline `#[cfg(test)]` module beside the table (a JSON writer's or a self-description's) can pin its length. Extended 2026-10-25: a change to the stand's control set also reaches pins that name no id — a control count (`checked.len()`), a per-task lint finding count and `stand_requirement_sweep`'s `include_str!` source table — so search for what they count, not only for the ids.
- 2026-10-15: In a contract test whose expected total follows from a table the test itself holds (expectations per app, steps per case), assert the table's computed sum, never a hand-typed literal beside it — a literal drifts from its own table and reads red against a correct implementation.
- 2026-10-19: Code compiled only off unix is unverified on this linux host until a non-unix build reads it — after adding or moving a `#[cfg(unix)]` gate (a file-wide `#![cfg(unix)]` split into per-item gates included), have a non-unix build read it before the chunk is called done — this host cannot build `cargo check --tests --locked --target x86_64-pc-windows-gnu -p {crate}` (aws-lc-sys needs `x86_64-w64-mingw32-gcc`), so the witness is the CI windows job's own log, read only after its `Compiling blitz-tests v` line is seen (else the log is unread and its zero is no reading) and counted for the warning or error the gate concerns: a helper left calling a gated item compiles here and breaks only the windows job, and `cfg_attr(…, allow(dead_code))` cannot excuse a call to an item configured out. [corrected 2026-11-26: the local windows check cannot build on this host — the CI windows job-log read is the witness]
- 2026-11-07: A regression test ported from upstream across a dependency's major version is a fix's witness only once it reads red with the fix reverted — the other version's scheduling can keep its input off the path — so run it against the unfixed code before naming it the witness, and name a test that does read red where it does not.
- 2026-11-09: When a test joins a check file whose tests the masters or leaves name by ordinal (`host_log`'s fourth test), append it after the named ones or sweep the ordinal phrasings too — an insertion above shifts every later ordinal, and a sweep keyed on test names and counts reads none of them.
- 2026-11-13: A control that deletes a loop's advance statement (a `while let` walk's step to the parent) never ends, so the test binary hangs rather than reading red — neutralise the step to the loop's exit (assign `None`) instead, and the control reads the walk's stop red in seconds.
- 2026-11-14: A control for a font-family reading removes nothing from a one-font context — on a font collection holding one font, fontique's fallback reaches that font for every generic family, registered or not, so removing a family's registration reads green; make the red control a font context holding other fonts (the host's system fonts), where the family leaves the bundled face.
- 2026-11-14: In a `gate.py control` file a control's `case` names the test function alone — never prefixed by its test binary's or target's id. Extended 2026-11-16: its `holds` needs every named case to read failed, so a control names only the case its edit reddens — a second named case that still passes reads INDETERMINATE. Extended 2026-11-18: its case reader knows nextest, libtest, pytest and, since `gate v1.38`, unittest result lines, so a control on the `ci-scripts` leg reads its named case itself. [corrected 2026-11-22: at v1.38 both `ci-scripts` controls of 2026-11-21-dependency-and-ci-debts read `holds` on unittest cases (its `evidence/control-1.txt`); the INDETERMINATE «no result line» reading was an older gate's]
- 2026-11-14: The Integration bullet's counts are stale — it reads «36 readers» of `session_common` and «32 checks» sharing `fixtures`, while the anchored `git grep -l -E '^mod session_common;'` and `'^mod fixtures;'` over `tests/blitz-tests/tests` read 38 and 35 — count the declarers before citing either figure.
- 2026-11-19: A blitz-tests target installs no tracing subscriber and blitz-dom's `tracing` feature is off in it, so `RUST_LOG=trace` prints nothing from the engine there — locate an engine-side failure with temporary prints, restoring each instrumented file by its saved bytes and comparing sha256 before the green reading.
- 2026-11-20: A change of the driver's node-key or diff-reading count also sweeps escher-driver's `describe.rs` inline `counts` array and `stand_diff.rs`'s hand-written per-reading list — a sweep on `NODE_FIELDS` or `Reading::ALL` by name reaches neither. Extended 2026-11-24: a change of the verb count also sweeps the literal `assert_eq!(VERBS.len(), …)` pins in the stand and seven_guis checks — a sweep on the count's words («fifteen», «eleven») reaches none of them.
- 2026-11-22: Any cargo run on the shared `target/` without `SKIA_BINARIES_URL` — a plain `cargo build`, an editor's cargo, a sweep's keep run — re-runs skia-bindings' build script (`rerun-if-env-changed`) back to its https fetch and rebuilds its dependents, so a `FROM: file://` reading of a skia-bindings build output is the last run's alone — read it straight after the leg that exported the variable, and name the run that unset it from Cargo's `run-build-script` fingerprint, never from a process census.
- 2026-11-23: While an editor's cargo (rust-analyzer's `cargo check --workspace`) runs on the shared `target/`, cargo can read a crate `Fresh` against sources just edited, so a test reads the pre-edit code — a re-run or a `touch` does not clear it and `cargo clean -p {crate}` does; a red that holds after an edit is first re-read after that clean, never taken as the edit's verdict.
- 2026-11-25: A change of the driver's fixed program text — a verb's help, a cause's meaning — sweeps its pins by the text's opening clause, never its new words: a pin may hold the whole old text (`schema_tests.rs`, `refusal.rs`'s unit test) or a prefix read by `contains` (`json_tests.rs`), and a grep for the changed words finds neither.

## Overflow from `.andromeda/harness/rules/verification-harness.md`
- 2026-10-06: A boot smoke bounded by `timeout N` exits 124 when the stand stays up, but the Andromeda gate tool reads any entry exit 124 or 137 as its own bound firing (`timeout`), so `expect = ['exit 124']` never reads green — author the entry so its own exit is 0 on the stay-up case, or drive it by hand and record its exit and atoms under the chunk's `evidence/`.
- 2026-10-31: State what a CI job did from that job's own log on both runs — a step's `completed · skipped` or `success`, the runner image and agent versions, a `df` line — never from the workflow YAML or one failing run: an `if:` can name no row that runs, and two jobs of one run can stand on different images.

## Overflow from `AGENTS.md (USER:product-learnings)`
- 2026-10-05: This checkout carries an `upstream` remote (DioxusLabs/blitz) and no `gh repo set-default`, so a bare `gh run` / `gh cache` / `gh api` call reads upstream — on every read of the fork pass `-R Turbolet85/escher` to `gh run` and `gh cache`, give the repo positionally to `gh repo view Turbolet85/escher`, and write it into `gh api`'s path (`repos/Turbolet85/escher/…`), which takes no `-R`. (confidence 0.8) [corrected 2026-11-22: `gh repo view` takes `[<repository>]` and `gh api` lists no `-R`]
- 2026-10-10: A per-crate `cargo clippy -p {crate} -- -D warnings` is not the lint leg and reads red in blitz-dom outside any change (its `file-input` feature is off) — lint with `bash .github/scripts/ci-leg.sh clippy`, compile-check one crate with `cargo test -p {crate} --locked`. (confidence 0.9) Extended 2026-10-15: a per-package build or test (`-p escher-driver`, `-p seven_guis`) also warns blitz-paint's `variant Intrinsic is never constructed` under that feature set — not the change's defect.
- 2026-10-10: At a wrap's route-resolve every open finding the chunk report leaves unowned — a defect, a CI gap, a bound that does not hold, a measured fact, an open question — gets a route owner without a halt for placement (work to do a `CARRY:` on the entry ahead of the first work that needs it, observe-only a `WATCH:`), and the handoff says where each landed; an upstreamable flag stays in the handoff. (confidence 0.9) Extended 2026-10-18: a check owed on code the chunk changed goes on the earliest markerless entry that can take it, not the catch-all «Quality gates».
- 2026-10-10: At a wrap's Validate a boundary widening is never resolved without a halt, even when the founder's answer is already recorded or relayed — stop on one card that cites his recorded word and lists the proposals it covers by document, put any rule that rides the ruling on the same card in full, and wait for one confirm before any apply. (confidence 0.7) Extended 2026-11-17: the card lists only the operations that word itself covers; one that reaches past it is its own question in the same halt.
- 2026-10-13: Write a founder's word only as he gave it — his chosen label verbatim, in its own script (Cyrillic stays Cyrillic) — never a relay's transliteration of it, in any file a skill writes, a run-dir relay copy included. (confidence 0.7) Extended 2026-10-31: a master body takes none of his words and no `by the founder ({date})`, only the bare `ratified` — the words go in the sidecar entry, and a wrap's `· as:` direction says so. Extended 2026-11-01: the operator's reading of his fork text is entered as the operator's, never as a new word of his.
- 2026-10-16: A wrap holds its chunk's tree from P1 to its commit — an edit to a file the scope read counts (`.gitignore` included) made after P1 moves the new-text listing and halts the wrap, so it lands with a later chunk, before that wrap's P1. (confidence 0.8)
- 2026-10-18: The operator pass's pre-CI commit, a merge commit included, takes exactly the subject `chore({marker}): operator pre-CI commit…` with nothing between the scope and those words — the wrap's tools find the chunk's base by that fixed string and fall back to HEAD when it is absent. (confidence 0.8)
- 2026-10-24: Since the masters were split into bodies and `.andromeda/{doc}-detail/` category files, `cascade.py sweep` (cascade v1.16), `cascade.py leaves`' leaf deltas and `cites.py` (cites v1.5) read each body and its category files, so their rows and controls cover the whole set; a tool stamped older reads the bodies alone — check the stamp before trusting a zero there. (confidence 0.7) [corrected 2026-10-24: this wrap's sweep, leaf deltas and citation sweep each read category-file lines]
- 2026-11-14: Fire `/andromeda-implement` only once the plan's P5 card holds the operator's recorded word — the chunk's capability claim is phase P5.4's, so a run ahead of it has `matrix.py implement` refused (`chunk null — claim first`) and a second run must write the ref. (confidence 0.8)
- 2026-11-16: Never push to answer a CI red while that run is still going — a push cancels it and hides its later reds (`ci.py conclusion` stops at the first failed check); wait until it completes, read every failed job, and fix all its reds in one commit. (confidence 1.0)
- 2026-11-18: A docs leaf states no per-file test count — it retells the code, no master states it, so it goes stale at the next split where no leaf comparer can see it; name the tests, never count them per file. (confidence 0.7) Extended 2026-11-18: nor a CI leg's membership — `ci-leg.sh` holds it, so a leaf neither lists a leg's files nor says a test is outside a leg. Extended 2026-11-24: a comparer's finding whose leaf-text keeps such a count re-pins it — read every finding against the report's moved counts and decline one that does.
- 2026-11-23: When a wrap's row sets only rescope a claim and every `rows-land` dry run prints `patterns: none`, still sweep the claim's old phrasings from the wrap's own `cascade-patterns.toml` — the pickers and proposers left two test-plan rows stating it flat in their `why`, and only that sweep caught them and fed the leaf comparers their swept lines. (confidence 0.7) Extended 2026-11-26: run that sweep before the answer card, so the card lists every row it finds.
- 2026-11-24: A guard hook's refusal of a write the step needs is a stop: tell the operator what was refused and why the step needs it, and never route the same write around the guard by a script, another path or another tool — only a call whose form the guard itself names is re-issued. (confidence 0.7)
- 2026-11-24: Once the operator pre-CI commit stands in HEAD, a fix the pass needs lands as a fix commit inside the operator pass, recorded in `evidence/operator-pass.md` and carried by the wrap's report close — `/andromeda-phase`'s pending guard refuses a plan revision then, and the guard stands. (confidence 0.8)
