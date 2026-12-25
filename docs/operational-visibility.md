# Owner operational visibility

Available in installed 0.4.0 as of 2026-09-26. Select a
qualified source binary explicitly and check its `--json interface`. This milestone
does not install it, change the store format or close the wider adoption pilot.

From the registered owner directory, with its original `NTV_DATA_DIR`:

```text
ntv usage
ntv --json usage
ntv check-backup /absolute/path/project.ntvb
ntv --json check-backup /absolute/path/project.ntvb
```

Both commands retain the existing store lock through CLI output. They do not run
recovery, save changes, record operations, create requests, update registration,
materialize files or clean up archives. A prepared transaction returns
`RECOVERY_PENDING` (exit 5); stale owner bindings return exit 4. Preserve pending
files and use the existing owner recovery workflow deliberately. Pending archive
cleanup/deletion is left untouched. Ordinary filesystem reads may update access
times. The lock serializes NTV writers, not arbitrary external programs.

Only a valid registered owner view is accepted. Worker views, including legacy or
revoked ones, cannot inspect global size, archive inventory or backup existence.
Input syntax is checked before authorization; file access follows authorization.
Missing and existing valid input names give the same `UNAVAILABLE` denial to a
worker. Unprotected directories are not an alternate recovery authority.
Both commands reject `--request-id` and `--expected-version` (exit 2).

## Usage measurement

`data.measurement = "sum_of_regular_file_lengths"`. `data.local.files` counts
regular file directory entries recursively under the bound local store;
`data.local.bytes` sums their logical lengths (`st_size`) in bytes. Hard links
count once per entry. Sparse files count their logical length. Directory sizes,
allocated blocks, filesystem metadata, compression, reflink sharing and physical
device utilization are not measured. Symlinks and special files fail closed.

`local_by_category` partitions every measured file exactly once:

| Category | Included local files |
|---|---|
| `content` | Stored content files |
| `history` | Saved-state records, file inventories and operation history |
| `metadata` | Store control, lock, policy, task/view/session and retention records |
| `recovery` | Recovery copies, handoffs, conflicts and request records |
| `work_copies` | Materialized directories inside the store |
| `archive_packs` | Embedded archive files under local retention storage |
| `other` | All other regular files, including unclassified temporary files |

Temporary files in a known category count in that category. Source/work directories
outside the store, registries, build caches and external backup/archive files are
excluded. Counts describe files, not verified logical records; `usage` is not a
substitute for content verification.

`archive_references` reports archived/restored/deleted record counts. Its
`referenced_objects` and `referenced_content_bytes` deduplicate content identifiers
across **all** recorded dispositions, using sizes recorded in the catalog. These
are references, may overlap local data, and are never added to local totals.
External paths are not probed: `availability` is always `not_checked`. An offline
archive does not prevent local usage reporting. No deletion or reclaimability
conclusion follows from these numbers.

## Complete native backup check

`check-backup FILE` uses the native decoder and restore validators. It
checks the encoding, native checksum, canonical safe and unique paths,
project identity, policy presence, content digests, saved history and ancestry,
operations, view/task/session/handoff/request links, retained content, and embedded
archive checksums/coverage. The checksum is integrity evidence, not authenticity.
No extracted content is written, no store is restored and no historical path in
the bundle is accessed. The current project's saved state need not equal an older
valid backup; project identity must match.

Required archive packs must be inside the bundle. A missing pack fails even if
its original external file is available; a complete bundle remains checkable when
the original archive is offline. Previously owner-deleted archives remain recorded
as unavailable history and are reported by `deleted_archive_records`; success does
not recover those bytes or unsaved directory edits. Checks apply the existing
trusted-host native format rules, not hostile multi-tenant isolation.

Successful `data` includes `valid`, `project_matches`, encoded `bundle_bytes`,
summed `decoded_bytes`, `files`, `saved_states`, `manifests`, `objects`,
`embedded_archives`, and `deleted_archive_records`. Historical object counts may
include retired references; embedded archive counts identify verified packs.
JSON is deterministic for unchanged inputs and omits timestamps and random IDs.
Failure uses the existing typed envelope: integrity failures are `INTEGRITY`,
unsafe/file/parse failures use the existing error mapping (generally exit 1).

FILE is a literal relative or absolute filesystem input, unlike project-relative
content selectors. Empty paths, traversal, dot components, duplicate separators,
backslashes, NUL, symlink leaves/ancestors, nonregular files and hard-linked input
files are refused. Use a regular file owned by the current Unix account with no
group/world write permission, under supported owner-controlled directory ancestry.
Saved files and the backup as a whole have no size limit (0.10.0); only a
single history record may not exceed 128 MiB (`BUNDLE_TOO_LARGE`). The file is
read in small pieces, so memory use does not grow with the size of the saved
files, only a little with their number. Backups made before 0.10.0 are read
whole and keep their limits: 128 MiB per entry, 512 MiB decoded, 1 GiB encoded.
Too little free space for a backup, restore or rehearsal is `DISK_FULL`, before
anything is written. Resource limits assume a trusted host.

`backup --output FILE` and `backup --pre-upgrade --output FILE` keep their interface.
`restore-backup` shares this complete validation before installing any decoded
data; restored authorization reset remains exclusive to actual restoration.

Implementation: `engine::{owner_inspection,bundle_validation,usage}`,
`store_read.rs`, existing `verification`/`verify_*`/`retention_store` validators,
and CLI `operational.rs`. Qualification and limits are recorded in the
[milestone evidence](evidence/2026-09-18-operational-visibility/REPORT.md).
