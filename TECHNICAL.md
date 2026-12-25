# NTV reliable local workflows: technical contract

## Working together (0.11.0)

Several people and agents on one project, without branches or pull requests
([user guide](docs/working-together.md)). No history format change: the new
record and policy fields are additive, and a store without them reads as
before. No new dependency.

- **Combining saves of two computers** (`engine/sync_combine.rs`,
  `merge.rs`). When both lines have new saves, `sync` makes one more save on
  top of theirs: a three-way merge against the last common save. The saves
  made here stay in this history off the line (`Operation.combined` names the
  last of them), so the line in the folder only grows, and `ntv undo` of the
  combined save takes out what came from here. Different files and different
  places of one text combine by themselves.
- **Both versions** (`engine/both_versions.rs`). Where both changed the same
  lines of a text, the file gets both, between marker lines that name author
  and description of the last save that touched it on each side. Anything else
  that does not fit (not text, over 1 MiB, deleted here and changed there, a
  file against a folder, permissions) is `SyncBoth` with the paths, and
  nothing changes until `--mine`/`--theirs` names a side for each.
  `still_marked` holds everything back while a file that the others do not
  have so contains a marker whose label belongs to a save in this history.
  Nothing is recorded for that: the text itself is looked at, so an undo, a
  restore, a new name, other line endings and another computer change nothing.
  A text about such markers has other labels. `--no-check` sends it anyway.
- **What may be sent** (`SyncSend`, CLI `share.rs`). With a check, `sync` runs
  as `None` (receive and combine only), then `check_to_send` tries the last
  save, then `Through(save)` sends only if that is still the newest; a save
  made meanwhile is tried first. Up to five rounds if others keep sending. It
  is held (`Verdict::Breaks`) if the last save fails and what the others have
  works. If they have nothing yet, one that worked here before counts instead.
  If theirs fails too, it goes out (`BrokenBefore`). The verdict is about what
  the others get as the project; earlier saves of the line travel with it.
- **The check** (`checks.rs`, `engine/check.rs`). Command and results live in
  `<data dir>/checks/<project>.json`, not in the history: tools belong to a
  computer. A result belongs to the digest of a file list; a success is used
  again only while the environment and the private files are the same
  (`Tryout::around`), and never by `ntv check` itself. A command that cannot be started, exits 126 or
  127 or is stopped by Ctrl-C says nothing about the files.
- **Where it runs** (`engine/tryout.rs`, `tryout_run.rs`). One private folder
  per project in the cache, `0700`; only files that differ are written, what a
  build made beside them stays. History is not locked meanwhile. Python and
  others take a file of the same size and second for unchanged, so two saves
  are never written in the same second of the file system's own clock.
  `find-break` uses the same code in a folder of its own, by halving the line
  of saves.
- **Agent work** (`check_with_work`, `keep_out`). `work combine` and `review
  accept` first merge in memory and try the result. If it fails and the
  project alone works, the work is refreshed (the others' changes go into its
  directory) and sent back with the end of the output, but only if its agent
  may read every file that could be in it. `combine_only` ties the combine
  that follows to exactly the two states that were tried.
- **Conversation** (`engine/say.rs`). A message is an operation record that
  changes no files. Every view may write and read all of them.
- **Team folder** (`sync/team.rs`, `engine/team.rs`). `team/` inside the sync
  folder has numbered JSON files with a checksum, only ever added. Each
  repeats the one before it, so only the newest is read; after 100 messages a
  file begins again and names the last older one. It holds messages, the check's command
  and who chose it, and the names of private files. A check from there is
  stored as an offer: it runs only once somebody on this computer typed
  `ntv check`.
- **Private files** (`secrets.rs`, `engine/private.rs`).
  `Policy.private`, `not_private` and `stopped` are lists of paths. Every scan
  leaves out ignored paths, private paths, and what looks private and is not
  saved yet: by name (some also by their first 64 KiB, for a key or a password
  that is written out), or because a folder around it is (`.env/`, `.ssh/`).
  The first owner save, `start` or `ntv private` that meets one writes it down
  as private. Evidence (`save --attach`) follows the same rules.
- **Under another name** (`same_file.rs`). `<data dir>/private/<project>.json`
  remembers inode number and time of creation of each private file, nothing
  about its content. A file with a remembered identity is private whatever it
  is called now, by rename or by hard link. A copy, or a file that an editor
  replaced and that was renamed before the next save, is a new file.
- **Rules on saved files.**
  `private PATH` and `ignore PATH` on saved files make one save without them in
  the same journal as the rule. Files on disk are not touched, here or where the
  save arrives, and undo, redo and restore neither bring them back nor write
  over them. Agents get no private file and do not learn of one: a refusal
  reads as for any path they may not use.
- **Lent to the check.** This computer's private files are copied into the
  check's folder (`0600`), noted before the first is written, and removed after
  the command. Ctrl-C and a request to stop end the command and not NTV
  (`tryout_signals.rs`), so that happens then too; after a kill, the next save,
  `status` or check does it. Values from them,
  and from environment variables whose names say password, token or key, are
  replaced by `***` in the output before anybody reads or stores it
  (`secrets::hide`): lines of keys, and values of settings that are not
  ordinary words, numbers or addresses.
- **Partial saves** (`save --path`), **line origins** (`read --saves`,
  `engine/line_origin.rs`) and `find-break` replace `git add FILE`, `git blame`
  and `git bisect`.

Regressions: `ntv-core/tests/{sync_combine,team,check,check_same_second,say,private_files,save_paths,line_origins}.rs`,
`scripts/test_everyday_0110.py`, `scripts/test_team_0110.py` (the commands as
people and agents type them, and a teammate with 0.10.0).

## Backups of any size (0.10.0)

- **File** (`backup_envelope.rs`, `backup_reader.rs`). A tar archive (POSIX
  ustar, with a pax header only for names over 100 bytes or sizes from 8 GiB)
  in one canonical form: `ntv-backup.json` (`format` 2, `project_id`), the
  store's files sorted by path, `ntv-backup-end.json` (`files`, `bytes`,
  `checksum`), 1,024 zero bytes. The reader rebuilds every header from the name
  and size it read and compares it byte for byte, requires zero padding,
  ascending order and the exact end, and believes a size only as far as the
  file goes. The checksum is BLAKE3 over every header and content digest, so
  no byte is unchecked. It shows damage, not who made the file.
- **Writing** (`engine/backup.rs`). Under the store lock, after a full verify:
  list the files, check record sizes and free space, then stream each through a
  no-follow, fenced read; a saved content must still match its name. Archive
  packs are held one at a time (128 MiB at most). `backup_output::create_with`
  writes to an unnamed file (`O_TMPFILE`), syncs it and links it to its name,
  which never replaces anything; where a file system lacks that, a private
  named temporary and a hard link, as before.
- **Reading** (`engine/bundle_validation.rs`, `backup_files.rs`). `scan` hashes
  the file once and notes where each entry is. `Store::from_bundle` then reads
  records from the file in place, comparing each with the digest noted, and the
  usual validators run; saved contents need no second read. Afterwards the
  file's stamp must be unchanged. `extract` copies entries in parallel by
  folder, each checked while it is copied, into the private staging folder of
  restore or rehearsal, which is verified as before. The JSON file of older
  releases is still read, in memory and within its limits.
- **One read per verification.** `verify_data` remembers each content it has
  read with its stamp and reads it again only if the stamp changed; before,
  the work grew with saves times size. Nothing is remembered between runs.
- **Sync.** The folder format always allowed large content; only the 128 MiB
  check is gone (kept for file lists), and content is streamed both ways.
- `publication::fingerprint` streams too; its values are unchanged.

## The project's own data directory (0.9.1)

An owner `.ntv` names its store by path, so discovery never needed
`NTV_DATA_DIR`; the registry, sync settings and generated work directories
do. `engine/data_directory.rs` asks whether the registry in use selects this
store and project. `require_its_data_directory` stops sync, sync status, new
work views, access changes, `work run` and the upgrade's backup before they use
it. Another copy of a project (a second computer's,
or a restored backup) has the same project ID, so a lookup by ID alone is not
enough. `doctor` and the owner inspections still refuse, but `explain`
replaces the invalid-link refusal with `Error::OtherDataDirectory` when store,
project, owner view, its version, principal and canonical root all match the
store's own record; any mismatch keeps the old refusal. `admin projects` stays
opaque. `status` reports it and carries on. NTV opens its data directory
without following links, so a linked one is refused with its real path
(`data_location::real_path`) instead of failing half way.

Output for people is built whole and written once (`output::say`); only a
closed pipe counts as success. Once a mutation has run, a failure to read or
write its result is `Error::NotShown`, never an ordinary failure; the request
record decides whether it has run. A journal that can be seen will be
finished, so failing to flush it is `RecoveryPending`. Scheduled backup jobs retry through
`Restart=on-failure` with `RestartMode=direct`, so `OnFailure` alerts once,
when the start limit refuses another try. The limit's interval is longer than
six of the slowest tries with their pauses.

## Sync through a folder (0.9.0)

`ntv sync` and `ntv sync get` ([user guide](docs/sync.md)). No store, journal
or backup format change, no new dependency, no NTV on the other side.

- **What is shared.** The line of saves (parent chain of the owner's head
  snapshot) and `Policy.ignores`. Operation logs differ per computer from the
  first day (a nightly backup records an operation), so they are not shared:
  a receiver records each save under its own next sequence number. Snapshot
  IDs, parents, manifests and content are identical everywhere.
- **Folder** (`sync.rs`, `sync/pack.rs`). Numbered immutable files
  `00000001.ntvsync`, …: `ntv-sync 1\n`, 16-digit header length and `\n`,
  JSON header, content, 64 hex digits (BLAKE3 of everything before). The
  header holds project identity, writer's store format, number, checksum of
  the previous file, saves (oldest first), the ignore list, and the name and
  size of each content file (`objects/`, `manifests/`, `trees/` only). A
  sender adds one file with the saves and content the folder lacks.
- **Place** (`sync/place.rs`). Three operations (newest, read, add), each a
  small POSIX `sh` script: through `ssh -T HOST`, `--ssh PROGRAM`, or `sh`
  for a folder here. Every step's result is checked by itself: a listing or
  size that fails is an error, not an empty folder. Adding writes a private
  temporary, checks its size, flushes it, checks that the previous number
  still ends with the expected checksum, `ln`s it to a number that must not
  exist, and flushes the folder (`sync FILE` where `sync --help` offers it,
  else everything). Whoever finds a file it did not know flushes the folder
  again before accepting it, so a failed flush is not forgotten. Two senders
  cannot overwrite each other; the later one reads again. Every value put in
  a script is a number, a checksum, a UUID, or the folder as one
  single-quoted word. A local folder may not be inside an NTV project, agent
  work or NTV's data.
- **Position** (`sync/settings.rs`): `<data dir>/sync/<project>.json`, with a
  lock so one sync per project runs at a time. It remembers the place and the
  newest file seen and is only a shortcut: if the folder does not match it,
  everything is read again from file 1. A sync that finds it untrue and then
  stops forgets it (`after_failure`), so `status` claims nothing. `left_out`
  numbers the project's saves its line goes on without, worked out from the
  operation log by every sync. A program given as a path is kept absolute.
- **Decision** (`sync::relate`, `engine/sync_step.rs`). The two lines are the
  same up to a point and share nothing after it: send, receive, both changed
  (combined since 0.11.0; before, `SyncBoth` and nothing done), or unrelated. An older save that comes again,
  or a known save with another file list, makes the folder damaged; saves
  that were set aside here do not come in again (`SyncReturns`). The
  network is used without the store lock; the decision is made under it, from
  the current state. `--take-theirs` receives from the last common save; the
  saves left out stay in the operation log and are named by number.
- **Receiving** (`engine/sync_incoming.rs`, `sync_receive.rs`). Everything is
  checked before anything changes: every file list is rebuilt and validated,
  all content is present with its recorded size, names fit the disk, no save
  comes twice. Missing content is installed first (harmless if the run stops
  there). Then one journal carries the snapshots, operations, evidence pins,
  policy, view and the folder change; `finish_journal` accepts a version step
  equal to the number of operation records in the journal, which must be the
  ones right before `next_operation`. A received undo or redo is recorded as
  a save. What a save changed is recorded against its own parent.
- **Receipt.** Before that journal, `<project>.unfinished.json` beside the
  settings notes what is about to change (`Unfinished`), the ignore list
  alone included. Any NTV command may finish the journal; `finished_since`
  then recognises the change by the number and checksum of its last operation
  record. The next sync reports it with the place it used (`earlier`, apart
  from its own work) and continues from there, `status` too; the settings
  remember which change they include (`includes`).
- **After sending** (`settle_sent`). The merged ignore list changes the
  policy here only once the file is in the folder, merged again with what
  changed here meanwhile; saves made meanwhile are counted in `unsent`. An
  error after something was sent or received is `SyncPartly`, with the report
  so far.
- **Unsaved files.** The folder is scanned with only those ignore rules both
  lists have, so a file that stops being ignored is seen. An unsaved change
  in the way of an incoming one stops the sync (`SyncUnsaved`); a file
  deleted here and changed there comes back; other unsaved changes stay. When
  the first save that records permissions arrives, files that still have the
  0600 or 0700 NTV gave them in format 4 take its permissions; others keep
  their own, as an unsaved change. A save without permissions (from format 4)
  never changes those here, except for a changed executable flag. In a
  format 4 store a replaced file gets 0600 or 0700, so sync refuses to
  replace one with other permissions until the upgrade. Unsaved
  files that a new rule hides are named (`now_ignored`).
- **Ignore lists** merge three ways against the list at the last position:
  additions from both sides stay, removals from either side count. A rule
  that would hide a file of the newest save is dropped on every path (sent,
  received, `sync get`), as `ntv ignore` would refuse it. No plan is started
  that would write a file under a rule that hides it
  (`materialization_planned::refuse_hidden`, `IgnoredReturns`): undo and redo
  used to stop half way there.
- **`sync get`** (`engine/sync_get.rs`, `sync_pending.rs`) builds and fully
  verifies a store, writes the files beside the new folder (`.ntv-tmp-UUID`,
  which no project can save), and only then writes a bootstrap record of its
  own (`sync-get.json`) with the place, the result to report and the identity
  of both. It shares the lock of `ntv start` and adoption for that folder, and
  none of them starts while another one is unfinished. `finish_bootstrap`
  moves the files into place (`publish_output`), then the store, registry
  entry and `.ntv`. Repeating a run that stopped anywhere finishes it and
  leaves later edits, saves and settings alone; it needs the same place, but
  not the folder. One of which nothing was published is dropped, by its
  recorded identities, when a project was started around it. When the same
  project came to this computer another way, an unfinished one can no longer
  be finished (`abandoned`): what it staged is removed, and a folder already
  in place stays as an ordinary one. Links in the destination's path are followed
  first; every check is about the resolved folder, which may not be the
  current one.
- **Overlapping set-ups** (`engine/setup_overlap.rs`). Start, adoption and
  `sync get` hold one more lock per data directory
  (`bootstrap/lock`, after the folder's own; `Busy` after 10 s) from the last
  look at the folders around until the locator exists. Under it, an
  unfinished set-up inside or around the folder refuses the new one, as long
  as its files and history are still there. A project started around a
  finished one is allowed, as before.
- **Limits.** 128 MiB per saved file until 0.10.0, none since; content archived here and not yet sent
  gives `HISTORY_ARCHIVED`; a format 4 store refuses files written by a
  format 5 one until upgraded.

Regressions: `ntv-core/tests/sync*.rs` (every fault point), `sync/*_tests.rs`,
`scripts/test_sync.py` (CLI; `NTV_SYNC_PLACE` runs it against a server),
`scripts/rehearse_sync.py` (copies of live projects), `scripts/test_sync_gate.py`.

`scripts/ntv_sync_gate.py` is an optional forced command for an SSH key
([guide](docs/sync.md)). It runs a request only if it is one of the three
scripts of `sync/place_scripts.rs`, for the one folder in its argument, and
picks the staging name itself, since a leftover staging file can be a second
name of a synced file. It has its own copy of the scripts; the test fails
when they differ, so change both together and copy the gate to the server.

## Human surface (0.8.0)

CLI-only changes to what a person sees; store format, journal, `--json`
results, MCP tools and recorded request arguments are those of 0.7.1.

- **Save.** `Command::Save.description` is optional. `save_view::describe`
  runs after discovery and authorization and before `request_flow::prepare`:
  on a terminal standard input it asks, otherwise the description is made
  from the status report (`save_view::automatic`). `checks::invalid` refuses
  a missing description with `--json` or `--request-id` (exit 2), so a
  recorded request always carries the caller's own text; `save` never gets an
  allocated request ID.
- **Diff.** `read_actions::bare_diff` turns a flagless human `diff` in the
  owner directory into `--unsaved` when the status report has changes and
  prepends a heading. JSON and work directories keep `Context::content_diff`
  as it was.
- **Start.** `start_view::run` (human, no `.ntv` yet, no `--exclude`, no
  `--request-id`, terminal) proposes existing top-level generated names and
  plain `.gitignore` entries (`candidates`), then every symbolic link outside
  the chosen exclusions (`start_links::find`, never followed), and passes
  accepted names as initial exclusions. Core `start_options::exclusions` now
  accepts a symbolic link as the final component of an exclusion
  (`checked_exclusions(.., true)`, as adoption): the link is recorded as
  ignored and never read; a link as an ancestor, or not excluded, is refused
  (`Error::Symlink`). The resulting state is the one `ntv ignore LINK`
  already produced after start.
- **History.** `Context::history_query_display(query, human, details)`:
  human pages are newest first, saves only unless `details`, text matched
  ignoring case; selectors are assigned before filtering and reversal.
  The CLI lists five files per save unless `--details` (0.8.1).
  `history_query` (JSON, MCP) is `(query, false, true)`.
- **Parsing and help.** An unknown top-level command found in `habits.rs`
  prints guidance (exit 2; JSON parse errors unchanged). The four script
  options are hidden globals listed by hand in the top-level help.
  `help::tests::help_is_help_on_every_command` pins that `--help` never runs
  a command.
- **Output.** `output::escaped` leaves quotes raw; `shown_line` (diff and
  restore-preview lines) also leaves tabs and backslashes raw; control and
  invisible characters are always escaped. Failure classification lives in
  `error_codes::classify`. `here::hint` adds a top-folder path hint built
  from the typed words only.

Regressions: `scripts/test_human_080.py` (pty-driven), CLI unit tests,
`ntv-core/tests/{start_setup,adoption_symlinks,history_human}.rs`.

## Store format 5: folder trees and restored modes (0.7.0)

Tickets NTV-010 and NTV-002 (roadmap Phase 1 item 3). No new dependency.
Design and its two deliberate deviations from the 2026-10-17 modes plan:
[docs/plans/format-5-2026-10-20.md](docs/plans/format-5-2026-10-20.md).
Additive interface features `store-format-5`, `tree-manifests`, `restored-modes`;
`store_formats` = `{"read":[1..5],"write":5,"writable":[4,5]}`.

**Compatibility.** `model::readable_format` (1-5), `writable_format` (4, 5),
`records_modes` (5). A format 4 store stays format 4 under 0.7.0 and stays
byte-compatible with 0.6.9: capturing scans drop modes (`scan::for_format` in
`Context` scans, refresh and handoff capture), `install_manifest` writes flat
lists, and two guards refuse any mode reaching a format 4 record
(`modes::refuse_in_format` on manifests; `refuse_json_in_format` on journal
payloads, journal updates and `write_json`: any object with both `blob` and
`mode`). Journals are now written compactly (same checksum rule). New stores
(`start`, `adopt`) are format 5. 0.6.9 refuses a format 5 store as an
unsupported project format (`INTEGRITY`) without writing.

**Trees** (`trees.rs`, `trees_store.rs`, `store_manifests.rs`). A format 5
snapshot names `manifests/<d>.json` holding a root document
`{"format":3,"tree":T[,"list":1]}` (`list`: the flat list's own format when it
is 1). `trees/<d>.json` is one folder: `{"format":1,"entries":[...]}`, each
entry a file `{name, blob, size, executable?, mode?}` or a folder `{name, tree}`.
Digests are BLAKE3 of the exact bytes. `check_node`: strictly increasing names,
valid components (`validate_component`, no `/`), no two siblings equal after
case folding, lowercase 64-hex digests, file flags valid (`modes::validate_flags`);
below the root a folder is never empty. Limits (`trees_limits.rs`), applied
identically when saving (`within_limits`, before any node is written) and when
reading (`Budget`): at most 256 folder levels, 2^20 files, 2^21 files and
folders counted along every path, 256 MiB of path names and 32 MiB per encoded
folder node (native backup and adoption read nodes whole; about 250,000 entries
in one folder; a node file is size-checked from its metadata and read with that
bound, fenced, through the no-follow reader, also when a save finds it already
present); manifests and format 4 records are read the same way with a 128 MiB
bound (native backup's limit for a record); a crafted tree that
reuses one folder under many names stops there (comparisons allow twice that). Valid components,
order and case-distinct siblings imply every rule `check_manifest` applies, so
an expansion is recorded validated (`path::mark_validated`) instead of being
re-checked. `Store::manifest` expands a root (refused outside format 5) into
the same in-memory flat `Manifest`, in path order; nodes are memoized per
process (64 MiB of node bytes, then cleared). `install_manifest` (format 5)
builds every node in memory; absent nodes are written with `install_verified`,
existing ones are re-read through the bounded, no-follow, fenced `node_bytes`
and checked, all before any journal (`install_verified` itself now checks an
existing file without following a link at its name, by type and exact length,
while streaming at most that length, then fences it: descriptor unchanged and
the name still that file); a one-file save
writes the root document, the root folder and the folders on that file's path.
`manifest_changes` walks two roots together and skips equal folder digests
(flat lists fall back to the full comparison); navigation history and the undo
record's pins use it (`tree_step_changes`, `tree_entry`). `verify_required`
re-reads every node a required root reaches from disk through the no-follow
reader (`verify_tree_files`, no memo); `verify` checks every file in
`trees/` (orphans from interrupted saves allowed, as for content) and refuses
`trees/` files in a format 4 store; in a format 4 store a flat list or a
replayed journal carrying a mode is refused too. `trees` must be a real folder. Backups carry `trees/` and now refuse (instead
of silently skipping or including) a link, special file or path a restore
would reject, reading each entry through the anchored, bounded, fenced reader; archive retention
reads lists through `Store::manifest`, so a tree's objects stay pinned; archives
never remove manifests or trees. Adoption's frozen readers expand trees through
their anchored, size-limited reader (`trees::manifest_from_bytes`).

**Modes** (`modes.rs`). Recorded: `st_mode & 0o7777` (scans in format 5;
adoption records none, since its approved plan binds only the executable flag:
permissions are recorded from the first save after adoption). Validated: at most `0o7777`, owner read set, executable
flag equal to `mode & 0o111 != 0`. Tracked bits `mode & 0o755`: restore sets
exactly these (`install_mode`), and change detection (`same_mode`, `same_image`,
`holds`, scan classification, materialization, merge) compares only these, so
group/other write and setuid/setgid/sticky are recorded, never restored, and
never a change on their own. Entries without a mode (older history, conflict
content resolutions) keep 0600/0700. `fsinstall` creates the private temporary
0600, writes and verifies it, then sets the final mode (`temp_mode_set`), fsyncs
and renames, so an installed file already has its mode and replay needs no
later `chmod`; it refuses any mode outside `0o755` or without owner read.
Temporary cleanup accepts a complete temporary already carrying its final mode.
Before an exchange `recheck` reads the destination's full mode; the displaced
file is accepted only with that same mode (a `chmod` during the operation is a
divergence: the exchange is undone, `RECOVERY_PENDING`, `resume --keep-edits`
keeps the user's file). Deletion is verified the same way
(`materialization_remove`, new in 0.7.0; before it a file replaced between the
recheck and the unlink was lost): the file is renamed without replacing to the
journal's private temporary, checked through one descriptor (expected image and
the exact mode `recheck` saw) and unlinked only then; otherwise it is renamed
back (never over a new file) and the plan stops `RECOVERY_PENDING`. Replay
(`settle`) unlinks a quarantined file only if it is the stored expected image,
else puts it back. Accepted limit, as since 0.6.1: bytes written through a
descriptor opened before the exchange or quarantine and landing after the check
are not detected; writers must pause. Folders standing where a plan puts a file
are pruned through no-follow descriptors anchored at the root
(`materialization_prune`, 0.7.0; before it a folder swapped for a link was
followed). Upgrade validates its pre-upgrade bundle as a whole and accepts the
external archive packs a backup embeds (before 0.7.0 such stores could not
upgrade). One rule for every output: owner directory, work
directories, `restore --to`, artifacts, Git export (Git: 644/755). The recovery
rehearsal's proof copy stays private. Merge: executable flag and mode merge
three-way as one permission value; a missing mode matches any. Incompatible
changes conflict with reason `executable` (flag differs) or `permissions`
(`merge_permissions.rs`); conflict sides carry `mode`. Diffs report
`before_mode`/`after_mode` as octal text when recorded.

**Undo at scale** (`materialization_planned.rs`). Undo and redo set
`Store.planned_materialization` around their own journal: the survey observes
only the changed paths (stat-cache digests, no-follow fenced reads) and the
final check re-observes them. Anything unusual on or above a planned path (a
folder, link or other non-file at it, a non-folder ancestor, an ignore rule
covering it) falls back to the full-tree survey; crash replay (`recover`,
`resume`) and every other command keep the full survey. An unrelated file edited
during an undo therefore stays an unsaved change instead of stopping the undo.
Plan differences use a one-pass merge over path-ordered lists
(`materialization_planned::changes`). The undo window is unchanged from 0.6.3
(newest 4096 steps; oldest leave first under the 8 MiB record).

**Upgrade** (`engine/upgrade.rs`). 4 -> 5: owner, lock, recover, verified native
backup (`upgrade_backup_verified`), full `verify_data` (`upgrade_verified`), one
`upgrade` operation and `project.format = 5` in one journal; nothing else is
written (work records, access, history unchanged). Formats 1-3 go straight to 5
through the existing migration. Retrying the same request is idempotent.

**Rollback** (`scripts/rollback_format5.py`). 0.6.9 cannot read format 5. Run
with editors and agents stopped. Read-only checks first (inputs resolved once to
absolute paths and not inside the moved paths, which may sit inside the data
folder; no pending recovery; a complete 0.7.0 `status`, since an unignored link
can be saved by neither release; the pre-upgrade bundle restores with 0.6.9
on scratch paths, a final format 5 backup); then it freezes the project by
renaming the store and then the folder aside (`*.format5-<time>`, untouched;
no NTV command can use the project after the store rename), inventories the
frozen folder (folders with modes, files with SHA-256 and mode, link targets),
copies it, restores the bundle with 0.6.9 at the original store path, recovers
the project at its original path, moves entries only the restored save had to
`EVIDENCE/displaced/`, removes folders it should not have once empty, copies the
folder back and requires the whole namespace and the frozen folder to equal the
inventory before and after one 0.6.9 save (a receipt if nothing tracked differs).
Every move is a no-replace `renameat2`; each rename (the two freeze renames and
every displacement, after a recorded reconciliation plan) is recorded
write-ahead (pending, renamed, parent fsynced, done); new folders (evidence,
`displaced/` parents) are created one level at a time, exactly 0700, with each
parent fsynced, receipts and inventories exactly 0600 (`rollback_support.py`);
files are hashed in 1 MiB pieces,
with verify and a clean status. Each phase is fsynced to
`EVIDENCE/rollback.json`; any failure stops with the phase and kept paths
recorded and nothing deleted. Post-upgrade history survives in the kept store
and bundle (readable by 0.7.0), not in the active history; agent access must be
reissued.

## Review queue and save evidence (0.6.9)

Ticket NTV-009 (roadmap Phase 3 items 3, 4). No new dependency; store format 4
unchanged; additive features `review-queue`, `save-evidence`. Code: `ntv-core`
`model/evidence.rs` (records), `evidence.rs` (pending evidence, verify,
archive pins), `engine/evidence_capture.rs` (`save --attach`),
`engine/review.rs` (queue and items), `engine/review_actions.rs` (decisions,
attachment reads, the agent's notice); CLI `review_args.rs`, `review_view.rs`,
`mcp_review.rs` (tool arguments and output schemas).

**Records.** `Operation` gains an optional `evidence` member (omitted when
empty, so records without evidence are byte-identical to 0.6.8's):
`attachments[] {name, path?, blob, size}`, `check` (`passed`/`failed`),
`client` (MCP `clientInfo` "name version"), `program` (the file name of the
`work run` command's first argument) and `review {work, assignment, decision
(send_back/discard), note}`. Unknown values from later releases parse as
`other`; unknown members are ignored. Operation records are immutable and
written once; 0.6.8 deserializes them without the member, never rewrites
them, and backup/restore copy store files byte for byte, so nothing is lost.
New top-level store directories were avoided because 0.6.8's restore accepts
only its known ones. Attachment bytes are content objects (`objects/`,
BLAKE3), installed as transaction prerequisites of the save's operation,
together with `recovery/evidence-pins-N.json` (`{format, operation,
objects}`) for operation N. 0.6.8's history archiving keeps every object a
`recovery` record names (`retention_pins`), so its archive runs and archive
deletion never move or remove attachment bytes (review round 1 P1; tested
with retained 0.6.8 and a mutation check); 0.6.9's verify requires the pin
record for every operation with attachments, exactly as written (format 1,
the operation's number, its attachment objects in order).

**Attaching.** `Context::save_with(intent, SaveEvidence)` reads the files
under the store lock, then runs the ordinary save; `Store::take_evidence`
attaches the pending evidence to the save's operation (`save`, `save_work`,
or `save_receipt` for an unchanged save) and is cleared whatever happens.
The CLI turns relative paths into absolute ones against the caller's
directory before the request is recorded. A path inside the view root (after
lexical `.`/`..` resolution) is normalized as a project path and read with
`read_regular_no_follow` (no links in any component, regular file); it is
tied to that path (`name == path`). Work views need read and write permission
on it under the view's policy; outside the root only the owner may attach
(name = file name, untied), never the store; outside files too are opened by
walking every component without following links (`streaming::open` from
`/`). Each file is size-checked on the open descriptor before reading and
read with a bound (`min(16 MiB, what is left of 64 MiB) + 1`), and refused
(`STALE_STATE`) if it changed while read or its name no longer names it
(replaced or gone). Limits: 16 files, 16 MiB each, 64 MiB per save;
duplicate names refused; `--check` needs `--attach`.

**Visibility.** `attachment_visible`: the owner sees all; a non-owner sees an
attachment whose tied path it may read under its current view policy
(project policy ∩ task ∩ session), never an untied one. History shows
evidence only on entries the view sees unredacted (the owner's, or its own);
a work view's history also lists its own `save_receipt` operations that
carry attachments (only 0.6.9 writes those, so existing histories keep their
numbers; `visible_anchor` skips them).
`review attachment` returns `UNAVAILABLE` for anything not visible, exactly
as for a missing name. Review lists each attachment with `save` (the save it
came with; null for an unchanged save) and `entry` (its history entry number
in this view, unchanged saves included; null where the view's history omits
it); `--save #N` matches entry numbers, other references resolve to saves. Each
listed attachment also has `ref`, its 1-based place in the work's list (the
agent's operations oldest first, attachments this view may see), always set
even when the save is not in the view's history (for example after a path
it changed was denied); `review attachment FILE --work NAME --ref N` reads it
(`review_evidence::listed` gives the same order).

**Queue.** `Context::review_queue(all)` lists `works()` (a work view: its
own) that are active or conflicted (`--all`: every work). One pass over the
store's published operations serves every listed work (`operations_by_work`);
`review_item` does the same for one work; every record routed to a work must
have a valid time. Before format 3 records carry no work identity, so work
directories get `UPGRADE_REQUIRED` from review (status and `work show` omit
it there); the owner reviews legacy stores by principal. Operations belong
to a work
(`attribution.assignment_id` equal to the work's id, a review decision
naming it, or for format < 3 the agent's unattributed saves). State:
`decision_needed` (pending handoff), `conflicts`, `accepted`, `discarded`
(closed with a discard decision last), `closed`, `refresh_needed`
(conflicted work whose conflicts are all decided is `refresh_needed` or
`ready`, never `conflicts`; it is not sent back, since it cannot save),
`sent_back` (newest review decision is send-back and no later save by the
work's agent follows it), `no_changes` (no changed files against its base),
else `ready`. (`no_changes` means no net file change; evidence-only saves
still count in `saves`.) For a work view, only operations its history shows,
or that carry an attachment it may see, contribute to `saves`, `last_save`,
labels and the check; a hidden evidence-only save leaves no trace. `sent_back` is reported separately (true while the newest
decision is a send-back and the agent has made no save since, for active or
conflicted work; undo and other operations do not answer it), so a work can be both sent back and
`refresh_needed`; owner status then gives `review_state: "sent_back"` (a pending handoff or
conflicts keep the work under "Waiting for your decision" with its existing
route). A review decision belongs only to the work its `assignment` names
(routing, notes and `sent_back` ignore it elsewhere); verify refuses an
attributed one. Attachment names are checked with the same rule when
attaching and by verify (`evidence::valid_name`: no control character). Author: policy principal kind; model/provider/executor from the
active access grant (`AuditIdentity`) or the newest attributed operation;
client and program from the newest evidence carrying them; `verified:
false` always; without current access, each of model, provider and
executor comes from the newest of its saves that recorded it. Check: the newest evidence with a check all of whose attachments
this view may see (save number
in the view's own numbering, or null for an unchanged save), else
`not_recorded`. Files: projected base vs current manifests (`diff --work`).

**Decisions.** `review_decidable` refuses accepted, closed, discarded and
handoff-pending work (send-back also conflicted work). Accept's preflight
`review_acceptable` (`review_preflight.rs`, used by preview, the question
and `--yes`) also refuses work needing a refresh (policy, access or archived
history: `require_refreshed_history`) conflicted work whose conflict set
is stale, and any accept while the owner directory has unsaved edits
(combine would safety-save them first and merge against that, so the
preview would not be exact; `work combine` keeps its automatic safety
save), so a refused accept writes nothing. Accept then runs
`Context::accept`, combine refusing (not safety-saving) unsaved edits its own
scan finds, which closes the interval after the last check. Its preview shows `accept_plan`: the
same `merge_manifests` call combine makes (decided conflicts included) with
object installation suppressed (`Store::plan_only`), classified against the
current files;
`combine` itself refuses those two cases before its safety save as well
(covering edits made between preflight and apply). `inspect` (work list,
work show, review state, status) counts archived history the work has not
taken in as needing a refresh (format 4, open work only), as combine does.
`combine` builds its materialization's expected state from the scan it
checked and safety-saved, not from a second look, so an edit made after
that scan blocks the change (named; `admin resume [--keep-edits]`) instead
of being replaced (a pre-existing race in 0.6.8's combine, fixed here).
An unchanged save keeps evidence only when it has attachments (labels alone,
from a `work run` that changed nothing, are dropped). Accept runs
`Context::accept`: combine's merge and conflict behaviour, refusing unsaved
owner edits its own scan finds (the CLI records the request as `Combine
{work_name}`, so a retry matches either form).
`send_back` appends metadata operation `send-back` (owner actor, review
evidence; no mutable record changes). `discard` is `close_locked` with action
`discard` and the review evidence. Request matching uses the command name as
the action (`send-back`, `discard`), which 0.6.8's request verification also
accepts. Command capabilities: `review` → inspect; `send-back` and `discard`
have none (work views are refused before anything runs), and both require the
owner. Confirmation: `request_flow::prepare` → `confirm::review` (human
preview and question; `--yes`; no terminal: exit 2); `checks::invalid`
refuses `--json` without `--preview`/`--yes`; `--preview` is read-only.

**Status and inspection.** The owner dashboard computes the review state of
all open work in one pass (`review_queue`) and adds `work_waiting[].review_state`
and `review_next_action` (existing fields, including `next_action`, keep their
0.6.8 values; text points at `ntv review`; a "Sent back, waiting for the
agent" group). A work view's `status` adds `data.review` (`review_notice`)
and `work show` adds `review`. `verify` checks evidence (`verify_evidence`:
names, paths, count, the 16 MiB / 64 MiB limits, a check only with
attachments, object size and integrity, the pin record; a review
decision must name a work whose id is its `assignment`, be recorded by the
owner, unattributed, with the matching action and a note as the writer
would record it (trimmed; send-back non-empty; at most 4096 bytes)); every
work must have its own identity (`verify_unique_work`; every review read
checks it across all work records too, since 0.6.8 does not);
`reclaimable` keeps every attachment object out of archive cleanup. The
record part of those checks (`Store::check_evidence`: evidence only where
writers put it (attachments and labels on `save`/`save_work`/`save_receipt`,
a decision alone on its own record, never an empty member, `client`/`program` exactly as `label` records them),
a valid time,
names, paths, sizes, limits, review records; no content read) also runs on every evidence record
that history, review routing (`operations_by_work`) and attachment reads
see, so malformed records restored by 0.6.8 fail closed there too.

**MCP.** Tools `review` (`all`) and `review_show` (`name`, bound under the
broker) map to `Command::Review`; `save` adds `attach` (`Kind::Paths`:
1-16 distinct canonical project paths) and `check` (`Kind::Check`), with
`dependentRequired {check: [attach]}`. `Executor::call` passes the client
label (from `initialize` or the request's `_meta` clientInfo), recorded via
`mcp_review::labelled`; it is not part of recorded request arguments.
Decisions and `review attachment` are not tools and fail `permitted`.

## MCP server for agents: `ntv mcp` (0.6.8)

Ticket NTV-008. Model Context Protocol over the stdio transport
(newline-delimited JSON-RPC 2.0), implemented with `serde_json` and `std`
(no MCP crate, no new dependency); `libc` (already in `ntv-core`) for the
broker's peer check. No store or record change; JSON results are unchanged
except that `work-run` with `--mcp` adds `data.mcp`. Additive feature
`mcp-server`. Code: `mcp.rs` (protocol), `mcp_tools.rs` (the tool table),
`mcp_schemas.rs` (schemas), `mcp_args.rs` (arguments to commands and the
allowlist), `mcp_call.rs` (running a call), `mcp_broker.rs` and
`mcp_relay.rs` (`--mcp`), `dispatch.rs` (shared with the command line), and
`ntv-core` `mcp_channel.rs`.

**Protocol revisions.** Verified on 2026-10-19 against
modelcontextprotocol.io: the current revision is **2026-07-28**, which is
stateless (no `initialize`, `notifications/initialized` or `ping`; each request
carries `_meta["io.modelcontextprotocol/protocolVersion"]` and
`...clientCapabilities`; `server/discover`; results carry `resultType`). NTV is
a dual-era server, as that revision's compatibility rules allow:
- a request with that `_meta` key is served statelessly: version not
  `2026-07-28` → `-32022` with `data.requested` and `data.supported`
  (`["2026-07-28"]`, the versions that path accepts; the 2025 revisions are
  negotiated only through `initialize`); `clientCapabilities` must be an
  object (its `roots`, `sampling` (and its `context`, `tools`),
  `elicitation` (and its `form`, `url`), `experimental` and `extensions`
  members, and each extension, objects), a present `progressToken` a string
  or number, a present `clientInfo` an object with string `name` and
  `version`, a present `logLevel` a logging level (else `-32602`); extension
  keys are allowed; missing
  `clientCapabilities` → `-32602`; results get `resultType: "complete"` and
  `_meta["io.modelcontextprotocol/serverInfo"]`; `tools/list` and
  `server/discover` add `ttlMs` (300000) and `cacheScope` (`"private"`);
  `ping` is method-not-found;
- the first valid exchange pins the connection's era: after `initialize`,
  a request with 2026-07-28 `_meta` is `-32600`; after a valid 2026-07-28
  request, `initialize` is `-32600`;
- `initialize` selects the 2025 handshake for that process, once: it needs a
  string `protocolVersion`, an object `capabilities` and `clientInfo` with
  string `name` and `version` (else `-32602`); with 2026-07-28 `_meta` it is
  refused (`-32602`), a second one is `-32600`. The client's version is echoed
  if it is `2025-11-25` or `2025-06-18`, otherwise `2025-11-25` is offered;
  then `tools/list`, `tools/call` and `ping` work without `_meta`;
  capabilities are `{"tools":{"listChanged":false}}`;
- `tools/list`/`tools/call` with neither → `-32602`; unknown method → `-32601`;
  invalid JSON or a line over 4 MiB → `-32700` (id null); a non-object
  message, a batch, a wrong `jsonrpc`, a null or non-integer id (signed or
  unsigned 64-bit integers and strings are accepted), or an object that is
  neither a request, a notification nor a well-formed reply (a `result`
  object, or an `error` object with integer `code` and string `message`) →
  `-32600`;
  notifications and client replies get no answer. Standard output carries
  only protocol messages; standard input closing ends the server (exit 0).

**Tools.** A closed table; each runs exactly one ordinary command:

| Tool | Command (`ntv --json …`) | Arguments |
|---|---|---|
| `status` | `status` | none |
| `save` | `save INTENT` | `intent`, `request_id`, `expected_version` |
| `diff` | `diff` | `summary`, `unsaved`, `work`, `from`+`to`, `path` (with from/to) |
| `history` | `history` | `text`, `path`, `since`, `until`, `limit` 1-1000, `offset` |
| `undo` / `redo` | `undo --preview` / `undo --yes` (redo alike) | `apply` (default false: preview); `request_id`, `expected_version` with `apply: true` |
| `work_list` | `work list` | none |
| `work_show` | `work show NAME` | `name` |
| `work_refresh` | `work refresh NAME` | `name`, `request_id`, `expected_version` |
| `work_conflicts` | `conflicts NAME` (hidden earlier name; the conflict list) | `name` |
| `work_resolve` | `work resolve NAME PATH --choose S` or `--delete` | `name`, `path`, `choose` (project/work) or `delete: true`, `request_id`, `expected_version` |

Tool calls are rate-limited per server process (broker: per run, across
connections): 100 at once, refilled at 50 a second (`mcp_wire::RateLimit`);
every `tools/call` is counted before anything else; a refused call runs
nothing: for a known tool it is a tool result with `isError` and code
`RATE_LIMITED` (retryable), otherwise JSON-RPC `-32000`.
`request_id` (a UUID) and `expected_version` are `--request-id` and
`--expected-version`: a lost response is retried with the same `request_id`
(on any connection) and returns the recorded result. `--from-file`
resolution is not offered (it reads a file named by the caller).
In a work directory `save` saves the work, as on the command line.

**Schemas.** `inputSchema` (JSON Schema 2020-12, the MCP default dialect):
`additionalProperties: false`; strings 1-4096 characters (names and save
references 1-256), no NUL; a work name has no leading `-`, `/` or control
character; a path must be canonical as NTV writes it (`ntv_core::
is_canonical_relative`: relative, non-empty parts, no `.`/`..` part, no
backslash, no reserved name such as `.ntv` or `.git` in any case, Unicode
NFC), with no leading `-` or control character (the schema pattern states all
but the reserved names and NFC); a save reference has no leading `-` or control character; days
are `YYYY-MM-DD`; `limit` and `offset` are JSON Schema integers (`1`,
`1.0` and `1e0` alike), `offset` at most 10^9; the command line's combination rules (`from`/`to` together,
`path` needs them, `work` excludes `from` and `unsaved: true`, exactly one of
`choose` and `delete: true`) as `dependentRequired`/`not`/`oneOf`.
`mcp_args::validate` checks the same rules; a refusal is a tool result with
`isError: true` and the `--json` failure shape, code `INVALID_ARGUMENTS`
(MCP: input validation errors are tool execution errors). An unknown tool, a
missing or non-string name, or present non-object `arguments` (including
`null`; omitted means none) is a JSON-RPC `-32602`.
`outputSchema`: the unchanged `schema_version` 1 result object
(`schema_version`, `command` = the tool's command, `outcome`, `data`, `error`);
for a failed outcome `data` is an object or null and `error` has `code`,
`message`, `retryable`, `next_action`; otherwise `data` is described per tool
and `error` is null.

**Same results, same authority.** Arguments become typed `Command` values
directly (no argument list is parsed, so no value can act as an option);
`mcp_args::permitted` then admits only Status, Save, Diff, History, Undo, Redo,
Works, Inspect, Refresh, Conflicts and Resolve without a file: no archive,
archive deletion, share, upgrade, forget, backup restore, recover, resume,
export, backup, artifact, verify, start, combine, close, capabilities, scope,
access or `mcp` command can run, whatever the tool name or arguments.
`dispatch::run` is the command line's own path after parsing (argument checks,
request allocation for undo/redo apply, discovery, `authorize_command`, request
flow, actions, receipt, failure codes), run in the server process with JSON
results captured in a thread-local buffer (`output::capture`) instead of
written to standard output. The result line is returned verbatim as the text
content and parsed as `structuredContent`; `isError` is true exactly for
outcome `failed` (`conflicts` and `incomplete` are results). The digest cache
is persisted and then cleared after every call, so each call starts as a new
`ntv` process would. A panic is caught and reported as `FAILED`.

**Broker (`ntv work run NAME --mcp …`).** Inside a run the store is
invisible, so a server started there cannot work. With `--mcp` the unconfined
NTV process serves the tools for that work only:
- relay: NTV copies its own executable to `TMPDIR/bin/ntv` (0700) in the
  run's private TMPDIR and puts that directory first on the command's `PATH`
  (NTV's install may lie inside a protected data location, where the sandbox
  cannot execute it). `ntv mcp --connect` connects to `mcp.sock` beside its
  own executable (`current_exe`), so it needs neither environment variables
  nor inherited descriptors (Codex 0.163 closes every descriptor but the
  standard streams for the MCP servers it starts, and passes only some
  environment variables; `PATH` and `TMPDIR` among them), and copies standard
  input/output both ways. It opens no project, store or file;
- socket: once the private TMPDIR exists and before the command starts, NTV
  binds a Unix stream listener at `TMPDIR/bin/mcp.sock` (`RunRequest.broker`
  callback). The sandbox may connect to it (the TMPDIR grant includes
  `RESOLVE_UNIX`); nothing is added to the Landlock allowlist;
- who is served: after `accept`, `mcp_channel::peer_in_run` requires the
  peer (`SO_PEERCRED`) to have NTV's user ID and to be a descendant of the NTV
  process (walking `/proc/PID/stat` parents; NTV is the subreaper of the run,
  so orphaned run processes are re-parented to it), and the process
  descriptor from `SO_PEERPIDFD` to be alive after the walk (so the process ID
  was not reused meanwhile). Anyone else (an unconfined process, another
  run, even one granted `--write` on this TMPDIR) is closed unanswered. At
  most 8 connections at once;
- authority: every call runs with `Scope { cwd: work directory, pin: work's
  view, link: the bytes the broker expects }`: `Context::discover_pinned`
  reads only `WORK/.ntv` (no parent is searched; a link or non-regular file is
  not a binding), requires it to equal those bytes and name that view, whose
  recorded root must be that directory, and its second read (after the store
  lock) to equal the first byte for byte, so a link swapped between the reads
  fails `INVALID_BINDING` before anything is written. A `name` or
  `work` argument other than the run's work is refused (`INVALID_ARGUMENTS`)
  before anything runs; recovery blockers are never looked up for a pinned
  call;
- link: before each call the work's `.ntv` must equal the bytes NTV expects
  (else `INVALID_BINDING`, nothing runs). After a call NTV expects exactly the
  link it writes for that view now (`mcp_channel::expected_link`: project,
  view and the stored view version, serialized as NTV writes it), read from
  the store's project and view records under the store lock, never from the
  work's `.ntv`. If that fails, the broker is poisoned: every later call is
  refused and the run cannot save (`RUN_NOT_SAVED`, "could not be
  confirmed"), whatever link is put back. The end-of-run check compares
  against the expectation, so `--save` still works after saves through MCP
  but never through a link the command changed, even during a call;
- lifetime: calls run one at a time; after the command and its leftovers have
  ended, NTV closes the broker: a closing flag is set first, so a call
  waiting for its turn is refused even if it gets the turn before NTV does;
  the call in progress finishes; every connection is shut down and joined;
  only then come the link check and any `--save`. `data.mcp` (`connections`, `calls`) is added to the
  `work-run` result.

Regression: `scripts/test_mcp.py` (+ `mcp_support.py`, `mcp_broker_checks.py`,
`mcp_inside.py`): protocol over real stdio, schemas validated against every
result, results byte-identical to `ntv --json` for read tools (owner and
work) and the same failures, refused tool names and arguments with the store
unchanged, schema and server agreeing on a corpus, the stateless revision,
help placement, and the broker (only its work, link tampering, an
unconfined process and another work's run refused, a client that closes
inherited descriptors served, no save after the run, `--save` after MCP
saves, relay without a broker; debug builds: a call in progress when the
run ends, a call queued behind it, a link rewritten during a call or
between pinned discovery's two reads (fault point `pinned_discovery_reread`),
a panic in a call, a link that cannot be confirmed after a call), retries with `request_id` across connections, stale
`expected_version`, and the rate limit (known and unknown tools).
Unit tests: `mcp_tests.rs`, `mcp_protocol_tests.rs`,
`ntv-core/tests/pinned_discovery.rs`.

## Sandboxed agent launch: `ntv work run` (0.6.7)

Ticket NTV-007. Linux Landlock through direct system calls (`libc`, already a
dependency); no new crate, no external tool, no store, record or JSON format
change. Additive feature `sandboxed-work-run`.

`ntv work run NAME [--read PATH]... [--write PATH]... [--save INTENT] -- CMD [ARGS...]`
starts CMD in the work directory of active work NAME (owner view, or the work's
own directory) and waits for it.

**Fail closed.** `landlock::Ruleset::new` requires Landlock ABI 9 or newer:
ABI 9 adds `LANDLOCK_ACCESS_FS_RESOLVE_UNIX`, without which a confined process
could connect to a pathname UNIX socket such as the D-Bus session bus and have
a service (for example the systemd user manager) run code outside the
sandbox. Older or absent Landlock, a ruleset or rule error, a failed
`PR_SET_NO_NEW_PRIVS`, `landlock_restrict_self` or `close_range` refuses the
run (`SANDBOX_UNAVAILABLE`, exit 1, nothing executed); there is no weaker mode. A newer
ABI is used with the ABI-9 rights: rights a future ABI adds restrict operations
that are outside NTV's stated guarantees anyway, so a newer kernel never gives
less than the audited ABI 9/10 behaviour.
A run with a terminal (a standard stream, or a controlling terminal found by
opening `/dev/tty`) is also refused unless
`/proc/sys/dev/tty/legacy_tiocsti` is `0`, because TIOCSTI would let the
command type into the parent shell. Debug builds can simulate the ABI
(`NTV_TEST_LANDLOCK_ABI`) and the TIOCSTI setting (`NTV_TEST_LEGACY_TIOCSTI`);
both hooks are compiled out of release builds.

**Ruleset.** Handled: every filesystem right through ABI 9 (bits 0-16) and the
scopes `SIGNAL` and `ABSTRACT_UNIX_SOCKET`; network rights are not handled, so
TCP/UDP stay open. Rules (path-beneath, from `O_PATH` descriptors opened in the
parent):
- work directory, private TMPDIR, each `--write`: all rights;
- `/usr /bin /sbin /lib /lib32 /lib64 /libx32 /etc` (existing ones, assumed
  root-managed; `/opt` is left out): execute, read file, read directory;
  `/proc`: read file and directory;
- `/dev/{null,zero,full,random,urandom,tty,ptmx}`: read, write, truncate,
  device ioctl. Not `/dev/pts` (other terminals of the user); inherited
  terminal descriptors keep working;
- the resolved target of `/etc/resolv.conf`; the command's resolved file
  (found like the shell: a name with `/` relative to the caller's directory,
  otherwise the first executable on `PATH`, relative entries included)
  (read and execute); each `--read` (read, execute, list).
A non-directory receives only file rights.

**Target (`Context::run_target`).** The project must be at the current store
format (`UPGRADE_REQUIRED` otherwise: legacy formats cannot prove current
access). The caller must be the owner or the work's own view (`UNAVAILABLE`
otherwise, also for another work of the same agent). The work's recorded directory must be a
real directory (not a link, canonical path equal to the record) whose `.ntv`
parses and names this project and the work's own view; otherwise
`INVALID_BINDING`. Exempt from protection are only the target's own current
records (its view record, its work record, executions of its view, in its own
store, and completed access replacements whose target is its view) naming
exactly its directory, and, when the work's own agent launches
it, the caller's directory inside it. Any other record at or below the work
directory (another project's store placed there, say) refuses the run.

**Allowlist check (`sandbox_paths`, `sandbox_checks`).** Protected locations:
NTV's configured data directory, `~/.local/share/ntv` and
`$XDG_DATA_HOME/ntv`, this project's store, every store registered in any of
those data locations (a missing registry lists nothing; any other error, or a
registry or pending journal that is not a regular file, fails the run), the
caller's view root and current directory, and every directory named in the
view, work, execution and handoff records (`root`, `source_root`, `directory`)
every external history archive in the retention catalog and grants
(`output`, `destination`), and every absolute path in request results and
recovery records (backup files, export, copy and recovery destinations,
adoption copies) and a pending `transaction.json`, of this store and of every
registered store, including removed ones; and every path in the bootstrap
(start, adoption, upgrade), recover-request and restore-request records of each
data location. Records exempt only the work's exact directory (its own records,
and this project's request results naming it, such as access issue/replace);
only the caller's own directory, when the work's agent launches its own work,
may lie inside it. A
registered store that does not exist keeps its own path protected but
contributes no record-derived paths; any other error (permission, a
non-directory, unreadable records, an unsupported registry format, or a
registered store's `project.json` that is missing, damaged or in an
unsupported format: `INTEGRITY`) fails the run. Allowed paths inside a directory holding a `.ntv`
link, or inside an NTV store or data directory (recognized by layout, any
registry), are refused too; these probes fail closed on any error but "not
found".
Each allowed path is opened first and checked through what was opened (a
non-UTF-8 resolved path is refused, since grants are reported in JSON): its
resolved name (`/proc/self/fd`) and the (device, inode) chain of it and its
ancestors. An entry is refused (`SANDBOX_PATH_REFUSED`, exit 2) when it is,
contains, or lies inside any protected location, by name or by identity, so
symbolic links, `..`, `/proc/self/root/...`, alternative spellings and bind
aliases of a protected directory itself are caught. A missing protected path
still guards its existing ancestors. The work directory must lie inside a data
location and must not be or contain any other protected location; no ancestor
of it may hold a `.ntv` link or look like an NTV store, and none other than
that data location may look like an NTV data directory. Entries
inside the work directory are already covered and skipped. The refusal names
the caller's own path, never the protected location it hit. Landlock cannot
see what is already open or linked, so NTV also refuses: a regular file with
more than one link anywhere in the work directory; a standard stream that is a
regular file or directory failing the same check, or a regular file with more
than one link (an unlinked here-document file passes); a TMPDIR parent inside
a protected location or the work.

**Inventory of grants (`sandbox_inventory`).** The work directory, `--read`,
`--write`, the command file and the resolver file are walked through the
pinned `O_PATH` descriptor Landlock receives (`/proc/self/fd/N`, no link
following below it, at most 2,000,000 entries, any walk error refuses): an
entry named `.ntv` in any letter case (except the work's own top-level link),
a directory with a protected identity, or a directory laid out as an NTV store
(`project.json`, `objects/`, `manifests/`) or data directory (`registry.json`,
`registry.lock`) refuses. In a writable grant (`--write`, and the work
directory, checked before) any regular file with more than one link refuses.
In read-only grants such files (any owner) are collected; only if there are any, every outermost existing protected
location is walked (skipping the target work, which holds none) and a
multi-link file with a collected identity refuses. A protected root that does
not exist, or an entry removed during the walk, is skipped; any other error
refuses. Handoff records are read at every nesting level; a non-regular entry
among the records fails the run (`INTEGRITY`), as NTV's own store reader does. Mounts of parts of protected trees are not detected (THREAT_MODEL.md).

**Process.** First, any closed standard descriptor (0-2) is filled with
`/dev/null`, so no descriptor NTV opens later can take its number. The parent
resolves the work (`Context::run_target`: active,
current access, nothing to refresh or decide), takes an exclusive `flock` on
the work directory and resolves it again under that lock (the second result is
used; a second run of the same work fails `BUSY` before starting). The lock is
held through cleanup and any save, and is also kept open in the command at a
descriptor of 250 or above, reserved before spawning (without close-on-exec), so it lasts while any process of the
run lives even if NTV itself is killed; the direct child also gets
`PR_SET_PDEATHSIG` (SIGKILL) and does not start if NTV is already gone. A
process of the run can deliberately close or unlock that descriptor, giving up
its own work's protection. It records the exact `.ntv` bytes and the
protected list, releases the store, builds the ruleset and allowlist, checks
the TMPDIR parent, creates a private TMPDIR there with mode 0700 and then sets
0700 exactly (independent of umask; removed if that fails), and spawns the command (`sandbox_process`) with
`pre_exec`: default and unblocked SIGINT/SIGQUIT (checked), `PR_SET_NO_NEW_PRIVS`,
`landlock_restrict_self`, then `close_range(3.., CLOSE_RANGE_CLOEXEC)` so no
inherited descriptor above stderr reaches the command. The parent sets
`PR_SET_CHILD_SUBREAPER` and ignores SIGINT/SIGQUIT while waiting (checked; a
terminal's Ctrl-C reaches the command). When the command exits, the parent
reaps every remaining descendant (they re-parent to it even after `setsid`):
SIGTERM to its unreaped children, SIGKILL after 2 s, until `waitpid` reports
`ECHILD` (`EINTR` retries; any other error, or survivors after 10 s, fail the
run with `SANDBOX_CLEANUP_FAILED`, exit 1: the command ran, nothing is saved).
Then it removes the
private TMPDIR (reported if that fails). The environment is passed unchanged
except `TMPDIR`.

**Saving.** NTV inside the sandbox cannot reach its store, so the command only
edits files. A blank `--save` description is refused before anything runs.
Afterwards the unconfined parent refuses to save if the `.ntv` bytes changed; with `--save INTENT` and exit 0 it saves the
work through the ordinary work save (`Context::discover_mutation` in the work
directory, the work's own authority); otherwise the changes stay unsaved. The
command's exit status is returned (128+N for signal N) unless NTV itself fails.
Any failure after the command started (waiting for it, a changed link, the
save itself) is
`RUN_NOT_SAVED` (exit 1, not retryable; failure `data.temporary_left` names a
private temporary directory that could not be removed, as for
`SANDBOX_CLEANUP_FAILED` and `RUN_SAVE_INCOMPLETE`: the command's effects stay; save in the
work directory rather than rerunning), except a save interrupted with recovery
pending, which may already be recorded: `RUN_SAVE_INCOMPLETE` (exit 5; the
owner finishes it with `ntv admin resume`). Refusals caused inside protected
locations (an unreadable protected subtree, say) never name them.
If the final result cannot be delivered (a full output, or in JSON mode a
closed or `/dev/null` standard output), NTV says on standard error that the
command ran (and whether it saved) and still returns the command's exit
status. Failure results after the command started are written the same way
(and announced on stderr when the JSON output is closed or `/dev/null`); a
write failure never panics or changes the exit status, nor does a failure to
keep the speed cache.
`work run` is not a request: `--request-id`/`--expected-version` are refused.

**Output.** Human: the command keeps stdout; NTV reports on stderr. JSON: the
command's stdout is redirected to stderr so stdout is exactly one
`schema_version` 1 object, command `work-run`, data `work`, `directory`,
`exit_code`, `signal`, `saved`, `changed`, `save_skipped` (`command_failed`),
`version` (after a save; null if the new version could not be read, the save
itself having succeeded) and `sandbox` (`mechanism`, `abi`, `exit_code`,
`signal`, `readable` and `writable` (grants with read or write file access; a
grant can be in both), `network: "allowed"`, `stopped_processes`,
`temporary_left`).

**Not covered.** Landlock cannot restrict `stat`, `chdir`, `chmod`, `chown`,
`utime`, `setxattr`, `access` or `flock` on paths it can name, so a command can
see that protected names exist and change their metadata (modes, timestamps,
extended attributes), though not read, list or write their contents. Other
limits are in THREAT_MODEL.md.

## Parallel hashing for start, adopt and full scans (0.6.6)

Ticket NTV-011. Standard library only (`std::thread::scope`); no new
dependency, no store, record or JSON format change. Feature `parallel-hashing`.

**What runs in parallel.** `parallel::ordered` runs a closure over a slice on
up to `parallel::workers()` threads: `available_parallelism()` capped at 16
(`MAX_WORKERS`). The work is mostly waiting on fsync, which overlaps well past
the core count on this workstation's btrfs. `NTV_HASH_WORKERS=N` (1 to 16)
overrides the count; 1 is the sequential path, and any other value fails every
command that reaches either caller (`status`, `verify`, `doctor`, `interface`
and adoption preview ignore it). Two callers:
- `scan_batch`: every pass of the `scan::scan_tree_*` scans, so also their
  first scan after a lost stat cache. Direct scans: `start` and its preflight,
  save and work save, `diff --unsaved`, undo/redo and in-place restore, work
  combine/refresh, handoff capture, `backup-coverage --unsaved`, backup
  rehearsal. Materialization scans run before and after every materialization
  (also `work new`, access issue/replace, `admin recover` and resume of a
  pending materialization). Files are spool-captured only in capture-mode
  scans (`start`, save, combine/refresh, handoff capture). Later saves still
  install new objects one at a time (`install_captured`).
  `status` uses the separate diagnostics walker (`scan_diagnostics`), which
  stays sequential; `doctor` is metadata-only. The walk stays sequential
  and in walk order: listing, path validation, symlink and file-type refusal,
  stat-cache lookup and stability-pass reuse. Only opening (anchored,
  no-follow), reading, hashing, fence checks and spool captures of files run on
  workers, at most 1024 files per batch.
- `Store::install_all`, a new store's first state (`start`, adoption
  execution; adoption preview, capture and preservation stay sequential). Workers
  take whole object shards (`objects/ab/`) in digest order, so no shard
  directory is created by two threads; each worker uses its own `Store` handle
  for the same root.
- Captures share one process-wide spool directory handle
  (`captured_blob::spool_dir`, opened under a mutex). Each capture still
  revalidates that the spool path names that directory and that it is private.
  0.6.5 kept one spool descriptor per held capture.

**Sequential results.** Items are claimed strictly in order, once every worker
thread has started. After a failure no later item starts, and every earlier
item has already started and finishes; if a thread cannot be started, no item
starts at all. A panic in a worker stops later items in the same way and is
raised again (the lowest item's) once every worker has finished; captures of
items still in flight then stay in custody.
Results are folded back in walk (or digest) order, so manifests, the blob map
(first path wins for duplicate content), stat-cache updates (looked up while
walking with `hash_cache::peek`, marked used and written in fold order) and the
reported error are those of a sequential pass. A read failure precedes a walk
failure found later in the same batch. Whether a file's stamp is settled is
decided right after its source fence passes (in capture mode before the spool
sync), and only that decision is used (`put_validated`,
`Known::record_validated`): never again after the sync or at fold time, when
the stamp may have aged past the window. A path with the same full stamp as an earlier unread
path of its batch (a hard link) is not read in parallel: when folded it hits
the cache entry the earlier read left, or, if that was not cacheable, is read
then, as sequentially. Captures started after the failure are released, as a
sequential pass would never have made them; so are partial captures of reads
that failed after the first failure (`CapturedBlob::capture` reports its
spool file through `partial` right after creating it exclusively, before its
`fstat`, mode, syncs or copy; a file whose identity was not yet read is
released only if its name still holds an empty, single-link regular file of
this account). `install_all` releases captures in digest order up to
the first failed installation only; later ones stay in custody. A failed `start` or adoption may leave more objects in its unpublished
`.ntv-init-*` temporary than a sequential one; that temporary is never
published.

**Unchanged guarantees.** Both scan passes, the 2 s settle window, stamp-keyed
cache, fences and the stability comparison are unchanged; an edit during a
parallel scan fails `StaleView` and protects nothing. Durability is unchanged:
each object is still fsynced and its shard directory synced before
publication. Per-file work in flight is bounded by the batch size and worker
count (each worker holds a few descriptors and a 64 KiB buffer); whole-tree
results (manifest entries, held captures) are as in 0.6.5, except that held
captures no longer hold descriptors. The worker count fails closed if the
parallelism query fails. `status`, `verify`, adoption preview/capture and
preservation comparison stay sequential; `verify` still re-reads every object
and `doctor` remains metadata-only.

**Evidence.** `tests/parallel_hashing.rs` (identical objects and manifests for
1, 2 and 16 workers; the sequential error for read/walk failures in one or
several batches; invalid worker counts; an edit during a parallel scan via the
debug pause point `scan_file_hashed`), `parallel.rs` unit tests, and
`scan_batch_tests.rs` (settlement decided at validation; hard links read as
sequentially), `stream_store_tests.rs` (capture custody after a failed
install), `captured_blob` tests (settlement decided at the source fence), debug
fault points `capture_file_created` and `capture_temporary_created` with a
test rendezvous so four workers overlap there (only the first failed capture
keeps its partial capture),
and `scripts/test_parallel_hash.py` (CLI: identical objects, manifests,
output, history and errors for 1 worker, the default and a retained older
client; a fresh 2.5k-file start under a 256-descriptor limit; the
benchmark's adoption-limit and cleanup guards).
`scripts/benchmark_performance.py` records `start_ms`, `hash_workers` and the
load; `--adopt` times adoption and refuses, before building anything,
fixtures above adoption's limits (100000 entries, 128 MiB per file, 256 MiB in
total): use `--fixtures 10k,99k`.

## Everyday vocabulary, tiers, dashboard and save references (0.6.5)

Release-by-release design notes up to 0.6.4 (stat cache, undo window,
interrupted writes, blocked recovery, reliability, selective recovery, modes,
adoption, projects, visibility, archives) are kept verbatim in
[docs/releases/notes/TECHNICAL-to-0.6.4.md](docs/releases/notes/TECHNICAL-to-0.6.4.md).
They remain the current contract for those areas.

**Vocabulary.** Human output and help use: save, undo, redo, history, restore,
work, combine, conflict, access. Internal terms stay in JSON and here:
*state/snapshot* = a save (`#N` is `Snapshot.sequence` for the owner, the
1-based visible-history index in a work view); *view* = a project or work
directory; *principal* = a person or agent name; *assignment/task* = a piece of
work; *execution session* = agent **access**; *projection* = what a name may
see; *custody* = files NTV is holding during an operation. Core error messages,
`next_action` texts and generated intents ("automatic safety save before
undo", "undo the last change") were reworded; JSON codes are unchanged except
`UnknownState`, which now reports `UNKNOWN_SAVE` (was the generic `FAILED`), and
the new `AMBIGUOUS_SAVE`. Earlier records keep their recorded intent text.

**Command tiers.** `crates/ntv-cli/src/help.rs` applies `help_text.rs` and
`help_args.rs` to the clap tree: one-line help on every command and argument,
a tiered top-level page (Everyday, More, `work`, `admin`), and earlier
top-level names hidden but accepted. `Command::normalize` maps `ntv work …` and
`ntv admin …` onto the original `Command` variants before anything else runs,
so `name()`, authorization, JSON `command` values and request arguments are
unchanged. `ntv work access` is the triage's `work session` (alias `session`);
`work share --kind` (alias `--principal-type`); `admin archive authorize
--access` (alias `--session`). `interface` lists hidden commands with
`hidden: true` and `aliases`, plus `command_tiers`; interface version stays 1.

**Request arguments.** `Command::recorded` serializes the request fingerprint
input exactly as 0.6.4 did (`"Undo"`/`"Redo"`; `--yes`/`--preview` are not
recorded), so a retry made with either release matches. Request IDs are no
longer printed in human output unless `--verbose`. When the CLI allocates an
ID (undo, redo, in-place restore, access issue/replace), it first asks
`Context::resumable_request` for an unfinished request of the same view whose
recorded fingerprint matches (`requests/<view>/<id>.pending.json` without
`<id>.json`) and that can still continue from the current version (its
`accepted_version` equals the view's version token); exactly one match is
reused, so running the same command again finishes it, without asking again.
`admin resume` reports `requires_request_retry` only for a continuable
unfinished request of the resuming (owner) view
(`Store::continuable_requests`, which shares the validated reader with
automatic reuse); unrelated work views' records, completed requests and access
replacements never ask for a repeat. Pending replacements are listed instead
(`pending_access_replacements`, additive; human text points to
`ntv work handoff inspect WORK`). Automatic reuse and resume read pending
records through one validated reader (`Store::unfinished_requests`: canonical
UUID name, 64-hex fingerprint, exact `v-` + 32-hex version token, embedded
operation equal to its record, else `INTEGRITY`; `admin verify` keeps its 0.6.4
checks so existing stores do not newly fail verification); an explicit `--request-id` retry keeps the 0.6.4
checks (fingerprint and version must match, else `REQUEST_ID_REUSED`/stale). Access issue/replace record no such progress; instead a plain repeat continues
the work's pending replacement by reusing its request (`pending_handoff`, which
is that request's ID; different arguments fail `REQUEST_ID_REUSED`).
`work handoff inspect|resolve|cancel` accept the work name (an existing work
name wins even if it looks like an ID; otherwise, as before, the request ID)
and always show the work name, so ordinary output names work, not IDs.
An abandoned one starts a new request; a malformed pending record name fails
`INTEGRITY` instead of guessing. A confirmed
in-place restore is recorded without its generated plan; a request that already
made progress (found automatically or named by its original ID) is neither
previewed nor asked again and finishes from its retained plan
(`Context::restore_selected_with` without a token), so the save reference is
not resolved again. Several continuable matches (possible in work views) fail
and ask for the original `--request-id`.
`--verbose` prints the chosen ID before execution, after confirmation (as 0.6.4
always did); repeating with it is exactly-once even if it was never recorded
(it then simply starts that request). Limit: a request that completed but whose
response was lost has a terminal record, not a pending one, and is not reused:
a repeated plain command is a new request. It cannot be told apart from a
deliberate second undo; human prompts show the last change (omitted where the
directory may not inspect status; the prompt always notes undos that can still
be redone, from `redo_available`), and agents
pass their own `--request-id`. `ntv work INTENT --with NAME` keeps its 0.6.4 meaning when INTENT is
a `work` subcommand name: with `--with` and no other positional argument it is
rewritten to `work new INTENT` before parsing (`legacy_work.rs`).

**Preview, then ask.** `Context::navigation_preview(redo)` runs the same plan
as undo/redo (`navigation_inputs`, `navigation_step`) under a read guard,
after `require_settled` and `require_writable`, and returns the file changes
and the unsaved paths undo would first save. A human run prints it and asks on
a terminal; `Context::navigate_previewed` refuses with `StaleView` if the plan
no longer equals the accepted preview. In-place restore previews with
`selective_preview` and applies its exact `plan`, so the existing plan check
guards it. Without a terminal and without `--yes` nothing is changed (exit 2).
A declined, unconfirmed (no terminal) or ambiguous command applies no
requested operation and says "This command changed nothing". An already-matching
confirmed in-place restore changes no project files but records its completed
request ("no files were changed (the request is recorded)"). As for
every mutation since 0.6.0, mutation discovery may first finish an earlier,
already-authorized interrupted operation; 0.6.5 does not add a separate
pending-recovery probe (one that ran before authorization exposed owner state
to work views and raced with discovery; review round 14).
`--json` never asks: undo/redo apply as before; in-place restore needs
`--preview`, `--plan` or `--yes`. `restore` without `--to` means in place.

**History.** `HistoryEntry.saved` (JSON `history[].saved`, additive) marks
entries that created a save this view can refer to: `base_state` is none or
differs from `resulting_state`, and in a work view the save is on that view's
own line (`reachable_sequences`); for example a replacement's capture of the
previous directory is listed without a number. Human history shows `#N` only for those (others show `-`,
for example ignore rules, access changes and unchanged-save receipts) and
plain action words (`access revoke`). Undo/redo previews also carry
`redo_available` (undone steps on this line; Undo authority only) so a repeated
undo is shown as such even where status is not permitted.

**Dashboard.** `status` adds `data.last_save` (`number`, `time`, `intent`;
`Context::last_save`: head snapshot for the owner, redacted visible history in
work views) and owner `data.work_waiting[]` (`name`, `intent`, `status` =
`review|refresh_needed|conflicts|decision_needed`, `next_action`). Pending
recovery still fails `RECOVERY_PENDING` (exit 5); status, doctor and the error
all name `ntv admin resume`.

**Save references** (`engine/save_ref.rs`, called from `resolve_state`):
`current`, `previous`, `N` or `#N`; `N save(s) ago` (owner: N parent steps; work
views: N steps back through visible history only, `previous` = `1 save ago`,
anchored on the newest visible save at or before the current one, which counts
as "now" only if this view's permitted files are identical; otherwise it is
already one back); local
times `yesterday`, `yesterday HH:MM`, `today HH:MM`, `HH:MM`, `YYYY-MM-DD`,
`YYYY-MM-DD HH:MM` (the newest save strictly before the end of that minute or
day: owner walks the head lineage by `created_at`; work views use visible
history times at or before the current save, skipping saves this view's line
cannot reach); anything else is intent text, matched case-insensitively
against visible (redacted) history entries that are saves this view can refer
to (`saved`), exact before substring; metadata-only operations never compete.
Output restore resolves the save once and copies that save
(`restore_snapshot_paths`). Several matches fail
`AMBIGUOUS_SAVE` with up to 20 `data.candidates` (`number`, `time`,
`intent`, newest first) before this command writes anything; output restore resolves the
save before creating its destination (`Context::publish_paths`). Local times
that a clock change skips or repeats are refused. Work-view `last_save` is null
when no visible save shows exactly the current permitted files.

## Local installation and project compatibility

One account-level executable can serve separate project stores and recorded
registry bindings. Executable activation does not migrate those stores. Read
compatibility is insufficient for mutation compatibility: 0.2.0 writes
format 3, while 0.3.0 writes format 4. The shared command and NTV's own store
were upgraded to 0.3.0 / format 4 on 2026-09-18; see the
the local rollout verification.
A project awaiting migration must
use an explicitly selected compatible retained binary after shared activation.
See the [cadence and recovery plan](docs/plans/local-versioning-cadence-2026-09-06.md).

## Modules and formats

The Rust workspace separates `ntv-cli` from `ntv-core`. Engine modules cover
initialization, save, integration, undo, refresh, inspection, projections, and
publication. Transaction replay, file materialization, request records, namespace
merge, verification, and filesystem primitives have separate modules. New code
modules target at most 300 lines.

`Project.format` 4 or 5 enables mutations (0.7.0 writes 5 only after `ntv admin
upgrade`; new stores are 5). Formats 1, 2 and 3 remain readable and are upgraded
only by an explicit owner command after a verified native backup. The locator,
registry, operation, snapshot, and bundle wire envelopes retain version 1; optional
new fields are omitted when absent so genuine v1 journal checksums remain valid.
Immutable old objects, manifests, snapshots, and operations are never rewritten.
A format3-to4 upgrade preserves active task/session bindings and instance identity.
Unsupported formats fail closed. Upgrade is journaled and safely replayable.
`upgrade --store` permits explicit owner recovery of a restored store without its
former materialized directory; restricted views and failed discovery cannot use
that route to acquire owner authority.

An external store contains immutable BLAKE3 objects, deterministic flat manifests,
snapshots and attributed operations; mutable policy, sessions, views, conflicts,
execution authorizations, owner handoff records, request records and `state.json`; and a pending `transaction.json`. Store/control
files are private. Source and work roots contain only a small `.ntv` locator.
Restricted locators omit the canonical store path. Root, project, view and store
bindings are validated; a view's principal is bound store-side.

## Transaction and filesystem recovery

Every NTV mutation holds the store lock. Immutable content and before-images are
installed and fsynced before journal preparation. The journal records required
objects/operation identity, expected and desired directory manifests, a unique
materialization identity, exact ignored paths, expected/desired locators, final
metadata and resulting state. File progress is inferred from exact before/after
contents and journal-owned temporary names; it is not guessed from a counter.

Only affected paths are replaced or removed. Before each change, NTV rechecks its
filesystem precondition. Files are installed through no-follow directory
handles, a private journal-named temporary, fsync and atomic rename. File/directory
transitions remove planned files and empty directories only. Ignored content is
never removed to clear a destination. Unrelated files remain untouched; files
created after preparation that are not in the expected state stop replay.

The journal remains pending through directory application, locator changes,
metadata updates and final state publication. A work session becomes combined
only in the final updates. Recovery accepts each file only in its exact expected
or desired state, resumes partial application, and refuses unexpected bytes.
Already-published state must match the journal exactly. I/O failure after journal
preparation yields pending recovery. No immutable before-image is discarded.
Owner recovery route: pause writers, inspect the pending journal and preserved
snapshots, preserve unexpected local bytes elsewhere, restore expected paths,
and retry an owner command. Malformed/inconsistent journals fail integrity checks.

Ingestion scans twice and checks descriptor identity, size, mode, mtime and ctime
around reads. This detects inconsistent scans and narrows races; arbitrary
concurrent external editing is not atomic. Writers must pause during
materialization. NTV commands serialize; this lock does not constrain editors.

Start uses an external bootstrap record for store publication, registry and
locator recovery. Initial literal exclusions are validated before scanning,
fingerprinted for replay and persisted with policy. Setup preflight is read-only;
restricted/nested views cannot initialize an owner store. New bootstrap records
retain root/data/store-parent and staged-store inode identities; descriptor-based
publication and replay refuse substitutions. Old records remain readable with
identity fields absent. Linux data-root resolution now uses standard-library
home/account discovery and XDG rules without the MPL directory-helper dependency. New work and recovered views are journal-materialized. Fresh
artifacts/exports/bundles use staged, fingerprinted no-replace publication and
journaled destination identity. Bootstrap restore requests likewise retain their
publication record. Pre-journal orphan immutable files remain retained; retried
operation-number installation moves an unpublished predecessor into recovery.

## Paths, modes and exclusions

Validate paths before authorization: normalized relative paths, Unicode NFC,
reserved-name checks, no traversal/absolute/backslash aliases, no symlinks or
non-regular files. Validate every manifest for duplicate paths, case-insensitive
component collisions, ancestor-file/subtree conflicts and object identities.
Namespace conflicts are grouped and resolved as a complete side or deletion.

Captured entries carry an executable boolean. Legacy entries carry unknown
metadata (`null`/absent) and materialize without execute permission. Delivered
projections record the actual conservative mode, allowing read-only legacy work
to save without inventing mode changes. Newly captured files record known modes;
unseen inherited legacy entries may retain unknown historical metadata.
Before format 5, materialized ordinary files use 0600, executables 0700 (format 5
records and restores modes: see the 0.7.0 section); directories 0700. Creating
a destination does not chmod unrelated existing ancestors. Empty directories,
symlinks, ownership and arbitrary POSIX permission bits are not history.

Exclusions are audited owner-managed normalized exact paths/subtrees in external
policy. Work inherits them. Rules covering saved owner or open-work files are
refused. They affect unversioned content only; there is no implicit `.gitignore`
or sensitive-file exclusion. An ignored obstruction returns `IGNORED_COLLISION`.

## Policy, work and integration

Nonowners start with no access. Specific allow/deny rules govern read/write;
deny wins ties. Administrative actions, full verify and native backup are owner
only. List/read/search/status/diff/history/conflict/artifact/restore/export results
are projected, with no canonical hashes, global counts or other-assignment work
in restricted results. Denied and unavailable path requests are indistinguishable.
Full-store corruption may stop all access; this is not a hidden-data oracle API.

A durable assignment records full integration base, exact delivered projection, principal
revision, current saved state, view version, and undo boundary. Saves compare
against delivered bytes, check changed-path access, and overlay onto preserved
full history. A relevant principal policy change makes mutation and old receipt
replay require refresh. Newly granted but undelivered absence cannot be deletion.
Work version tokens omit unrelated project activity.

Combine locks/replays first, scans the owner, and safety-saves dirty content,
additions, deletions and modes. It independently checks all proposed work deltas
against current read/write authorization. It then combines base, project and work.
Conflicts preserve the safety-captured owner contents. `diffy = 0.5.1`, pinned in
Cargo.lock, supplies unified diffs and byte-preserving three-way text merge.
Each input must be UTF-8, contain no NUL, and be at most 1 MiB and 20,000 lines.
Binary/oversized overlaps have explicit manual reasons. Mode conflicts are
separate from content conflicts. Conflict-marker output is never published as
an automatic resolution. See https://docs.rs/diffy/0.5.1/diffy/.

Resolutions bind to exact base/project/work entry sets. Supplied file bytes are
installed immutably; group content substitution is refused. Changed inputs
invalidate decisions. Refresh captures dirty/revoked bytes under owner attribution,
filters permitted proposals, recomputes combination, preserves only unchanged
resolutions, updates delivered policy, and establishes an undo boundary. Undo
creates new history and checks permissions; it cannot traverse back across that
boundary. Closed/combined work retains saved history and materialized directories. Close
is metadata-only; it never reads or rewrites historical directory locators.

## Task authorization and execution handoff

Project policy, frozen task scope and owner-issued execution scope intersect for
both paths and operations. Default operations are inspect/save. Optional undo,
close, restore, artifact and export-git require all three ceilings. Inspect scope
files as owner; task/session grants cannot contain owner-only operations. Later
project grants never expand existing frozen scopes. Models/providers/executor
labels are owner-supplied audit data, not authentication or implicit permission.

Each assignment has one active execution and distinct registered work directory.
Another assignment with the same principal receives no discovery/history access.
Revocation commits metadata under lock and denies subsequent commands and old
result replay. The CLI holds its lock across authorization, replay, execution and
stdout, and checks authorization before and after journal recovery. Core library
embedders must use the corresponding `Context::read_guard` while producing
responses. A permitted worker close receives its originating result once; later
access to the closed view is denied. Refresh requires an active current-instance
execution and checks the exact on-disk instance/registry/project/view/version
binding before capture. It cannot write into a revoked or rebound root.

Issue/replace reserves B's identity and durably revokes A before fallible source
qualification, capture and destination creation. Owner-attributed capture retains
A's unsaved bytes. Saved proposals are merged against current project/task policy;
a separate merge carries permitted unsaved edits into B's materialized directory.
B's saved projection excludes that experiment until B deliberately saves it.
Handoff conflicts explicitly select `--phase saved|unsaved`; exact-input choices
survive retries, changed inputs invalidate them. Retry the original owner request
with its original arguments/expectation to reuse the capture and reserved B.

Owner `handoff cancel ID` cancels pending issuance while retaining captures,
directories and A's revocation. It permits a corrected new issuance request;
completed handoffs cannot be cancelled. The final journal activates B only when
its directory, locator, execution, assignment and result receipt agree. Unexpected
B bytes stop recovery. Present invalid A bindings also stop recovery; saved-only
cannot bypass an available current-instance directory. Restored/historical or
absent roots require explicit saved-only issuance, which carries saved bytes only.
Legacy migration freezes a missing delivered projection from the last saved work,
not its original integration base, and preserves retained legacy view references.


Creating a previously undelivered path requires read/write authority over its
parent namespace; an exact-file grant permits edits to that delivered file, but
is insufficient to create a new unknown spelling. Descendant and portable-case
permission boundaries also constrain structural writes, independent of whether
hidden entries exist. Save and worker undo share this check; collision errors do
not disclose hidden canonical filenames.

## Agent protocol

`--json` writes one result `{schema_version, command, outcome, data, error}` to
stdout. Errors have code, retryable and next_action. Parser errors honor JSON.
Exit values: completed 0; failure/denial 1; usage 2; conflicts 3; stale/refresh 4;
pending recovery 5. Human filenames/control strings are escaped; content reads
remain byte-preserving. Inspection adds scoped opaque `data.version` tokens.
Mutation `--expected-version` is checked under lock. Bootstrap commands without
an existing view reject that flag rather than ignoring it.

UUID request IDs are scoped to assignment/execution/view/principal and bound to serialized command
arguments, including expectations. Results are journal metadata and bind their
terminal transaction version; replay cannot report completion before state
publication. Completed saves replay without scanning later edits. Intermediate
safety captures retain accepted-version and target information; exact continuation
accepts its own advancement, rejects unrelated advancement, and refuses newly
changed filesystem contents. Policy and task/session authorization revisions also bind stored results. Bootstrap
start/restore/recover maintain external scoped request records. Close and other
no-op successes receive a transactional result record when requested.

## Backup, verification and limits

Full native backup holds the lock while selecting, verifying and copying state.
Its deterministic envelope (above; JSON/base64 before 0.10.0) excludes locks, pending journals
and temporary files. The bundle represents the selected state before the CLI's
backup-publication operation. Restore verifies envelope, bounded paths/bytes,
manifest structure/content sizes, snapshot ancestry, committed operation sequence,
and session/view/projection/conflict links before publication. History remains
byte-identical. Restoration appends an audited authorization-reset operation,
marks historical roots for every supported format, and gives format3-and-newer stores a new
instance ID with no active sessions. Full verify checks execution, handoff and
request references as well as content integrity under lock.

Git is an export edge into a fresh separate directory, with hooks/config/templates,
excludes/signing and inherited identities disabled. Executable bits are retained.
No network publication or source-tree Git is needed. Merging works in memory on
files of at most 1 MiB; the qualification is not a large-repository benchmark. Debug builds
contain environment-controlled fault hooks; release builds compile them out.
Remote collaboration beyond one owner's computers (0.9.0 sync), complete Git
history interchange, secure erasure and production hostile-user isolation
remain deferred.

## Release identity and readiness (0.2.0)

CLI `build.rs` hashes sorted, length-delimited Rust/Cargo inputs with BLAKE3;
`--version` includes a source prefix, target and profile. `interface` returns the
full digest, compiler, core fault-hook flag, supported formats and a Clap-derived
command tree including positionals, defaults, groups and conflicts. The explicit
ignore/remove requirement shares a constant with the parser. Dynamic authorization
and state validation remain execution checks. Source identity is not binary
identity: the installer records full artifact SHA-256. Build flags/toolchain details
beyond the reported compiler/target/profile can affect binary reproducibility.

`engine/doctor.rs` uses a separate locked read-only discovery path, validates
locator/registry/root and session authority, then returns scoped metadata checks.
The CLI retains the lock through disclosure. It never calls recover or scans source
contents. Global pending transactions and handoffs are owner-only; restricted
reports cannot claim global readiness. Inspection remains subject to session
revocation and capability ceilings. No canonical storage IDs/counts are returned.

`backup --pre-upgrade` uses the existing locked `Context::backup` copy/verification
route for formats 1–3, with owner/store output containment guards and no new store
operation. Its output parent must already exist, so containment refusal cannot
create directories first. A fsynced private file is installed with atomic hard-link
create-if-absent: existing entries, dangling links and competing-store outputs
are never replaced. An interrupted pre-upgrade output may retain a complete
destination (and, on file systems without unnamed files, a private temporary); inspect it before choosing another output.
It rejects request/expectation flags. It is an explicit external output,
not an idempotent mutation; existing outputs are preserved/refused. Ordinary
inspection discovery in development source refuses pending recovery. The owner
explicitly uses resume or retries the original authorized mutation. Retained clients
keep earlier discovery behavior. Preserve unsaved directories separately.

`ntv-setup` owns retained-release installation under a descriptor-anchored lock,
verifies SHA-256 package contents and sealed-memory candidate interface, and records
prepared/installed/initialized/complete requests. Native `start_bound` binds capture
to the preflight directory identity. Exact retries preserve completed history and
recover their own bootstrap; another pending request is refused. `--check` never
executes candidate code or creates files. Activation uses no-replace publication or
exchange, retains displaced links, and reports uncertain post-publication state.
`install_local.py --package` is a developer wrapper over this same executable.
Packages bind both executable build metadata to the locked source graph, enforce
`deny.toml`, and retain each exact inventory/notices package by identity. See
[setup contract](docs/plans/easy-setup-contract-2026-09-05.md) and
[build instructions](docs/build-offline-package.md).
