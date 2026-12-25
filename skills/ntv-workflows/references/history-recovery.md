# History navigation and backup recovery

Use only within the assigned task. Available in installed 0.4.0; confirm
`history-navigation`, `backup-coverage` and `recovery-rehearsal` in the selected
binary's interface. [Full contract](../../../docs/history-recovery.md).

## Locate saved work

1. `ntv --json history --text TEXT --path PATH --since YYYY-MM-DD --until YYYY-MM-DD`
   combines optional filters. Dates include both UTC days. Text matches visible
   intent case-sensitively; paths are literal subtrees. (Human `ntv history`,
   0.8.0: newest first, saves only unless `--details`, `--text` ignoring case;
   the JSON result is unchanged, so keep using `--json`.) Denied paths give
   `UNAVAILABLE`, not an empty existence probe.
2. Read `data.history` and `data.next_offset`. Default limit 50, allowed 1–1000;
   repeat identical filters with `--offset` for another page. Numbers are assigned
   before filtering; never renumber results yourself. Pages are fresh observations.
3. `read PATH --at STATE` gets exact saved bytes without restoring them.
   `diff --from STATE --to STATE [--path PATH] [--summary]` compares saved versions.
   Both state flags are required and exclude `--work`/`--unsaved`.
4. Use JSON base64/patch/mode fields. Missing/unavailable files and unknown states
   fail explicitly. Administrative history entries need not resolve to a saved
   file state. Both sides respect `HISTORY_ARCHIVED`; physical duplicate bytes are
   not authority to bypass a boundary. Current/previous refer to the caller's view.

These are Inspect operations under current task/session/path rules. Reconcile
returned view versions across changes. With `nonmutating-inspection`, read/history
refuse pending physical recovery and the owner explicitly uses resume before
exact request continuation. Retained clients can resume during ordinary discovery.
No output directory,
new saved state, or restore/export grant is created by history navigation.

## Make or restore a native backup

Owner `ntv backup --output FILE` keeps saved history. Since 0.10.0 (feature
`streaming-backup`) files and projects may have any size, and memory use stays
small; the backup takes about as much disk space as the history (`DISK_FULL`,
before anything is written, when there is not enough). The file is a plain tar
archive that needs NTV 0.10.0 or newer to restore; `tar -tf FILE` lists it.
Backups of older releases are still read, within their old limits
(`BUNDLE_TOO_LARGE`). Before 0.10.0: 128 MiB per file entry, 512 MiB in all.
Stopping a backup leaves no file. Stopping a restore can leave a private
`.ntv-restore-*` folder beside the destination: tell the owner, who may delete
it. Git export carries one saved snapshot.

To recover in a fresh data directory, set `NTV_DATA_DIR` there and run
`ntv admin backup restore FILE --store NEW_STORE`. Use the printed project ID
(or `data.project_id` in JSON) with `ntv admin recover PROJECT_ID --to NEW_DIR`,
keeping the same `NTV_DATA_DIR`. The owner inventory requires a materialized
owner directory, so it need not list the restored store before recovery.

## Compare a supplied backup

`backup-coverage FILE [--unsaved]` is current-owner only, validates the complete
same-project backup and live saved metadata/content, and never resumes recovery.
Exact identity plus recoverable content determines `covered`, `missing` or
`partial`; `archived_paths` need explicit reconnection and `unavailable_paths`
include deleted archive disposition. `current_saved_covered` is not a claim that
unsaved work or every work directory is backed up. `backup_only_states` can expose
a diverged backup. Without `--unsaved`, owner source is not scanned; with it,
`unsaved.changes` reports a point-in-time scan with exclusions. Both forms explicitly
exclude unsaved bytes from coverage. Never switch a denied worker to owner context.

## Rehearse recovery

Only if output/recovery work is authorized: allocate and retain one request UUID,
then `ntv --json --request-id UUID admin backup rehearse FILE --to NEW-DIRECTORY` from the
owner view. The parent must exist; the destination must not exist. The command
retains a detached verified store, exact current saved files, JSON receipt and
Markdown report. It does not register the restored store, activate a binary,
recover unsaved bytes, or contact an off-device backup provider.

Request identity is scoped to the output parent; allocate a new UUID for every new
logical trial. Retain the sibling `.ntv-rehearsal-UUID` workspace and exact arguments. Retry only
with the same backup bytes and project instance. Incomplete build attempts remain;
a fresh attempt resumes the logical request. A ready publication/replay checks
bytes and restrictive permissions. Changed output or input is not overwritten.
If early request/evidence damage prevents retry, preserve it and start a new trial
with a new UUID and absent destination; never remove files to make a retry pass.
No automatic cleanup, migration, live adoption or history retirement is implied.
