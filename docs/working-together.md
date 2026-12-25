# Working together

For a project that agents, or several people, work on at once. There are no
branches, merges or pull requests: everybody saves, NTV combines what fits,
and what does not work together stays with whoever saved last until it does.

## 1. Say how to tell that the project works

```sh
ntv check -- cargo test          # or: npm test, ./gradlew build, python3 test.py
```

From then on NTV runs this after each save and before agent work goes in, on a
private copy of the saved files. Your folder is not touched, and what a build
leaves in that copy stays there, so the next one is quick.

- `ntv check` runs it now; `ntv status` says whether the last save works, and
  if not, which save broke it.
- `--no-check` skips it once; `ntv check --off` ends it on this computer.

## 2. Agents on this computer

```sh
ntv work share . --with kim --read --write
ntv work new "faster search" --with kim
ntv work combine faster-search
```

When work goes in, NTV tries it together with everybody else's changes first.
If that breaks a project that worked, the work does not go in. It goes back to
its agent, with the others' changes already in its folder, what the check
said, and what came in meanwhile. The agent fixes it there and saves again.
Your project keeps working all the time.

## 3. People on their own computers

One person shares the project, through a folder on a server that everybody can
reach with `ssh` (or a shared disk):

```sh
ntv sync --to myserver:ntv-sync/shop
```

The others get it, once:

```sh
ntv sync get myserver:ntv-sync/shop shop
```

After that there is nothing to push or pull. `ntv save` saves, brings in what
the others saved, combines the two, runs the check on the result and sends it
if it works. `ntv sync` does the same without a save, for example in the
morning. If the server cannot be reached, the save is made all the same and
goes out with the next one; `ntv save --no-sync` keeps it here on purpose.

Your name in the project is your user name on the computer; to use another
one: `ntv sync get … --as ann`. Everybody's saves and messages carry their
name.

**If it breaks,** it is not sent. Your folder has both sides' changes, and NTV
shows the error and who saved what. Fix it and save: it goes out. The others
never get a version that does not work, unless theirs did not work either.
The saves on the way there, broken ones included, go along as history.

**If you and somebody else changed the same lines,** the file gets both
versions, one after the other:

```text
<<<<<<< ben: Prices
about prices
=======
about shops
>>>>>>> ann: Shops
```

Make one of the two, take the three marker lines out, and save. Until then
nothing of yours is sent, and nothing new comes in. Changes in different places of a file are combined
without asking. For a file that is not text, NTV asks which one to keep; the
other one stays in history.

## 4. Talking

```sh
ntv say "ben: why price_of and not price?"
ntv say                          # the conversation
```

Everybody hears it: you, the others, and all agents, wherever they work. New
messages are shown by `ntv status` and with each save.

## 5. Files that are only yours

`.env`, keys and passwords do not belong in a project that others can read.

- New files that look private stay on your computer by themselves: `.env` and
  its kind (not `.env.example` or `.env.test`), private keys, files with
  sign-in tokens, and `secrets.yml`, `credentials`, `terraform.tfvars` and the
  like if a password is written out in them. NTV says so when it leaves one
  out.
- For any other file: `ntv private config/local.toml`. `ntv private` alone
  lists them; `ntv private PATH --remove` saves one with the project after all.

A private file is never saved and never sent, and agents do not get it. That
stays so when you rename or move it. A copy is a new file. Only its name goes to the others: they are told that they need their own, and it is
private for them too. The check on your computer runs with yours beside the
project, and what it prints is shown without the passwords in it.

**Was it saved already?** `ntv private PATH` ends that and leaves the file
where it is, on every computer. The earlier saves still have it, and so does
everybody who has the project: replace that password or key with a new one.

## Good to know

- **Everybody who has the project can read all of it,** with its history.
  Limiting who sees which file works for agents on your own computer only.
- **Names are labels,** as in Git: NTV does not check who somebody is. Who can
  reach the folder is decided by the server.
- **The check runs the project's code on your computer,** what others and
  agents wrote included, as you, with your private files beside it. That is
  what `git pull && make test` does too. It is not run in a sandbox.
  Somebody else's check runs on your computer only after you typed `ntv check`.
- **A check that passed counts again** for the same files, as long as your
  environment variables and private files are the same too. After installing
  another compiler or tool, run `ntv check` yourself: that always runs it.
- **NTV finds private files by their name and by what a key looks like.** It
  does not find a password typed into ordinary source, or in a file it has no
  reason to look into. `ntv private` lists what it keeps out.
- An agent does not get your private files, but one started with `ntv work run`
  can find out whether a file of a certain name exists in your project.
- What the check prints is searched for the values in your private files, and
  for passwords and keys in your environment variables. A program that wants to give one away can still write it differently.
- Private files are not in `ntv backup`. Keep a copy of your own.
- `ntv admin adopt` takes a Git project as it is, private files too. Run
  `ntv private` afterwards: it names the ones that look it.
- Everybody needs NTV 0.11.0. An older one syncs, but has no messages, checks
  or private files: it saves a `.env` like any other file.

More about the folder, keys for it and every message: [sync](sync.md).
