# NTV reliable local agent workflows

## Current release

NTV 0.11.0 (2026-12-25) is for several people and agents on one project,
without branches or pull requests: everybody saves, NTV combines it, and what
breaks the project's check stays with whoever made it until it is fixed
([docs/working-together.md](docs/working-together.md)). People work on their
own computers through a folder on a server they can reach with SSH; `.env` and
other private files stay with each of them.

Before it: NTV 0.10.0 (2026-12-25) backs up, restores and syncs files and projects of any
size; before, a backup stopped at 128 MiB a file and 512 MiB in all.

Before it: NTV 0.9.1 (2026-12-23) was a release with fixes only: one answer about a
project's data directory, no failed-looking result for a change that happened,
and backups that are tried again.

Before it: NTV 0.9.0 (2026-12-23) added `ntv sync`: the owner's projects on more than one
of their computers, through a folder on their own server over SSH
([docs/sync.md](docs/sync.md)). It stops when both sides have new saves.
Store format 5 is unchanged.

Before it: NTV 0.8 on store format 5 (0.8.2 installed 2026-11-17). Everyday use is `ntv start`, `ntv save`, `ntv status`,
`ntv undo`/`ntv redo`, `ntv history`, `ntv diff` and `ntv restore`; at a
terminal they ask before rewriting files. `ntv read` and `ntv search` answer
from the last save, not from unsaved edits. `ntv restore SAVE --to DIR` makes a
plain copy of the files, not a project. No earlier release is kept for
rollback (owner direction, 2026-11-16): problems are fixed forward. What each
release changed is in [docs/releases/](docs/releases/README.md); the
paragraph below is the 0.7.0 summary, kept as written.

NTV 0.7.0 (2026-10-20) introduces store format 5: each save stores only the
folders that changed, so saves grow with the change rather than the project,
one-file undo and redo take about a quarter second on 10,000 files, and saves
record file permissions, which undo, redo, restore and export bring back
(never more open than `755`). Existing projects stay on format 4 until the
owner runs `ntv admin upgrade`; a tested script rolls an upgraded project back
to 0.6.9 without losing a file (historical: that rollback path was retired
on 2026-11-16 with the retained releases). The NTV and Another Launcher projects are
upgraded. 0.6.9 (2026-10-20) added the review queue: `ntv review` lists finished
work with its intent, author labels, files, the reported check result,
conflicts, evidence and notes; the owner accepts (combine), sends back with a
note, or discards (kept in history). `ntv save --attach FILE` attaches
evidence, governed like the path it came from. No store format change.
0.6.8 added `ntv mcp`: AI agents get NTV's status, save, diff,
history, undo/redo and work tools as typed MCP tools, with exactly what
`ntv --json` may do where the server starts and no owner administration;
`ntv work run --mcp` serves them to a sandboxed agent for its own work only.
0.6.7 added `ntv work run`: an agent started this way runs in
a Linux Landlock sandbox where it can change file contents only in its own work
directory (and paths granted with `--write`) and cannot read NTV's history, the
owner's directory or other work. 0.6.6 starts large folders several times
faster by reading and storing their files in parallel, with the same results. 0.6.5 brought
one everyday vocabulary, `status` as the single dashboard, asking before
undo/redo/restore rewrite files, and saves by `#N`, time or description. Release notes for every version are in
[docs/releases/](docs/releases/README.md); earlier release sections of this
brief are kept verbatim in [notes](docs/releases/notes/PROJECT_BRIEF-to-0.6.4.md).

## Purpose

An owner can give an agent scoped coding work, inspect its changes, preserve
progress, recover after interruption, and combine results without losing either
party's saved or unsaved work. Normal local use remains `start`, `save`, `status`,
and `undo`; agent orchestration has an explicit structured interface.

## Implemented and locally qualified scope

- Versioned local CLI installation, machine-readable interface discovery and
  read-only scoped readiness checks; retained binary rollback.
- Private external immutable history and attributed operation records.
- Default-deny project/task/session paths and operations; frozen scopes and
  revision-bound delivered projections, with inspect/save worker defaults.
- Durable work assignments, owner-issued revocable sessions, attribution and
  recoverable replacement in a fresh directory without submitting unsaved edits.
- Owner safety capture before combination; recoverable directory application.
- Independent text merge, explicit content/mode/namespace conflict handling,
  immutable supplied resolutions, and history-preserving undo.
- Saved file permissions (format 5, capped at `755`), executable flags and
  explicit owner-managed generated-output exclusions.
- Versioned JSON, typed outcomes, opaque view versions, and durable request replay.
- Work discovery, inspection, owner refresh, and non-destructive close.
- Review queue with owner decisions (accept, send back, discard) and evidence
  attached to saves (0.6.9); author and check results are labels.
- Verified native backups, explicit old-store upgrade, fresh restoration and
  authorized Git export as an interchange edge.

## Acceptance scenario

Use disposable copies of NTV's source with separate external stores. Real coding
workers build/test in their work directories, use JSON to inspect/save/retry, and
work sequentially and concurrently. Exercise independent edits in the same file,
true overlap, owner edits, permission changes, and interrupted commands. Agent A
saves a fix and leaves an experiment; the owner revokes A and issues B; B resumes
saved/unsaved progress separately, while A and unrelated assignments are denied. Retain
source hashes, command outcomes, elapsed time, peak memory, storage growth,
retries, and interventions. Do not use the live game project or upgrade the live
NTV source store. The earlier live v0 dogfood report is historical evidence only.

## Boundaries

Qualification is local and trusted-host. It does not establish hostile-user
isolation, production secret storage, semantic correctness of automatic merges,
or atomicity against arbitrary external editors. Writers must pause during
materialization. No hosted service or publication, no accounts or verified
identities (0.11.0 `ntv sync` serves people who may all read the whole
project), complete Git
history/protocol compatibility, new authentication system, source-tree Git
initialization belongs to the ordinary task/session workflow. The separately
authorized archive milestone below permits retirement in disposable qualification
stores and exposes separately authorized archive-copy deletion.

See PLAN.md for gates, TECHNICAL.md for implementation, THREAT_MODEL.md for trust,
and PROGRESS.md for current evidence and review status.

The installed release and its evidence are recorded in PROGRESS.md and
[docs/releases/](docs/releases/README.md); this brief does not track them.
Scripted coding trials establish mechanics, not comparative human simplicity.
