# NTV local-workflow threat model

## Trust boundary

Protect source bytes, attributed history, policies, work projections, request
results and recovery information on one trusted Linux host. Principals are
application identities bound to registered views. They are not OS users or a
production authentication mechanism. A hostile process using the same OS account
can access the external store directly; NTV does not claim otherwise.

Owner recovery capabilities include an explicit external-store upgrade and
locator-independent recovery into a new owner directory. A restricted current
view is denied the explicit upgrade route, including when discovery fails.
Start, recover and restore-backup also reject active/revoked restricted current
bindings before target access or request replay. These capabilities assume the trusted host operator controls unbound directories,
store locations and registry access. They are not safe multi-tenant endpoints.

## Controls and evidence

| Risk | Implemented control |
|---|---|
| Unsaved owner work lost during combine | Locked scan and attributed safety snapshot; conflicts preserve it |
| New permissions turn unseen absence into deletion | Exact delivered projection and per-principal revision; owner refresh |
| Revoked work leaks or changes protected paths | Current filtering, revision-bound receipts, permitted-delta checks on save/undo/combine |
| Session obtains unrelated task rights | Project/task/session intersection, frozen ceilings and one active execution per assignment |
| Provider/model label increases authority | Labels are audit-only and owner-supplied; no authentication claim |
| Revoked session replays an old result | Authorization check and lock through replay/stdout; post-recovery recheck |
| Handoff failure leaves old session active | Durable revocation before capture/destination preparation |
| Unsaved experiments silently become proposals | Separate saved merge and dirty carry; owner-attributed immutable capture |
| Incorrect issuance options strand work | Audited cancellation retains capture/history and revocation |
| Backup resurrects a session or adopts foreign roots | New instance/inactive sessions; explicit historical-root provenance for v1/v2/v3; saved-only issue |
| Rebound source or locator changes during recovery | Validate exact work binding before refresh capture and locators before materialization |
| Restored close mutates original directory | Metadata-only close; never touches a source locator |
| Refresh ancestry removes owner-only files | Explicit undo boundary and independent combine authorization |
| Invalid file/subtree or case namespace | Every manifest validated; complete conflict groups |
| Traversal, reserved aliases, symbolic links | Normalize before policy, no-follow descriptors, nonregular rejection |
| Interrupted file application loses bytes | Immutable before-images, prepared journal, exact preconditions and resumable replacement |
| Editor changes after preparation | Stop on unexpected bytes; recheck before replacement; verified exchange or no-replace creation at replacement; pause-writers requirement |
| Early or duplicate success response | Terminal-version-bound transactional receipts and exact argument matching |
| Retry absorbs unrelated changes | Intermediate accepted-version/target binding; unexpected state rejected |
| Hidden global activity inferred from tokens/counts | View-scoped nonowner tokens, projected history, owner-only full verification |
| Partial or mixed native backup | Hold store lock through selection, verification and copying; verify restore before publication |
| Upgrade invalidates old history | Explicit owner action, verified prior backup, byte-preserved immutable files and genuine v1 fixture |
| Unsafe file modes | Private work/artifact roots, ordinary0600/executable0700; unknown legacy mode is non-executable |
| Generated output overwritten or silently untracked | Audited explicit exclusions, tracked-file refusal, obstruction failure |
| Export leaks policy/history or runs hooks | Projected fresh output, raw verified Git objects, isolated fixed local Git invocation |
| Undo cycles through its own audit records | Checksummed immutable logical navigation, strict published association and bounded orphan custody |
| Inspections complete pending writes | Nonrecovering discovery; authorized owner resume and exact original request continuation |
| Temporary-looking user files deleted | New journals require exact creation identity and accepted-content prefix; unknown remnants preserved |
| Large files exhaust capture memory | Fixed-buffer hashing/install/materialization; metadata and separate diff/merge/bundle limits remain |

Executable regression evidence includes original four review findings, subsequent
independent review findings, code/content/mode/permission tests, concurrent
processes, actual SIGKILL boundaries, injected ENOSPC, genuine v1 journal and
backup recovery, and real-source coding-worker dogfood. All fixtures use synthetic
content; canaries in older leakage scripts are uniquely fake. Full review packets
and reports omit credential values.


Creating a previously undelivered path requires read/write authority over its
parent namespace; an exact-file grant permits edits to that delivered file, but
is insufficient to create a new unknown spelling. Descendant and portable-case
permission boundaries also constrain structural writes, independent of whether
hidden entries exist. Save and worker undo share this check; collision errors do
not disclose hidden canonical filenames.

## Recovery behavior

A prepared operation is not abandoned or replaced by a new command. Development inspections return RECOVERY_PENDING without completing writes. Since 0.7.1 (NTV-018) a work view's command authorization is checked under the store lock before discovery consults or finishes recovery state, so a denied work command cannot distinguish a settled store from a pending or damaged one. The
authorized owner uses `resume` in the owner view; an authorized mutation retry can
also finish its prepared transaction. Physical recovery runs under the store lock, retains the journal until files/locator/metadata agree,
and stops on unexpected filesystem content. The owner preserves unexpected bytes
elsewhere and restores expected paths before retrying. Before-images, revoked
refresh captures and unresolved conflict sides remain in owner-controlled history.
No unrequested cleanup, garbage collection, secure deletion or live-store upgrade
is automatic. Recovery may finish an already-authorized exact archive cleanup or
archive-copy deletion; offline/changed external destinations defer deletion. The
owner cancellation route suppresses external deletion before discovery recovery.

An ignored obstruction may require an explicit move before recovery proceeds.
A corrupt journal or missing content requires owner integrity investigation;
NTV does not fabricate a successful state. Errors after journal preparation can
leave a partially materialized directory with an explicit pending recovery route.

## Limits

Tests do not establish hostile-user isolation, production secret storage,
cryptographic authentication, tenant separation, secure erasure, physical/device
fault tolerance, or availability against adversarial resource exhaustion. Scan
consistency and per-file prechecks narrow races but cannot make arbitrary editor
writes atomic; pause writers during materialization. Textual merge success is not
semantic correctness. Linux local filesystem behavior is the qualified platform;
other filesystems and platforms require separate proof. User UX/readability remains
unqualified beyond deterministic CLI scenarios and agent consumption of JSON.

## Local release and diagnostics

Static `interface` discovery is public and grants no access. `doctor` is a
read-only metadata path with inspection authorization and locking through output;
restricted callers cannot inspect global pending transactions or handoffs. It
excludes filesystem/content verification and cannot certify all operations ready.
The owner pre-upgrade backup route can read older formats without upgrading;
development-source ordinary inspections refuse pending recovery without materialization;
retained releases keep their earlier discovery behavior. Check interface features
before choosing the workflow.
Unsaved source requires separate preservation.

Installation trusts the supplied locally built executable, validates artifact hashes
and reported release/fault-hook identity, and retains versions for activation.
This is not signed distribution, compiler attestation or protection from a malicious
same-account binary. A CLI rollback never authorizes store downgrade. Qualification
scripts canonicalize their new external destination and reject every protected
ancestor before discovery, preventing accidental recovery in a live project.

## History archive authority and custody (format 4)

Only an owner or the exact active execution in an owner-issued archive grant can
retire the approved main-history selection. Grants bind project/store instance,
transaction, immutable cutoff, literal paths, destination and session; they are
revocable and do not expand read permissions. Specific grant checks precede CLI
request replay; library callers establish the grant before request acceptance.
Archive inventories/checksums/locations are owner-only. Archive-copy deletion and
restoration are separately owner-only. Fresh native restores invalidate original
grants and external cleanup/deletion authority by instance identity.

Partial packs include only selected historical file entries/content, with no live
policy or unrelated path inventory. Plaintext archive files need owner-controlled
storage; 0600 is not encryption and same-account hostile shell isolation is outside
scope. An archive made from saves that had a private-looking file (.env) contains
it like any other. Restoring an archive
never reinstates old policy or revoked sessions. Deleting one archive copy is not
secret revocation, secure erasure, or deletion of backups/other copies.

Retirement exemptions are checked against exact saved-state/path entries. Current
and unselected content, off-main work states and metadata recovery pins remain
locally verified. External packs are verified before publication and before local
reclamation; unavailable packs defer cleanup. Native backups embed needed packs or
fail. Active verification must not be represented as verification of offline packs.

## Development reliability limits

[The reliability contract](docs/reliability.md) defines the new temporary creation
identity and namespace protocols. Legacy journals keep their exact prior checks;
new creation-window remnants without a durable identity record require explicit
preservation outside the view before owner resume. No prefix alone authorizes
cleanup. Navigation pins remain conservative and bounded traversal can refuse
long histories. Status diagnoses unsupported authorized paths, retains incomplete
exit 1 and prunes closed worker subtrees. Mutations preflight denied obstructions
with opaque refusal before journal publication. Share warns about same-account
shell access; only commands started with `ntv work run` are sandboxed (below). Git supervision covers the
owned Linux process group, with callbacks/background maintenance disabled, not
escaped hostile processes. Qualification in disposable stores grants no release
activation, live archive or human usability credit.

## Sandboxed agent launch (`ntv work run`, 0.6.7)

`ntv work run NAME -- CMD` confines one command and its descendants with Linux
Landlock (ABI 9 or newer; otherwise nothing runs). It narrows what an agent
process running as the same OS account can reach; it does not change who that
account is. NTV's application permissions (shares, scopes, capabilities) still
decide what the work directory receives and what its saves may change.

What the confined command cannot do (regression: `scripts/test_work_run.py`,
real processes, fake content):
- open for reading or writing, list, truncate, link, rename or remove anything in NTV's data
  directories, any store, the history archives, backup files, copies,
  adoption preservation copies and pending outputs that a store or data
  directory records (by absolute path), the owner's directory or other work
  directories,
  including through symbolic links, `..`, `/proc/self/root`, renames or hard
  links (created by it; or present beforehand in the work directory or a
  `--write` path, or in a read-only grant pointing into a project NTV
  locates through its known registries; see the read-only residual below), or through a descriptor above
  standard error inherited
  from the caller. "Other work" and "owner's directory" mean those of every
  project registered in any known data location (the configured one,
  `~/.local/share/ntv` and `$XDG_DATA_HOME/ntv`); projects registered
  elsewhere are recognized by a `.ntv` link or a store or data directory
  layout at or above an allowed path, or anywhere in the work directory or a
  caller-chosen grant;
- read the rest of the home directory or any path outside the allowlist;
- connect to pathname or abstract UNIX sockets created outside the sandbox
  (D-Bus, systemd user manager, SSH/GPG agents), except pathname sockets that
  something outside places inside the work directory, TMPDIR or a `--write`
  path;
- signal or trace processes outside the sandbox (including the waiting NTV
  process), or read their `/proc` environment, working directory or descriptors;
- gain privileges through set-user-ID programs (no new privileges);
- run concurrently with another `work run` of the same work: the work is
  locked for the whole run, and the lock stays held by the run's processes if
  NTV itself is killed (a process of the run can give up its own lock);
- keep running after it exits: NTV is the subreaper of everything it starts,
  stops what is left (SIGTERM, SIGKILL after 2 s) and reaps it before it
  checks or saves the work directory; if that fails (`SANDBOX_CLEANUP_FAILED`),
  nothing is saved and survivors may still be running, still sandboxed;
- save to NTV itself; NTV saves the work afterwards, only after a successful
  exit with `--save`, and never if the work directory's `.ntv` link changed.
  With `--mcp` (0.6.8) it can ask NTV to run the MCP tools for this one work
  while it runs, with the work's own authority (see "MCP server" below).

Before starting, NTV also refuses (nothing runs): a work directory that is a
link, whose `.ntv` names other work, or that lies inside another NTV project
(a `.ntv` link or store at or above its data directory, or a data directory
above it other than its own); a regular file with several hard links
inside the work directory; a standard stream that is a file or directory
inside a protected location, or a multiply linked file; a temporary directory
(TMPDIR) whose parent is inside a protected location or the work.

What stays reachable (not claimed):
- **Network**: TCP and UDP are unrestricted so agents reach their APIs; the
  command can send anything it can read to any host, and can ask any local
  network service (a development server, a database, SSH to this host with
  credentials it can read) to act outside the sandbox on its behalf.
- **Environment variables** of the caller are passed through unchanged
  (API keys included); NTV adds only TMPDIR (and, with `--mcp`, its relay
  directory at the front of PATH).
- **Readable system paths**: `/usr`, `/etc`, `/proc` and similar, the
  command file, and every `--read`/`--write` path the caller adds (for example
  an agent's configuration and credentials directory). `/proc` exposes other
  processes' command lines and metadata. Files under `/etc` are readable.
- **Mounts, system directories and concurrent changes**: the work directory
  and caller-chosen grants (`--read`, `--write`, the command file, the
  resolver file) are walked before the run, through the descriptors Landlock
  is given, and refused if they hold another NTV project (a `.ntv` link, or a
  store or data directory recognized by its layout, from any registry), the
  same directory as a protected location (a bind mount of it), or a hard link
  to a file of a project located through the known registries. A writable grant may hold no file
  with several hard links at all. A read-only grant may: a hard link there to
  a file of an NTV project NTV cannot locate (registered elsewhere, and not
  along or inside the granted paths) is readable, exactly as a copy placed
  there would be; creating either takes an unconfined same-account process,
  which is outside this boundary. Mounts are discussed below. The
  check assumes no unconfined process changes a granted tree between the check
  and the end of the run (an unconfined same-account process could read the
  store directly anyway). The default system
  directories (`/usr`, `/bin`, `/sbin`, `/lib*`, `/etc`) are assumed
  root-managed and are not walked; `/opt` is not granted by default.
- **Standard streams** are passed as given: whatever the caller connects to
  them (a pipe, terminal, socket, or a file redirected in or out, even one
  elsewhere in the home folder) is readable or writable by the command. Only a
  file or directory inside a protected location or another NTV project, or a
  multiply linked file, is refused.
- **Metadata** (an accepted limit of a Landlock-only design): Landlock cannot
  restrict `stat`, `access`, `chdir`, `chmod`,
  `chown`, `utime`, `setxattr` or `flock`. The command can learn that a named
  protected path exists, see its size and times, and change modes, timestamps
  and extended attributes of files it can name, including in the store, the
  owner's directory and other work (contents stay unreadable and unwritable).
  NTV records only whether a file is executable: an executable-bit change in
  the owner's directory or other work appears on their next status, while
  other permission bits, timestamps and extended attributes may change
  unnoticed or show only as access errors; a changed store mode can make NTV
  commands fail until it is restored. The work directory's `.ntv` link names the store location.
- **Terminal**: runs with a terminal (a standard stream or a controlling
  terminal) are refused unless the kernel disables TIOCSTI typing
  (`dev.tty.legacy_tiocsti=0`); the command can still read, write and control
  the terminal it was given (its standard streams and `/dev/tty`). The user's
  other terminals (`/dev/pts/*`) are not granted; pseudo-terminals the command
  creates are usable only through their master descriptor, not by name.
- **Outside the filesystem**: other kernel interfaces (shared memory created
  before the run, `ptrace` of its own children, CPU, memory and disk use) and
  any kernel or Landlock bug.
- **Mounts** (the trusted host operator controls them; the confined command
  cannot mount): a bind mount of a protected directory itself, or of one of
  its parents, is caught by the (device, inode) identity chain. A bind mount
  of only a *part* (a subdirectory or file) is not. An OverlayFS mount has its
  own identities; it is caught only if the merged view still shows a `.ntv`
  link or a store or data layout, so an overlay that hides those is not.

This is filesystem confinement of one same-account process tree on one trusted
host. It is not hostile multi-tenant isolation, network isolation, secret
management, or protection against kernel vulnerabilities. Agent CLIs that
start their own namespace-based sandbox (for example Codex's bubblewrap mode)
cannot do so inside Landlock; run them with their own sandbox off and NTV's
as the boundary.

## MCP server (`ntv mcp`, 0.6.8)

`ntv mcp` serves typed tools (status, save, diff, history, undo/redo,
work list/show/refresh/conflicts/resolve) to an MCP client over standard
input/output. It is a facade, not a new authority:
- Each call runs the ordinary command, in the server's directory, through the
  same code path as `ntv --json` after argument parsing (discovery,
  `authorize_command`, request handling, result and failure codes). Results
  are the `schema_version` 1 objects `--json` prints (regression: byte
  equality with `ntv --json` for read tools in owner and work directories,
  `scripts/test_mcp.py`). The client's process identity is the server's; no
  identity, principal or credential is added, and policies, path validation,
  scopes and capabilities apply exactly as for `--json` there.
- Only those eleven tools exist. Argument values become typed commands
  without parsing an argument list, so values cannot act as options; a final
  allowlist admits only the eleven underlying commands. Archive, archive
  deletion, share, upgrade, forget, backup restore, recover, resume, export,
  backup, artifact, verify, start, combine, close, capabilities, scope,
  access and the server itself are unreachable through any tool name or
  argument. Unknown fields, wrong types, absolute paths, `..` parts, and names,
  paths or save references starting with `-` are refused before anything runs
  (store unchanged, tested). Conflict resolution from a caller-named file is
  not offered.
- Undo and redo only preview unless `apply: true` (as `--yes`). Mutating
  tools accept `request_id` and `expected_version` with the command line's
  meaning (exactly-once retries, refusal when stale).
- An MCP client that can start `ntv mcp` can equally run `ntv --json` with
  the same account: the server adds convenience, not containment. Starting it
  in the owner's directory gives the client the owner's ordinary (non-admin)
  commands; start it in a work directory, or use `--mcp`, to limit an agent
  to its work.

**Per-run broker (`ntv work run NAME --mcp`).** NTV listens on a socket in
the run's private TMPDIR and serves a connection only if the connecting
process is a live descendant of that NTV process (the run's processes) with
the same user ID; an unconfined process or another run (even one granted
`--write` on that TMPDIR) is closed unanswered (tested). Calls are served by
the unconfined NTV process for that work only:
- discovery is pinned to the work's own view in the work directory (no parent
  `.ntv` is searched; a copied, linked or removed link fails), so a call can
  never act as the owner, another work, or another project; another work's
  name is refused before anything runs; administration is absent as above;
- a call finding the work's `.ntv` different from what NTV expects is
  refused, and the end-of-run `--save` still refuses a link the command
  changed, even during a call (NTV's expectation after a call is the link it
  writes, read from the store's records, never from the file; if it cannot
  be read, the broker refuses every later call and the run cannot save);
- discovery for a call is bound to the exact link bytes NTV expects, read
  twice identically, so a link swapped during discovery fails before
  anything is written (tested with a pause between the reads);
- calls are serialized and rate-limited; when the command and everything it
  started have ended, NTV stops serving (only the call in progress finishes;
  calls waiting behind it are refused) before it checks or saves; nothing is
  served after the run (tested: a leftover saving in a loop is stopped and no
  save follows; a queued call is refused);
- a process of the run can use the tools as the work's agent could anyway.
  The relay copy of `ntv` in the run's TMPDIR holds no authority; a run
  process can replace or remove it, or the socket file, which only affects
  its own run.
- Not covered: a process of the run can hand an open connection to a process
  outside the run (it would have to cooperate with it, and the connection still
  acts only for this work and only while the run lasts); the descendant check
  reads `/proc` and assumes no process ID in the chain is reused while it
  walks (the connecting process itself is pinned by its process descriptor);
  more than 8 simultaneous connections are refused.

## Review queue and save evidence (0.6.9)

`ntv save --attach FILE` records evidence; `ntv review` lists and shows work
for review; the owner accepts, sends back or discards it.

- **Storage.** Attachment bytes are ordinary immutable content objects; the
  record is an optional `evidence` member of the save's immutable operation
  record (with an optional check result, MCP client and `work run` program
  labels, or a review decision). Store format 4 is unchanged. Releases
  without the member (0.6.8) ignore it and copy records byte for byte, so
  they read, verify, back up and restore these stores without losing it
  (tested with retained 0.6.8 and on live-store copies). 0.6.9's verify
  checks every attachment object's presence, size and integrity and the
  per-file and per-save limits (also for restored backups); history
  archiving keeps attachment objects, also when run by 0.6.8: each save with
  attachments writes a `recovery/evidence-pins-N.json` record naming its
  objects, which 0.6.8's archiving already keeps (tested: a 0.6.8 archive run
  and archive deletion over source sharing an attachment's bytes, then 0.6.9
  verify and read; removing the record makes that test fail).
- **Policy.** An attachment taken from inside the directory is tied to its
  project path and is visible exactly to whoever may read that path, under
  the current policy and task scope (revoking read later hides it); one from
  outside (owner only) is visible to the owner only. A work directory may
  attach only its own files whose path it may read and write, read without
  following links in any part of the path and size-checked before reading
  (a huge file is refused before it is read; a file that grows while read is
  read at most to the limit and then refused), never
  files outside (so an MCP broker, which runs outside
  the sandbox, cannot be used to read the owner's files). A view never sees a
  name, size, count, check result or content of an attachment it may not
  see (a check result is shown only when every attachment it came with is
  visible); asking for one gives the same `UNAVAILABLE` as asking for a missing
  one (tested with fake canaries in a denied path and outside the project).
  Redacted history entries carry no evidence. The owner's files from
  outside the project are read the same way (no link in any part, never the
  store). Native backups (owner only)
  carry every attachment; Git export and artifacts carry source only, for
  every principal.
- **Labels, not identity.** Author kind, model, provider and executor come
  from the work's access grant; the MCP client name and version are what the
  client stated; the program is the file name of the `work run` command's first argument; a
  check result is what the saver reported. None is verified (verified
  identity is NTV-012). An exit status is never shown as a check result.
- **Decisions never discard a side.** Accept is `combine` (overlap stays a
  structured conflict with both sides). Send-back appends a metadata record
  with the note and changes no work, save or directory. Discard closes the
  work and appends the decision; its saves stay in history (restorable by
  number) and its directory is kept. No review action removes a save, an
  object or a record (tested by comparing every immutable record before and
  after). Accept changes the owner's current files exactly as combine
  does, deletions included; earlier content stays in history (tested:
  an accepted deletion, then the file restored from history). Combine (and
  so accept) now treats an owner edit made after it looked at the directory
  as a blocker it keeps, not content it may replace; 0.6.8's combine could
  replace such an edit in that short window (fixed and tested in 0.6.9). Verify refuses a review record whose work name and
  identity disagree, that is attributed to a work, that was not recorded by
  the owner as the matching action or whose note no writer would record, and
  two works sharing one identity. The same record checks (all but reading
  content) run whenever any command reads evidence (history, review, status,
  work show, attachment reads), so a record no NTV writer makes, for example
  in a store a release without these checks restored, fails closed
  (`INTEGRITY`) before its path meets policy or its note reaches a work
  (tested with a forged `notes.txt/../secret/key.txt` attachment and a
  decision carrying another work's identity).
  Decisions are owner-only: work directories have no capability for
  them (`OPERATION_DENIED`, nothing written), and they are not MCP tools, in
  the plain server or the per-run broker; the broker's `review_show` serves
  its own work only.
- **Notes** are the owner's free text addressed to the work's agent; the
  owner should not put content there the agent may not read.
- Not covered: a label or check result a client or agent makes up; content
  of an attachment beyond its bytes (it is stored as given, up to 16 MiB per
  file, 16 files and 64 MiB per save).

## Store format 5: folder trees and restored modes (0.7.0)

- **Compatibility claims.** A format 4 store used by 0.7.0 stays readable,
  resumable and restorable by 0.6.9: no record 0.7.0 writes there carries a
  mode or a folder tree (scans drop modes; a structural guard refuses any file
  entry with a mode in journals, journal updates and `write_json`; flat lists
  only). Tested with retained 0.6.9 resuming a 0.7.0 journal interrupted
  mid-undo, and across the review, reliability and selective suites on format
  4 stores. 0.6.9 refuses a format 5 store without writing (tested: store files
  byte-identical after status, verify, history, doctor, read and a refused
  `restore-backup`).
- **Integrity.** Folder nodes are immutable, content-addressed and
  checksum-verified on every read; names, order, case-distinct siblings,
  emptiness, depth and digests are checked; a saved list built from nodes
  satisfies every rule a flat list is checked for. `verify` checks every node,
  and refuses folder trees or root documents in a format 4 store. Memoized
  nodes are trusted only within one process (same-account tampering during a
  command is outside the trusted single-host model, as for the stat cache).
- **Permissions.** Restores never set group/other write or
  setuid/setgid/sticky (`0o755` cap, also refused at the install primitive) and
  never more than the saved mode; the mode is set on the private temporary
  before it becomes visible. A `chmod` on the file being replaced, between
  NTV's last check and the exchange, puts the user's file back and stops
  (tested with a pause at that point). Deleting a file is now verified the same
  way: a file replaced, or whose permissions changed, after NTV's last check is
  put back and the change stops (tested). Bytes written through a descriptor
  opened before NTV moves the file and landing after its check are still not
  detected (accepted since 0.6.1): pause editors during undo, redo and restore.
  Work directories, `restore --to`,
  artifacts and Git exports use the same rule inside folders NTV creates
  `0700`. Group/other bits on recorded files are not a confidentiality control:
  the store and its backups hold every file's bytes regardless, under the
  owner's account. Policy, projections and leakage rules are unchanged; modes
  of denied paths are not shown (tested on format 5).
- **Undo change-proportionality.** Undo/redo check only the paths they change
  (falling back to the full-tree check for any unusual path); edits to other
  files during an undo are left as unsaved changes rather than stopping it.
  Crash replay keeps the full-tree check.
- **Rollback.** The documented rollback deletes nothing: the format 5 store and
  folder are renamed aside, every current file is copied back and saved once
  with 0.6.9, and the result is checked file by file. History made after the
  upgrade is not in the restored history (kept aside, readable by 0.7.0).

## Sync through a folder (`ntv sync`, 0.9.0)

- **Trust.** One owner, their own computers and their own server. SSH decides
  who reaches the server; NTV adds no authentication and no encryption at
  rest. Anyone who can read the folder can read every synced version of the
  project; NTV creates it `0700` with `0600` files.
- **What the folder can do to a computer.** Its files are checked data, never
  run. Checksums catch damage, loss and mix-ups, not a deliberate forgery:
  someone who can write to the folder can add a well-formed save, and the
  next sync would bring its files into the project, as with any shared
  folder. Such a save cannot name paths outside the project, `.ntv`, or
  links, cannot replace unsaved work, and can be undone like any other.
- **Who may sync.** The owner directory only. Work directories get
  `UNAVAILABLE`, MCP has no sync tool, and `ntv work run` cannot reach NTV's
  data. Access rules do not travel: agents have no access on a new computer
  until its owner shares paths there.
- **Commands run.** `ssh`, or the program the owner names, with a fixed set
  of scripts. Host names that could be read as options are refused; the
  folder name is one quoted word. Whatever `ssh` prints on failure is shown
  as text with control characters removed.
- **A team** (0.11.0). Several people use one folder, each with their own
  account or a key limited to it. Everybody who has the project reads all of
  it with its history; access rules work for agents on one computer only.
  Names in saves and messages are labels that nobody verified. Somebody who can
  write to the folder can claim any name, and can add a check command, which is
  shown as an offer and runs here only after `ntv check` is typed here.
- **Losing the folder** loses no history: every computer has the complete
  line of saves, and a new folder is filled from any of them. It is not a
  backup of what stays local (see [sync.md](docs/sync.md)).

## The project's check and private files (0.11.0)

- **The check runs the project's code as this user, without a sandbox**, on
  files that teammates and agents wrote, with the caller's environment and this
  person's private files beside it. That is the risk of building anybody's
  code. `ntv work run` confines the agent, not what the owner's check later
  runs of its work. Read work you do not trust before it goes in, or use
  `--no-check` and build it elsewhere.
- **Private files stay out of** saves, agents' directories, sync, backups, Git
  exports and artifacts from the moment they are private. Names go to the team;
  contents never do. This is not encryption: they are ordinary files here, and
  programs under the same account can read them.
- **What is recognised by itself** is a list of names, some confirmed by
  content, and a private file that was renamed or linked. A copy under an
  ordinary name is not. A password in ordinary source, or in a file with an ordinary name,
  is saved like anything else.
- **Already saved is already shared.** `ntv private` does not remove a file
  from earlier saves, backups, archives or other people's computers. The
  password has to be replaced, and NTV says so.
- **Hiding values in the check's output guards against accidents.** A program
  that wants to print one encoded, reversed or in pieces can, and short or
  ordinary values are not hidden. An agent that may not read every file gets no
  output at all.
- **While a check runs,** copies of the private files are in the cache folder
  (`0700`, files `0600`). A killed run leaves them there until the next save,
  `status` or check.
- **That a file exists** can be found out by an agent in `ntv work run` that
  guesses its name: the sandbox refuses content, not `stat` (see above). NTV's
  own commands do not tell an agent.
