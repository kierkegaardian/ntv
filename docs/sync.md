# The same project on several computers

NTV keeps a project the same on your computers, or on those of a team, through
a folder on your own server or a shared disk. The server needs SSH and nothing
else: no NTV, no service, no account. How people and agents work on one
project: [working together](working-together.md).

## Set it up

On the computer that has the project, in its folder:

```sh
ntv sync --to myserver:ntv-sync/my-project
```

`myserver` is any name `ssh` knows; the folder is made if it is missing. Use
one folder for each project. A shared or USB disk works too:
`ntv sync --to /mnt/disk/my-project`.

On the other computer (NTV installed, `ssh myserver` working), from the
folder the project's own new folder should be in:

```sh
ntv sync get myserver:ntv-sync/my-project my-project
```

For somebody else's computer: give them an account on the server, or a
[key that can only sync this project](#a-key-that-can-only-sync-one-project).
They run the same command and get their own name in the project, their user
name or `--as NAME`.

## Every day

Nothing: `ntv save`, `ntv undo` and every other command that changes the
project bring in the saves made elsewhere and send yours. `ntv sync` does it
without a save, for example before you start. `ntv save --no-sync` keeps a
save here for now, and `ntv status` says how many have not been sent. Only
saves travel; unsaved edits stay where they are.

If the project has a [check](working-together.md), only what passes it is
sent.

| What you see | What it means | What to do |
|---|---|---|
| `Nothing new.` | The project as last saved is the same on both sides | Carry on |
| `Not sent, because the project went on without them` | This computer's history has saves that are not part of the project any more: you set them aside, or NTV made them before an undo | Nothing; `ntv restore '#N' --to NEW_DIR` shows one |
| `Your unsaved changes to 2 file(s) were kept.` | Saves came in; your edits to other files were left alone | Save when ready |
| `you have unsaved changes to the same files` | A file you are editing also changed on the other computer. Nothing was changed | Move those files out of the project, run the command again, then put back what you want to keep |
| `Combined with the changes made here, as` | There were new saves on both sides; this save has both | Carry on |
| `You and the others changed the same part of` | The file has both versions now, between `<<<<<<<` and `>>>>>>>`. Nothing of yours was sent | Make one of them, take the marker lines out, save |
| `both sides changed` … `Choose a version of` | The same, for a file that is not text. Nothing was changed | See below |
| `Not sent: what the others have works, and together with what is new here it does not` | The check fails with your changes. Your folder has both sides' changes | Fix it and save |
| `Not sent: the others would begin with a project that is broken` | You share the project for the first time, and the check fails although it passed before | Fix it and save, or send it as it is: `ntv sync --no-check` |
| `No longer saved with the project, and private from now on` | Somebody made that file private. Yours stays | Nothing |
| `ann has a private file that is not here` | The project needs a file that everybody has their own of | Ask what belongs in it: `ntv say "…"` |
| `the sync folder is damaged or incomplete: content is too large` | NTV on this computer is older than 0.10.0, and the project has a file over 128 MiB. Nothing was changed | Update NTV here. The folder is fine: do not rename it |
| `cannot sync with …` | The server did not answer, or refused | Check `ssh`, then run the command again |
| `has save(s) that this project went on without here` | That folder went on from saves you set aside on this computer. Nothing was changed | Sync with a new folder (`ntv sync --to`), or copy what you want out of those saves |
| `Set to sync with …, but what it has is not known` | The last sync found something else there than before | Run `ntv sync` and read what it says |
| `the sync folder is damaged or incomplete` | A file there is broken or gone. Your project is not affected | On the server, rename the folder; `ntv sync` on a computer that has the whole project, then on the others |
| `Now ignored, so ntv save leaves out what is there` | The other computer ignores a path where you have unsaved files. They stay, but no save includes them | To save them: `ntv ignore PATH --remove` |
| `An earlier sync with … was interrupted` | It stopped half way; the change was finished since, and the lines below it say what it did | Nothing |
| `What this sync did before that stays` | It stopped part way, for example because the connection was lost; the saves listed did arrive | Run `ntv sync` again |

A run that is interrupted can simply be repeated. One that was killed may leave
a hidden `.ntv-incoming-…` file in the sync folder, or a `.ntv-tmp-…` folder
beside a new project; once the repeated run is through, you can delete those.
If you got the project into another folder instead, the first one is left as an
ordinary folder with the files that were already there.

## When both computers have new saves

NTV combines them into one save. Changes to different files, or to different
places of one text, need nothing from you. `ntv undo` after that takes your
own changes back out of the project; the other computer's stay.

If both changed the same lines of a text, the file gets both versions, marked
with whose each is. Make one of them, take the marker lines out and save. If
an undo or a restore brings such a file back later, it waits here again.

If both changed a file that is not text, or one deleted what the other
changed, NTV asks for each: the one here, or theirs. Without a terminal it
changes nothing and lists them; run the command again with `--mine FILE` or
`--theirs FILE` for each. The version you did not choose stays in history.

To drop all your new saves instead: `ntv sync --take-theirs`. The files become
those of the other computer. Your saves are still in this computer's history,
but not in the sync folder (`ntv sync` and `ntv status` remind you, `ntv
backup` includes them), and `ntv restore '#N' --to NEW_DIR` shows one.

## What travels and what stays

- **Travels:** the project's saves (files, permissions, description, author,
  time, attached evidence), the list of ignored paths, what is said with
  `ntv say`, the project's check, and the names of private files.
- **Stays on each computer:** [private files](working-together.md#5-files-that-are-only-yours),
  unsaved edits, agent work and its review notes, who may read what, archives,
  and the record of commands such as backups. Agents see nothing on a new
  computer until you share paths there.
- **Save numbers are each computer's own.** The same save can be `#41` here
  and `#12` there. Its description and time are the same.
- An undo is sent as one more save. On the other computer `ntv undo` steps
  over it like any other change.
- Older saves that you moved into an archive before the first sync must be
  reconnected first (`ntv admin archive reconnect FILE`). Archiving them
  afterwards is fine.
- A project in history format 4 cannot take saves from one in format 5, nor
  changes to a file whose permissions it would lose (any but `0600` and
  `0700`): run `ntv admin upgrade` there first. `ntv sync` says so.
  Format 4 did not record permissions, so a file may show up as changed once
  afterwards: yours are kept until you save them.

A sync folder is not a backup you can rely on alone: it holds the project's
own line of saves, not everything NTV recorded. Keep `ntv backup`.

## A program instead of ssh

`--ssh PROGRAM` runs `PROGRAM COMMAND` instead of `ssh myserver COMMAND`. The
program must pass standard input and output through unchanged and print
nothing of its own. A name is looked up in `PATH`; a path such as `./wrap`
is remembered in full. NTV remembers it with the folder:

```sh
ntv sync --to myserver:ntv-sync/my-project --ssh my-ssh-wrapper
```

## A key that can only sync one project

An ordinary SSH key lets its computer do anything your account can do on the
server. For a laptop or handheld that may get lost, limit the key: copy
[`scripts/ntv_sync_gate.py`](../scripts/ntv_sync_gate.py) to the server (it
needs Python 3.10 or newer) and put the new computer's public key into
`~/.ssh/authorized_keys` there, on one line:

```text
restrict,command="/usr/bin/python3 -I /home/me/ntv_sync_gate.py /srv/ntv-sync/my-project" ssh-ed25519 AAAA... laptop
```

One such line for each person or computer. The folder must be written as in
`ntv sync`, after `HOST:`. That key can then list and read the synced files of
this one project and add new ones. It
cannot replace or delete any, open a shell, copy other files or forward
ports: everything else is answered with `this key can only sync the NTV
project in …`. A lost computer is shut out by removing the line. After an NTV
update that changes what it asks the server for (0.11.0 does: it also uses the
folder `team` inside that one), copy the file again. Only
you (and root) may be able to write to the sync folder and the folders above
it, and there must be no symbolic links in it.

## Who can read it

Everyone who can read the folder on the server can read every saved version
of the project and the conversation. NTV makes the folder and its files private to your account
there (`0700`, `0600`); it does not encrypt them.
