# Find saved work and rehearse recovery

These features are available in installed 0.4.0. Select a binary whose
`ntv --json interface` advertises `history-navigation`, `backup-coverage` and
`recovery-rehearsal`. They do not change the store format or activate a release.

## Search and inspect

```sh
ntv history --text "fix login" --path src --since 2026-09-01 --until 2026-09-18
ntv history --limit 20 --offset 20
ntv read src/main.rs --at 12
ntv diff --from 12 --to current --path src
ntv diff --from previous --to current --summary
```

History filters combine with AND. Text is a substring of the visible intent
(case-sensitive in JSON; human output ignores case since 0.8.0). Paths are literal normalized files/subtrees, not globs; `src`
does not match `src-other`. Dates are inclusive UTC calendar days in YYYY-MM-DD.
JSON results retain chronological order; human output (0.8.0) lists saves
newest first and leaves out records that are not saves unless `--details` is
given, paging from the newest; since 0.8.1 it lists five files per save
unless `--details`. Default output is 50 entries; `--limit` accepts
1–1000. JSON adds `next_offset` (null at the end) to `history`; use the same filters
and returned offset for the next page. Result count is bounded; the underlying
history inspection still reads the authorized history and is not a bounded-I/O
index. Pagination is a fresh observation, not a retained snapshot across changes.

`state` selectors retain their original meaning after filtering/pagination.
Owners use saved state numbers. Worker selectors are positions in that view's
complete authorized history. Current permissions, refreshes and revocation can
change that view; reconcile the returned `version` when chaining operations.
Administrative history entries may have no corresponding saved file state and
then return `FAILED` (unknown state). `current` and `previous` select the current view's
saved state and its parent. These commands do not expose or capture unsaved bytes.

`read --at` returns exact bytes (base64 in JSON). `diff --from A --to B` requires
both selectors, conflicts with `--unsaved`/`--work`, and optionally selects a
literal file/subtree with `--path`. JSON uses existing `changes` fields: path,
kind, patch, manual_reason and before/after executable flags. Binary/oversize text
has no patch and reports `binary_or_text_limit`. Additions, removals, empty files,
mode-only changes and reversed comparisons remain explicit.

Inspection requires current Inspect authority and read permission. Hidden
intents are redacted before filtering; denied paths fail with `UNAVAILABLE`
before selector lookup. Both comparison sides obey archive boundaries even when
identical bytes remain pinned elsewhere. `HISTORY_ARCHIVED` needs deliberate
owner archive recovery; it is not an empty comparison. Invalid paths and dates
fail explicitly; syntax combinations exit 2. No restore/export capability is
implied. As with existing Context inspection, opening a view can resume already
prepared recovery; the history operation itself writes no saved state or output.

## Backup coverage

```sh
ntv backup-coverage /private/backup.ntvb
ntv backup-coverage /private/backup.ntvb --unsaved
```

Owner-only, read-only and recovery-free. It applies the complete `check-backup`
validation and current store validation, then compares exact immutable saved
identities. Matching sequence numbers alone do not establish coverage. A same-ID
metadata disagreement is `INTEGRITY`. A different project's backup is rejected.

JSON `coverage_version: 1` contains `current_saved_covered`, chronological `states`,
`backup_only_states`, `unsaved` and `limits`. Each state has `state`, `time`,
`intent`, `coverage`, `unavailable_paths`, and `archived_paths`:

- `covered`: that saved state and its content are available in this bundle.
  Nonempty `archived_paths` need explicit reconnection from embedded archive packs.
- `missing`: the exact saved state is absent from the supplied backup.
- `partial`: state metadata exists but content is unavailable or recorded as
  permanently deleted. `unavailable_paths` identifies the affected paths; pinned
  duplicate bytes do not override the archive deletion disposition.

`backup_only_states` identifies saved states present only in the backup, including
history that diverged after a prior restore. Coverage includes saved work states;
it does not inventory unsaved work-directory edits. No archive pack outside the
bundle is opened. The check does not establish off-device accessibility or key
custody and is not a backup schedule/freshness service.

Without `--unsaved`, `unsaved` is `{status: "not_inspected", covered: false}`.
With it, the owner directory is scanned using current exclusions and the result
has `status: "inspected"` and `changes` with path/kind. Unsaved bytes are never
claimed covered, even if identical bytes occur elsewhere in history. External
writers must pause for a reliable observation; two matching scans do not constrain
arbitrary subsequent edits. Worker denial occurs before any input-file probe or
owner-directory scan. Request/expected-version flags are rejected (exit 2).

## Disposable recovery rehearsal

```sh
ntv --request-id YOUR-UUID rehearse-backup /private/backup.ntvb --to /private/rehearsal
```

Requires a current owner, a supplied valid same-project bundle, a retained UUID
and an absent destination with an existing safe parent. Relative or absolute
literal input/output paths are accepted; traversal, symlink ancestry, protected
source/store/registry destinations and `.ntv-rehearsal-*` destinations are refused.
Existing destinations, including empty directories and dangling symlinks, are
preserved. `--expected-version` is unsupported; command syntax alone never grants
backup/output authority.

The command produces:

- `store/`: detached native store, verified before and after resetting restored
  execution authority. Old work/session roots remain provenance, not scan targets.
- `files/`: the backup's current saved files, compared byte-for-byte and by
  executable flag to the saved manifest. It has no owner locator.
- `receipt.json` and `REPORT.md`: request attribution, saved state, file/byte counts,
  verified history count, embedded/deleted archive counts, and exact proof limits.

No live store, source directory or registry is modified. The detached store is
not registered or activated. Embedded archive packs remain retained; only current
saved files are materialized. The restored authorization-reset operation is
appended to the detached store. Unsaved source and previously deleted archive
content cannot be recovered by this command.

Request identity is scoped to the selected output parent; use a new UUID for each
new logical trial, including a trial in another parent. A private sibling
`.ntv-rehearsal-UUID/` retains the immutable request, publication
receipt, lock and any incomplete attempts. Keep it with the output. Retry with
identical UUID, input path, byte-identical bundle, destination and current project
instance. A mismatch fails; it never silently chooses a newer backup. Interrupted
builds retain their attempt and retry in a fresh attempt. A verified ready attempt
is published without replacement; interruption after publication is recognized
by its exact digest. Replays also recheck restrictive permissions, preserving
altered evidence and refusing success. An interrupted attempt is not a successful
receipt. Concurrent requests for the same destination cannot overwrite each other.

If input/evidence was edited, the request file is unreadable, or early request
preparation is incomplete, preserve the entire workspace and output, diagnose the
error, and use a fresh explicitly chosen destination and new UUID for a new trial.
Never delete an attempt or edit a receipt to force a retry. No cleanup is automatic.
The command is local trusted-host proof; it is not hostile-user isolation, real
lost-machine recovery, off-device access or human usability acceptance.
