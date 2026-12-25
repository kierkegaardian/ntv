# Reliability behavior (0.6.0)

Available in installed 0.6.0, activated locally on 2026-10-07. Check the selected
binary's `interface` features on other installations. Retained 0.5.0 and 0.4.2
keep their earlier behavior. [Release evidence](evidence/2026-10-07-release-060/REPORT.md).

## Undo and redo

`undo` steps backward through logical saved changes rather than following the
new audit record it creates. `redo` reapplies the latest undone change. Both create
attributed history. A new changed save clears the redo chain; saving unchanged
content reports `unchanged: true` and records a receipt without adding a logical
step or changing the saved head. No `--allow-empty` command is needed.

Undo preserves unsaved work in an immutable safety state. Redo restores that work
as unsaved content against its saved baseline. Obstructing unsaved changes return
`UNSAVED_CHANGES` rather than being overwritten. Selective owner recovery and its
undo/redo affect only their selected paths; unrelated work remains unsaved.
Workers need the existing Undo capability, current scope and active session for
both commands. A refresh remains a navigation boundary.

Format 4 adds checksummed immutable navigation records and matching optional
snapshot/operation markers. Old immutable records are never rewritten. Missing
required custody is an integrity error. Retained clients can verify, back up and
advance the store; they retain their earlier undo behavior. New clients reconstruct
intervening validated saves. Legacy undo establishes an explicit boundary.
Navigation traversal is limited to 8192 snapshots, each stack to 4096 steps, and
records to 8 MiB. `HISTORY_LIMIT` preserves work; use deliberate historical restore.
Since 0.6.3 the stacks are a window: the newest 4096 steps are kept and older ones
leave it (their snapshots remain for restore), records pin only content that
differs inside a step, and pins are omitted rather than exceeding 8 MiB
(0.6.x retention re-derives them from step manifests). See TECHNICAL.md.

Navigation step IDs use byte arrays and explicit digest pins so retained clients
do not pin unrelated, previously archived snapshot content. Navigation records
conservatively pin their available recovery content, including
invalidated redo records and safety snapshots. Archive preview may therefore
reclaim less space. Already archived inputs remain subject to archive boundaries;
selected recovery does not require unrelated unavailable content. This change does
not authorize live retirement, deletion or relaxed retention.

## Inspection and interrupted operations

`status`, `diff`, `history` and other ordinary inspection commands never complete a
prepared write. They return `RECOVERY_PENDING` (exit 5) when physical recovery is
needed. Read-only commands do not create a missing lock or alter source/store,
locator or registry content. Filesystem access-time updates are outside that claim.
Metadata-only `doctor`, `projects` and existing operational inspections retain
their documented diagnostic behavior.

An authorized owner runs `ntv admin resume` (earlier name `ntv resume`) in the
original owner view to complete the exact prepared operation. It reports
`resumed`, `recovery_pending`, `requires_request_retry` and (0.6.5)
`pending_access_replacements`. Only when `requires_request_retry` is true does a
remaining phase need the original command and arguments: when NTV allocated the
request ID itself (0.6.5), repeating the identical command finds and finishes it;
an explicitly supplied UUID must be repeated with it. When resume reports the
operation finished, do not repeat it. A pending access replacement is continued
or decided through `ntv work handoff inspect WORK`. Resume never invents a request. Work views cannot run global resume.
An authorized mutation retry can still recover its already prepared transaction.
`recover PROJECT --to DEST` continues to create a fresh owner view.

Archive cleanup/deletion retains its exact recorded authority. Resume does not
create a deletion grant, delete unknown copies or turn unavailable media into
success. `archive-delete-cancel` retains the existing cancellation route.

## Unsupported files and temporary custody

Status returns `changes`, at most 64 escaped `diagnostics`, `incomplete` and
`diagnostics_truncated`. Incomplete status exits 1 and never reports a skipped saved
file as a deletion. Resolve the name/type/permissions or deliberately exclude the
literal path before saving. Symlinks, FIFOs, non-UTF-8 and non-NFC names and reserved
names remain unsupported. Full authorized relative paths appear in diagnostics;
closed worker subtrees are pruned without exposing names or hidden counts.

New capture reserves `.ntv-tmp-` in every component, case insensitively. Unknown
prefixed files are preserved and block capture; there is no broad cleanup. Existing
historical prefixed files remain readable, backed up and exported. Live replacement
refuses reserved collisions; fresh explicit historical outputs preserve saved data.
New recovery cleans only exact journal temporary names with a durable creation
record matching the view directory and file inode, a private owned regular file
with one link, and an accepted-content prefix. A crash between creation and
registration leaves an unclaimed file: preserve it outside the view before owner
resume. Unexpected identities, contents, links or directories block recovery.
Legacy journals without the new protocol keep their exact prior namespace and
content-prefix checks, without a retroactive creation-identity guarantee.

## Files, export and sharing

Save, status and undo hash files with fixed 64 KiB buffers and matching scan passes,
using no-follow descriptors and identity/size/mode/time fences. Save stages accepted
bytes privately outside the view before journal publication. Successful staging
cleanup follows exact inode custody; failed captures are retained for inspection.
Object verification and materialization stream with content hashes checked before
publication. Size and mtime alone never establish unchanged content. Since 0.6.3 a
command reuses a digest only for a file whose full stamp (device, inode, size,
mode, mtime and ctime in nanoseconds) is identical and older than 2 s, within the
same process; every replacement still re-hashes its target first.

This bounds file-content memory, not metadata growth. Merge, content diff and native
bundle serialization retain their separately bounded/in-memory contracts. No speed
or production security guarantee follows from a green resource trial.

Git export writes raw saved bytes directly to Git objects, verifies their hashes,
and installs a NUL-delimited index with explicit modes. `.gitattributes` cannot
convert saved exported object bytes. Later user Git operations can apply attributes.
Git remains fixed to `/usr/bin/git` or `/bin/git`, with a cleared environment,
disabled callbacks/background maintenance, a 120-second deadline, and a Linux
lifetime-pipe supervisor that terminates/reaps its owned Git process group on
cancellation. Escaped or daemonized hostile processes are outside this guarantee.
Partial output stays unpublished and retained on failure.

Legacy executable metadata `None` compares as false while immutable manifests stay
unchanged. Content overlap still remains a structured conflict.

Share permissions apply through NTV on one trusted host. Shell access under the
same account can follow the locator/registry and read the external store. Use an OS
sandbox for untrusted agents; grants are not a hostile-user isolation boundary.
