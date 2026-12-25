# Recover selected files in place

Available from 0.5.0; current installed release is 0.6.0 (`selective-recovery` in `ntv --json interface`).
Store format remains 4. In-place recovery is owner-only; existing work-view
`restore --to` authorization does not grant it.

```sh
ntv restore 12 --in-place --path src/example.rs --preview
ntv --request-id YOUR-UUID restore 12 --in-place --path src/example.rs --plan TOKEN
ntv undo
```

Use a saved state number, `current`, or `previous`. Repeat `--path` for literal
files or subtrees; no globs. A selection absent from both historical and current
saved/working content is rejected. A selection present now but absent in the
target is a deletion. Root-wide selection is intentionally unavailable.
Keep the same state, selections and token when applying the preview. `--to`
remains the separate fresh-destination workflow and cannot combine with
`--in-place`. Pause editors/build writers during recovery.

## Preview and application

Preview returns `plan`, canonical `paths`, `changes` (patches, binary reason and
before/after executable flags), `saved_changes`, `preserved_unsaved`, and opaque
`version`. It scans but never writes or resumes pending recovery. Pending journals
return exit 5. Empty changes mean no file action or safety save is needed.

The token binds project instance, owner view/version, target identity, exclusions,
selections and the full observed working manifest. Changed content, executable
flags or project state invalidate it. Preview/apply reject unsafe or reserved
paths, symlinks, overlaps with explicit exclusions (including absent exclusions),
portable-case and file/directory namespace collisions. Archived selected content
requires explicit owner archive reconnection. Unselected archived content does
not prevent recovery of available selected content.

Apply preserves selected unsaved changes in a recoverable safety save before
replacing them. Only selected paths enter the new saved state. Unrelated file
bytes, executable flags and unsaved status remain unchanged. Regular saved
executables materialize as `0700`, other files as `0600`; old unknown execute
metadata stays non-executable. No dependency, format or permission grant changes.

Successful JSON includes `changed`, `in_place`, `version`, and `request_id`.
If the CLI allocates the request UUID, it prints it on stderr before any mutation;
stdout remains one JSON object. Supplying a UUID in advance is best for automation.
Replay with the exact UUID/arguments/expectation returns the recorded result and
does not touch later edits. A no-op preserves dirty status; its request receipt
still records completion. No-op recovery must not be undone as though it changed files.

## Undo and interruption

While the latest saved state is a selective recovery, ordinary `undo` reverses
its selected paths. It first preserves any newer selected edits and keeps unrelated
edits unsaved. In retained 0.5.0 undo creates a recoverable state that another
undo toggles back to. Release 0.6.0 with `logical-undo-redo` instead uses
`redo` to reapply it, while repeated undo steps to earlier logical changes.
Preserved selected dirt returns as unsaved. After an ordinary save, ordinary
whole-state undo semantics apply. See the [reliability contract](reliability.md).

Recovery uses existing journaled materialization. A prepared safety step retains
the exact target and complete accepted working manifest. Exact retry never
reinterprets `previous` after that safety save. Intervening head/version changes
or new working bytes refuse continuation; retain those bytes and the request
evidence, reconcile deliberately, then retry or make a fresh plan. Never delete a
journal or recovery record to force success. `--expected-version` is supported on
apply; preview rejects mutation flags.

Recovery records carry checksums and verified snapshot/operation relationships.
They are retained by native backup, including conservative content pins; the
feature does not claim precise archive space reclamation. Unrelated unsaved files
remain outside the saved source state even if journal custody retains their blobs.

The retained 0.4.2 client can read, verify, back up and rehearse the resulting
format-4 data. Its `undo` retains its older whole-state behavior. Use 0.5.0 for
selective undo, including after restoring a native backup. Rollback does not
downgrade a store or erase the new history.

Local trusted-host, paused-writer qualification does not establish hostile-user
isolation, arbitrary concurrent-writer atomicity or human usability acceptance.
See the [implementation plan](plans/selective-recovery-2026-09-28.md).
