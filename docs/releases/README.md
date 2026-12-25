# Release notes

| Release | Date | Summary |
|---|---|---|
| [0.11.0](0.11.0.md) | 2026-12-25 | Working together: a check that keeps what breaks the build with whoever made it, teams on their own computers, combined saves, `ntv say`, private files, `save --path`, `read --saves`, `find-break` |
| [0.10.0](0.10.0.md) | 2026-12-25 | Backups, restores and sync of any size, in a file `tar` can open; `verify` reads each large file once |
| [0.9.1](0.9.1.md) | 2026-12-23 | Fixes: `status` and `doctor` agree about the data directory, nothing is written to the wrong one, cut-off output no longer crashes, backups are retried |
| [0.9.0](0.9.0.md) | 2026-12-23 | `ntv sync`: the same project on two computers, through a folder on your own server over SSH |
| [0.8.2](0.8.2.md) | 2026-11-17 | Answers you can act on: worker save numbers, honest accept preview, project ID on restore, named backup limits, notes on which state `read`/`search`/`redo` use |
| [0.8.1](0.8.1.md) | 2026-11-16 | `ntv history` lists the first five files of a save, then "and N more" |
| [0.8.0](0.8.0.md) | 2026-11-16 | Simpler for people: `save` without a description, `diff` shows unsaved work, `start` asks about generated folders and links, Git-habit guidance, newest-first history, shorter help |
| [0.7.1](0.7.1.md) | 2026-10-26 | Denied agent commands no longer reveal pending owner recovery (NTV-018); owner inspections wait out a running save (NTV-015) |
| [0.7.0](0.7.0.md) | 2026-10-20 | Store format 5 (tree manifests), restored file permissions, faster undo |
| [0.6.9](0.6.9.md) | 2026-10-20 | Review queue (`ntv review`, accept / send back / discard) and evidence attached to saves (`ntv save --attach`) |
| [0.6.8](0.6.8.md) | 2026-10-19 | NTV tools for AI agents over MCP: `ntv mcp`, and `ntv work run --mcp` for sandboxed agents |
| [0.6.7](0.6.7.md) | 2026-10-19 | Sandboxed agent launch: `ntv work run` (Landlock) |
| [0.6.6](0.6.6.md) | 2026-10-18 | Faster `start` and adoption of large folders (parallel hashing) |
| [0.6.5](0.6.5.md) | 2026-10-18 | Everyday vocabulary and help, `status` dashboard, preview before undo/redo/restore, saves by `#N`, time or description, plain README |
| [0.6.4](0.6.4.md) | 2026-10-18 | Faster status, save and undo (stat cache) |
| [0.6.3](0.6.3.md) | 2026-10-17 | Undo at scale, interrupted `.ntv` writes |
| [0.6.2](0.6.2.md) | 2026-10-16 | Names files that block recovery, `resume --keep-edits` |
| [0.6.1](0.6.1.md) | 2026-10-16 | Concurrent-edit data-safety patch |
| [0.6.0](0.6.0.md) | 2026-10-07 | Logical undo/redo, reliability fixes |
| [0.5.0](0.5.0.md) | 2026-09-28 | Selective in-place recovery |
| [0.4.2](0.4.2.md) | 2026-09-28 | Executable modes |
| [0.4.1](0.4.1.md) | 2026-09-27 | Adoption with excluded symlinks |
| [0.4.0](0.4.0.md) | 2026-09-26 | History search, backup coverage, rehearsal |

Release sections that used to open README.md, PROJECT_BRIEF.md and
TECHNICAL.md are kept verbatim in [notes/](notes/). Qualification evidence for
each release is under [docs/evidence/](../evidence/).
