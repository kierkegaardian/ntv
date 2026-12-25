# Existing-project adoption execution

Development source provides `adoption-execution` in `ntv --json interface`.
The installed 0.3.0 binary remains unchanged. Qualify the selected binary before
use; [preview](adoption-preview.md) and execution are separate explicit actions.

```text
ntv --json adopt --preview /absolute/project --exclude runtime
ntv --json --request-id UUID adopt /absolute/project --plan TOKEN \
  --preserved-copy /absolute/private-copy --store /absolute/new-store \
  --exclude runtime
```

Supply a UUID, the current preview token, a complete independent preservation
copy and a new external store. Repeat all literal exclusions exactly (ordering
and duplicate exclusions are normalized). Global `--request-id` works before or
after the command. `--expected-version` is unsupported. Execution requires explicit
project-adoption authority; possession of a preview token does not grant it.

Pause editors, builds and Git writers. NTV verifies the whole preservation tree,
including excluded data, Git metadata, empty directories, full descendant modes
and literal symlink targets. It never follows those links. The copy root must be
owned by the current user with no group/other permissions, normally mode 0700.
Root modes need not match, but descendant modes do. The copy must be separate
from the source, store and writable data root. Hardlinks, special files, foreign
owners, group/other writable regular files/directories, unsupported encodings and nested `.ntv`
bindings fail closed. A Git copy is preserved byte-for-byte; this does not verify
every historical Git object or establish an off-device backup.

All paths are literal; only exact `.` is accepted for the target. Aliases,
traversal and symlink ancestry are refused. A bound caller needs a fresh registered
owner binding before any target/copy/store probes. An unbound caller acts as the
trusted Unix owner. Copy, store and data destinations cannot lie inside another
NTV view, including a missing descendant of one. Store/data/source/copy overlaps
are refused; a new store may be below its external data root.

First execution rechecks the preview and complete copy, captures the approved
regular files, constructs the native starting state privately, and records a
durable adoption receipt before publishing the store, registry and locator.
Only `.ntv` is added to the source. Existing Git and excluded files stay in place.
Native history starts with the selected current bytes; Git history is not imported.
Git ignore rules remain informational and are never implicit exclusions.
Native `start` and the installer's Git-project refusal remain unchanged.

JSON success `data` has `protected: true`, `request_id`, `plan`, `directory`,
`store`, and `preservation` (`directory`, `fingerprint`, `files`, `bytes`, `symlinks`,
`directories`). Preservation bytes sum regular-file lengths, including Git and
excluded files; directory/symlink storage, allocation and compressed size are not
included. No deletion, reclaimability, remote backup or secret-detection claim
is made. Native restore omits Git, excluded data and empty directories.

## Retry and failure

Retain the exact request UUID, arguments, working directory and data-root setting.
After interruption or lost response, repeat them. Replay verifies the preserved
copy, receipt, root identities, original capture and current owner binding; it
reuses the frozen starting state without recapturing later source edits. Successful
replay returns the same JSON. Legitimate later saves/policy changes are allowed;
later unsaved files remain unsaved. Only one initial operation is created.

Each publication step is resumable. The locator temporary name is recorded;
retry reuses only its exact safe bytes. Unexpected files are retained and refused.
Changing the plan/options, replacing roots or damaging preservation/store bytes
does not authorize repair. Ordinary `start`, including the retained installed
binary, cannot resume an adoption receipt. Adoption cannot resume a start receipt.
Do not edit receipts, repoint locators, remove unexpected files, mint another UUID
or switch to owner authority to evade a failure.

Exit 2 reports missing/conflicting arguments; exit 4 reports changed bindings or
stale plans; exit 5 reports `RECOVERY_PENDING` or retryable `BUSY`; other integrity,
path, authorization and request-mismatch failures exit 1. Owner denial is
`UNAVAILABLE`. Pause writers and inspect the specific error before retrying.
A failed first request may leave private preparation data/locks, but publishes no
store, registry entry or locator before its receipt. Killed pre-receipt attempts
may leave private temporary stores for separately assessed cleanup.

Completed replay requires the original starting history to remain local and the
preservation copy to remain intact at its recorded identity. Later archive
retirement, lost copies, large advanced metadata or lost receipts can prevent
replay; preserve evidence and use separately authorized recovery. Replay checks
the original capture and current metadata, not every later history object's bytes.
It never invokes unrelated transaction recovery.

## Limits and qualification boundary

Capture retains preview limits: 128 MiB/file, 256 MiB total, 100000 entries,
depth 64. Full preservation comparison streams at most 8 GiB/file, 64 GiB total,
one million entries and depth 64. Adoption metadata reads are bounded to 32 MiB
per file (locator 16 KiB); original captured blobs are length-checked and streamed.
The same frozen-state checks run before the initial receipt and on replay.
Repeated scans detect observed changes; they are not an atomic filesystem snapshot.
This remains application policy on one trusted host, not hostile-user isolation.

[Qualification evidence](evidence/2026-09-18-adoption-execution/REPORT.md) records
tests, independent review and the source checkpoint. The launcher trial uses
disposable copies. Live adoption and binary activation remain separate scopes.
The pilot stays open for two real coding sessions and at least 48 hours, earliest
wider-adoption review September 20, 2026 at 12:22:09 CDT. Feature tests earn no
pilot credit.

Since 0.4.1, explicitly excluded symlink leaves remain untouched and uncaptured.
Full preservation still checks their literal targets, not target contents.
Ancestors must be real directories; exclusion does not permit path traversal.
