# Migrated Pipeline Meta-Learnings

Extracted from v3 `CLAUDE.md` `USER:session-learnings` during v3 -> v4 migration.
These items describe pipeline/harness behavior rather than product invariants.

- 2026-10-07: Inside a Bash tool call `grep` is a shell function running Claude Code's embedded ugrep (`/usr/bin/grep` is GNU grep), and a pattern with a long bounded repetition (a `.{0,200}` context window) exceeds ugrep's complexity limit and leaves stdout empty — use `command grep` or Python's `re`, never read an empty grep as an absence, and read stderr first (detail in `.claude/docs/session-learnings.md`). (confidence 0.7) [corrected 2026-10-07: the host's grep is GNU; the function is the tool's]
- 2026-10-18: A P4 fork whose options each change engine behaviour for every document with no ruling behind it is the founder's, asked as a dialog the overseer relays; how far a fix he already ruled reaches inside his principle, and the consequences of his answers, are the operator's — when unsure whose a fork is, ask the operator rather than route it to the founder. (confidence 0.9)
