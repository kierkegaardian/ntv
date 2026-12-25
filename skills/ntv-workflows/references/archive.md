# Archive older history (source release 0.3.0 / store format 4)

Use only when the actual binary's `--json interface` advertises `history-archive`.
Earlier installed 0.2.0 binaries do not implement these commands. A new binary
requires an explicitly authorized `upgrade` before writing older stores. Never
upgrade or retire a live store merely to test this skill.

## Owner workflow

Use the owner's saved-state selector from `history` (`current`, `previous`, or a
numeric saved state). Metadata-only history events are not selectable snapshots.
The boundary must belong to the main project's history, not an assignment.

```bash
ntv --json archive --keep-from current --path src --path docs --output /protected/archive/history.ntva --preview
ntv --json --request-id REQUEST_UUID archive --keep-from current --path src --path docs --output /protected/archive/history.ntva --plan PLAN_FROM_PREVIEW
```

Replace placeholders from actual results. Require `--all` or repeatable literal
`--path` selectors; no glob syntax or inferred rename following. `--all` includes
permission-protected older main-project content under the owner's authority.
Preview returns `plan`, `keep_from`, `paths`, `all`, `output`,
`archive_content_bytes`, and `reclaimable_bytes`. A plan binds current transaction,
resolved boundary, scope and destination; execution rechecks it. Any intervening
NTV mutation makes it stale (exit 4), requiring deliberate replanning. A preview
creates no plan file or operation. With `nonmutating-inspection`, inspection
refuses a prepared transaction; the authorized owner explicitly uses resume or
retries its original mutation. Retained clients may resume during ordinary
discovery; use doctor when recovery is uncertain.

The boundary and later saved contents, current/unsaved directories, unselected
history and current permissions remain intact. Original state identities and audit
metadata remain local. Reclaimable bytes count removable content, not entire
snapshot sizes. Shared content, off-main assignment history and recovery references
are retained conservatively. Repeated archives skip state/path occurrences already
retired and pack only newly eligible history. This works after earlier archive-copy
deletion; restoring one segment does not reactivate another. Coverage includes
file absence, so a pre-introduction state is not silently restored as a deletion.
There is no automatic later
cleanup of initially pinned content; a restored/replanned archive can reassess it.

After archiving, existing assignments must be owner-refreshed before combining.
`REFRESH_REQUIRED` does not authorize moving worker commands to an owner directory.
New assignments start current. A conflicted refresh establishes the new generation
while conflict resolution remains mandatory. Archive restoration does not undo the
refresh requirement or relax project/task/session permissions.

## Delegation

An owner can approve an exact preview for one existing active session:

```bash
ntv --json archive-authorize --keep-from current --all --output /protected/archive/history.ntva --plan PLAN_FROM_PREVIEW --session SESSION_UUID
ntv --json --request-id REQUEST_UUID archive-run GRANT_UUID
ntv --json archive-revoke GRANT_UUID
```

The second command runs in the authorized agent's registered directory. A grant
is revocable, single-operation, non-transitive, and bound to that store instance.
The authorization itself is the one permitted intervening transaction; further
mutations require a new owner preview/grant. Completed grant retries return the
same archive identity without capturing new work. Revoked grants/sessions cannot
replay old results. Ordinary inspect/save grants do not include archive authority.
Worker output contains no archive inventory, global byte counts or hidden paths.

Archives are private 0600 files in an existing owner-controlled external directory.
They are NOT encrypted. Application permission grants do not grant archive-reading
rights, but this trusted-host implementation cannot isolate agents with equivalent
Unix filesystem authority. Use appropriately protected storage; portable encryption
must be provided outside NTV. Do not claim a plaintext archive hides secrets from a
holder of the file. Never place an archive in a materialized project/work directory.

## Recovery and deletion

- `archives`: owner-only archive identities, boundaries, locations, checksums,
  dispositions, pending cleanup and `deletion_pending`. Location is the originally approved destination;
  a moved archive may be supplied explicitly to `unarchive`/`archive-delete`.
- `unarchive FILE`: verify and reconnect the archive to its original project.
  Newer work, materialized directories, permission grants and revocations stay as-is.
  It also accepts a verified relocated copy or a pack embedded in a native restore.
- `restore STATE --path docs --to DEST`: restore only requested authorized literal
  paths. This keeps unarchived history usable alongside a partial archive. A full
  restore/undo across an archived boundary returns `HISTORY_ARCHIVED`, even when
  deduplication left the underlying bytes local. There is no silent partial restore.
- `archive-delete FILE --preview`: inspect exact checksum/size for this archive copy.
  `archive-delete FILE --checksum CHECKSUM`: permanent, owner-only deletion, separately
  authorized from archiving. Use a request UUID for retries. Rechecks checksum and
  filesystem identity, retains an audit tombstone, and never deletes live content.
  Other copies/backups are not erased; this is not secure erasure or secret revocation.

- `archive-delete-cancel`: owner-only cancellation of remaining external deletion
  authority. It suppresses deletion before discovery recovery, including when an
  offline drive has just returned. It does not restore already-unlinked bytes.
  Cancelled deletion request IDs cannot be replayed to revive the old intent.

Publication is verified before catalog commit. Cleanup is journal-recoverable and
rechecks current dependencies and exact object bytes. If an external pack is missing
or invalid, cleanup remains pending without deleting remaining local bytes; current
work stays usable. Restore a verified copy with `unarchive FILE` to recover. A native
backup requires every non-deleted, still-archived pack to be available, embeds it,
and fails rather than producing an incomplete backup. `verify` checks active local
content and catalog references; it does not certify offline archive availability.
If an external deletion destination is offline, unwritable or has changed, current work remains
usable and `archives` reports `deletion_pending`. The deletion request remains
pending (exit 5), and another deletion cannot replace it. Reconnect the unchanged
destination to finish, or explicitly cancel remaining authority. The archive is
marked deleted only after completed unlink; cancel alone does not establish whether
a disconnected copy still exists. Native backup still requires archived copies.

Restored stores invalidate old grants and external deletion/cleanup authority.

Initial size limits: at most 64 MiB of raw unique content per archive and 128 MiB
encoded pack (native backups have no total limit since 0.10.0). Oversized operations
fail before retirement. Archives are uncompressed; same-disk relocation alone does
not free disk space. No remote pull/push or distributed-copy synchronization exists.

Evidence: `scripts/test_history_archive.py`, `scripts/test_archive_edges.py`, `crates/ntv-core/tests/archive.rs`, and
`docs/evidence/2026-09-05-history-archive/REPORT.md`.
