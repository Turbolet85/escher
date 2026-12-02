# Playbook Gaps — escher

Tracked log of missing Project Overseer playbook guidance or recurring operational friction.
Keep every entry host-sterile (no host paths, usernames, or secrets) and concise (2-3 lines max).

## Entry Format
- `YYYY-MM-DD · chunk · situation · playbook_gap`

## Pruning Cadence
- Operator reviews and prunes this log when entries exceed 20 or at version close, folding validated fixes into `/andromeda-adapt`, skills, or contracts.

## Entries
- 2026-12-02 · 2026-12-02-the-drag-verb · Phase planned raw cargo clippy --workspace --all-targets as Gate 2 instead of the repo CI clippy leg (ci-leg.sh clippy), triggering a --keep-tree replan on pre-existing host clippy lints in untouched crates · Playbook Plan Review should cross-check planned lint gates against the repository CI script before approving phase plans.
- 2026-12-02 · 2026-12-02-the-drag-verb · Wrap rec.py rows-union exited 3 after prep-fanout --stage pick skipped a zero-fact master, requiring manual union assembly from pick outputs before propose · Playbook and wrap tooling should document zero-fact master union fallback until rec.py rows-union tolerates skipped masters.
- 2026-12-02 · 2026-12-02-the-drag-verb · After chunk wrap completed, brief.py build still auto-included the stale resolved escalation.json and rescue-packet.md from the earlier surfaced implement run, spending 4.6 KB of the 24 KB brief budget and clipping agents and rulings · brief.py should ignore escalations whose chunk is already complete or superseded by a newer green/done run.
