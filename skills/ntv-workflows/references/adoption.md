# Preparing an existing project

Use for authorized assessment and separately authorized execution. Check the supplied binary's `interface` for
`adoption-preview` and `adoption-git-inventory`; the shared installed 0.4.2 includes these features.

```text
ntv --json adopt --preview /absolute/project --exclude runtime --exclude build
```

`--preview` selects read-only assessment. Explicit execution requires the
`adoption-execution` feature described below. There is no Git history import or
automatic conversion. Do not substitute `start` to evade adoption checks.

Inspect `data.entries`, `capture_ready`, `capture_files`, `capture_bytes` and the
literal `exclusions`. File lengths are not allocated space or backup size. Every
ordinary supported file is a candidate regardless of Git tracking or ignore
rules. Preview v2 `git.files` separates saved presence, local Git changes, raw
working-file state and local ignore status. Counts overlap. Raw comparisons do
not apply clean filters, LFS or EOL transforms. `unknown` ignore status means
an applicable ignore input was excluded. User/global/include configuration is
outside this profile. System Git runs only against private sanitized copies;
unsupported/incomplete metadata fails closed. Null `git` means no standalone Git
directory or capture blockers prevented inspection. There is no secret detection.
Review selected paths before proposing adoption.

`excluded` working subtrees are opaque. Root `.git` has no capture byte total,
but selected local metadata is copied and inspected when capture has no blockers.
Preserve needed ignored/runtime files, Git metadata, symlinks
and unsaved work separately; native NTV restoration omits Git and excluded data.
Do not delete runtime archives or caches as part of preparing an exclusion list.
From 0.4.1, exact symlink-leaf exclusions omit the link without following
it; symlink ancestors and special-file exclusions remain rejected. A safe
ordinary parent can also be excluded. Inspected nested `.ntv` is refused; inspected nested or linked `.git`
blocks capture. Opaque exclusions do not certify the absence of nested projects.

The `plan` fingerprint covers inspected capture, exclusions and directory
identity and Git inventory. Excluded working contents are outside it. It is not authority, an atomic snapshot, preservation proof or a promise of
later Git history import support.
Edits to captured content/modes require a fresh preview; pause writers before
eventual adoption. Keep complete private source/Git preservation and verify it.

Bound callers need registered owner authority, with no recovery; worker denial
must not be worked around. Unbound callers act as the trusted filesystem owner.
Paths must be literal, except exact `.`; no aliases or symlink ancestry. Files
must be owned, single-link and not group/world writable; unsafe modes/ownership
fail without being changed. Preview supports 128 MiB/file, 256 MiB captured total,
100000 entries and depth 64. See [full contract](../../../docs/adoption-preview.md).

Exit 1 `ADOPTION_BLOCKED` includes the report; correct the selection only within
the authorized scope. Other typed errors may have no report: `UNAVAILABLE` for
owner denial, stale exit 4, recovery-pending exit 5. Exit 2 covers missing mode arguments and mutation flags supplied to preview. Read-only calls create no mutation receipt, locator or registry.
Private disk scratch is removed after inspection; source/Git/NTV state is unchanged
(access times are not preserved). `/usr/bin/git` is required only for this Git edge;
normal NTV setup/use remains Git-free. Qualify the selected system Git version.

On 2026-09-27 the technical pilot assessment verified two distinct real source
coding sessions and the elapsed original 48-hour period. The user authorized
Another Launcher adoption and real development use, now completed with 0.4.1.
Human UX acceptance and independent backup-passphrase custody remain unconfirmed.
This is scoped authorization, not automatic authority for other projects.
[Adoption evidence](../../../docs/evidence/2026-09-27-launcher-adoption/REPORT.md).
All live projects use the default `~/.local/share/ntv` registry; NTV's own
source moved there from its `dogfood` path on 2026-12-23. Leave `NTV_DATA_DIR` unset
for them.

## Execute an approved adoption

Confirm the project is within the authorized adoption scope and the selected
binary advertises `adoption-execution`. Pause writers. Obtain and retain a complete
independent copy including Git, ignored/runtime files, symlinks and unsaved bytes;
its root must be owned and private (normally 0700). NTV checks descendant modes,
bytes, empty directories and literal link targets without following links. It
refuses hardlinks, special files, nested NTV bindings and unsupported ownership.
Never weaken permissions or drop data just to pass this check.

```text
ntv --json --request-id UUID adopt /absolute/project --plan TOKEN \
  --preserved-copy /absolute/private-copy --store /absolute/new-store \
  --exclude runtime --exclude build
```

Repeat the preview's exclusions exactly. Keep the command, UUID, cwd and data-root
setting for retries. No `--expected-version` applies. Source/copy/store/data paths
must not overlap; copy/store/data cannot be inside an existing NTV view. A store
may be below its external data root. Do not use a denied worker as an adoption
caller or switch it to owner merely to bypass denial.

Success preserves original files and adds `.ntv`; Git history is retained in the
original and preservation copy, not imported. Native restore covers only captured
regular files. JSON provides `protected`, `request_id`, `plan`, `directory`, `store`
and `preservation` counts/hash. Verify status and full native backup/restore in
disposable rehearsal before any authorized live adoption.

After a lost response or interruption, repeat the exact request. Replay verifies
the frozen initial capture and original preservation identity, returns the same
JSON and leaves later edits unsaved. Changed arguments, replacement roots,
corruption or unexpected temporary bytes fail closed. Do not remove files, edit
receipts or use ordinary `start` to force completion. `BUSY` exits 5; wait for the
other operation, then retry. Other pending recovery needs paused writers and
specific owner diagnosis. Preserve failed preparation artifacts for assessed cleanup.

The copy and original initial history must remain locally available for replay;
archive retirement or lost preservation may prevent it. Reads have explicit
limits, including 32 MiB per metadata file and 16 KiB locators. See the
[execution contract](../../../docs/adoption-execution.md) for all limits, error
semantics and the distinction between current-metadata and full-history checks.
Later projects still require authorization within their own scope.
