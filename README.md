# NTV

Save points for a folder, with undo that never loses anything.

NTV keeps a private history of a project directory. You save when something
works, describe it in plain words, and go back when something breaks. There are
no branches, commits or staging areas to learn.

```sh
ntv start                       # start protecting this folder
ntv save "login form works"     # save, with a description
ntv status                      # last save, unsaved changes, anything waiting
ntv diff                        # what you changed since the last save (or the last change)
ntv undo                        # step back (shows what changes, then asks)
ntv redo                        # changed your mind
ntv history                     # your saves, newest first: #12, #11, ...
```

That is the whole everyday loop. `ntv save` on its own works too: it asks what
works now, and if you just press Enter it describes the save from what changed.
Used to Git? `ntv commit`, `ntv log` and the like tell you the NTV command for
the job, and [Coming from Git](docs/coming-from-git.md) has the full table.

## Why

- **Undo is safe.** Undo adds a new entry to history instead of erasing one, so
  you can always get back to where you were, even after undoing. Undo, redo and
  restoring files in place show what will change and ask first (`--yes` skips
  the question).
- **Saves survive crashes.** If a save, undo or restore is interrupted by a
  crash or power loss, NTV keeps a journal of it. If NTV says an operation was
  interrupted, run `ntv admin resume`. If it then asks you to run the command
  again, do; NTV finishes the earlier attempt instead of starting a new one. If
  it says the operation finished, you are done. Your files aren't left half-written. If you
  can't tell whether a command finished, check `ntv status` first (undo and
  restore also show the last change before asking, where you may see status).
- **History lives outside your project.** The folder gets one small `.ntv`
  file. Everything else is stored in a private location elsewhere on disk.
- **Built for working with coding agents.** You can give an agent its own copy
  of part of a project, review what it changed, and combine it back. Overlapping
  edits are kept as conflicts for you to decide, never silently dropped.
  `ntv work run` starts the agent in a Linux sandbox where it can change file
  contents only in its own copy, a private temporary folder and folders you
  grant with `--write`, and cannot read your history, your project or
  the rest of your home folder (network access stays open, and it can still
  change modes, times and extended attributes of files it can name; see
  THREAT_MODEL.md for the limits).
- **Built for working together.** Tell NTV how to test the project
  (`ntv check -- YOUR_TEST_COMMAND`), and what breaks it stays with the agent or
  person who saved it, together with everybody else's changes, until it is
  fixed. Nobody pushes, pulls or merges; people and agents talk with
  `ntv say`. `.env` files and keys stay on each person's computer.
  [Working together](docs/working-together.md).

## Install

NTV runs on Linux x86_64. Extract a release package you trust, then:

```sh
./ntv-setup --project /path/to/project --exclude target --exclude node_modules
```

This installs `ntv` to `~/.local/bin` and saves the project's starting point.
No compiler, network, account or administrator access is needed. Use
`./ntv-setup --check ...` first to preview what it will do.

With `ntv` installed, any other folder is one command: `cd` there and run
`ntv start`. At a terminal it first lists folders that look generated or
downloaded (`node_modules`, `target`, `.venv`, plain names from `.gitignore`)
and asks whether to leave them out. A folder that already uses Git can be
started the same way: Git keeps working beside NTV, and NTV does not import
Git's history. To bring a Git project over with a checked copy of everything
Git held, use the [adoption workflow](docs/adoption-preview.md)
(`ntv admin adopt`).

## Everyday commands

| I want to… | Command |
|---|---|
| Save my work | `ntv save "what works now"` |
| See where I am | `ntv status` |
| See what's changed | `ntv diff` |
| Go back one step | `ntv undo` |
| Find an older version | `ntv history --text login` |
| Look at an old file | `ntv read src/app.rs --at "#12"` |
| Get an old file back | `ntv restore "login form works" --path src/app.rs` |
| Copy an old save elsewhere (plain files, not a project) | `ntv restore "#12" --to /path/to/new/dir` |
| Save only some files | `ntv save "fixed the typo" --path README.md` |
| See which save a line came from | `ntv read src/app.rs --saves` |
| Find the save that broke something | `ntv find-break -- npm test` |
| Know whether the project works | `ntv check -- npm test`, once; then after each save |
| Keep build output out of saves | `ntv ignore target` |
| Keep a file with secrets on this computer | `ntv private config/local.toml` (`.env` and keys by themselves) |
| Say something to the others and the agents | `ntv say "why the new name?"` |
| Make a backup | `ntv backup --output /path/to/new/file` |
| Share it with my other computer or other people | `ntv sync --to HOST:FOLDER`, once; then every save ([how](docs/working-together.md)) |
| Hand a snapshot to Git users | `ntv export-git /path/to/new/dir` |

Refer to a save the way you remember it: `#12` (its number in `ntv history`),
`"2 saves ago"`, `"yesterday 15:00"`, or words from its description. If several
saves match, NTV lists them and does not restore anything.

Run `ntv doctor` if something seems wrong. It checks the project without
changing anything and says what to do. Agent work is under `ntv work …`, owner
tools under `ntv admin …`; `ntv COMMAND --help` explains each command.

## Backup and recovery

`ntv backup --output FILE` writes the whole saved history to one file. Files
and projects can have any size; the backup takes about as much space as the
history. `ntv admin backup check FILE` checks it completely. Git export puts
only the current saved files in one commit.

To recover from a backup, set `NTV_DATA_DIR` to a fresh data directory and run
`ntv admin backup restore FILE --store NEW_STORE`. It prints the project ID and
the command to recover your files. Keep the same `NTV_DATA_DIR` when you run it.
A backup made by NTV 0.10.0 or newer needs at least that version. It is also an
ordinary tar file: without NTV, `tar -xf FILE` unpacks it, with the content of
every saved file under `objects/`.

## Things to know

- **Everything in the folder is saved unless you leave it out.** NTV does not
  apply `.gitignore` patterns. `ntv start` offers to leave out folders that
  look generated; `ntv start --exclude PATH` and `ntv ignore PATH` name others.
  Paths are plain file or folder names from the project's top folder, not
  patterns.
- **Files with secrets are not saved** if NTV can tell: `.env` and its kind,
  private keys, files with sign-in tokens. It says so when it leaves one out,
  and `ntv private` lists them. It does not find a password in ordinary source.
- **`ntv ignore PATH` deletes nothing.** If the path was saved already, NTV
  stops saving it; the files stay on disk, and earlier saves keep their copies.
- **Paths are written from the project's top folder**, the way NTV prints
  them, wherever you run the command: `ntv read src/app.rs`, even from inside
  `src/`. Run below the top folder, NTV prints a note naming the path it used.
- **`ntv read` and `ntv search` look at the last save**, not unsaved edits;
  NTV says so when the files here differ. `ntv diff` shows unsaved edits.
- **Symbolic links aren't saved.** NTV never follows a link. `ntv start`
  shows the links it finds and asks to leave them out. A link that appears
  later stops saving until you leave it out (`ntv ignore PATH`) or replace it
  with a real file; `ntv status` names it. Empty folders aren't saved.
- **File permissions are kept, up to `0755`.** Files come back with the
  permissions they were saved with, never group- or world-writable. Saves made
  before NTV 0.7.0's history format come back `0600` (`0700` if executable).
- **Pause other writers** (editors autosaving, build watchers) during undo,
  restore or combine.
- **Not a security boundary.** Permissions for agents are enforced by NTV
  itself on one trusted machine. Any program running as your user can read the
  history store directly, unless it was started with `ntv work run` (a Linux
  Landlock sandbox with the limits in THREAT_MODEL.md). It is not multi-user or
  network isolation.
- **Everybody you share a project with can read all of it,** with its history,
  except private files. It goes through a folder on your own server
  ([how it works](docs/sync.md)). For the public, use `export-git`.

## More

- [Working together](docs/working-together.md): the check, agents, a team,
  messages and private files
- [Agent workflows](skills/ntv-workflows/SKILL.md): giving agents scoped
  work, reviewing and combining it
- [Reliability behaviour and limits](docs/reliability.md)
- [Recovering files and history](docs/history-recovery.md)
- [Technical contract](TECHNICAL.md) and [threat model](THREAT_MODEL.md)
- [Release history](docs/releases/README.md)

## Building from source

Requires Rust 1.90+ on Linux x86_64:

```sh
cargo build --release --locked
cargo test --workspace --locked
```

For disk-backed development builds (avoiding tmpfs build directories):

```sh
python3 scripts/cargo_disk.py test --workspace --offline
```

## License

MIT License — see [LICENSE](LICENSE).
