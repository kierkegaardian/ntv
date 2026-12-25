# PROJECT_BRIEF release sections to 0.6.4

Moved verbatim from PROJECT_BRIEF.md on 2026-10-18 (NTV-006).

## Faster status and save / installed 0.6.4 — 2026-10-18

NTV remembers files it has already read, so `status`, `save`, `undo` and `redo`
no longer re-read unchanged files, and `save` stores only new content. On
10,000 files `status` takes about 0.09 s (was 0.34 s), a one-file `save`
0.18 s (was 57 s) and `undo` 0.47 s (was 1.8 s). Edits are still always seen.
The remembered details are a disposable folder outside every store.
[Release notes](../../../docs/releases/0.6.4.md).

## Undo at scale / installed 0.6.3 — 2026-10-17

Undo now works on very large projects and after more than 4096 saves (the newest
4096 steps stay undoable; older saves remain restorable). A crash while NTV
rewrote its `.ntv` file no longer blocks the project, and new folders are flushed
to disk. Restored files still come back private (`0600`/`0700`); keeping original
permissions is planned. [Release notes](../../../docs/releases/0.6.3.md).

## Reliability fixes / installed 0.6.0 — 2026-10-07

Logical undo/redo, unchanged-save receipts, streamed file capture/materialization,
exact Git export, reserved temporary custody, nonmutating inspection with owner
resume, bounded diagnostics and legacy-mode comparison are implemented. Format 4
and dependencies remain unchanged. Source qualification passes 165 Rust tests,
strict lint/formatting, resource and recovery/compatibility trials. Independent review passes with no remaining
P0/P1/P2 findings. User-authorized 0.6.0 is installed; independent release review,
exact-package gates, retained 0.5.0 rollback and unchanged live-project readbacks
pass. Human acceptance remains separate.
[Release evidence](../../../docs/evidence/2026-10-07-release-060/REPORT.md).
[Evidence](../../../docs/evidence/2026-10-07-reliability/REPORT.md).
[Contract](../../../docs/reliability.md), [plan](../../../docs/plans/reliability-fixes-2026-10-07.md).

## Selective recovery / 0.5.0 — 2026-09-28

Recover a selected file or folder from an earlier save directly in the owner
working directory. Preview changes first; apply the exact plan while preserving
selected unsaved work and leaving other edits unsaved. Ordinary undo reverses
the selected recovery. [Contract](../../../docs/selective-recovery.md). Version 0.5.0 is
installed locally; source, package and installed workflows passed qualification.
Both known projects retain their format-4 stores, bindings and work assignments.
[Evidence and limits](../../../docs/evidence/2026-09-28-selective-recovery/REPORT.md).

## 0.4.2 local patch release — 2026-09-28

The executable-mode fix is packaged for the shared NTV command used by the NTV
and Another Launcher checkouts. [Release notes](../../../docs/releases/0.4.2.md) and
[qualification evidence](../../../docs/evidence/2026-09-28-release-042/REPORT.md) track
exact-package testing and the live switch separately.

## Executable file preservation — 2026-09-28

Source qualification now preserves a captured regular file's executable flag in
private work, restore, artifact, native-backup recovery and Git export, including
when the caller's umask masks owner execute. Output files remain private: scripts
are `0700`, ordinary files are `0600`, and symlinks remain excluded from capture.
[Evidence](../../../docs/evidence/2026-09-28-executable-modes/REPORT.md).

## Launcher adoption and 0.4.1 — 2026-09-27

The user authorized the first real project adoption and development use. A narrow
[0.4.1 fix](../../../docs/releases/0.4.1.md) permits explicitly excluded runtime-link leaves
without following them. Installed activation, launcher adoption and initial recovery passed. The first
real launcher change fixes unreadable/invalid ROM diagnostics (325 tests,
14 graphical skips). [Evidence](../../../docs/evidence/2026-09-27-launcher-adoption/REPORT.md).
Final source checkpoints and recovery are recorded externally in
`~/.local/share/ntv/launcher-adoption/20260927T150126Z/completion.json`. Original Git and runtime data are preserved.

## 0.4.0 activated — 2026-09-26

Local release passed package qualification and independent review under the [reviewed plan](../../../docs/plans/release-0.4.0-2026-09-26.md).
The shared 0.4.0 command now provides T003–T008; store format remains 4
and dependency versions are unchanged. [Live rollout and verification](../../../docs/evidence/2026-09-26-release-040/LIVE-ROLLOUT.md). See [release notes](../../../docs/releases/0.4.0.md).
Pilot closure and live project adoption remain separate decisions.

## History and recovery batch — 2026-09-18

T008 implements searchable/paged history with stable authorized-view selectors,
`read --at`, saved-state `diff --from/--to`, owner-only exact backup coverage, and
an owner-authorized disposable recovery rehearsal with retained attempts and
verified publication. No dependency, format or installed-binary change. Current
policy and archive boundaries apply; unsaved work remains outside native backup
coverage. The rehearsal preserves live source/store/registry and resets only the
detached store's historical execution authority.

[Contract](../../../docs/history-recovery.md), [plan](../../../docs/plans/history-recovery-2026-09-18.md)
and [skill workflow](../../../skills/ntv-workflows/references/history-recovery.md).
Qualification passes: 132 Rust tests, strict lint/formatting, 58 CLI events with
37 unchanged-tree checks and six SIGKILL recovery points, seven existing workflow
suites, skill validation, and independent Codex review with an 11-command forward
trial. The accepted replay-permissions finding is fixed and regression-tested.
[Evidence and checkpoint receipt](../../../docs/evidence/2026-09-18-history-recovery/REPORT.md).
Installed activation and the observation pilot remain separate.

## Owner project overview — 2026-09-18

Development source adds owner-only read-only `projects`: explicit registry scope,
verified source directories, saved progress, store compatibility and actionable
metadata readiness. Every displayed entry proves its own owner binding; hidden
or unverifiable entries remain opaque. Human and deterministic JSON reports do
not imply clean source, verified content or fresh backups. No dependency, format
or live activation change; the two-session/48-hour pilot remains open.
[Contract](../../../docs/projects.md).

## Adoption execution — 2026-09-18

Development source executes an exact preview with a verified complete private
preservation copy, explicit exclusions, new external store and retained UUID.
Original Git/runtime/unsaved bytes remain; interrupted publication resumes without
capturing later edits. No Git history import, dependency/store-format change or
live binary activation. [Contract](../../../docs/adoption-execution.md). Another Launcher
is the disposable trial; actual adoption and the observation pilot remain open.

## Adoption preview — 2026-09-18

Development source adds read-only `adopt --preview PATH` with literal exclusions,
explicit capture/blocker inventory and a fingerprint of inspected inputs.
Preview v2 adds separate saved, local Git, raw working-file and local ignore
classifications using private sanitized Git inspection. It does not adopt a project.
Another Launcher's existing work is preserved and rehearsed in a disposable copy;
Calorie Tracker and Task Engine remain later candidates. No format, dependency
or live installation change. [Contract](../../../docs/adoption-preview.md).
The two-session/48-hour NTV observation pilot remains open.

## Owner operational visibility — 2026-09-18

The development source adds owner-only `usage` and `check-backup FILE`, in human
and deterministic JSON forms. Local file lengths and archive references are
separate; complete native backup validation writes no project data. No dependency,
format change or shared executable activation is included. The wider adoption
pilot retains its two real coding sessions and 48-hour observation requirements.
[Contract and limits](../../../docs/operational-visibility.md).

## Local use and maintenance — 2026-09-06

Current local status, 2026-09-18: shared 0.3.0 is active and NTV's own store is
format 4 following the separately authorized and verified
[live rollout](../../../docs/evidence/2026-09-18-rollout-preparation/LIVE-ROLLOUT.md).
The NTV-only observation period remains open before wider adoption.

NTV's own source continues under its existing NTV history. One account-level
installation can serve multiple protected projects with separate history and
permissions. The [cadence plan](../../../docs/plans/local-versioning-cadence-2026-09-06.md)
proposes weekly release review, qualified activation and explicit per-project
migrations; another project's adoption and unattended updates are outside this slice.

## Offline easy setup, 2026-09-06

Implemented the approved [handoff](../../../docs/plans/easy-setup-handoff-2026-09-05.md):
native `ntv-setup`, initial exclusions, exact retry receipts, retained-release
activation, permissive dependency/license gates, inventory/notices and the shared
developer wrapper. Git-free/network-free runtime qualification passes. 74 Rust tests, Clippy, formatting, package/license negatives, isolated native
workflows and independent final GO pass; see
[evidence](../../../docs/evidence/2026-09-06-easy-setup/README.md). Public distribution and
operator installation/store changes remain outside scope.

## History archive milestone — 2026-09-05

Source release 0.3.0 introduces format 4 with exact-plan partial/main-history
archiving, verified packs, recoverable content reclamation, owner-issued revocable
archive grants, generation-gated combination, selected-path restore, unarchive,
and separately authorized permanent archive-copy deletion. Current content,
unselected history, off-main assignment history and permission state are preserved.
The installed 0.2.0 binary and live format-3 store have not been changed by this slice.

See [implementation contract](../../../docs/plans/history-archive-2026-09-05.md),
[workflow/limits](../../../skills/ntv-workflows/references/archive.md), and
[evidence](../../../docs/evidence/2026-09-05-history-archive/REPORT.md).
Initial packs are unencrypted and bounded (64 MiB raw / 128 MiB encoded). Repeated
archives retire newly eligible history; each segment can be restored independently. Metadata and conservative recovery
pins stay local. This is local trusted-host qualification, not remote synchronization,
hostile-agent secret isolation or secure erasure.
