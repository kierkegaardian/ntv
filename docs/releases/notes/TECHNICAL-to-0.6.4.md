# TECHNICAL release sections to 0.6.4

Moved verbatim from TECHNICAL.md on 2026-10-18 (NTV-006). These sections still
describe current behavior (stat cache, undo window, recovery, reliability,
archives); TECHNICAL.md links here for their detail.

## Stat cache and change-proportional commands — 2026-10-18 (installed 0.6.4)

Ticket NTV-001 (roadmap Phase 1 items 1, 2 and 5). Format stays 4: no store,
record or journal change. Additive interface feature `stat-cache`.

Persistent digest cache. `hash_cache` (0.6.3, per process) now persists. Key:
the full metadata stamp (`streaming::stamp`: device, inode, size, mode, mtime
and ctime with nanoseconds). Value: BLAKE3 digest and size. Entries belong to a
scope, a view root or a store root. The cache lives in a rebuildable sidecar,
`<data dir>/stat-cache/<blake3(scope path)[..32]>.v1` (`hash_cache_file`): a
magic header, the scope path, a generation counter, fixed 108-byte rows and a
trailing BLAKE3 checksum, written private (0600) with write-new plus rename.
- A file that is unreadable, damaged, truncated, for another path or fails its
  checksum is treated as empty and replaced on the next write.
- Deleting the directory only costs one full re-read.
- The sidecar is outside every store, so backup, export, `verify` and older
  clients never see it.
- It is never written inside a scope or store (see hardening below); such a
  scope is cached for the current process only.
- The CLI writes it once per command, after the command, and only for scopes
  that learned digests. A failed write prints a stderr notice and never changes
  the command's outcome.
- Entries unused for 32 writes of their scope are dropped; above 2²⁰ entries a
  scope keeps only those used by the current command.

Racily clean files. `put` refuses any file whose mtime or ctime is within 2 s
(`SETTLE`) of now, at the moment the digest was read under its fence. Any later
write moves ctime to the kernel clock, past the cached value, so the stamp no
longer matches. This holds even when a tool restores mtime (`touch -r`,
`cp -p`, `rsync -t`), and a rename-over replacement changes the inode.
Limits:
- Changing the system clock backwards across a write, or a filesystem with
  coarse or unreliable ctime (some network or FUSE filesystems), can defeat
  the rule. Those filesystems are outside the trusted single-host model.
- Writes through a shared `mmap` that the kernel has not yet stamped are seen
  only once the timestamp updates (the same limit as Git's index).

Where the cache is used:
- Scans (`scan.rs`, the status scanner `scan_diagnostics.rs`): a stamp hit
  takes the digest from the walk's lstat without opening the file. A miss opens,
  hashes (or captures) and fences as before, then records the digest.
- A capture-mode scan (save) no longer copies cache hits to the spool. They stay
  `Source` references; if the store lacks the content, `install_captured`
  re-opens the file, compares its stamp and verifies the digest while
  installing, so a change in between fails `STALE_VIEW` instead of saving wrong
  bytes.
- `Store::checked_blob_size`/`present_blob_size` (object install, transaction
  prerequisites, the unchanged-save receipt, the materialization survey,
  save/undo content checks) trust an object whose file stamp was cached after a
  full verification. The stamp comes from `object_stat.rs`: shard directories
  are opened once per process through the same no-follow descriptor walk as
  object reads, then each object is one `fstatat` without following, so a
  symlinked `objects` or shard directory is refused (review round 3). An
  opened shard handle is reused for the rest of the command and not
  revalidated, so another same-account process that swaps a shard during
  one command is not detected (accepted, review round 4: concurrent
  same-account tampering is outside the trusted single-host model); the next
  command re-opens and refuses it. `verify`, backup,
  archive and retention checks keep `verified_blob_size`, which always
  re-reads. `verified_reader` records its result.

Stability pass. Every scan keeps its two walks. The second pass
(`scan_reuse::Known`) takes over the first pass's entry for a file only if
that file was settled in the first pass and its stamp is identical. Otherwise
the file is validated and read in full again. So the second pass compares stat
data, and still re-reads files written within the settle window, where a
same-tick write could keep the stamp.

Change-proportional save and undo:
- Owner save, work save and undo/redo snapshots pass
  `prepare_snapshot_transaction` only content the store lacks
  (`save::missing_content`). Every object the new manifest references is
  checked through `Store::present_blob_size` (metadata only once verified and
  cached). A present object must be an intact regular file of the recorded
  size (a digest repeated with two sizes fails); an absent one is installed
  from the scanned file; a reference with neither (for example a work view's unmaterialized private file whose object
  was lost) fails `INTEGRITY` before any journal (review round 2). 0.6.3 did not
  check such unmaterialized references at all.
- An unchanged save (receipt only) checks the full current manifest the same
  way, including a work view's unmaterialized entries (review round 4).
- Skipped private captures are released, so the spool is left empty.
- Transaction prerequisites therefore list only new objects.
- Materialization still touches and verifies only changed paths. The 0.6.1
  recheck-before-rename (`recheck`, `Replace::Verified`) is unchanged.

Linear helpers (same results, tested against the 0.6.3 versions):
- `validate_manifest` uses hash sets, reuses directory prefixes between
  siblings and has an ASCII fast path (ASCII is always NFC; its lowercase is
  its ASCII lowercase). Successful checks are remembered per process by a BLAKE3
  fingerprint of format, paths and digests (16 entries).
- `validate_portable_collisions` allocates only for non-lowercase names.
- `classify_changes`/`changed_paths` merge path-sorted manifests in one pass and
  fall back to the map comparison otherwise.
- `path::below` strips the walk root by bytes.
- `Store::manifest` memoizes up to 8 verified manifests per process
  (immutable, content-addressed).
- Only a scan's first pass records the lookup table that the second pass
  compares against.

Sidecar hardening (review rounds 1–2):
- Never written inside the scope it describes, any scope of the process, any
  store opened by the process (`hash_cache::protect` from `Store::new`), or
  any directory recognizable as an NTV view (`.ntv`) or store (`project.json`
  and `objects/`), or any output directory of the command (fresh destinations,
  `export-git`, `restore --to`, `artifact`, rehearsal; review round 5).
  Paths are compared after resolving links; an unresolvable tree disables
  persistence.
- A non-regular destination is refused before writing, and a failed write
  removes its own temporary (fault point `stat_cache_written`).
- Reads are bounded by the format's maximum size before allocation and fenced
  by stamp.
- Writes are capped at 2²⁰ rows (the reader accepts 2²¹).

Benchmark (`scripts/benchmark_performance.py`, release qualification with
`--gate`). Fixed fixtures: 10k files, 100k files, and one 1 GiB file. After
`start` and a settle wait it times `status` and a one-file save/undo/redo
cycle as whole processes (median). Limits:

| Fixture | status | save | undo | redo |
|---|---|---|---|---|
| 10k | 100 ms | 300 ms | 800 ms | 800 ms |
| 100k | 2000 ms | 5000 ms | 12000 ms | 12000 ms |
| 1 GiB | 100 ms | 300 ms | 300 ms | 300 ms |

10k status/save and the 1 GiB limits are the ticket's targets. The ticket's
300 ms undo/redo target at 10k is not met: undo measures about 430 ms. The
undo/redo and 100k limits are regression limits with about 2× headroom. What
remains in undo is structural:
- three full-tree scans, each keeping its two passes (pre-undo, survey and
  final check);
- whole-tree JSON manifests parsed for history and written into the journal
  plan;
- a check of every referenced object.
Tree manifests (NTV-010, format 5) are the planned fix.
Results and the machine load at the time are in the 0.6.4 evidence. `start`
still reads and fsyncs every file (about 5 minutes at 100k on this
workstation, against 25 for 0.6.3; parallel hashing is ticket NTV-011), and the first command after
an upgrade or a cache deletion reads every file once.

Rollback to 0.6.3 is plain. It ignores `stat-cache/`, reads, verifies and
navigates 0.6.4 stores (no format or record change), and uses its own
per-process cache.

## Undo at scale and interrupted writes — 2026-10-17 (installed 0.6.3)

Code-review findings #4–#6; #7 is deferred to a format change (below). Format
stays 4 with no new record fields. Retained 0.6.2/0.6.1 clients read, verify and
back up the result and navigate within their own limits. Rollback limits
(review rounds 1–2, accepted, nothing is lost or corrupted):
- 0.6.2 rebuilds full pins on its next undo/redo, so on a ~130k-file tree, past
  4096 steps, or on a store whose full-pin record is already near 8 MiB (where
  one more step of its own would do the same), it fails `HISTORY_LIMIT`.
- 0.6.2 does not recognise 0.6.3's owner-named locator temporary. If 0.6.3 was
  interrupted between writing it and the rename, 0.6.2's `resume` stays
  `RECOVERY_PENDING` (as it does after its own interruption at that point); run
  `resume` with 0.6.3 first, or move that one file aside.

Undo window (#4). `Navigation::trim` keeps the newest `STEPS` (4096) past and
future steps; `navigation_history` stops walking once it has a full window (or
after 2×`STEPS` snapshots) instead of failing `HISTORY_LIMIT`. Older steps leave
the window; their snapshots stay in history for explicit `restore`. Exhausting
the window reports `NO_EARLIER_CHANGE` like any other exhausted navigation. The
walk skips manifest loads when a snapshot's manifest digest equals its parent's.
`install_navigation` pins only content that differs inside a step
(`step_changes`: entries whose blob differs between the step's before, after and
work-after images, limited to its selection), and validates only those entries
(present or archive-recorded). A small LRU (`ManifestCache`, 4 entries) avoids
re-parsing adjacent steps' shared images. If the pins alone would exceed the
8 MiB record they are omitted, and if the steps alone do, the oldest steps leave
first (`HISTORY_LIMIT` only if one step per stack still does not fit). Retention
(`retention_pins`) in 0.6.x clients re-derives pins from every step manifest, so
omitted pins never release recovery input there. Clients before 0.6.0, which only
read explicit pins, keep content changed by window steps; content shared with the
current state stays pinned through it. An archive run by such a client can at most
make older steps report `HISTORY_ARCHIVED` (objects stay in the archive pack).

Carried pins (#4, round 8). `navigation_payload` marks the loaded record's
steps as `validated` (not serialized) when its pins were not omitted;
`install_navigation` starts from that record's pins whose objects are still
present and diffs only steps not carried over, so an undo/redo costs its new
steps, not the whole window. Pins of steps that left the window may linger
(conservative) until the size cap clears them.

Large plans (#4, round 8). `survey` excludes this plan's private temporaries by
exact path set (`scan_tree_materialization(.., exact)`, subtree pruned like
`rule_covers`) instead of one ignore rule per changed path, which made a
130k-path undo CPU-bound (O(n²), present since 0.6.1). Work-view undo/redo
compute the policy once and look paths up in a set. Remaining super-linear
costs, documented rather than changed: each scanned entry is still checked
against every configured ignore rule; selective path lists are normalized and
matched pairwise; an oversized record is trimmed one step at a time; the first
undo after many saves diffs each of those saves' manifests once.

Hashing (#4). Materialization `survey` verifies stored images only at changed
paths. Undo/redo pass `prepare_snapshot_transaction` only scanned blobs the new
snapshot references and the store lacks (`navigation_apply::missing_blobs`), so
stored objects are not re-hashed per file. `hash_cache` keeps, per process, a
digest per full metadata stamp (`streaming::stamp`: device, inode, size, mode,
mtime and ctime with nanoseconds). Files whose mtime or ctime is within 2 s of
now are never cached, so a second write inside one timestamp tick cannot hide.
Capture and the non-capture scan record digests after their fence check; nothing
is persisted, so each command still hashes every file once. `recheck` and the
displaced-file verification before each replacement always re-hash.

Locator temporaries (#5). Locator writes now use a temporary named by their
owner: `.ntv-tmp-locator-<first 32 hex of the journal checksum>` for journal
locator updates (`transaction::locator_temporary`, `locator_temp::write`) and
`.ntv-tmp-locator-start-<view id>` for `start`. A failure after the temporary is
written leaves it (fault point `locator_temp_written` / `start_locator_temp_written`).
`locator_temp::remove_interrupted` removes exactly that name, and only if it is
an owner regular file with one link holding a prefix (possibly empty) of the
locator bytes being written, read through one descriptor with an unchanged stamp.
It renames the file to its fixed quarantine name (`<temporary>-q`, fault point
`locator_quarantined` right after), then through the same
descriptor re-checks identity, link count, size, mtime and the bytes, and checks
the quarantine name still refers to that inode with an unchanged full stamp
before unlinking it. Anything else is renamed back and the call fails
`RecoveryPending`. A quarantine left by an interrupted cleanup is verified the
same way and removed first on the next attempt. Residual (trusted-host,
pause-writers model): a same-user process that replaces the quarantine name
between that last check and the unlink would lose its file. `finish_journal`
runs it for every locator update before materialization replay (so the leftover is
not reported as an unexpected file), and `start` before publishing. Anything else
at that name is preserved and blocks as before. Leftovers from 0.6.2-era random
names (`.ntv-tmp-<uuid>`) are not recognised; status names them. A 0.6.2 client
resuming a 0.6.3 journal interrupted at that point still reports the temporary.

Directory durability (#6). `fsunix::open_child_dir` fsyncs a directory it
created and then its parent before anything is written inside (fault points
`directory_created` before, `directory_synced` after). With `create`, an existing
directory that is still empty is treated the same, since it may be the remnant of
a creation interrupted before that sync; owner `rwx` is restored on such a
directory if a restrictive umask left it without search
(`fsutil::repair_owner_access`). A directory that cannot even be opened (mode
`000` after `mkdir` under umask `0777`) is handled by
`fsutil::repair_empty_remnant`: owned directories get owner `rwx` added, kept only
if the directory is empty, otherwise its mode is put back and the error stands.
`materialization::apply` first runs that repair on directories along planned
paths (`repair_interrupted_dirs`) so the tree scan can run. NTV as a whole still
requires owner access under its own files (umask `0177` is the tested
restrictive case); other writers under umask `0777` are out of scope. `fsutil::ensure_dir` creates one level at
a time, fsyncs each new directory's parent, and resyncs an existing empty one.
`SafeDir::child` already synced its parent.

Restored modes (#7) — deferred. Saved file lists still record only the
executable flag, so restores stay `0600`/`0700`. An additive `mode` field on
`ManifestEntry` was implemented and rejected in review: retained clients
recompute several checksums by re-serializing structures that embed manifests
(the journal checksum in `read_journal`, archive `plan_id`, selective plan
tokens) and would drop the field, so a 0.6.3 journal interrupted mid-undo could
not be resumed after rollback. A safe design needs modes outside every
re-serialized record, replayed and fsynced with the install, and checked against
concurrent `chmod`; see [the format plan](../../../docs/plans/restored-modes-format-2026-10-17.md).

## Blocked recovery and nested metadata — 2026-10-16 (installed 0.6.2)

`materialization::survey` computes, without changing anything, the plan's
changed paths and the *divergent* set: every path whose current content matches
neither the expected nor the desired image (including files created
meanwhile). `Survey::obstructed` adds desired paths whose destination holds
something the plan will not remove: an existing ignored path, or a directory
containing any non-directory entry other than planned removals
(`unremovable`, no-follow walk). That includes nested `.git`/`.ntv`, which scans
never capture. `materialization::precheck` (metadata only, no hashing) runs the
obstruction check in `apply_transaction` before the journal is written, so a new
command refuses with `IgnoredCollision` and leaves nothing pending. Undo/redo and
selective restore also run it (`Context::precheck_materialization`) on the planned
tree before any automatic safety snapshot (undo and selective restore take one;
redo never does), so a refusal records no history and leaves no request
progress. Because it runs before the archive/history boundary checks, an undo
that is both obstructed and archived reports `IGNORED_COLLISION` rather than
`HISTORY_ARCHIVED`. Workers' views see only projected paths, so this leaks
nothing. Combine computes its merged tree only after its
safety snapshot. That snapshot is a real save of the current work, and combine
can be repeated after moving the obstruction aside (with the same request ID if
one was given). An unreadable
directory counts as an obstruction. `history` now omits preserved unpublished
pre-journal operations (sequence ≥ `next_operation`), as verify already does. Replay repeats
both checks before any deletion. Without keep mode, divergence
fails `RecoveryPending` and an obstruction fails `IgnoredCollision` with the tree
untouched. Previously a directory-to-file change deleted planned files first and
then failed in `prune_empty`.

`materialization::blockers` / `Store::recovery_blockers` report those paths
(absolute, journal root joined; checksum-verified journal; stored images are not
re-hashed) plus `keep_edits_available` (owner locator). `engine::resume::recovery_blockers`
is owner-only (`Context::discover_resume_nonblocking` + `require_owner`) and
read-only. `Store::nonblocking_lock` makes every lock acquisition in that context
fail `Busy` instead of waiting, and the CLI then omits the list. The CLI calls it after any `RECOVERY_PENDING`/`IGNORED_COLLISION`
failure, prints the paths with both ways out, and adds `data.blocked_paths` in
JSON (`data.blocked_paths`, `data.keep_edits_available`). The keep hint is shown
only when available. For non-owners the call fails and nothing is added. It
costs one materialization tree scan (two hashing passes) on that error path only.
Limits: an obstruction refused before the journal is not listed (the message
says to move obstructing files aside); an edit sitting in this plan's private temporary after a crash at the
exchange is not listed, and nothing is named when the tree scan itself fails (a
symlink or unsafe name). `resume --keep-edits` still settles the first case on its
second pass. With several displaced edits, `--keep-edits` may need repeating
(nothing is lost).

`ntv resume --keep-edits` (`resume_keeping_edits`) sets `Store::keep_edits` for one
recovery. `materialization::apply(.., keep)` honours it only when the plan's
locator is an owner locator (`store_path` present): work/task directories stay
blocked, because a policy-driven removal must not be skipped. Held paths are the
divergent and obstructed sets. `covers` also holds every changed path above or
below a held path. Held paths are neither removed nor written, and the final scan
compares only paths outside held coverage. Temp cleanup still runs for every
changed path. If cleanup exchanges a displaced edit back (and returns
`RecoveryPending`), resume runs one more pass, which then keeps it. Kept
paths from both passes are returned, sorted and deduplicated, in `ResumeResult.kept_edits`. They are left exactly as found
and appear as unsaved changes against the new saved state, so nothing is
captured or discarded implicitly.

`status` reports nested (below top level) `.git`/`.ntv` entries in
`StatusReport.excluded` (`NESTED_METADATA`). It honours ignore rules and view
scope, caps at 64, and does not set `incomplete`. Doctor and projects advice now
point to `ntv resume` rather than `status` (which never resumed).

## Concurrent-edit replacement — 2026-10-16 (installed 0.6.1)

`materialization::write_named` installs with `fsinstall::Replace::Verified` when
the recheck saw a regular file: after the temporary is synced, `RENAME_EXCHANGE`
swaps it in, the displaced inode is opened no-follow at the private temporary
name and re-hashed, and it is unlinked only if equivalent to the plan's before or
after entry, its metadata stamp did not move during the read, and the private
name still refers to it. Otherwise `fsinstall::restore_displaced` exchanges it
back (or no-replace renames it if the destination vanished) and the apply fails
`RecoveryPending`; verification errors are returned after the restore. A
destination that vanished before the exchange also fails `RecoveryPending`.
Absent destinations use `Replace::Never` (`RENAME_NOREPLACE`; `EEXIST` maps to
`RecoveryPending`).

On replay, `materialization_temps::cleanup` handles a temporary failing custody
(an interrupted exchange): it removes it only when it is an owner regular file
exactly equal to a verified stored before- or after-image (any link count; other
links are untouched). Otherwise, if the destination is the journal's registered
custody inode holding the after-image, the displaced file is exchanged back so
the edit is visible at its own name and replay stops `RecoveryPending`; any other
case returns the custody error and preserves both files. Writes through a
descriptor opened before the exchange that land after verification are not
detected (as with ordinary rename-replace); the pause-writers requirement still
applies. Known P3 limits: legacy journals without `namespace_protocol` skip the
custody-failure branch, so a crash after exchange while resuming one can leave the
displaced file at its private name and block replay; and the replay exchange-back
does not re-verify the destination after swapping, so an in-place write landing in
that window can end up at the private name. `renameat2` makes this
path Linux-only, like the rest of descriptor-anchored materialization.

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

Owner-only `restore --in-place` uses nonrecovering owner inspection for preview,
a content/version-bound plan, selected safety capture with durable request
continuation, and existing journaled materialization from the frozen accepted
scan. The saved result changes only selected paths. Checksummed recovery records
bind undo to its selected inverse; native backup retains these records. Existing
restore/undo operation names preserve 0.4.2 verification compatibility; selective
undo requires 0.5.0. No format/dependency/grant change. [Contract](../../../docs/selective-recovery.md)
and [plan](../../../docs/plans/selective-recovery-2026-09-28.md).

The exact release package is installed locally, with disabled fault hooks and
retained 0.4.2 rollback. Both project stores passed unchanged-state readbacks;
installed selective recovery and executable-mode workflows passed.

## 0.4.2 local patch release — 2026-09-28

Version 0.4.2 packages the executable-mode fix without changing store format 4,
dependency versions, CLI authority or JSON schemas. The shared installer selects
the exact qualified binary while retaining 0.4.1 for rollback. NTV and Another
Launcher keep separate registry roots and stores. [Release evidence](../../../docs/evidence/2026-09-28-release-042/REPORT.md).

## Executable file modes — 2026-09-28

The manifest's executable boolean is the saved mode contract. Unix materializers
set `0700` or `0600` on the newly opened file descriptor before syncing and
publishing it; creation mode alone is insufficient because umask can remove owner
execute. Newly created descriptor-anchored directories regain `0700` before use.
Git export runs each child with private `0077` umask so Git's own directories stay
traversable. Native bundles keep private store metadata at `0600`; saved file
executable flags live in manifests and survive detached restore and recovery.
`O_NOFOLLOW`, regular-file checks, manifest validation and default-deny projection
remain in force. [Qualification](../../../docs/evidence/2026-09-28-executable-modes/REPORT.md).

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

`engine::projects::projects` selects explicit registries without changing the
caller's configuration. `projects_binding` separately proves fresh caller and
target owner bindings with existing nonblocking/reused store locks. `projects_guard`
records bounded metadata hashes and directory identities for revalidation through
CLI output. `projects_metadata` checks current head/coherent counters, per-directory
freshness, pending recovery and supported format compatibility without content
scans or recovery. Limits bound reads, enumeration and retained descriptors;
failed reads consume their reserved allowance. Unverifiable entries are constant
opaque omissions; restored stores with the same project ID remain separate.
[JSON, authority and proof limits](../../../docs/projects.md).

## Adoption execution — 2026-09-18

`adopt_execute::adoption_execute` separates first capture from receipt replay.
`adopt_request` validates literal arguments, disjoint paths and descriptor-backed
unbound destinations. `adopt_preservation` streams complete tree comparisons;
`adopt_capture` reads exactly approved files with preallocation limits. The shared
`initial_state::write` retains native start semantics. `adopt_record` binds the
action, arguments, identities, temporary path, original metadata and capture in
an external bootstrap receipt. `adopt_frozen` and `adopt_current` bound reads and
validate original data/current metadata before publication or replay.
`adopt_replay` reuses the held owner store descriptor or acquires a distinct lock
nonblockingly. The caller guard and bootstrap/store/directory guards remain held
through output. Locator temporary bytes are exact and resumable. No native store
format changes; ordinary start receipts cannot be replayed as adoption or vice
versa. [Execution semantics, JSON and limits](../../../docs/adoption-execution.md).

## Adoption preview — 2026-09-18

`engine::adopt_preview::adoption_preview` validates lexical paths, then checks a
bound caller with `owner_inspection::open` before target probes. Unbound setup uses
trusted Unix ownership. `adopt_scan` uses `SafeDir` descriptors, no-follow regular
file reads, bounded streaming BLAKE3 and two matching scans. `adopt_git` copies
bounded local metadata into private disk scratch, synthesizes safe configuration,
then invokes `/usr/bin/git` only against that copy. Environment, hooks, filters,
includes, network, replacement objects and external object stores are excluded.
Saved/index/raw-working/ignore dimensions remain independent. Raw BLAKE3 and
executable flags are compared without Git clean conversions. `adopt_git_snapshot`,
`adopt_git_parse` and `adopt_git_process` own no-follow copying, strict parsing
and bounded subprocesses; metadata is rehashed before output and scratch removed.
The fingerprint binds inspected entries, capture bytes/modes, directory identity,
exclusions, Git inventory and limits. Excluded working subtrees are outside that
identity; inspected Git metadata is included. This is not full Git integrity proof.
Preview performs no store write, recovery or import. CLI `adoption::run` / `preview`
keeps the owner guard through output; global mutation flags are rejected.
[Full semantics, limits and JSON](../../../docs/adoption-preview.md).

## Owner operational visibility — 2026-09-18

`owner_inspection::open` validates the registered owner binding and retains the
existing store lock without invoking recovery. `usage` sums recursive regular-file
lengths and separates catalog references without external archive reads.
`bundle_validation::load` decodes native backups into an in-memory `Store` read
surface; shared history/content/authorization validators and archive validation
are used by both `check-backup` and actual restore. No extracted project data is
written by checks. Restore alone installs data and resets execution authority.
The decoder rejects unsafe aliases and incomplete embedded archive data; policy
presence and owner history links are verified. No wire/store format or dependency
change. [Fields, byte definitions and limits](../../../docs/operational-visibility.md).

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
