# Trusted offline setup

Use only after the user authorizes installation and, for project mode, initial
capture. Availability does not grant task authority. Never install over the
operator's current NTV or act on a live store merely to qualify a build.

From an extracted, explicitly trusted Linux x86_64 package:

```sh
./ntv-setup --project /absolute/project --exclude target --check
./ntv-setup --project /absolute/project --exclude target
cd /absolute/project
NTV_DATA_DIR=/reported/data/root /reported/prefix/bin/ntv save "describe what works"
```

| Action | Options | Result/authority |
| --- | --- | --- |
| Install and capture | `--project PATH` | Owner-authorized installation and fresh private capture |
| Install without capture | `--install-only` | Owner filesystem action; no project selection |
| Preview | `--check` with either mode | Read-only path/package checks; no candidate execution or recovery |
| Choose locations | `--prefix PATH --data-dir PATH`; project-only `--store PATH` | Preserve the reported data root in later commands |
| Initial exclusions | repeated project-only `--exclude PATH` | Literal file/subtree selection before capture; bytes remain on disk |
| Machine output | `--json` | schema_version 1, phase/outcome, installation, readiness, typed error/retry |
| Exact request | `--request-id UUID` | Same UUID requires exact inputs; default identity is deterministic |
| Select retained release | `--install-only --activate ID` | Verified retained binary; no store downgrade |

Exactly one mode is required. Prefix defaults to `HOME/.local`. Data defaults to
explicit `NTV_DATA_DIR`, otherwise absolute `XDG_DATA_HOME/ntv`, otherwise
`HOME/.local/share/ntv` (Unix account home if HOME is unavailable). Relative command
paths are resolved from the invocation directory; exclusions must be literal
normalized project-relative paths (0.8.0: an exclusion may name a symbolic
link itself, which is then left out unread). Setup rejects symlink paths, unsafe ownership/
permissions, namespace overlap, unsupported filesystems, incompatible stores,
restricted/nested NTV views, and existing Git projects. An empty unrelated ancestor
`.git` directory alone is not treated as a Git repository. No automatic adoption.

The 0.4.0 `ntv adopt --preview PATH` can prepare an explicit capture
inventory for a later adoption decision. It does not change this installer rule
or implement adoption execution. See [adoption preparation](adoption.md).

Pause other writers. No filename-based secret detection or `.gitignore` is applied.
Captured `.env` content is owner-only history under application policy on one
trusted host, not protection from arbitrary shell access. No secret contents are
printed. Excluded bytes and source permissions remain unchanged.

Identical completed requests do not save unsaved edits, replace exclusions, or
advance history. Conflicting options fail. Retry interrupted setup with the same
package, working directory and arguments. Keep prefix receipts, staged stores and
history. `RECOVERY_PENDING` for another bootstrap is a refusal to take it over;
resume that original authorized request. `REQUEST_MISMATCH` requires the original
inputs, not editing receipts. `INVALID_BINDING`/`TARGET_CHANGED` requires checking
preserved directories and the original data root; never rewrite `.ntv` manually.
`UPGRADE_REQUIRED` is an explicit separate owner workflow.

Installation and capture are separate durable phases. An error can report an
installed release with incomplete project setup, or an attempted activation whose
final state is uncertain. Exact retry verifies retained state and resumes. Releases,
displaced activation links and each exact package's notices are retained. A damaged
current release does not block selection of another verified retained binary.
Selecting a release after a previous completed selection may require a fresh
explicit request UUID. Binary rollback never downgrades a store.

Checksums do not authenticate a publisher. Both setup and CLI must be release
builds with fault hooks disabled, same source/compiler/target, and complete package
metadata. `--build-info` is setup's read-only development metadata query. Runtime
minimum is the actually qualified glibc version in package.json; older symbol floors
are recorded separately and do not imply tested support. Public distribution,
signing, other platforms and live activation are separate decisions.

Core/action map: [commands.md](commands.md). Build and gates:
[build-offline-package.md](../../../docs/build-offline-package.md).
