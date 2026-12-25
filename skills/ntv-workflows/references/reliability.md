# Reliability workflow (0.6.0–0.6.4)

Check `logical-undo-redo`, `nonmutating-inspection` and `status-diagnostics` in the
selected binary's interface. Installed 0.6.0 provides these features; retained
0.5.0 has earlier semantics. Never infer new
behavior from its version number alone. See the [contract](../../../docs/reliability.md).

- `status` returns changes plus bounded escaped diagnostics. Exit 1 with
  `incomplete: true` means capture is blocked. Preserve unsupported data, resolve
  it or explicitly exclude it with existing owner authority; do not silently drop it.
- `undo` steps through logical changes; `redo` reapplies an undone step. Both retain
  history. Unsaved work is captured first and redo restores it as unsaved. A changed
  save clears redo; an unchanged save records `unchanged: true` without a new step.
- Selected undo/redo preserves unrelated dirt. Worker Undo authority covers redo,
  subject to scope, policy revision, active session and refresh boundaries.
- Inspection never resumes writes. For `RECOVERY_PENDING`, an already-authorized
  owner runs `resume` in the owner view, then repeats the original command/UUID and
  exact arguments when `requires_request_retry` is true. Never promote a denied
  worker command into owner authority. `recover PROJECT --to DEST` remains fresh-view
  recovery. Resume preserves recorded archive authority and cancellation safeguards.
- A work view is checked for its command before recovery state (0.7.1, NTV-018): a
  command the work may not run fails `OPERATION_DENIED` (or `REFRESH_REQUIRED` /
  `SESSION_REVOKED`) the same way whether or not an owner operation is pending.
  Only an authorized work command reports `RECOVERY_PENDING`. On a format 1-2 store a
  work view can only read; everything else it may do fails `UPGRADE_REQUIRED` and owner
  commands `UNAVAILABLE`, either way.
- Owner inspections (`check-backup`, `backup-coverage`, `usage`, previews) that
  wait for a running save then read its new `.ntv` version (0.7.1, NTV-015); they no
  longer fail `INVALID_BINDING`. A real `INVALID_BINDING` still means the binding
  changed: do not retry blindly.
- `NO_EARLIER_CHANGE` / `NO_REDO` are exhausted navigation, not corruption.
  `UNSAVED_CHANGES` requires preserving or saving the obstructing work.
  `IGNORED_COLLISION` from a new command is refused before any journal (with
  `resume-keep-edits`): move the obstruction aside, such as a nested `.git` in a
  folder that becomes a file, then repeat the command. Undo and selective restore
  refuse before their safety snapshot. `combine` may already have saved current
  work as its safety snapshot; repeating it is safe (reuse the request ID if one
  was given). During replay it is
  pending; the owner failure lists the paths. `RECOVERY_PENDING` caused by files
  edited mid-operation lists them too. Restore their bytes and `resume`, or use
  `resume --keep-edits` (owner directories only, `keep_edits_available`) only when
  the user wants those edits kept.
  `HISTORY_LIMIT` requires deliberate historical restore; never truncate records.
  With `undo-window` (0.6.3) only the newest 4096 steps are undoable; beyond them
  `NO_EARLIER_CHANGE` means the window is exhausted, not that history is gone. Use
  `history` and explicit `restore` for older states. Records are never rewritten.
- Unknown `.ntv-tmp-` files, including case variants and nested components, are
  preserved. Do not delete them based on their name. Since 0.6.3 replay (and a
  repeated `start`) removes its own `.ntv-tmp-locator-<id>` only when it is an owner
  single-link file holding a prefix of the locator being written; run `resume`
  rather than deleting by hand. An older random `.ntv-tmp-<uuid>` left by 0.6.2
  after a crash it already resumed is not recognised: ask the owner before moving it. Exact journal temporary cleanup
  requires durable directory/file identity, accepted-content-prefix, type, mode and
  ownership checks for new journals. Unregistered creation-window remnants must be
  preserved outside the view before owner resume; legacy journals keep their prior
  exact-name/content-prefix checks without the new identity guarantee. Keep failed
  external capture staging for assessment; no blanket cleanup authorization.
- Navigation pins can reduce archive reclamation. Always read the exact preview;
  invalidating redo does not release old immutable custody.
- Streaming bounds content memory for save/status/undo, not merge/diff/bundles or
  metadata growth. Do not rely on mtime/size as content proof. NTV reuses a
  digest only for an identical full stamp (device, inode, size, mode, mtime and
  ctime), recorded for files unchanged for 2 s, and re-hashes before every
  replacement. Since 0.6.4 (`stat-cache`) these digests persist across commands
  in `<data dir>/stat-cache/`, a disposable sidecar outside the store: deleting
  it is safe and only makes the next command read every file. `verify` still
  re-reads all stored content (`doctor` is metadata-only). Edits through tools that restore
  mtime are still seen (ctime moves); a filesystem without reliable ctime, or a
  clock set backwards across a write, is outside this guarantee.
- Export verifies raw object bytes and modes, independent of attributes. System Git
  has a 120-second owned-group supervisor; retained partial output needs inspection
  before retry. Same-account shell access remains outside NTV's application policy;
  share output recommends OS containment for untrusted agents.

Function pointers and JSON/exit mappings are in [commands.md](commands.md).
