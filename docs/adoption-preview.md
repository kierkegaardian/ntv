# Existing-project capture preview

> **Current (2026-11-17, NTV 0.8):** the command is `ntv admin adopt --preview
> PATH` (`ntv adopt` is still accepted), and plain `ntv start` also works in a
> folder that uses Git: Git keeps working beside NTV and its history is not
> imported. The rest of this page was written for the 0.3/0.4 development
> preview; statements about the installed 0.3.0 binary and about `start`
> refusing Git projects are historical.

The development source provides:

```text
ntv adopt --preview PATH [--exclude LITERAL]...
ntv --json adopt --preview PATH [--exclude LITERAL]...
```

Select a qualified source binary whose `interface` lists `adoption-preview` and
`adoption-git-inventory` for the version-2 report described here.
The shared installed 0.3.0 binary has not been replaced. This read-only mode
requires `--preview`; [explicit execution](adoption-execution.md) is separate.
There is no Git history import. Native `start` and the offline installer's refusal
of existing Git projects are unchanged.

## What the report means

The report inventories prospective local capture, including files ignored by Git
and files never saved in Git. A separate Git inventory distinguishes saved files,
local Git changes, raw working-file differences, and locally ignored files. Existing
Git and source preservation are separate prerequisites for a later adoption.
An ordinary archive must retain unsaved files, ignored data, Git metadata and
symlinks where needed; a native NTV backup alone cannot preserve all of these.

JSON `data` contains `preview_version: 2`, `directory`, `capture_ready`, `plan`,
sorted/deduplicated `exclusions`, `capture_files`, `capture_bytes`, `entries`, and
nullable `git`, and `limits`. Each sorted entry has `path`, `kind`, `disposition`, nullable `bytes`,
`executable`, `blake3`, and `reason`:

| Disposition | Meaning |
| --- | --- |
| `capture` | Read and hashed regular file, with byte length and executable flag |
| `directory` | Inspected directory; NTV does not preserve empty directories |
| `excluded` | Explicit literal boundary; contents are not inspected |
| `external_metadata` | Root `.git` directory; inspected separately, never captured or imported |
| `blocked` | Unsupported name/type, nested/linked Git metadata, or content limit |

Bytes are the sum of captured regular-file lengths, not allocation, compressed
backup size, savings or reclaimable space. Excluded subtree and Git metadata
sizes are unknown. Null values mean unmeasured, not zero. A blocked file's reported
length is metadata only and is not included in capture totals.

`plan` is a BLAKE3 fingerprint of this preview schema, directory path/identity,
exclusions, inspected entries, captured bytes/modes, Git inventory and preview limits. Repeating
an unchanged inspection is deterministic. Captured edits, executable changes,
selected exclusions or replacement of the directory change the fingerprint.
Changes to inspected Git metadata also change it. Changes inside excluded working
subtrees do not. It is not authorization or preservation proof. Explicit execution accepts the
token only with the same selection and independently revalidated complete preservation.
Two matching scans detect observed changes, not an atomic filesystem snapshot.
Pause concurrent writers before later adoption and obtain a fresh preview.

## Separate Git inventory

`git` is null when the target has no standalone root `.git` directory or capture
blockers prevent inspection. A non-null object has `profile: raw-local-v1`,
`metadata_blake3`, `has_saved_state`, sorted `files`, overlapping `counts` and
`limits`. Missing tracked files appear even though they cannot be captured.
Paths below explicit excluded boundaries are omitted from this inventory.

| Per-file field | Meaning |
| --- | --- |
| `saved` | Present in Git's current saved tree; an unborn repository has none |
| `index_stages` | Empty means absent from the local Git index; 0 is ordinary, 1–3 represent unresolved sides |
| `index_differs_from_saved` | Independent index content/mode/presence comparison with the saved tree |
| `intent_to_add` | Git intent-to-add marker, distinguished from ordinary added content |
| `raw_working_state` | `unchanged`, `modified`, `missing`, `new`, or `type_changed` against saved bytes and executable mode |
| `ignore_status` | `ignored`, `not_ignored`, `unknown`, or `not_applicable` for indexed/missing/directory entries |

Counts cover `saved`, `raw_modified` (including type changes), `missing`,
`index_changed`, `untracked` (present, absent from index, known not ignored),
`ignored` and `ignore_unknown`. They are separate dimensions, not disjoint totals.
A staged local change with working bytes restored to the saved bytes can have
`index_differs_from_saved: true` and `raw_working_state: unchanged` simultaneously.

This is a raw-byte comparison, not Git clean equivalence. No clean/smudge filter,
LFS process, text conversion or EOL conversion runs. Local inspected `.gitignore`
and `.git/info/exclude` determine ignore status; global/user/include configuration
is not loaded. Repository `core.ignoreCase` is retained. An excluded `.gitignore`
ancestor yields `unknown` for otherwise untracked files. Ignore status never
changes capture selection: use explicit NTV exclusions.

Only the optional Git inspection edge needs `/usr/bin/git` (qualified with 2.55.0).
Normal NTV setup and operation remain Git-free. NTV copies bounded local metadata
into a fresh private directory under `/var/tmp`, treats original configuration as
inert input, synthesizes a minimal configuration, and gives Git explicit private
metadata/work paths with a cleared environment. Hooks, fsmonitor, inherited config,
external diff, lazy fetch, replacement objects and protocols are disabled.
Metadata and capture are checked again before disclosure. Private scratch is
removed after successful and failed inspections; source/Git/NTV data is not written.
A killed process may leave private scratch for separately scoped recovery/cleanup.

Linked worktrees, sparse/skip-worktree entries, alternate/partial object storage,
unsupported repository extensions, unsafe metadata paths and corrupt required
objects fail closed. An invalid saved state is not silently called unborn.
This inventory is not a full history integrity check, Git preservation, or import.
Limits are independent: metadata 128 MiB/file, 256 MiB total, 100000 entries,
depth 64; saved blobs selected for comparison 128 MiB/file and 256 MiB total
unique declared content, including blobs whose lengths already differ;
buffered command input/output 32 MiB, raw blob output streamed under the saved-content
limits, and each process 30 seconds. There is no aggregate
wall-clock deadline; many unique files require many bounded subprocesses. Missing/unsupported Git
also fails closed. See Git's [file inventory](https://git-scm.com/docs/git-ls-files)
and [raw diff options](https://git-scm.com/docs/git-diff) for the underlying formats.

## Authority and support limits

A caller within an NTV view needs its fresh registered owner binding. The existing
store lock remains held through output. Worker/stale/malformed bindings cannot
be used to inspect another target; no ordinary recovery is invoked. An unbound
caller acts as the trusted Unix owner, as with initial setup. This is application
policy on one trusted host; it cannot restrict direct shell access.

PATH can be literal relative or absolute; only the exact single `.` selects the
calling directory. Traversal, slash/dot aliases, non-UTF8 paths and symlink
ancestry are rejected. The target must be owned by the current user and not
writable by others. Inspected regular files must also be owned by that user,
not group/world writable, and have exactly one hard link. Existing directory
ancestry follows `SafeDir`'s owned/root-owned, non-writable-by-others checks.
Foreign ownership, unsafe modes, hardlinks and inaccessible entries fail closed;
they do not cause permission changes.

Exclusions are literal normalized relative file/subtree paths, never globs or
secret detection. From 0.4.1, an exact literal exclusion may name a symlink leaf: the link
is omitted without reading its target. Symlink ancestors still fail. Direct special-file exclusions
remain blockers. An ordinary parent directory can be excluded opaquely. Nested
NTV detection applies only to inspected portions: any inspected `.ntv` or target
inside an NTV view is refused without scanning protected contents. A root `.git`
directory is inspected separately; root `.git` files/symlinks and inspected nested `.git`
entries are blockers. Reserved case variants and portable case collisions fail
closed. Excluding a subtree does not certify its contents safe or preserved.

Resource limits are specific to preview: 128 MiB per captured file, 256 MiB total
captured content, 100,000 inspected entries and 64 nested directory levels.
Oversized content is a blocker; entry/depth overflow fails the inspection.
No store-format or general scanner limit is changed.

Exit 0 means the inspected capture has no blockers, not adoption approval.
Blockers return exit 1 with `ADOPTION_BLOCKED` and the report. Other failures use
existing typed errors; owner denials use `UNAVAILABLE`, stale bindings exit 4,
pending recovery exits 5. Missing both `--preview` and execution arguments, or mutation flags (`--request-id`,
`--expected-version`) supplied to preview, return exit 2. No registry, locator, history or source data
is written, no project transaction is recovered, and no Git hooks/filters run.
Filesystem reads may update access times.

## Launcher-first preparation

The [launcher preparation](plans/launcher-adoption-2026-09-18.md) retains the full
current tree and qualifies these semantics in a disposable copy. The existing
NTV pilot stays open: two real coding sessions plus at least 48 hours, earliest
wider-adoption review September 20, 2026 at 12:22:09 CDT. Feature qualification
and disposable rehearsals do not satisfy that gate. Actual project adoption and
activation of a new shared binary require their own reviewed execution scope.
