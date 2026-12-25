# Coming from Git

NTV does the everyday job of Git with fewer ideas. There is no
staging area, no commit objects and no branches: you save, look back, and go
back. If you type a Git command out of habit (`ntv commit`,
`ntv log`, `ntv checkout`), NTV tells you the command for that job; it never
guesses and runs something else.

| In Git you would | In NTV |
|---|---|
| `git init` | `ntv start` |
| `git add -A && git commit -m "msg"` | `ntv save "msg"` (every changed file is saved; nothing to add first) |
| `git commit` with no message | `ntv save` (asks, or describes the save from what changed) |
| `git status` | `ntv status` |
| `git diff` | `ntv diff` (unsaved changes; with none, the last change) |
| `git log` | `ntv history` (newest first; `--text WORDS`, `--path FILE`) |
| `git show REV:FILE` | `ntv read FILE --at SAVE` (`ntv read FILE` alone prints the last saved version, like `git show HEAD:FILE`) |
| `git diff A B` | `ntv diff --from A --to B` |
| `git checkout REV -- FILE` | `ntv restore SAVE --path FILE` (shows the change and asks) |
| `git reset --hard HEAD~1`, `git revert` | `ntv undo` (and `ntv redo`); nothing is erased |
| `git stash` | `ntv save "half-done idea"`, then `ntv undo` |
| `git worktree add`, `git clone` of an old state | `ntv restore SAVE --to NEW_DIR` (a plain copy of the saved files: no history, and not a project until you run `ntv start` there) |
| `git grep TEXT HEAD` | `ntv search TEXT` (searches the last save; unlike plain `git grep`, unsaved edits are not searched, and NTV says so when there are some. `grep -r` searches the files on disk) |
| `git add FILE && git commit` | `ntv save "msg" --path FILE` (only that file or folder; the rest stays unsaved) |
| `git log -- FILE` | `ntv history --path FILE`, then `ntv read FILE --at SAVE` |
| `git blame` | `ntv read FILE --saves` (which save each line came from) |
| `git bisect` | `ntv find-break -- YOUR_TEST_COMMAND` |
| `.gitignore`, `git rm --cached` | `ntv ignore PATH` (plain names, not patterns; the files stay on disk) |
| `.env` in `.gitignore` | nothing to do: such files stay on your computer by themselves; for others `ntv private PATH` |
| `git tag` | not needed: refer to a save by words from its description |
| `git branch`, `git merge` | no branches. Try the idea and `ntv undo` it, or give an agent its own copy with `ntv work` and review what comes back |
| `git push`, `git pull` | nothing to do: `ntv save` does both once the project is shared, with a folder on your own server: `ntv sync --to HOST:FOLDER` ([sync](sync.md)) |
| a pull request, CI | `ntv check -- YOUR_TEST_COMMAND`: what breaks the build stays with whoever saved it. To talk about it: `ntv say "…"` ([working together](working-together.md)) |
| `git clone URL` | `ntv sync get HOST:FOLDER NEW_DIR` |
| sharing with Git users | `ntv export-git NEW_DIR` hands over the current files as one commit |
| `git fsck` | `ntv doctor`, `ntv admin verify` |

## Naming a save

Anywhere a command takes a save you can write its number from `ntv history`
(`#12`), `"2 saves ago"`, a time (`"yesterday 15:00"`), or words from its
description (`"login form"`). If several saves match, NTV lists them and
changes nothing.

## What is different on purpose

- **Undo never erases.** `ntv undo` adds a new entry to history; `ntv redo`
  brings the change back. There is no equivalent of a lost reflog entry.
- **A save is the whole folder** unless you name files with `--path`. There is
  no staging area to keep in mind.
- **Nothing broken is passed on.** If your changes and somebody else's fit as
  text but break the build, you have both in your folder and fix that, instead
  of finding out from a failed merge.
- **Unsaved edits are kept before anything rewrites files.** Undo and restore
  save them in history first and say so.
- **History is not in the project folder.** The folder holds one small `.ntv`
  file; the history is in NTV's private data directory. Back it up with
  `ntv backup --output FILE`.

## Using both

`ntv start` works in a folder that already has a `.git` directory. NTV leaves
`.git` alone and Git keeps working; neither imports the other's history. NTV
does not apply `.gitignore` patterns, so `ntv start` asks about folders that
look generated before the first save. To move a Git project to NTV with a
checked copy of everything Git held, see [adoption](adoption-preview.md); to
go the other way at any time, `ntv export-git NEW_DIR`.

## What NTV does not do

No branches that live for months, signed commits, hosting or public projects.
NTV is for a person or a team that works on one version of a project, with
their agents. See the limits in the
[README](../README.md#things-to-know) and [THREAT_MODEL.md](../THREAT_MODEL.md).
