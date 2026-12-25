# NTV: reliable local agent workflows

NTV protects local source directories with saved states, intentions, scoped work,
and recoverable combination. Canonical history lives in a private external store.
Ordinary use is:

```text
ntv start
ntv save "first working version"
ntv status
ntv undo
```

Installed 0.6.0 adds logical `undo`/`redo`, unchanged-save receipts,
streamed files, nonmutating inspection with explicit `resume`, diagnostics and exact
Git export. [Behavior and limits](../../../docs/reliability.md). [Release qualification and activation](../../../docs/evidence/2026-10-07-release-060/REPORT.md) passed on 2026-10-07.

Release 0.5.0 introduced [selective owner recovery](../../../docs/selective-recovery.md): preview
a file/folder recovery, apply the exact plan, and undo it while other edits stay
unsaved. [Qualification and local activation](../../../docs/evidence/2026-09-28-selective-recovery/REPORT.md) passed on 2026-09-28.

Development source now includes [history navigation, backup coverage and disposable
recovery rehearsal](../../../docs/history-recovery.md). See that guide for searchable
history, `read --at`, `diff --from/--to`, `backup-coverage` and `rehearse-backup`.
These features remain present in installed 0.6.0. Retained 0.5.0 remains available for rollback.

## Owner project overview (development source)

`ntv projects` lists verified owner projects in the configured registry, with
source directories, current saved intent/time, store location/format and metadata
readiness. `--json` is deterministic; repeated `--data-dir DIRECTORY` explicitly
select other registries. Every entry requires its own owner binding. Inaccessible
entries are opaque omissions, so empty output is not a complete inventory.
No recovery, source scan or shared binary activation. See the [contract](../../../docs/projects.md).

## Existing-project adoption (development source)

`ntv adopt --preview PATH [--exclude LITERAL]...` inventories prospective capture
without adopting or writing project data. Its isolated Git inventory distinguishes
saved files, local changes, untracked files and locally ignored files. Git-ignored files require explicit exclusions;
root Git metadata and excluded subtrees remain separate preservation duties.
Owner binding, safe paths and deterministic JSON are supported. Execution uses
`ntv adopt PATH --plan TOKEN --preserved-copy COPY --store STORE --request-id UUID`
with the same exclusions. It verifies a complete private copy, preserves Git and
excluded files, and supports exact retry without capturing later edits. It does
not import Git history or activate a binary. See the [preview](../../../docs/adoption-preview.md),
[execution contract](../../../docs/adoption-execution.md) and [launcher preparation](../../../docs/plans/launcher-adoption-2026-09-18.md).

## Owner operational visibility (development source)

`ntv usage` reports local store file lengths/counts and separate archive references.
`ntv check-backup FILE` checks the complete same-project native backup in memory,
including embedded archives, without restore or project writes. Both support
`--json`, require the registered owner view, and leave recovery/cleanup untouched.
Select the actual binary and inspect its interface; source changes do not activate it.
See [measurement, command and recovery limits](../../../docs/operational-visibility.md).

This source already uses NTV history. For daily checkpoints, the shared local
installation and proposed weekly release review, see the
[versioning and upgrade cadence](../../../docs/plans/local-versioning-cadence-2026-09-06.md).
Installing an executable and upgrading a project's history format are separate
operations; preserve each project's recorded data-directory binding.

Obtain and extract an explicitly trusted local/offline Linux x86_64 package, then:

```sh
./ntv-setup --project /absolute/path/to/project --exclude target --exclude node_modules
```

Users need no compiler, Python, Git, account, administrator privileges or network.
The package states its tested minimum glibc version. Use a supported local
filesystem (ext4, Btrfs, XFS or tmpfs) and pause other project writers during setup.
`--check` previews without changing files or executing candidate code.
`--install-only` installs without capturing a project. Exactly one mode is required.
Existing Git projects require a separate adoption workflow and are refused.

Setup defaults to `~/.local/bin/ntv`, retains releases under
`~/.local/share/ntv/releases/`, and keeps history in a private external store.
`--prefix`, `--store` and `--data-dir` select explicit locations. Retain the reported
`NTV_DATA_DIR` for subsequent commands. Setup prints the next save command and PATH
instructions when needed; it never edits shell startup files.

Exclusions are literal project-relative paths/subtrees, applied before the first
capture; excluded files remain on disk. There is no implicit `.gitignore` or secret
detection. Captured `.env` files become owner-only history under the trusted-host
model; this does not isolate them from direct shell access.

Repeat the same package and arguments to recover an interruption. An identical
completed setup preserves unsaved edits and history. Conflicting exclusions/store
bindings are refused. Use `--json` for versioned phase/outcome, location, installation
and retry receipts. Setup may install successfully before project capture fails;
keep the package and retry instead of deleting state. No automatic store upgrade,
agent grants, archive, source save, Git import or publication occurs.

For explicit rollback, use `./ntv-setup --install-only --activate RETAINED_ID`.
Retained IDs are in machine receipts under the installation prefix. If a completed
request previously selected another active release, supply a fresh `--request-id UUID`
for the deliberate selection. Rollback preserves all releases and does not downgrade
stores. Unmanaged commands are preserved and installation is refused.

Package checksums detect damage; the supplied package must already be trusted.
Public download hosting, signing and live activation are separate decisions.
Application/installer dependencies must pass the approved permissive-license gate;
packages carry inventory and notices, including separately reviewed runtime inputs.
See [setup reference](../../../skills/ntv-workflows/references/setup.md),
[build instructions](../../../docs/build-offline-package.md) and
[qualification evidence](../../../docs/evidence/2026-09-06-easy-setup/README.md).

`ntv --version` distinguishes release/source/target/profile. `ntv --json interface`
reports versioned command/option discovery, constraints, result schema and supported
store formats without opening a project. Availability grants no permission.

Run `ntv --json doctor` for metadata readiness without recovery or filesystem changes.
It checks directory binding, compatibility, inspection authorization and projection
freshness; owners also see pending recovery/handoffs. Restricted reports exclude
global recovery activity. It does not scan contents or replace owner-only `verify`.
Keep the original `NTV_DATA_DIR` for projects initialized with a custom registry.

For work on NTV itself, run Cargo through `python3 scripts/cargo_disk.py` (for
example, `python3 scripts/cargo_disk.py test --workspace --offline`). It defaults
to `~/.cache/ntv-build/development`, puts compiler scratch files on disk, and
rejects tmpfs/ramfs destinations, including symlink aliases. Set `CARGO_TARGET_DIR`
to select another disk-backed target; direct Cargo storage/config flags are
rejected. This is a development wrapper, not a system-wide Cargo restriction.
The source project's live store
was explicitly upgraded to format 3 and checkpointed on 2026-09-05. A new project gets one small `.ntv` locator. `start --store PATH`
selects an external location. Repeating `start` preserves the existing binding.

## Archive older history (format 4)

The format-4 source adds `archive --keep-from STATE --all` or repeated `--path`
selectors, with an external `--output` and mandatory preview-plan execution.
The owner may delegate one exact operation to a registered session. `unarchive`
reconnects historical content without replacing current files; `archive-delete`
is a separate owner action with an exact-checksum preview. `archive-delete-cancel`
retires a pending deletion without deleting a reconnected archive first.

Read the [archive workflow](../../../skills/ntv-workflows/references/archive.md) for commands,
permissions, repeated segments, protected-file handling, offline recovery and size
limits. Archives are plaintext private files, not encrypted secret storage. Earlier
installed binaries lack this interface; check `ntv --json interface` and explicitly
upgrade an authorized store before using the new binary for mutations.

## Coding work

Configure generated-output exclusions before building inside work directories:

```text
ntv ignore target
ntv ignore --list
ntv share src --with coding-agent --read --write --principal-type agent
ntv work "fix the parser" --with coding-agent
ntv works
ntv inspect fix-the-parser
```

Work creation reports its directory. The worker edits, runs checks, inspects
`ntv diff --unsaved`, and saves there. The owner inspects `ntv diff --work NAME`
and runs `ntv combine NAME`. Unsaved owner additions, modifications, deletions,
and executable changes are automatically preserved first. Independent text
edits combine; overlapping changes remain explicit conflicts. Automatic textual
success still requires normal code review and tests.

```text
ntv conflicts NAME
ntv resolve NAME path --choose project
ntv resolve NAME path --choose work
ntv resolve NAME path --from-file /path/to/reviewed-result
ntv resolve NAME path --delete
ntv combine NAME
```

Namespace conflicts require choosing a complete side or deleting the group.
Supplied resolution bytes are preserved immediately; decisions become stale if
their inputs change. Conflicted work remains inspectable.

After permissions or the project change, the owner uses `ntv refresh NAME`.
Refresh of an active session preserves dirty bytes, including edits to newly
revoked paths, in owner recovery history. It validates the directory binding, updates the
projection, carries permitted changes forward, and recomputes conflicts. Undo
cannot cross a refresh boundary. `ntv close NAME` retains history and the directory.

Exclusions are owner-managed exact paths/subtrees stored outside the source tree.
Remove one with `ntv ignore PATH --remove`. They never silently untrack saved
files. `.gitignore` has no implicit effect. Ignored content remains untouched;
move it aside if it obstructs a required destination.

## Replace an agent while retaining its work

Work creation freezes a task's path scope from its policy principal and grants
inspect/save by default. A session may be narrower; it can never expand its own
access. The owner can inspect/update task ceilings with `scope NAME`, use JSON
scope files with `--scope-file`, and manage optional operation ceilings with
`capabilities PRINCIPAL --set inspect,save,...`. Provider/model/executor labels
record who performed work; they grant no authority.

```text
ntv sessions NAME
ntv session revoke SESSION-ID
ntv session issue NAME --executor replacement --provider PROVIDER --model MODEL
```

`ntv session replace SESSION-ID` combines revocation and issuance. It creates a
fresh directory for B and retains A's directory. Saved proposals and unsaved
experiments remain separate. A's later NTV commands, including save retries, are
denied. Use the returned B directory. One session is active per assignment.

Retain the issuance request ID through interruptions and conflicts. The owner
uses `handoff inspect REQUEST-ID` and `handoff resolve REQUEST-ID PATH --phase
saved|unsaved --choose refreshed|captured` (or `--from-file FILE` / `--delete`), then
repeats the original issue/replace request. To correct failed issuance options,
`handoff cancel REQUEST-ID` retains history and revocation and permits a new
issuance request. It cannot cancel a completed handoff.

A native restore never adopts an old directory or revives its sessions. Issue
restored assignments explicitly with `session issue NAME --saved-only`; native
backups contain saved progress, not unsaved bytes from old work directories.
Saved-only cannot bypass a present, valid directory bound to the current instance.


Creating a previously undelivered path requires read/write authority over its
parent namespace; an exact-file grant permits edits to that delivered file, but
is insufficient to create a new unknown spelling. Descendant and portable-case
permission boundaries also constrain structural writes, independent of whether
hidden entries exist. Save and worker undo share this check; collision errors do
not disclose hidden canonical filenames.

## Structured automation

`--json` emits one versioned result on stdout, including parser failures. Use
`data.version` as an opaque token and supply it with `--expected-version` on a
mutation. Use a fresh UUID `--request-id` per logical mutation; repeat the exact
arguments and ID after a lost response. A completed request replays its recorded
result and does not capture later edits. Reusing its ID with different arguments
fails. Changed work permissions require refresh, including for old result replay.

| Exit | Meaning |
|---|---|
| 0 | Completed |
| 1 | Failure or denial |
| 2 | Invalid command usage |
| 3 | Unresolved conflicts |
| 4 | Stale version or required refresh |
| 5 | Pending recovery |

Pause external writers during combination, undo, refresh, and recovery. Retry an
interrupted request with its original arguments and working directory. If owner
assistance is required, an authorized owner opens the owner view to resume or
diagnose recovery, then the worker retries in the original work directory.
Never move a worker mutation to the owner directory. Unexpected bytes stop recovery;
move those bytes aside, restore the expected file state, and retry. Preserved
history remains available. The journal stays pending until files, locator, and
metadata agree. See [TECHNICAL.md](../../../TECHNICAL.md) for recovery inspection details.

The [NTV workflows skill](../../../skills/ntv-workflows/SKILL.md), invoked as
`$ntv-workflows` when installed, maps user actions to commands, required authority,
structured results, recovery steps, and core functions. Its improvement process
uses observed failures and verified corrections. It covers the current task/session
interface; see PROGRESS.md for qualification status and select commands from the
actual supplied binary's help.

## Compatibility and edges

Old stores remain readable. Mutations require explicit owner `ntv upgrade`, which
first creates and verifies a native backup. Immutable historical files retain
exact bytes. Legacy executable metadata is unknown and restores without execution
permission. New captured files record executable state; materialized ordinary
files use `0600`, executables `0700`, and directories `0700`.

`backup`, `restore-backup`, `recover`, `restore`, `artifact`, and `export-git`
provide recovery and interchange. Output destinations must be fresh and empty.
For a restored old store whose owner directory is unavailable, run
`ntv upgrade --store PATH` from an owner or unbound directory, then `ntv recover
PROJECT-ID --to NEW-DIRECTORY`. This explicit store route is an owner recovery
capability on the trusted host. `verify` and full native backup are owner-only.
Git export uses a separate fresh directory and does not publish remotely.
Permanent deletion is disabled in this qualification CLI.

## Qualification and limits

Run the Rust checks and five shell workflows listed in [PLAN.md](../../../PLAN.md).
Additional Python qualification scripts cover structured orchestration, actual
process interruption, concurrency, and original-store compatibility. Evidence,
source hashes, worker measurements, review findings, and remaining limits are
linked from [PROGRESS.md](../../../PROGRESS.md).

This is application-level policy on one trusted Linux host. It does not isolate
secrets from hostile processes using the same OS account. Remote collaboration,
complete Git-history interchange, MCP, production isolation, symlinks, empty
directory history, and secure erasure remain deferred. See [THREAT_MODEL.md](../../../THREAT_MODEL.md).
