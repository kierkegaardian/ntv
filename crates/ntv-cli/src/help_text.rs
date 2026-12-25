//! Help text for every command and argument, in the everyday vocabulary.
//! Paths are space-separated subcommand names; "" is the top level.

#[rustfmt::skip]
pub const EVERYDAY: &[&str] = &[
    "start", "save", "status", "undo", "redo", "history", "diff", "restore",
];
#[rustfmt::skip]
pub const MORE: &[&str] = &[
    "check",
    "say",
    "review",
    "private",
    "ignore",
    "read",
    "find-break",
    "search",
    "list",
    "doctor",
    "sync",
    "export-git",
    "backup",
];
#[rustfmt::skip]
pub const TOOLS: &[&str] = &["work", "mcp", "admin"];

#[rustfmt::skip]
pub const ABOUT: &[(&str, &str)] = &[
    ("start", "Protect this directory and save its starting point"),
    ("save", "Save the current files; describe what works now, or leave it out and NTV describes the save"),
    ("status", "Show the last save, unsaved changes, agent work and anything that needs you"),
    ("undo", "Undo the last change; shows what will change and asks first"),
    ("redo", "Redo what undo reversed; shows what will change and asks first"),
    ("history", "List your saves, newest first; filter by words, file or date"),
    ("diff", "Show changes: unsaved, from agent work, or between two saves"),
    ("restore", "Bring back files from an earlier save (asks first), or copy a save elsewhere"),
    ("ignore", "Leave generated files out of saves"),
    ("private", "Keep a file with secrets, such as .env, on this computer only; alone, list these files"),
    ("review", "List finished work to review, or show one: changes, author, check result and evidence"),
    ("review show", "Show one piece of work as a reviewer sees it"),
    ("review accept", "Accept work: combine it into the project (shows what will happen and asks first)"),
    ("review send-back", "Send work back to its agent with a note; nothing in it changes (asks first)"),
    ("review discard", "Close work you do not want; its saves stay in history (asks first)"),
    ("review attachment", "Print a file attached to a save as evidence"),
    ("read", "Print a file as it was last saved, or at an earlier save (not unsaved edits)"),
    ("check", "Run the project's check on the last save; the first time, say what it is: ntv check -- COMMAND"),
    ("say", "Say something to everybody who works on this project, agents included; alone, show what was said"),
    ("find-break", "Find the save that broke something, by running your test on earlier saves"),
    ("search", "Search the last save of your files for text (not unsaved edits)"),
    ("list", "List saved files"),
    ("doctor", "Check this directory without changing anything, and say what to do"),
    ("sync", "Share this project with other computers or people, through a folder on a server or shared disk"),
    ("sync get", "Get a shared project onto this computer, as a new folder"),
    ("export-git", "Export the current saved files as one Git commit (use native backup for history)"),
    ("backup", "Write a complete backup file of this project's history"),
    ("work", "Agent work: separate directories, sandboxed agent runs, review and combine"),
    ("mcp", "Serve this directory's status, save, diff, undo and work tools to an AI agent (MCP)"),
    ("work new", "Start agent work in its own directory"),
    ("work run", "Run an agent sandboxed: file contents change only in its work, a private temporary folder and --write paths"),
    ("work list", "List agent work and what each needs next"),
    ("work show", "Show one piece of work: directory, status and conflicts"),
    ("work combine", "Bring work into the project; overlapping edits become conflicts you decide"),
    ("work resolve", "Decide a conflict: keep one side, use a file, or delete"),
    ("work refresh", "Update work with the project's latest saves and permissions"),
    ("work close", "Close work; its directory and history are kept"),
    ("work share", "Set who may read or change a path through NTV (one trusted computer only)"),
    ("work scope", "Show or set the limits of a piece of agent work"),
    ("work capabilities", "Show or set which commands someone may use"),
    ("work access", "Manage an agent's access to its work directory"),
    ("work access list", "List the access issued for a piece of work"),
    ("work access issue", "Give an agent access to its work directory"),
    ("work access replace", "Replace an agent's access, keeping its saved and unsaved progress"),
    ("work access inspect", "Show one access grant"),
    ("work access revoke", "Withdraw access; the directory and history are kept"),
    ("work handoff", "Finish or cancel an access replacement that met conflicting edits"),
    ("work handoff inspect", "Show what the replacement needs decided"),
    ("work handoff resolve", "Decide one conflicting file"),
    ("work handoff cancel", "Cancel the replacement; nothing is discarded"),
    ("admin", "Owner tools: archives, backup checks, recovery, upgrades and diagnostics"),
    ("admin archive", "Move old history into an archive file, and manage archives"),
    ("admin archive preview", "Show what archiving would move, and the plan to run"),
    ("admin archive run", "Archive using the exact plan from preview"),
    ("admin archive authorize", "Let one agent run an exact archive plan"),
    ("admin archive run-grant", "Run an archive plan you were authorized to run"),
    ("admin archive revoke", "Withdraw an archive authorization"),
    ("admin archive reconnect", "Reconnect the history in an archive file"),
    ("admin archive delete", "Permanently delete an archive copy (preview first)"),
    ("admin archive cancel-delete", "Stop an unfinished archive deletion"),
    ("admin archive list", "List archives and whether they are available"),
    ("admin backup", "Check, compare, rehearse or restore backup files"),
    ("admin backup check", "Check a backup file completely without restoring it"),
    ("admin backup coverage", "Compare this project's saves with a backup file"),
    ("admin backup rehearse", "Restore and check a backup in a new directory (requires --request-id UUID)"),
    ("admin backup restore", "Restore a backup into a new history store and print the project ID"),
    ("admin recover", "Recover a project from its history store into a new directory"),
    ("admin projects", "List your projects and their health"),
    ("admin usage", "Show how much space this project's history uses"),
    ("admin verify", "Re-read and check all saved history"),
    ("admin upgrade", "Upgrade the history format after a verified backup"),
    ("admin resume", "Finish an interrupted operation"),
    ("admin adopt", "Bring an existing directory (Git included) under NTV: preview, then run the plan"),
    ("admin interface", "Describe this program's commands for scripts (use with --json)"),
    ("admin artifact", "Copy the files you may see into a new directory"),
    ("forget", "Not available: permanent history deletion is disabled"),
];

/// Earlier top-level names: still accepted, hidden from help.
#[rustfmt::skip]
pub const ALIASES: &[(&str, &str)] = &[
    ("interface", "admin interface"),
    ("projects", "admin projects"),
    ("usage", "admin usage"),
    ("check-backup", "admin backup check"),
    ("backup-coverage", "admin backup coverage"),
    ("rehearse-backup", "admin backup rehearse"),
    ("restore-backup", "admin backup restore"),
    ("adopt", "admin adopt"),
    ("archive", "admin archive preview|run"),
    ("archive-authorize", "admin archive authorize"),
    ("archive-run", "admin archive run-grant"),
    ("archive-revoke", "admin archive revoke"),
    ("unarchive", "admin archive reconnect"),
    ("archive-delete", "admin archive delete"),
    ("archive-delete-cancel", "admin archive cancel-delete"),
    ("archives", "admin archive list"),
    ("resume", "admin resume"),
    ("upgrade", "admin upgrade"),
    ("recover", "admin recover"),
    ("verify", "admin verify"),
    ("artifact", "admin artifact"),
    ("share", "work share"),
    ("handoff", "work handoff"),
    ("scope", "work scope"),
    ("capabilities", "work capabilities"),
    ("sessions", "work access list"),
    ("session", "work access"),
    ("works", "work list"),
    ("inspect", "work show"),
    ("conflicts", "work show"),
    ("refresh", "work refresh"),
    ("close", "work close"),
    ("combine", "work combine"),
    ("resolve", "work resolve"),
];

#[rustfmt::skip]
const SAVE: &str = "#N, \"2 saves ago\", \"yesterday 15:00\" or words from its description";

/// (command path, argument id, help, value name)
#[rustfmt::skip]
pub const ARGS: &[(&str, &str, &str, Option<&str>)] = &[
    ("", "json", "Print one JSON result (for scripts and agents)", None),
    ("", "expected_version", "Refuse the change unless the project is still at this version", Some("VERSION")),
    ("", "request_id", "Make a change safe to retry: repeat it with the same ID", Some("ID")),
    ("", "verbose", "Also print request IDs and other details", None),
    ("", "no_sync", "Keep a change on this computer for now, in a project shared with ntv sync", None),
    ("start", "store", "Where to keep history (default: NTV's data directory)", Some("DIR")),
    ("start", "exclusions", "Leave this file or folder out from the start (repeatable)", Some("PATH")),
    ("save", "description", "What works now, in a few words", None),
    ("save", "paths", "Save only this file or folder; other changes stay unsaved (repeatable)", Some("PATH")),
    ("save", "attach", "Attach a file as evidence, such as test output (repeatable)", Some("FILE")),
    ("save", "check", "The check result the attached evidence shows (your report, not verified)", None),
    ("save", "no_check", "Do not run the project's check after this save", None),
    ("undo", "yes", "Apply without asking", None),
    ("undo", "preview", "Only show what would change", None),
    ("redo", "yes", "Apply without asking", None),
    ("redo", "preview", "Only show what would change", None),
    ("history", "text", "Only saves whose description contains this text (ignoring case; JSON is case-sensitive)", None),
    ("history", "path", "Only saves that changed this file or folder", None),
    ("history", "since", "From this day, YYYY-MM-DD (your local day; UTC with --json)", Some("DAY")),
    ("history", "until", "Up to this day, YYYY-MM-DD (your local day; UTC with --json)", Some("DAY")),
    ("history", "limit", "Show at most this many (1-1000)", None),
    ("history", "offset", "Skip this many matches (for the next page)", None),
    ("diff", "summary", "List changed files without their contents", None),
    ("diff", "unsaved", "Compare the files here with the last save", None),
    ("diff", "work", "Compare agent work with the project", Some("NAME")),
    ("diff", "from", "First save to compare", Some("SAVE")),
    ("diff", "to", "Second save to compare", Some("SAVE")),
    ("diff", "path", "Only this file or folder", None),
    ("restore", "state", "Save to use (default: the last save)", Some("SAVE")),
    ("restore", "paths", "File or folder to bring back (repeatable)", Some("PATH")),
    ("restore", "to", "Copy the saved files into this new, empty directory instead (a plain copy, not a project)", Some("DIR")),
    ("restore", "in_place", "Bring files back here (the default without --to)", None),
    ("restore", "preview", "Show the full change; change nothing (with --json it also gives the plan for --plan)", None),
    ("restore", "plan", "Apply the exact plan from --json --preview", None),
    ("restore", "yes", "Apply without asking", None),
    ("ignore", "path", "File or folder to leave out of saves", None),
    ("ignore", "list", "List ignored paths", None),
    ("ignore", "remove", "Stop ignoring the path", None),
    ("private", "path", "File or folder to keep on this computer", None),
    ("private", "remove", "Save it with the project after all, for everybody who has it", None),
    ("read", "path", "File to print", None),
    ("read", "at", "Earlier save to read from", Some("SAVE")),
    ("read", "saves", "Show which save each line came from (owner)", None),
    ("find-break", "worked_at", "A save where it still worked (default: NTV looks for one)", Some("SAVE")),
    ("find-break", "command", "Your test: it must succeed (exit 0) when all is well (default: the project's check)", None),
    ("check", "off", "Stop checking this project on this computer", None),
    ("check", "command", "From now on, this command tells whether the project works: it must succeed (exit 0) when all is well", None),
    ("say", "text", "Your message; leave it out to read the conversation", None),
    ("search", "text", "Text to find", None),
    ("list", "path", "Folder to list", None),
    ("sync", "to", "Sync here from now on: HOST:FOLDER over SSH, or a folder on a shared disk (one folder for each project)", Some("PLACE")),
    ("sync", "ssh", "Program to run instead of ssh; it gets the remote command as its one argument", Some("PROGRAM")),
    ("sync", "mine", "Changed on both sides: use the whole file from here (repeatable)", Some("PATH")),
    ("sync", "theirs", "Changed on both sides: use their whole file (repeatable)", Some("PATH")),
    ("sync", "no_check", "Send it even if it breaks something, or has two versions of a part", None),
    ("sync", "take_theirs", "When both sides have new saves: continue from theirs alone; yours stay in this computer's history", None),
    ("sync get", "place", "Where the project is synced: HOST:FOLDER, or a folder on a shared disk", None),
    ("sync get", "directory", "New directory for the project", Some("NEW_DIR")),
    ("sync get", "name", "Your name on the team, shown with what you save and say (default: your user name here)", Some("NAME")),
    ("sync get", "ssh", "Program to run instead of ssh; it gets the remote command as its one argument", Some("PROGRAM")),
    ("export-git", "destination", "New directory for the Git repository", Some("DIR")),
    ("backup", "output", "New backup file to write", Some("FILE")),
    ("backup", "pre_upgrade", "Copy history before an upgrade, without recording it", None),
    ("mcp", "connect", "Inside `ntv work run --mcp`: connect to that run's tools", None),
];

#[rustfmt::skip]
pub const SAVE_REFERENCES: &str = SAVE;

/// After `ntv work run --help`: what the command can and cannot reach.
pub const RUN_AFTER: &str = "\
The command runs in the work directory under a Linux Landlock sandbox (kernel
support for version 9 or newer is required; otherwise nothing runs). It can
change files only in the work directory, a private temporary directory (TMPDIR)
and any --write paths (elsewhere it can still change metadata, including modes,
times and extended attributes, of files it can name).
It can read system folders (/usr, /etc, /proc and similar), the command itself
and any --read paths, but not your home folder, NTV's history and data, the
owner's directory or other work (files you redirect into or out of it excepted).
NTV commands inside cannot save; NTV saves afterwards with --save, or the
changes stay unsaved in the work. With --mcp, an agent inside can use NTV's
MCP tools for this work only by starting `ntv mcp --connect` (NTV puts a copy
of itself first on PATH, beside a socket only this run's processes are served on). Network access (and local network services),
environment variables and file names, sizes and times (not contents) elsewhere
remain reachable. --read/--write paths that hold or lie inside NTV data or
another project, --write paths holding any hard-linked file, and --read paths
holding a hard link into a project NTV knows here are refused. Processes it leaves
running are stopped when it exits; if that fails, nothing is saved. The
command's exit status is returned.

Example: ntv work run fix-parser --save \"parser fixed\" --read ~/agent-install --write ~/.agent-state -- my-agent \"fix the parser\"";

pub const CHECK_AFTER: &str = "\
Once set, NTV runs the check by itself:
  - after each of your saves. What you saved is always kept; NTV tells you
    when it broke the project.
  - in a project shared with ntv sync: before your saves go to the others,
    together with what they saved. What would break the project for them stays
    here until you fix it. They all have the same check, and each computer
    runs it once somebody there has typed ntv check.
  - before agent work goes in, on that work together with everybody else's
    changes. Work that breaks a project that works does not go in: it goes back
    to its agent, with the others' changes and what the check said.

It runs in a private copy of the saved files, which stays between runs, so a
build only does what is new. Your folder is not touched. Ignored files, such
as node_modules, are not in the copy, so let the command make what it needs.

Examples:
  ntv check -- cargo test
  ntv check -- sh -c 'npm ci && npm test'";

pub const SYNC_AFTER: &str = "\
Once a project is shared, you need this command only to look for news: every
save goes to the others by itself. NTV first brings in what they saved and
combines it with yours; with a check (ntv check), it tries the result, and
sends nothing that breaks what they have. --no-sync with any command keeps the
change here for now.

Where both of you changed the same lines, the file gets both versions, marked
with whose they are. Make one version of it and save, and it goes out. A file
that is not text has to be one of the two: --mine or --theirs.

Examples:
  ntv sync --to myserver:team/shop
  ntv sync get myserver:team/shop shop      (on the other computers)";

pub const FIND_BREAK_AFTER: &str = "\
The command runs in a private copy of each save tried, never in your project,
and nothing is recorded. Ignored files, such as node_modules, are not in a
save, so let the command make what it needs. What it makes is kept from one
try to the next.

Examples:
  ntv find-break -- cargo test
  ntv find-break --worked-at \"yesterday 15:00\" -- sh -c 'npm ci && npm test'";

pub const IGNORE_AFTER: &str = "\
PATH is a file or folder name from the project's top folder, such as target
or node_modules (not a pattern: * is not special). Ignored files stay on disk;
NTV just stops looking at them.

If PATH was saved already, NTV makes one more save without it. The files stay
on this computer, and on everybody else's; earlier saves keep their copies.

For files with passwords or keys, use ntv private PATH instead: it does the
same, and tells everybody who has the project to have their own.";

pub const PRIVATE_AFTER: &str = "\
A private file is never saved, never sent to anybody and never put in an
agent's directory, also after you rename it (a copy is a new file). Everybody who has the project has their own; NTV tells them
if theirs is missing. The project's check on this computer gets yours.

New files that look private become so by themselves: .env and its kind (not
.env.example), private keys, and files with sign-in tokens. NTV does not find
a password typed into ordinary source.

If PATH was saved already, NTV makes one more save without it, and the file
stays here. Earlier saves still have it, so replace that password or key.

Private files are not in backups made by ntv backup: keep your own copy.";
