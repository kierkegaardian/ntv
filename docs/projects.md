# Owner project overview (0.4.0)

`ntv projects` reports verified owner projects in the configured NTV data
registry. It supports human output and deterministic `--json` output. Confirm
`owner-project-overview` in the selected binary's `ntv --json interface` first:
the shared 0.4.0 binary includes this feature as of 2026-09-26.

```sh
ntv projects
ntv --json projects
ntv --json projects --data-dir /absolute/first-data --data-dir /absolute/second-data
```

Repeated `--data-dir DIRECTORY` options **replace** the default selection; they
identify directories containing `registry.json`, not source directories or
individual store directories. Without them, normal `NTV_DATA_DIR`, XDG or account
home defaults apply. Relative literal paths resolve from the calling directory;
`.` alone is allowed. Repeated selections are deduplicated and sorted. No
filesystem-wide discovery occurs. Unknown custom registries remain unknown.

## Authority and partial reports

Lexical path validation precedes authority checks and does not probe targets.
A bound caller must have a complete current owner binding in its **original
configured registry**, even when inspecting another selected registry. Work
views, revoked views, stale owners, malformed bindings, pending recovery and
unreadable required caller metadata receive the same `UNAVAILABLE` denial before
selected registries are opened. Changing `--data-dir` does not change caller
authority. Unbound callers use trusted Unix ownership, as initial setup does.
Never move a denied worker to an owner or unbound directory to evade this rule.

Every displayed store must independently prove its registry/project identity,
private owned store, and at least one owned registered owner directory whose
literal locator matches its project, view and store. An owner in one project does
not authorize another project's entry. Unsupported formats, broken owner identity,
missing directories, unavailable stores, unsafe paths and busy stores are omitted
without names, counts, raw errors or variable warnings. Failed registry selection
is likewise opaque. The same coverage limitation always accompanies the report.
**An empty report is not proof that no projects exist or that the selected registry
is healthy.** A report does not establish exhaustive machine inventory.

A recovered project can have several owner directories. Only independently
verified directories appear, sorted by absolute path. The project display name
is the basename of its first displayed directory, not a persisted project name.
A missing owner directory cannot be safely named as a broken binding; it is
omitted. Repeated store selections are deduplicated by filesystem identity and
project identity. Distinct restored stores remain separate even when they retain
the same project identifier.

## Results

The ordinary schema-1 CLI envelope contains `data.overview_version = 1`,
`data_directories`, `projects` and the constant `limits` string. Each project has:

| Field | Meaning |
| --- | --- |
| `name`, `store` | Derived display name and verified external store location |
| `store_format` | Supported native format, 1–4 |
| `compatibility`, `compatibility_next_action` | `CURRENT` for format 4; `UPGRADE_REQUIRED` for supported earlier formats, with backup/upgrade guidance |
| `saved` | Current head's `{state, time, intent}`, or null when pending/unreadable/incoherent |
| `owner_directories` | Verified directories with individual `directory`, `code`, `next_action` |
| `code`, `next_action` | Store metadata readiness and the suggested deliberate next action |

Saved state means the **current saved head**, which may result from start, save,
undo or combination; it is not the most recent `save` command's audit record.
Stored timestamps and intents are reported, with no generated inspection time.
Human output escapes control characters; JSON retains exact values safely encoded.

`READY` means the inspected metadata is coherent and at least one displayed owner
directory matches the saved head. A stale directory has `STALE_STATE`; if all
verified directories are stale, the project row also has `STALE_STATE`. Preserve
unsaved files and use a current owner directory or deliberately recover into a
fresh directory. Do not edit `.ntv` or overwrite an old owner directory.

`RECOVERY_PENDING` reports an existing transaction entry without reading or
applying it and suppresses saved-state details. Pause writers and inspect with
`ntv doctor` before deliberately choosing `ntv status` to resume. Pending recovery
in the calling owner directory denies the overview itself; an already-authorized
unbound operator can inspect selected stores. `METADATA_UNAVAILABLE` means owner
identity was proven but saved-state metadata could not be read or failed bounded
coherence checks. Preserve source/store data and use verified recovery material.

A completed inventory exits **0 even when rows need attention or entries were
omitted**. Automation must examine per-row/per-directory codes and compatibility.
Caller or final binding failure gives `UNAVAILABLE`, exit 1. Malformed paths and
more than 16 selected roots fail with exit 1; parser errors and unsupported
`--request-id`/`--expected-version` flags exit 2. No mutation receipt or view
version token is issued. Do not treat a successful inventory as authorization for
save, recovery, upgrade, backup, deletion or another project's adoption.

## Read-only and resource limits

The command uses existing store locks, acquired nonblockingly and held through
output. It reuses a caller lock, never creates a missing lock, never changes
`NTV_DATA_DIR` and never invokes ordinary discovery/recovery. Descriptor-validated,
no-follow reads enforce owned files and safe ancestry. Registry, binding and
successfully read metadata observations are revalidated before CLI disclosure.
The Rust API returns a `ProjectsGuard`; consumers must retain it and call
`revalidate()` immediately before disclosure.

Limits: 16 selected data directories, 1024 registry entries per registry, 1024
attempted stores in total, 64 displayed stores, 128 displayed owner directories,
128 directory entries in each store's views directory, 4 MiB per registry,
1 MiB per other metadata file, 16 KiB per locator, and 64 MiB total initial reads.
Failed reads conservatively consume their reserved allowance, including a growth
probe. Revalidation is separately bounded by the retained observations; locks
and descriptors are retained only within the stated store/directory limits.
Entries beyond limits are opaque omissions. Pause concurrent writers for stable
results; this is not an atomic snapshot across projects.

No working files, source objects, archive payloads or backup files are inspected.
Unavailable archive data does not block this metadata overview. There is no
claim of clean source, full content/history integrity, backup freshness, disk
usage or reclaimability. Reads may update filesystem access times; qualification
compares names, identities, modes, lengths, contents, modification/change times,
and all store/registry/source state excluding atime.

This remains application policy on one trusted host, not hostile-user isolation.
No dependency, native format or live binary change. The wider adoption pilot
still requires two real coding sessions and at least 48 hours of observation;
feature qualification grants no pilot credit.
