# Earlier releases

Moved verbatim from SKILL.md for 0.6.5. Check the actual binary's `--version`
and interface features; these describe what each release added.

0.10.0 and 0.9.1 text moved verbatim from SKILL.md for 0.11.0:

Installed 0.10.0 (activated 2026-12-25; feature `streaming-backup`): backups,
restores and sync take files and projects of any size in little memory (they
stopped at 128 MiB a file and 512 MiB in all), and `verify` reads a file many
saves share once. New backups need 0.10.0 or newer to restore; older ones are
still read. `DISK_FULL` is new: too little free space, nothing written.
[Release notes](../../../docs/releases/0.10.0.md),
[details](commands.md#backups-of-any-size-0100).

0.9.1 (2026-12-23; feature `data-directory-check`, fixes only). With the wrong `NTV_DATA_DIR`, `status` still works and says so
(`data.data_directory`), `doctor` names the directory in use, and `sync`,
`work new`, `work access issue|replace`, `work run` and `admin upgrade` stop
before they change anything. Set `NTV_DATA_DIR` to the data directory the
project was started with (unset it for the default) and repeat; do not edit
`.ntv` or run `admin recover` for this. An error that says "the command
ran, but its result could not be reported" is not a failed change: do not
repeat it as it was; look at `status`, or use the same `--request-id`.
[Release notes](../../../docs/releases/0.9.1.md),
[details](commands.md#data-directory-check-091).

0.7.1 text moved verbatim from SKILL.md for 0.8.0:

Installed 0.7.1 (activated 2026-10-26; no new features, no format change):
a work view is checked for its command before recovery state, so a denied
work command reads the same whether or not an owner operation is pending
(`work run --save` checks Inspect and Save before running), and owner
inspections that wait for a running save no longer fail `INVALID_BINDING`.
See the reliability reference. Everything from 0.7.0 below still applies:
store format 5 after an explicit owner `ntv admin upgrade`; saves keep file
permissions (restored at most `0755`) and store only changed folders;
undo/redo check only the files they change. The NTV and Another Launcher
stores are format 5. Retained 0.7.0 is the rollback; it reads format 5, so
going back is reinstalling it (no store change). Going back to 0.6.9 still
needs `scripts/rollback_format5.py` with the pre-upgrade backup.
[Release notes](../../../docs/releases/0.7.1.md),
[evidence](../../../docs/evidence/2026-10-26-release-071/REPORT.md).

0.7.0 text moved verbatim from SKILL.md for 0.7.1:

Installed 0.7.0 (activated 2026-10-20; features `store-format-5`,
`tree-manifests`, `restored-modes`): store format 5 after an explicit owner
`ntv admin upgrade`; saves keep file permissions (restored at most `0755`) and
store only changed folders; undo/redo check only the files they change. See
"Store format 5, upgrade and rollback" below. The NTV and Another Launcher
stores are format 5. Retained 0.6.9 is the rollback: it cannot open a format 5
store, so going back uses `scripts/rollback_format5.py` with the pre-upgrade
backup. [Release notes](../../../docs/releases/0.7.0.md),
[evidence](../../../docs/evidence/2026-10-20-release-070/REPORT.md).

0.6.9 text moved verbatim from SKILL.md for 0.7.0:

Installed 0.6.9 (activated 2026-10-20; features `review-queue`,
`save-evidence`) adds the review queue and evidence attached to saves; see
"Review loop" below. Store format, existing JSON fields and other commands are
unchanged (new fields only; `work combine` no longer replaces an owner edit
made while it writes). Retained 0.6.8 is the rollback; it reads, verifies,
backs up and restores 0.6.9 stores and keeps the evidence (it does not show
it). [Release notes](../../../docs/releases/0.6.9.md),
[evidence](../../../docs/evidence/2026-10-19-release-069/REPORT.md).

0.6.8 text moved verbatim from SKILL.md for 0.6.9:

0.6.8 (activated 2026-10-19; feature `mcp-server`) added `ntv mcp`:
eleven typed MCP tools (status, save, diff, history, undo, redo, work
list/show/refresh/conflicts/resolve) with exactly the authority `ntv --json`
has where the server starts, and `ntv work run NAME --mcp` to serve them to a
sandboxed agent for that work only; see "MCP or the command line" below.
Nothing else changed: store format, JSON results (`work-run` adds `mcp` with
`--mcp`) and other commands are those of 0.6.7.
[Release notes](../../../docs/releases/0.6.8.md),
[evidence](../../../docs/evidence/2026-10-19-release-068/REPORT.md). Retained
0.6.7 is the rollback; it reads 0.6.8 stores (it has no `ntv mcp`).

0.6.7 text moved verbatim from SKILL.md for 0.6.8:

Installed 0.6.7 (activated 2026-10-19; feature `sandboxed-work-run`) adds
`ntv work run NAME -- COMMAND`: the command runs in its work directory under a
Linux Landlock sandbox (ABI 9+), with only that directory, a private TMPDIR and
`--write` paths writable, and NTV's history, data, the owner's directory and
other work out of reach; see "Launch agents sandboxed" below. Nothing else
changed: store format, JSON envelope and other commands are those of 0.6.6.
[Release notes](../../../docs/releases/0.6.7.md),
[evidence](../../../docs/evidence/2026-10-19-release-067/REPORT.md). Retained
0.6.6 is the rollback; it reads 0.6.7 stores (it has no `work run`).

0.6.6 text moved verbatim from SKILL.md for 0.6.7:

Installed 0.6.6 (activated 2026-10-18; feature `parallel-hashing`) uses up to
16 threads in two places: reading and hashing working files (and spool capture
where a command captures) in every working-tree scan (`start`, save, `diff
--unsaved`, undo/redo, restore, `work new`/combine/refresh, access handoffs,
`admin recover`, resume, backup coverage and rehearsal); and storing a new
store's first state (`start`, adoption execution). Later saves still store new
content one object at a time; `status`, `verify` and adoption
preview/capture/preservation read one file at a time. Results, the reported
error, store format and JSON are those of 0.6.5, so nothing about choosing
commands changes. A file edited during the read still fails `STALE_VIEW`;
retry. For timing or diagnosis only, `NTV_HASH_WORKERS=N` (1 to 16; 1 =
sequential) sets the thread count; any other value fails every command that
reaches those places (`status`, `verify`, `doctor` and adoption preview ignore
it), so never set it to work around an error. [Release notes](../../../docs/releases/0.6.6.md),
[evidence](../../../docs/evidence/2026-10-18-release-066/REPORT.md). Retained 0.6.5
is the rollback; it reads 0.6.6 stores.

Installed 0.6.4 (activated 2026-10-18, feature `stat-cache`) stops `status`,
`save`, `undo` and `redo` from re-reading unchanged files, and `save` stores
only new content. Every file's details and the full file list are still
processed, so larger trees still take longer. Digests of unchanged, settled
files are remembered in `<data dir>/stat-cache/`, a disposable sidecar outside
every store (delete it any time; the next command re-reads files). Edits are
still always seen, including same-size edits by tools that restore mtime.
`verify` still re-reads all stored content (`doctor` is metadata-only; run
`verify` for content integrity). `save` now fails `INTEGRITY` if any object the
saved state references is lost or damaged and cannot be restored from the
working file; inspect the store from the owner view. A file changed mid-save
fails `STALE_VIEW`; retry. Run `scripts/benchmark_performance.py --gate` in
release qualification. [Release
evidence](../../../docs/evidence/2026-10-18-release-064/REPORT.md). Retained 0.6.3
is the rollback; it ignores the sidecar and reads 0.6.4 stores. Check `ntv
--version` and the interface features on other machines.

0.6.3 (activated 2026-10-17) keeps undo working on large trees and long
histories (newest 4096 steps form the undo window, feature `undo-window`),
removes NTV's own interrupted `.ntv` locator temporary during `resume` or a
repeated `start`, and syncs new folders. Restored files are still private
(`0600`/`0700`); keeping original permissions is a
[planned format item](../../../docs/plans/restored-modes-format-2026-10-17.md). [Release evidence](../../../docs/evidence/2026-10-17-release-063/REPORT.md).
Retained 0.6.2 was its rollback. Before rolling back to 0.6.2, finish any pending recovery
with 0.6.3 (`resume`): 0.6.2 cannot remove 0.6.3's `.ntv-tmp-locator-…` file and
stays `RECOVERY_PENDING` until that one file is moved aside. After rollback, 0.6.2's
own limits return (undo on very large trees or past 4096 steps: `HISTORY_LIMIT`).

0.6.2 (activated 2026-10-16) names the files that block recovery, adds
owner `resume --keep-edits` (feature `resume-keep-edits`), refuses obstructed
directory-to-file changes up front, and reports nested `.git`/`.ntv` in `status`
(`nested-metadata-notices`). [Release evidence](../../../docs/evidence/2026-10-16-release-062/REPORT.md).

0.6.1 (activated 2026-10-16) is a data-safety patch: undo, redo, restore,
combine and refresh stop with recovery pending instead of overwriting a file
edited mid-operation. [Release evidence](../../../docs/evidence/2026-10-16-release-061/REPORT.md).

0.6.0 (activated 2026-10-07) added logical undo/redo, unchanged-save
receipts, streaming, nonmutating inspection/owner `resume`, diagnostics and
exact-byte export. [Release evidence](../../../docs/evidence/2026-10-07-release-060/REPORT.md).
Retained 0.5.0 remains available for rollback with its earlier semantics.
Check interface features and follow
[reliability workflow](reliability.md).


Release 0.5.0 (activated 2026-09-28, retained) introduced owner-only selective in-place recovery and selective undo.
Check `selective-recovery` in the actual interface and follow
[selective recovery](selective-recovery.md). The exact package, both
live stores and installed workflows passed [qualification](../../../docs/evidence/2026-09-28-selective-recovery/REPORT.md).
Retained 0.4.2 does not provide this command mode or selective undo.

Version 0.4.2 (activated 2026-09-28, retained for rollback) introduced the executable-mode fix, also present in 0.5.0. It preserves a
captured regular script's private executable mode through work, restore,
artifact, native-backup recovery and Git export. Check the selected binary's
version and [release evidence](../../../docs/evidence/2026-09-28-release-042/REPORT.md)
on other installations; older entries without executable metadata
remain non-executable. Symlink capture remains refused.

Captured regular scripts materialize private and executable (`0700`); ordinary
files use `0600` even under restrictive umask (unchanged in 0.6.3). A permission
change alone is not a saved change.
Legacy entries without executable metadata remain conservative (`0600`). A native
backup carries the saved manifest flag; symlink capture remains refused. See
[the source qualification](../../../docs/evidence/2026-09-28-executable-modes/REPORT.md).

Version 0.4.1 (activated 2026-09-27) added exact excluded symlink leaves for adoption only; link targets
are never followed. See [release notes](../../../docs/releases/0.4.1.md) and the
adoption reference. Inspect the selected binary version; 0.4.0 refuses these links.

Local 0.4.0 was activated and verified on 2026-09-26, providing the features
described below. Format 4 and existing permissions remain unchanged.
[Live rollout](../../../docs/evidence/2026-09-26-release-040/LIVE-ROLLOUT.md).
Inspect the selected binary interface on other installations.
See [release notes](../../../docs/releases/0.4.0.md) and the
[release plan](../../../docs/plans/release-0.4.0-2026-09-26.md).

Release 0.3.0 adds format-4 history archiving to interface discovery, read-only
readiness diagnostics and the task/session authorization model for local,
trusted-host workflows. On this workstation, 0.3.0 was activated and NTV's own
store migrated on 2026-09-18; see the [live rollout receipt](../../../docs/evidence/2026-09-18-rollout-preparation/LIVE-ROLLOUT.md).
Other installations/stores may differ. Evidence and remaining limits are in PROGRESS.md.
Select commands from the actual supplied binary's help; earlier qualified binaries
still use principal-only work permissions and lack the session commands below.

For authorized daily checkpointing and planning shared-installation updates on
this workstation, follow the repository's
[local cadence plan](../../../docs/plans/local-versioning-cadence-2026-09-06.md).
Its weekly review rhythm is proposed, not an automated updater or upgrade grant.
Shared executable activation and each project's format migration are separate;
record compatible retained binaries for deferred projects and ongoing tasks.
