# Action and function map

Map for the current release line, 0.11.x on store format 5 (installed 0.11.0;
0.8.x to 0.10.x rows still apply unless a later section changes them). Sections are labeled with the release that introduced
them; check `--json interface` on the supplied binary.
Use `--json interface` on 0.2.0+; check supplied binary help for older builds.
Every command below accepts global `--json`. `NAME` is a work name, `PATH` is a
normalized project-relative path unless described as an output/input destination.
Run work actions from the assigned directory, owner actions from the authorized
owner view. Existing authorization still governs whether an action should run.

## Everyday vocabulary and tiers (0.6.5)

Feature `command-tiers`. New forms map onto the earlier commands before
execution (`crates/ntv-cli/src/command_meta.rs::Command::normalize`,
`work_args.rs`, `admin_args.rs`); authority, JSON `command` values and request
arguments are unchanged. Earlier names stay accepted and hidden from help.

|New form|Earlier name (JSON `command`)|
|---|---|
|`work new "intent" --with NAME [--name N]`|`work "intent" --with NAME`|
|`work list` / `work show NAME`|`works` / `inspect` (human text adds conflicts; `conflicts NAME` still returns both sides' bytes)|
|`work combine\|resolve\|refresh\|close\|scope\|capabilities ...`|same names|
|`work share PATH --with NAME --read [--write] [--deny] [--kind human\|agent]`|`share ... --principal-type`|
|`work access list NAME` / `work access issue\|replace\|inspect\|revoke`|`sessions NAME` / `session issue\|replace\|inspect\|revoke` (JSON `session_issue` etc.)|
|`work handoff inspect\|resolve\|cancel WORK` (work name, or the replacement's request ID)|`handoff ... ID`|
|`admin archive preview\|run --plan\|authorize --access ID\|run-grant\|revoke\|reconnect\|delete\|cancel-delete\|list`|`archive --preview`, `archive --plan`, `archive-authorize --session`, `archive-run`, `archive-revoke`, `unarchive`, `archive-delete`, `archive-delete-cancel`, `archives`|
|`admin backup check\|coverage\|rehearse\|restore`|`check-backup`, `backup-coverage`, `rehearse-backup`, `restore-backup`|
|`admin recover\|projects\|usage\|verify\|upgrade\|resume\|adopt\|interface\|artifact`|same names at top level|

Help text: `help.rs::command` applies `help_text.rs`/`help_args.rs`; parsing and
`interface` both use it. `interface` adds `hidden`, `aliases` per command and
`command_tiers`, `save_references`, `confirmation`; interface version 1.

|Action|CLI|Authority / JSON / errors|Core function|
|---|---|---|---|
|Preview undo/redo|`undo --preview`, `redo --preview`|Undo authority; read-only, no request/expectation flags; `changes[] {path,kind}`, `keeps_unsaved[]`, `redo_available`; pending recovery exit 5|`Context::navigation_preview`, `undo::{navigation_inputs,navigation_step}`|
|Undo/redo as a human|`undo`, `redo` (no `--json`)|Prints the preview and asks on a terminal; `--yes` applies; no terminal: the command applies nothing, exit 2 (discovery may still finish an earlier interrupted operation, as for every mutation); a tree changed after the accepted preview fails `STALE_STATE` (exit 4) unchanged|CLI `confirm::navigation`, `Context::navigate_previewed`|
|Restore in place as a human|`restore SAVE --path PATH...` (`--in-place` implied without `--to`)|Owner; preview, ask, then apply the preview's exact plan; `--yes` applies; no terminal: exit 2. `--json` requires `--preview`, `--plan TOKEN` or `--yes` (else exit 2 `INVALID_ARGUMENTS`); missing `--path` exits 2|CLI `request_flow::prepare`, `confirm::restore`, `Context::{selected_restore_preview,restore_selected_with}` (with the preview's token for a new restore; without a token only to finish an interrupted request's retained plan)|
|Name a save|any SAVE argument (`restore`, `read --at`, `diff --from/--to`)|`#N`/`N`, `current`, `previous`, `N saves ago` (work views count visible saves only), `yesterday[ HH:MM]`, `today HH:MM`, `HH:MM`, `YYYY-MM-DD[ HH:MM]` (local; times a clock change skips or repeats are refused), or intent text (exact then substring, case-insensitive, visible history only). No match: `UNKNOWN_SAVE` exit 1; several: `AMBIGUOUS_SAVE` exit 1 with `data.candidates[] {number,time,intent}` (max 20, newest first) before this command writes anything (discovery may first finish an earlier interrupted operation)|`engine::save_ref::{parse,Context::resolve_save_ref,Context::resolve_intent}`, `Context::resolve_state`|
|History numbering|`history`|JSON adds `history[].saved`; human output shows `#N` only for saves this directory can refer to (others `-`)|`Context::history` (`HistoryEntry.saved`)|
|Continue an access replacement|repeat `work access issue NAME` / `replace ID`|Reuses the work's pending replacement request (same arguments required, else `REQUEST_ID_REUSED`); decide conflicts with `work handoff resolve WORK ...` first|CLI `session_actions::pending_access_request`|
|Dashboard|`status`|Adds `last_save {number,time,intent}` (nullable) and owner `work_waiting[] {name,intent,status,next_action}` (0.6.9: `review_state`, `review_next_action`; work directories: `review`)|`Context::last_save`, `Context::review_queue`, `review_notice`, CLI `status_view::run`|
|Finish an interrupted request|repeat the same command|When the CLI allocates the request ID, exactly one unfinished request of this view with identical recorded arguments, still continuable at the current version, is reused (no second prompt); a completed request whose response was lost is not detected, so pass your own `--request-id` for exactly-once; `--verbose` prints the chosen ID before running|CLI `request_flow::prepare`, `Context::{resumable_request,request_in_progress}`, `Store::{resumable_request,request_progress}`, `Command::recorded`; as for every mutation, discovery may first finish an earlier interrupted operation|

## Human surface (0.8.0)

Features `habit-guidance`, `automatic-save-description`, `start-suggestions`,
`unsaved-diff-default`, `recent-history`. Human text only unless a row says otherwise; `--json`
results, MCP tools, store format and request arguments are as in 0.7.1.

|Action|CLI|Behaviour / JSON / errors|Code|
|---|---|---|---|
|Save without a description|`save` (no argument)|Terminal: asks "What works now?", Enter accepts the automatic description (`changed a.txt, added b.txt`; over 3 files `... and N more`; long paths counted by kind). No terminal: the automatic description. `--json` or `--request-id`: refused exit 2 (`INVALID_ARGUMENTS` in JSON), state your intent, so a retry names the same save. Needs `status` permission to describe; a work without it must give the description. The description is filled in before the request is recorded, so `--request-id` retries match. Human result: `Saved #N: text`; nothing changed: `Nothing to save: ...`|CLI `save_view::{describe,automatic,save}`, `checks::invalid`; `Command::Save.description` is `Option`|
|See what changed|`diff` (no flags, owner directory, no `--json`)|Unsaved changes if any, else the last change; first line says which. `--json diff`, work directories and `--unsaved/--work/--from` keep their 0.7.1 meaning. Patch lines print quotes, tabs and backslashes raw; control characters stay escaped|CLI `read_actions::bare_diff`, `output::shown_line`|
|Start with generated folders left out|`start` (no `--exclude`, terminal, not `--json`)|Lists existing top-level well-known generated names and plain `.gitignore` entries (no patterns, no nested paths, never links, at most 20) and asks; Enter/`y` passes them as `--exclude`, `n` saves everything. Only Enter/`y`/`yes` accept and `n`/`no` decline; other input asks again; end of input starts nothing (exit 1). No terminal, `--json`, `--request-id` or explicit `--exclude`: no question, exactly the given exclusions (text names what looked generated). Already protected with other exclusions: plain message pointing to `ignore`|CLI `start_view::{run,candidates}`; core `start_requested` unchanged|
|Start a folder that holds symbolic links|`start --exclude LINK...`; humans: `start` on a terminal|A link named by `--exclude` is left out (recorded as ignored; never read, followed or saved), as adoption allowed since 0.4.1; a link as an ancestor of an excluded path, and any link not left out, still fail `FAILED` exit 1 (`Error::Symlink`, next action names `ignore`/`--exclude`). On a terminal with no `--exclude`/`--request-id` the CLI lists every link outside the chosen exclusions and asks once; `n` or end of input changes nothing, exit 1; 200 or more links: refused, leave out their folders. Otherwise no question|core `start_options::exclusions` (`checked_exclusions(.., true)`), CLI `start_links::find`, `start_view::run`|
|Unknown command from another tool|`commit`, `log`, `checkout`, `push`, ...|Guidance on stderr naming the NTV command, exit 2, nothing runs; only for the top-level command word; `--json` keeps the `INVALID_ARGUMENTS` parse result|CLI `habits::{guidance,parse_failure}`|
|Read help|`COMMAND --help`|Script options (`--json`, `--request-id`, `--expected-version`, `--verbose`) are hidden per command, listed once in `ntv --help`, and still accepted everywhere; `interface` still lists them as global arguments|CLI `help::{command,note_script_options}`|
|Path typed below the top folder|`read`, `list`, `restore --path`, `ignore`, `history --path`, `diff --path` run in a subfolder (no `--json`, not MCP)|Paths stay project-relative (meaning unchanged; NTV-021 is an owner decision). 0.8.2: a one-line stderr note names the path used, as written from the top folder, and the one in this folder (`Note: paths start at the project's top folder, so this uses app (you are in src/; for the one here, give src/app).`): before the confirmation for `restore` and `ignore`, after success for read-only commands. After a failure (no note printed yet) the 0.8.0 hint. Built from the typed words only (no existence check, same text for denied and missing paths); `--json` stderr stays empty|CLI `here::{note,changes,hint}`, `dispatch::{run,print_note}`|
|Read history as a person|`history [--details] [filters]` (no `--json`)|Newest first, saves only (every saved state, safety saves included); at most five files per save then `and N more file(s)` (0.8.1); `--details` adds records that are not saves and lists every file; `--text` ignores case; 0.8.2: `--since`/`--until` are local days, the same days the rows show (were UTC); paging counts from the newest and numbers are assigned before filtering. `--json history` and MCP `history` are unchanged (chronological, all records, case-sensitive)|core `Context::history_query_display(query, human, details)` (`history_query` = `(q, false, true)`), CLI `read_actions::history_view::render`, `HistoryOptions.details`|
|Preview a restore as a person|`restore SAVE --path PATH --preview`|0.8.2: when both recorded modes are known and differ, `changed: app (permissions 0600 → 0644)`, else the executable flag when it changes; a permission-only change prints `(same content)` instead of empty patch headers; the confirmation list shows the same. No plan token in text: help says `--json --preview` gives the token for `--plan` (JSON `data.plan`, `before_mode`/`after_mode` unchanged)|CLI `restore_actions::{preview,permission_change,executable_change}`, `confirm::restore`|
|Read or search while files here have unsaved changes|`read PATH` (no `--at`), `search TEXT` (no `--json`)|0.8.2: both still answer from the last save. Human `read` compares the one named file on disk with the printed bytes and, if it differs or is missing, adds on stderr `Note: this is PATH as of the last save; the file here has unsaved changes (ntv diff shows them).` Human `search` runs one status scan (the cost of `ntv status`) and, with unsaved changes, notes that they were not searched; if status is not permitted it says results are from the last save. `--json` output unchanged, no note, no scan|CLI `saved_note::{note,read,search}` (called from `main::execute`), `Context::status_report`|
|Redo that brings back unsaved edits|`redo` (no `--json`)|0.8.2: when the redo step is edits undo took away unsaved (or kept on top of a selective change), the preview adds "These are your unsaved edits: they come back unsaved; save them to keep them." and the result says `Your unsaved edits are back, still unsaved: save them to keep them (ntv save).` Other redos keep `Redid the change`. JSON and the `undo --preview` JSON shape unchanged|core `Context::redo_restores_unsaved`, `NavigationPreview.restores_unsaved` (not serialized), CLI `actions::run`, `confirm::navigation_text`|
|Restore files that already match|`restore SAVE --path PATH`|No question when the preview has no changes (with or without a terminal); the request is still recorded with the preview's plan; result says nothing changed|CLI `confirm::restore`|
|Ignore a path that has saved files|`ignore PATH`|Until 0.10.0 refused; since 0.11.0 one more save without it, see "Working together"|core `engine/ignore.rs`|

Printed text: `output::escaped` leaves `'` and `"` as typed and escapes
control/invisible characters and backslashes. Error classification moved to
`error_codes.rs::classify` (codes unchanged). `NOT_STARTED` and
`AlreadyStarted` messages were reworded; codes and exits unchanged.

## Working together (0.11.0)

Features `project-check`, `conversation`, `team-sync`, `sync-combine`,
`both-versions`, `private-files`, `save-paths`, `line-origins`, `find-break`.
[User guide](../../../docs/working-together.md). "Agents" below are work
directories.

|Goal|Command|Authority / JSON / errors|Code|
|---|---|---|---|
|Set and run the check|`check -- COMMAND...`, `check`, `check --off`|Owner; no request ID. Always runs. `command`, `save`, `works` (`null`: not run), `ending`, `output` (last lines), `seconds`, `worked_at`, `since[]`, `since_count`, `missing[]` (private files others have), `not_tried` (unsaved changes), `next_action`; exit 1 when it fails. A command that cannot be run: `FAILED`, nothing is concluded. Without one, `check` takes over the team's|core `Context::{set_check,check_saved,take_offered_check}`, `checks.rs`; CLI `check_actions.rs`|
|Know the last result|`status`|`data.check` as above; nothing is run. Owner only|`Context::check_known`|
|After a change|`save`, `undo`, `redo`, `restore`, `ignore`, `work combine`, `review accept`|`data.check` (or `works: null` with `problem`), and in a synced project `data.sync`: the report of `sync` with `held`, or `problem {code,message,next_action}`. The command's own outcome and exit code do not change. `--no-check` (`save`, `work combine`, `review accept`, `sync`), `--no-sync` (global)|CLI `share::{after_change,run}`|
|Try agent work before it goes in|`work combine NAME`, `review accept NAME`|Works, or the project was broken before: goes in. Breaks a working project: exit 3 `CHECK_FAILED`, the work is refreshed and sent back with a note; overlaps with unsaved edits in the work become conflicts there|core `Context::{work_to_try,check_with_work,combine_only,keep_out}`; CLI `check_actions::before_combine`|
|Send and receive|`sync [--no-check] [--mine PATH]... [--theirs PATH]...`|Receives and combines first, then checks, then sends. Adds `combined[]`, `merged[]`, `both_versions[]`, `now_private[]`, `private_too[]`, `check`, `messages`, `looks_private[]` (first `--to`). Exit 3: `CHECK_FAILED`, `SYNC_BOTH_VERSIONS`, `SYNC_BOTH_CHANGED` (`data.both.files[] {path,what}`)|`engine/{sync_step,sync_combine,both_versions}.rs`, `Context::check_to_send`; CLI `share.rs`, `sync_actions.rs`|
|Join a project|`sync get PLACE NEW_DIR [--as NAME]`|The name is a label for this person's saves and messages; default: the user name|`sync_get_as`|
|Talk|`say TEXT`; `say`|Everybody, agents too; at most 4096 bytes. JSON `command` `say`: `said`, `reached` (`true` sent, `false` not yet, `null` nobody else); `messages`: `messages[] {number,time,by,with,text}` (`with`: whose agent), `new` (how many). Listing marks them as read|`engine/say.rs`, `engine/team.rs`, `sync/team.rs`; CLI `say_actions.rs`|
|Keep a file here only|`private PATH`, `private PATH --remove`, `private`|Owner. `private`, `stopped_saving` (files a further save took out), `reached`; the list: `paths[] {path,by,here}`, `saved[]` (look private, but are saved). `save`, `start` and `status` name new ones in `data.private`|`engine/private.rs`, `secrets.rs`; CLI `private_actions.rs`|
|A private file under another name, or as evidence|any save; `save --attach`|A renamed or hard-linked private file stays private and is named in `data.private`; attaching one is `FAILED`, nothing saved|`same_file.rs`, `engine/private.rs::is_private`|
|Stop saving a path|`ignore PATH`|Owner; `stopped_saving`. Files stay on disk everywhere; undo, redo and restore leave them alone. Refused while open work has added files there|`engine/ignore.rs`|
|Save some files|`save INTENT --path PATH`...|`left_unsaved`; nothing changed there: `FAILED`|`Context::save_with`|
|See where lines come from|`read PATH --saves [--at SAVE]`|Owner; text only. `lines[] {save,text}`, `saves[]`|`engine/line_origin.rs`; CLI `origins_view.rs`|
|Find what broke it|`find-break [--worked-at SAVE] [-- COMMAND...]`|Owner; default: the project's check. `broke_in`, `worked_in` (saves, or `null`), `tried[]`, `output`; records nothing|`engine/tryout.rs`; CLI `find_break.rs`|

MCP adds `say` (`text`) and `messages` (fifteen tools). Its `save` has no `path`.
Neither the check nor private files can be changed over MCP.

## Backups of any size (0.10.0)

Feature `streaming-backup`; `admin interface` lists `backup_formats`
(`read` 1 and 2, `write` 2). Commands, authority and result fields are unchanged.

|Situation|Result|Code|
|---|---|---|
|`backup --output FILE`, `backup --pre-upgrade`, the backup `admin upgrade` takes|One tar file in an exact form: `ntv-backup.json`, the history's files in path order, `ntv-backup-end.json` with their number, size and checksum. Any size; appears only when complete and on disk; stopping it leaves nothing (a private `.ntv-backup-*` on file systems without unnamed files)|`engine/backup.rs`, `backup_envelope::{Writer,header}`, `backup_output::create_with`|
|`admin backup check\|coverage\|rehearse\|restore`|Read both kinds. The new one is read in place, in one pass, then checked by the same rules; the JSON one (NTV 0.9 and older) is decoded in memory within its old limits. A damaged, cut or lengthened file is `INTEGRITY`|`engine/bundle_validation.rs`, `backup_reader::scan`, `backup_names`, `backup_files::BackupFiles`|
|Not enough free space for a backup, restore or rehearsal|`DISK_FULL`, exit 1, with what is needed and what is free; nothing was written. A disk that fills up meanwhile is `FAILED`, and what was written is removed|`backup_output::require_space`|
|A history record (not a saved file) over 128 MiB|`BUNDLE_TOO_LARGE`, before anything is written|`backup_envelope::check_size`|
|`sync`, `sync get` with a saved file over 128 MiB|Works; every computer that syncs the project needs 0.10.0 or newer (an older one says `SYNC_DAMAGED`, "content is too large", and changes nothing)|`sync/pack.rs`, `Store::install_reader`|
|`verify` and every check that includes it|Each saved content is read once in a run, however many saves share it|`Store::{verify_data,verified_blob_size}`|
|`diff`, restore preview, combining|Content over 1 MiB is `binary_or_text_limit` as before, without being read|`engine/merge.rs::text_patch`|

## Data directory check (0.9.1)

Feature `data-directory-check`. `.ntv` names the store, so `status`, `save`
and `history` work whatever `NTV_DATA_DIR` says (they may leave cache files
there). Sync settings, new work directories and the project's registration
live in the data directory it was started or recovered with.

|Situation|Result|Code|
|---|---|---|
|`status` with another data directory|Works; a line names the directory in use, JSON `data.data_directory` = `in_use`, `matches_project` (`false`, or `null`: its registry cannot be read, or it is reached through a link, then `real_path` too). `data.sync` is then absent. No `data_directory` when all is well, and never for workers|CLI `status_view::other_data_directory`|
|`doctor`, `admin usage`, and other owner inspections|`INVALID_BINDING`, exit 1, "NTV is using the data directory …, which is not the one this project belongs to"; `next_action` says to set `NTV_DATA_DIR`. Only when the link is the owner's current one; every other bad link is refused as before|`engine/data_directory.rs` `explain`|
|`sync`, `work new`, `work access issue\|replace`, `work run`, `admin upgrade` (without `--store`)|The same refusal, before the command changes anything|`Context::require_its_data_directory`|
|Data directory reached through a symbolic link|`FAILED`, exit 1, naming the real path, for the commands above and for saving changed files|`data_location::real_path`|
|`admin projects --data-dir`|Unchanged: one opaque `UNAVAILABLE` row|`engine/projects_binding.rs`|

Like every mutation, the refused ones first finish an operation of the owner
that was interrupted earlier.

Output for people into a pipe whose reader has gone ends with success. Any
other failed write, and any for `--json`, exits 1: "the command ran, but its
result could not be reported". What it changes is then changed, or waits for a
decision. Do not run it again as it was: check `status`/`history`, or repeat it
in the same directory with the `--request-id` it names (or yours), which
returns the result if it was recorded. `sync` takes no request ID. Request IDs belong to
one registered directory: after `admin recover` made a new one, an earlier ID
is not recognised and the command would run anew.
A preview that cannot be shown applies nothing. CLI `output::print`,
`main::ran`, `confirm::show`.

## Sync (0.9.0)

Feature `ssh-sync`. Owner directory only; no `--request-id` or
`--expected-version`. Runs in CLI `sync_actions::run` before the ordinary
command path, so history is not locked while the network is used.

|Goal|Command|Behaviour|Code|
|---|---|---|---|
|Choose where to sync, and sync|`sync --to HOST:FOLDER [--ssh PROGRAM]`|Remembered in `<data dir>/sync/<project>.json` after the first success. `HOST:FOLDER` is relative to the home folder there; anything without `HOST:` is a folder here. `PROGRAM` gets the remote command as its one argument|core `SyncPlace::parse`, `Context::sync`|
|Sync|`sync`|Brings in saves, then sends; JSON `place`, `sent`, `received`, `set_aside` (each `number`, `time`, `intent`, `changed`), `unsaved_kept`, `ignores_changed`, `unsent`, `now_ignored` (paths), `left_out` (numbers), `earlier` (`null` or such a report)|`engine/sync.rs`, `sync_step.rs`, `sync_receive.rs`, `sync_outgoing.rs`|
|Continue from the other side's saves|the refused command with `--take-theirs`|Sets aside what is new here instead of combining it (0.11.0; before, the only way on after `SYNC_BOTH_CHANGED`); saves made here stay in history (`set_aside`), copy one with `restore '#N' --to NEW_DIR`|`SyncOptions.take_theirs`|
|Get a project onto another computer|`sync get PLACE NEW_DIR [--ssh PROGRAM]` (JSON `command` `sync-get`)|New store and folder, fully verified first; repeat an interrupted run; refused if this data directory already has the project. JSON `place`, `directory`, `saves`, `files`, `newest`, `resumed` (an interrupted run was finished; it needs the same place). Getting it into another folder first leaves the interrupted one as an ordinary folder (stderr says so), or, once its history is in place, names it to be finished first. Not into the current folder. `start` and `sync get` refuse while a set-up inside or around the folder is unfinished; the message names what to repeat|`sync_get`, `sync_pending.rs`, `setup_overlap.rs`|
|See unsent saves|`status`|`data.sync` = `place`, `unsent` (`null`: not known), `left_out` (numbers) (or `problem` when the settings cannot be read); absent when not synced and for workers|`Context::sync_status`|

Errors: `SYNC_NOT_SET`, `SYNC_UNREACHABLE` (retryable), `SYNC_DAMAGED`,
`SYNC_UNFINISHED` (retryable; `data.done` is the report so far),
`SYNC_BOTH_CHANGED` (exit 3, `data.both.here/there`), `SYNC_LEFT_OUT` (exit 3,
`data.left_out.place/numbers`), `UNSAVED_CHANGES` with `data.paths`,
`HISTORY_ARCHIVED`, and a message naming `ntv admin upgrade` when this history
is format 4 and the folder has format 5 files or changes a file whose
permissions format 4 would lose. None of
them loses history, overwrites unsaved files or leaves a change half done.

## Sandboxed agent launch (0.6.7)

Feature `sandboxed-work-run`. Linux Landlock ABI 9+ only; see
[THREAT_MODEL.md](../../../THREAT_MODEL.md#sandboxed-agent-launch-ntv-work-run-067)
for what stays reachable (network, environment, metadata, readable system paths).

|Action|CLI|Authority / JSON / errors|Core function|
|---|---|---|---|
|Run an agent confined to its work|`work run NAME [--read PATH]... [--write PATH]... [--save "intent"] -- CMD [ARGS...]`|Owner, or the work's own agent from its own work directory (never another work of the same agent: `UNAVAILABLE`); current store format only (`UPGRADE_REQUIRED`). Work must be active with current access: closed/combined/conflicted or pending replacement exit 1 (`FAILED`, message names the next action), no access `SESSION_REVOKED`, `REFRESH_REQUIRED` exit 4, unknown work exit 1. CMD runs in the work directory; writable: work directory, private TMPDIR (removal attempted afterwards; a failure is reported in `temporary_left`), `--write`; readable: system folders, the command file, `--read`; network allowed. No request: `--request-id`/`--expected-version` exit 2. `--read`/`--write`/command/TMPDIR touching NTV data, a store, the owner's or another work directory: exit 2 `SANDBOX_PATH_REFUSED`, nothing runs. Landlock missing or older than 9, ruleset failure, or a terminal attached while `dev.tty.legacy_tiocsti` is not 0: exit 1 `SANDBOX_UNAVAILABLE`, nothing runs. Leftover processes that cannot be stopped after the command ran: exit 1 `SANDBOX_CLEANUP_FAILED` (the command's effects stay, nothing saved); post-run failures carry `data.temporary_left` when the private TMPDIR remains. Any failure after the command started (waiting for it, a changed `.ntv` link, the save itself): exit 1 `RUN_NOT_SAVED`, not retryable; changes stay unsaved; save in the work directory instead of rerunning. A save interrupted with recovery pending: exit 5 `RUN_SAVE_INCOMPLETE` (it may be recorded; owner `admin resume`, then `status`). A `--write` path holding any file with several hard links: `SANDBOX_PATH_REFUSED`. One run per work at a time: a second concurrent run exits 5 `BUSY` before starting. Exit status = CMD's (128+N for signal N) unless NTV fails. JSON (`command` `work-run`; CMD's stdout goes to stderr): `work`, `directory`, `exit_code`, `signal`, `saved`, `changed`, `save_skipped` (`command_failed`), `version` (after a save; null if unreadable although saved), `sandbox {mechanism, abi, exit_code, signal, readable[], writable[] (grants with read / write file access; a grant can be in both), network, stopped_processes, temporary_left}`. Human: CMD keeps stdout; NTV reports on stderr. `--save` saves only after exit 0, as the work (like `save` in the work directory); a work lacking Inspect or Save permission is refused `OPERATION_DENIED` before anything runs (0.7.1); a changed `.ntv` link fails `RUN_NOT_SAVED` and saves nothing; processes it leaves running are stopped and reaped first. Also refused before running: a linked or mismatched work directory (`INVALID_BINDING`), a multiply linked file in it, a protected or multiply linked file as a standard stream, the work directory or a `--read`/`--write`/command path holding another NTV project (`.ntv` link, store or data directory of any registry) or (for `--read`) a hard link into a project located through the known registries, or (for `--write`) any hard-linked file (`SANDBOX_PATH_REFUSED`); a blank `--save` description (exit 1, before running). Default readable system folders exclude `/opt`|CLI `run_actions::run`; `Context::run_target` (`engine/work_run.rs`); `sandbox::run`; `sandbox_paths::{Allowlist,Protected}`; `sandbox_checks`; `sandbox_inventory::Allowlist::inventory`; `sandbox_system`; `sandbox_process::spawn_and_wait`; `landlock::{Ruleset,enforce_in_child,abi}`|

Real agent CLIs usually need `--read` for their install directory and
`--write` for their own state directory; for example Codex (npm via mise):
`--read ~/.local/share/mise/installs --write ~/.codex`, with the real `node` on
PATH, and Codex's own sandbox off, since its bubblewrap mode cannot create
namespaces inside Landlock:
`ntv --json work run NAME --save "..." --read ~/.local/share/mise/installs --write ~/.codex -- codex -a never exec --skip-git-repo-check --sandbox danger-full-access "TASK"`.

## MCP tools (0.6.8)

0.6.9 adds `review` and `review_show` and `attach`/`check` on `save`; 0.11.0
adds `say` and `messages` (fifteen tools).

Feature `mcp-server`. `ntv mcp` serves these tools over MCP stdio
(2026-07-28 stateless, or the 2025-11-25/2025-06-18 `initialize` handshake).
Each tool runs exactly one ordinary command in the server's directory through
the command line's own path after parsing (`dispatch::run`), with the
authority `ntv --json` has there; its result is that command's unchanged
`schema_version` 1 object (`structuredContent`, and verbatim as text),
`isError` exactly when `outcome` is `failed`. Arguments are typed and checked
against each tool's `inputSchema` (`additionalProperties: false`; names, paths
and save references may not start with `-`; paths must be canonical project
paths: no empty, `.` or `..` part, no backslash, no reserved name, NFC):
a refusal is `isError` with code `INVALID_ARGUMENTS`; an unknown tool is
JSON-RPC `-32602`. Rate limit: 100 calls at once, then 50 a second per server
(per run under `--mcp`), counting every `tools/call`; beyond it `isError`
with `RATE_LIMITED` (retryable, nothing ran), or JSON-RPC `-32000` when the
tool name is unknown or missing. No other command is reachable (`mcp_args::permitted`).

|Tool|Input (schema)|Command / JSON `command`|Authority|Core function|
|---|---|---|---|---|
|`status`|none|`status` / `status`|as `status` there|`status_view::run` → `Context::status_report`, `last_save`, `works`|
|`save`|`intent` (1-4096 chars), `attach` (0.6.9: 1-16 distinct project paths, relative to the directory's root, at most 1024 characters, no control characters), `check` (`passed`/`failed`, needs `attach`), `request_id` (UUID), `expected_version`|`save INTENT [--attach P]… [--check C]` / `save`|as `save` there (a work directory saves the work); the client's stated `clientInfo` name and version is recorded as a label|`Context::save_with`|
|`diff`|`summary`, `unsaved`, `work`, `from`+`to`, `path` (needs from/to); `work` excludes `from` and `unsaved: true`|`diff …` / `diff`|as `diff` there|`Context::content_diff`, `Context::diff_at`|
|`history`|`text`, `path`, `since`, `until` (YYYY-MM-DD), `limit` 1-1000 (50), `offset`|`history …` / `history`|as `history` there; read-only|`Context::history_query`|
|`undo` / `redo`|`apply` (bool, default false); `request_id`, `expected_version` only with `apply: true`|`undo --preview` (read-only) or `undo --yes` / `undo` (redo alike)|as `undo`/`redo` there; apply allocates a request ID like the CLI|`Context::navigation_preview`, `Context::undo`/`redo`|
|`work_list`|none|`work list` / `works`|as `work list` there (a work sees only itself)|`Context::works`|
|`work_show`|`name`|`work show NAME` / `inspect`|as `work show`|`Context::inspect`, `content_diff`, `conflicts`|
|`work_refresh`|`name`, `request_id`, `expected_version`|`work refresh NAME` / `refresh` (outcome `conflicts` is not an error)|owner|`Context::refresh`|
|`work_conflicts`|`name`|`conflicts NAME` / `conflicts` (both sides' bytes, base64)|as `conflicts` there|`Context::conflicts`|
|`work_resolve`|`name`, `path`, exactly one of `choose` (`project`/`work`) or `delete: true`; `request_id`, `expected_version`|`work resolve NAME PATH --choose S` / `--delete` / `resolve`|as `work resolve` there; `--from-file` not offered|`Context::resolve`|
|`review` (0.6.9)|`all` (bool)|`review [--all]` / `review`|as `review` there (a work sees only itself); read-only|`Context::review_queue`|
|`review_show` (0.6.9)|`name`|`review NAME` / `review` (with `changes`)|as `review NAME`; read-only|`Context::review_item`, `content_diff`|

Review decisions (`review accept|send-back|discard`) and attachment reads
(`review attachment`) are not tools: unknown tool, JSON-RPC `-32602`
(`mcp_args::permitted` refuses them too). Save/review argument mapping:
`mcp_review::{command,check_paths,labelled}`; `Executor::call` receives the
client label (`mcp_wire::{client_label,request_client}`).

Protocol and CLI functions: `mcp::serve` (JSON-RPC, revisions, errors),
`mcp_tools::TOOLS`, `mcp_schemas::{input_schema,output_schema}`,
`mcp_args::{validate,command,permitted}`, `mcp_call::run` (captured result via
`output::capture`). Errors: `-32700` parse error or line over 4 MiB, `-32600`
invalid request, batch or a second `initialize`, `-32601` unknown method (and
`ping` without the handshake), `-32602` unknown tool, bad
`tools/call` params, an incomplete or 2026-era `initialize`, missing
`clientCapabilities` or neither revision, `-32022` unsupported
`protocolVersion` (`data.supported`, `data.requested`).

**Per-run broker.** `ntv work run NAME --mcp [...] -- AGENT ...` (same
authority and errors as `work run`): inside, the agent's MCP client starts
`ntv mcp --connect` (a copy of NTV first on PATH, which connects to the
socket beside it; only processes of this run are served, nothing needs to be
inherited). Calls run in the work directory pinned to the work's own
view (`Context::discover_pinned`); another work's `name`/`work` is
`INVALID_ARGUMENTS`; a changed `.ntv` is `INVALID_BINDING`; the broker closes
when the run ends. `ntv mcp --connect` elsewhere exits 1 ("only inside `ntv
work run --mcp`"). The `work-run` result adds `data.mcp {connections, calls}`.
Functions: `run_actions::start_broker`, `mcp_broker::{Broker::start,finish}`,
`mcp_relay::run`, `ntv_core::mcp_channel::{socket_path,relay_socket,peer_in_run}`,
`mcp_channel::install_relay`.

## Review queue and save evidence (0.6.9)

Features `review-queue`, `save-evidence`. Store format unchanged (4): evidence
and decisions are an optional `evidence` member of the immutable operation
record; attachment bytes are ordinary content objects. 0.6.8 ignores the
member and copies records byte for byte (backup, restore, verify).

|User action|CLI|Authority|JSON result (`data`)|Errors and recovery|Core function|
|---|---|---|---|---|---|
|Attach evidence to a save|`save "intent" --attach FILE [--attach FILE]… [--check passed\|failed]`|as `save`; a work directory attaches only its own files whose path it may read and write; the owner may attach files outside (owner-only)|adds `attachments` (names) when any; unchanged saves still record them (`save_receipt`)|at most 16 files, 16 MiB each, 64 MiB per save (checked before reading); links in any part of the path, non-regular files, files changing while read, `.ntv`, the store and duplicates refused (`UNSAFE_PATH`, `SYMLINK`, `NON_REGULAR`, `UNAVAILABLE`, `FAILED`); nothing recorded on refusal; `--check` needs `--attach` (exit 2)|`Context::save_with`, `evidence_capture::read_attachment`, `Store::take_evidence`|
|List work to review|`review [--all]`|owner: every work; a work directory: its own|`review[]` items: `name intent state author{name kind model provider executor client program verified:false} files[] saves last_save last_save_number test{status save} conflicts[] attachments[]{ref save entry name size check time} notes[]{decision note time by} sent_back next_action`|`state`: `awaiting_save ready no_changes sent_back conflicts refresh_needed decision_needed` (`--all` adds `accepted discarded closed`); `test.status` `passed failed not_recorded` (never inferred; `unknown` for a value a later release wrote)|`Context::review_queue`, `review_item`|
|Show one work|`review NAME` (or `review show NAME`)|as above; another work is `UNAVAILABLE`, like a missing one|`work` (item) and `changes` (as `diff --work`)|names that equal a subcommand: use `review show NAME`|`Context::review_item`, `content_diff`|
|Read an attachment|`review attachment FILE [--work NAME] [--save SAVE \| --ref N]` (`--save #N`: the item's `attachments[].entry`, unchanged saves included; `--ref N`: `attachments[].ref`, its place in the work's evidence list, always set, needs `--work` from the owner directory)|attachments this view may see: tied path readable, untied owner-only; a work directory looks in its own saves|raw bytes (text) / `bytes_base64`|anything not visible or missing: the same `UNAVAILABLE`|`Context::attachment`|
|Accept|`review accept NAME [--yes\|--preview]`|owner|as `work combine` (outcome `conflicts`, exit 3, keeps both sides); applies the work's changes, deletions included, to the project's files; `--preview` adds `plan {changes[], conflicts[]}`: exactly what combine would apply (decided conflicts included), when any decisions remain, `changes` is empty and `conflicts` names the paths needing decisions|`--json` needs `--yes` or `--preview`; human: shows and asks; work that needs a refresh (permissions, access or archived history) is refused (`REFRESH_REQUIRED`), and so is accepting while the owner directory has unsaved edits (save or undo them first; `work combine` still safety-saves them), before anything is shown or written; recorded request arguments equal `work combine NAME`'s|`Context::{review_acceptable,accept_plan}` (`review_preflight.rs`), `Context::accept` (combine refusing unsaved edits)|
|Send back|`review send-back NAME --note TEXT [--yes\|--preview]`|owner; active work (never conflicted work, decided or not: it cannot save until combined)|`work {name state:"sent_back"}`|empty or over 4096-byte note refused; work, saves and directory unchanged; agent sees `status.data.review`, `work show` `review`, `review` (item `sent_back: true` until its agent saves again, even when `state` is `refresh_needed`)|`Context::send_back`|
|Discard|`review discard NAME [--note TEXT] [--yes\|--preview]`|owner|`work {name state:"discarded" last_save}` (`last_save`: the work's newest save, never an undo; preview: `preview`, and `note` when given)|closes the work (action `discard`); saves stay in history: `restore '#N' --path P` or `--to DIR`; directory kept|`Context::discard`, `close_locked`|

A worker’s human save receipt shows the number from its permitted history when available (CLI `save_view::save`, `Context::history`). The save JSON has no save-number field. Owner status groups open work awaiting its first save under `awaiting_save`.

Agents: `send-back`/`discard` have no capability (`OPERATION_DENIED`); `review`
is `inspect`; before store format 3 a work directory gets `UPGRADE_REQUIRED`
from review (and `work show` has `review: null`). Status: owner `work_waiting[]` adds `review_state` and
`review_next_action` (`next_action` keeps its 0.6.8 value); a sent-back
work is listed as "Sent back, waiting for the agent"; a work directory's
`status` adds `review` (the note, or null). `history` entries add `attachments`
(own or owner entries only); a work directory's history also lists its own
unchanged saves that recorded evidence. Save results carry `attachments` in
the recorded request result too (replays included). MCP output schemas list
the new optional fields. Verify checks every attachment object
(`Store::verify_evidence`, including `recovery/evidence-pins-N.json`, which
also keeps 0.6.8's archiving away from attachment objects); 0.6.9 archiving
keeps them too (`Store::attachment_blobs`). Git export and artifacts carry source only.

## Store format 5 (0.7.0)

|User action|CLI|Authority, results and recovery|Core functions|
|---|---|---|---|
|Upgrade format 4 (or 1-3) to 5|`admin upgrade` (`upgrade`)|Owner. Native backup to `<data>/backups/<project>/before-upgrade-<id>.ntvb`, byte-checked against the store, full verify, then one `upgrade` operation and `project.format = 5`; nothing else written for 4 -> 5 (1-3 also migrate work records as before). JSON `data.backup` (null when already current: nothing changed), `data.format` 5. Interrupted: retry the same command (same request ID replays) or `admin resume`; killed before its journal the store is still format 4. Verify failure refuses before any change|`Context::upgrade` (`engine/upgrade.rs`)|
|Upgrade a restored store with no directory|`admin upgrade --store STORE`|Explicit owner recovery, as before|`Context::owner_for_upgrade`|
|See saved permissions|`diff --json`, `review NAME`|`before_mode`/`after_mode` octal text on changes when recorded (format 5 saves); absent otherwise|`engine/content.rs` (`octal`)|
|Resolve a permission conflict|`conflicts NAME`, `work resolve NAME PATH --choose project\|work`|Reason `permissions` when only non-executable mode bits differ (`executable` when the flag does); each side shows `mode` (octal text). Choosing a side keeps its mode|`merge_permissions::conflict_reason`, `ConflictFile.mode` (`engine/content.rs`)|
|Roll back to 0.6.9|`python3 scripts/rollback_format5.py --new NEW --old OLD --project DIR --data-dir D --backup PRE.ntvb --evidence DIR`|Owner, after activating 0.6.9, editors and agents stopped. Stops on pending recovery, inputs inside the moved paths, or any failed step (`EVIDENCE/rollback.json`, fsynced per phase, names it with the kept paths; nothing is deleted, the store/folder kept as `*.format5-<time>`). Proves the bundle with 0.6.9 on scratch paths first; freezes (renames) before copying; refuses if the frozen folder changes|script only (ntv commands)|

Restored permission rule (`modes::install_mode`): saved `mode & 0o755`; entries
without a mode 0600/0700. Comparison rule (`modes::same_mode`, `holds`): those
bits only. Recorded at capture: `st_mode & 0o7777` (`modes::captured`). Format
4 guards: `scan::for_format`, `modes::refuse_in_format`,
`modes::refuse_json_in_format` (journals, `write_json`). Trees:
`trees::{check_node, expand_with, parse_node, manifest_from_bytes}`,
`trees_build::build`, `trees_limits::{within_limits, Budget}` (256 levels,
2^20 files, 32 MiB per folder node, 128 MiB per record read whole),
`Store::{install_tree, tree_node, tree_changes, tree_entry, tree_step_changes}`
(`trees_store.rs`), `Store::{bounded_bytes, node_bytes, verify_tree_files,
verify_tree_nodes, verify_no_modes_before_format_5}` (`trees_verify.rs`),
`Store::{manifest, manifest_root, install_manifest, manifest_changes}`
(`store_manifests.rs`). Undo/redo survey: `materialization_planned::{observe,
changes}` with `Store.planned_materialization`. Verified deletion:
`materialization_remove::{remove, settle}`; folder pruning:
`materialization_prune::prune_folder`. Rollback helpers: `scripts/rollback_support.py`;
all five retained-client request IDs (trial restore and recover, restore, recover, the save) are in
the fsynced `rollback.json` before the first runs.

## Inspection

NTV source development (not an `ntv` product command):
`python3 scripts/cargo_disk.py build|check|test|clippy|fmt|metadata|run|doc ...`
requires already-authorized coding work. `CARGO_TARGET_DIR` selects checked
disk-backed output, default `~/.cache/ntv-build/development`; scratch uses
`~/.cache/ntv-build/tmp`. No wrapper JSON schema: Cargo output/exit is forwarded;
storage/usage failures exit 2 before Cargo. Correct the destination instead of
bypassing the check. `--target-dir`, `--build-dir`, and `--config` are rejected.
Implementation: `scripts/cargo_disk.py::{disk_directory,cargo_command,main}`.
This wrapper does not constrain direct shell/Cargo access or grant store authority.

|Action|Command|Useful JSON data|Core function|
|---|---|---|---|
|Discover binary interface|`interface`|`interface_version`, `build`, `syntax`, `store_formats`; public static syntax, no project access|CLI `interface::print`, `build.rs`|
|Read-only readiness|`doctor`|`scope`, `checks`; exit 1/4/5 and typed next action when blocked; inspection authority|`engine::doctor::doctor` (holds lock through output)|
|List verified owner projects|`projects [--data-dir DIRECTORY]...`|Current owner if bound; Unix owner if unbound; each entry proves owner binding. v1 `overview_version`, sorted `data_directories`, `projects[].{name,store,store_format,compatibility,compatibility_next_action,saved,owner_directories,code,next_action}`, constant `limits`; partial inventory, no hidden counts|`engine::projects::projects`, `projects_binding::{caller,registry,HeldStore::binding}`, `projects_metadata::{inspect,saved}`, `projects_guard::{Watch::read,ProjectsGuard::revalidate}`, CLI `projects::run`|
|Measure local store|`usage`|Owner; `measurement`, `local.{files,bytes}`, `local_by_category`, `archive_references`, `limits`; regular file lengths, references separate, no availability/reclaimability conclusion|`engine::usage::usage`, `owner_inspection::open`|
|Check native backup|`check-backup FILE`|Owner; `valid`, `project_matches`, `bundle_bytes`, `decoded_bytes`, `files`, `saved_states`, `manifests`, `objects`, `embedded_archives`, `deleted_archive_records`; complete validation, nothing extracted|`engine::bundle_validation::{check_backup,load}`, `Store::verify_data`, `store_read.rs`|
|Preview existing-project capture|`adopt --preview PATH [--exclude LITERAL]...`|Fresh owner if bound, Unix owner if unbound; v2 `preview_version`, `directory`, `capture_ready`, `plan`, `exclusions`, `capture_files`, `capture_bytes`, `entries`, nullable `git`, `limits`; no project writes in preview; sanitized system Git runs in private scratch|`engine::adopt_preview::adoption_preview`, `adopt_scan::scan`, `adopt_git::inspect`, `adopt_git_snapshot::{snapshot,configure}`, `adopt_git_parse::{saved,items,intent_to_add,sizes}`, `adopt_git_process::{run,blob_hash}`, CLI `adoption::run` / `preview`|
|Execute approved adoption|`adopt PATH --plan TOKEN --preserved-copy COPY --store STORE --request-id UUID [--exclude LITERAL]...`|Fresh owner if bound, trusted Unix owner if unbound; exact selection/private full copy; JSON `protected`, `request_id`, `plan`, `directory`, `store`, `preservation`; exact replay retains later unsaved edits; no expected-version|`adopt_execute::adoption_execute`, `adopt_request::{Request,require_unbound,try_lock}`, `adopt_initial::prepare`, `adopt_preservation::{compare,inspect}`, `adopt_capture::capture`, `initial_state::write` (0.6.6: `Store::install_all`, parallel by object shard), `adopt_record::{fingerprint,validate_frozen,publish_locator,validate_published_locator}`, `adopt_frozen::validate`, `adopt_current::validate`, `adopt_replay::lock`, `bootstrap::finish_bootstrap`, `locations::update_registry_limited`, CLI `adoption::run`|
|Unsaved file summary|`status`|Authorized view; `changes`, bounded escaped `diagnostics`, `incomplete`, `diagnostics_truncated`, `excluded` (feature `nested-metadata-notices`: nested `.git`/`.ntv` entries never saved, code `NESTED_METADATA`; notices only, not incomplete; an ignore rule on the folder silences them), `version`, 0.6.5 `last_save` and owner `work_waiting` (see above); incomplete exit 1, pending exit 5. With `stat-cache`, unchanged settled files are recognised by stamp, not re-read; status reads files sequentially (0.6.6 parallel reading covers start, save, undo/redo/restore and refresh scans)|`Context::status_report`, `scan_diagnostics::scan`, `scan_reuse::Known`, `hash_cache::{get,put}`, `scan_scope::Scope::include`|
|Unsaved content|`diff --unsaved`|`changes[].patch`, modes, manual reason|`Context::content_diff(true, None)`|
|Saved change comparison|`diff` / `diff --summary`|`changes`|`Context::content_diff(false, None)`|
|Saved changes in named work|`diff --work NAME`|`changes`|`Context::content_diff(false, Some(name))`|
|Discover work|`works`|`works[].name`, `directory`, `status`, `next_action`|`Context::works`|
|Inspect work and conflicts|`inspect NAME`|`work`, `changes`, `conflicts`|`Context::inspect`, `content_diff`, `conflicts`|
|Read available paths|`list [PATH]`|`paths`|`Context::list`|
|Read saved file bytes|`read PATH`|`bytes_base64` of the last save (not the file on disk)|`Context::read`|
|Search saved content|`search TEXT`|`matches` in the last save (unsaved edits not searched)|`Context::search`|
|Read recoverable history|`history [filters/page options]`|`history` with stable view-filtered state selectors and `next_offset`|`Context::history_query` calls `Context::history`|
|Inspect conflict sides|`conflicts NAME`|`conflicts[].reason`, `base/project/work` with base64 bytes, `executable` and (format 5) `mode`; reason `permissions` for a mode-only conflict|`Context::conflicts`|

`diff` defaults: owner current saved state versus its parent; work saved proposal
versus its base. The human heading names this comparison and points out local edits. `diff --unsaved` compares local bytes to that view's saved state.
`read` and `search` inspect saved content, not arbitrary unsaved filesystem bytes.
`inspect` does not imply that an agent's unsaved edits are saved or submitted.
Format-3 nonowners discover only their bound assignment and execution session;
older binaries retain principal-based discovery.

`projects` is available in installed 0.4.0+; require the selected binary's
`owner-project-overview` feature. Repeated `--data-dir` replaces the default selection
and never switches caller configuration. Bound work/stale/malformed/pending callers
receive `UNAVAILABLE` before selected-registry probes. Targets separately prove
owner identities; unverifiable/busy/missing/unsupported entries are silently omitted
with constant limits. Current saved `{state,time,intent}` may be null; inspect each
row/directory `code` and compatibility even after exit 0. Named `RECOVERY_PENDING`,
`STALE_STATE`, `METADATA_UNAVAILABLE` diagnostics require owner proof; formats 1–3
have `UPGRADE_REQUIRED`. Literal paths reject traversal/dot aliases except `.` alone;
selected symlinks are opaque omissions. Caller/revalidation failures exit 1; malformed
paths/selection limit exit 1; parser/mutation flags exit 2. No inventory completeness,
content integrity or backup-freshness claim. Core consumers retain and revalidate the
returned guard through disclosure. [Full contract and limits](../../../docs/projects.md).

`usage`/`check-backup` are available in installed 0.4.0. Check the actual
binary interface. Both open a fresh registered owner inspection without ordinary
discovery/recovery, hold the store lock through CLI disclosure, reject mutation
flags (exit 2), and return exit 5 for a prepared transaction or 4 for a stale
binding. Worker access gives `UNAVAILABLE` without inspecting the input file;
malformed syntax is rejected before authority checks. Owner integrity failures use
`INTEGRITY` (exit 1); preserve the original and inspect an authorized copy.
FILE accepts literal relative/absolute input paths with no traversal, dot aliases,
symlinks or special files, subject to owned-file/ancestry checks. See
[definitions and recovery limits](../../../docs/operational-visibility.md).
No version token, mutation receipt, restore, registry change or cleanup is produced.
Current project identity must match; an older valid backup is allowed. External
archives are never consulted by the check; required packs must be embedded.

## History navigation and recovery additions

Source features `history-navigation`, `backup-coverage`, `recovery-rehearsal` are
specified in [the workflow](history-recovery.md) and [contract](../../../docs/history-recovery.md).

| Action | CLI/options | Authority and JSON/errors | Core functions |
|---|---|---|---|
| Search saved intent/date/path (JSON; human view differs since 0.8.0, see "Human surface") | `history [--text TEXT] [--path PATH] [--since YYYY-MM-DD] [--until YYYY-MM-DD] [--limit 1..1000] [--offset N]` | Inspect; stable view `state` selectors, `history`, nullable `next_offset`; 50 default, chronological, redaction before filter; invalid limits/dates exit 1 | `Context::history_query`, `HistoryQuery`, `HistoryPage`; CLI `HistoryOptions::query` |
| Read older file | `read PATH --at SAVE` | Inspect/read path; exact `bytes_base64`; denied path before save lookup, `UNKNOWN_SAVE`/`AMBIGUOUS_SAVE` (0.6.5; was `FAILED`) or `HISTORY_ARCHIVED`; no materialization | `Context::read_at`, `historical_manifest`, `resolve_state` |
| Compare saved versions | `diff --from A --to B [--path PATH] [--summary]` | Inspect/read paths; existing `changes` patch/mode/manual fields; both archive boundaries, rejects work/unsaved combination | `Context::diff_at`, `historical_manifest` |
| Measure backup coverage | `backup-coverage FILE [--unsaved]` | Fresh owner, no recovery; `coverage_version`, `current_saved_covered`, `states`, `backup_only_states`, `unsaved`, `limits`; missing/partial/archived explicit, same-ID disagreement `INTEGRITY`; no request/expectation flags | `backup_coverage::backup_coverage`, `snapshots`, `available_blobs`, `bundle_validation::load`, `owner_inspection::open` |
| Rehearse supplied backup | `--request-id UUID admin backup rehearse FILE --to DEST` | Fresh owner; UUID required, no expected version; `RehearsalReport` plus retained files/store/receipts; exact request and bundle digest, fresh target, no registry mutation; mismatch/refusal preserves evidence, pending exit 5 | `rehearsal::rehearse_backup`, `rehearsal_build::{check_destination,build,publish,verify_output}`, `reset_restored_authorization` |

Coverage/rehearsal retain `InspectionGuard` through CLI disclosure. The former
never writes; the latter appends restored authority reset only in its detached
store and retains attempt/request receipts. The live project remains unchanged.
The history methods hold a read lock internally; CLI keeps its command guard
through stdout. Follow the workflow for retry/archived-content recovery limits.

## Mutation

`adopt --preview` is a 0.4.0+ inspection; select `adoption-preview` in the
actual interface and `adoption-git-inventory` for v2. PATH is a literal relative/absolute directory, or exact `.`.
Exclusions are literal normalized relative paths. Exit 1 `ADOPTION_BLOCKED`
returns an inventory; unsafe paths/ownership and protected targets fail closed.
Worker access gives `UNAVAILABLE`; pending owner recovery exits 5, stale exits 4.
Mutation flags and missing `--preview` exit 2. No NTV version/mutation receipt
is created. `AdoptionGuard::revalidate` checks directory and owner identities
through disclosure. [Preparation semantics](adoption.md) define opaque exclusions,
Git metadata, file/byte/depth limits and fingerprint scope. `git.files` reports
independent saved/index/raw-working/local-ignore dimensions; `git.counts` overlap.
Raw differences do not apply clean filters or EOL/LFS conversion; excluded ignore
inputs yield `unknown`. Git errors fail closed; null `git` means absent standalone
Git metadata or capture blockers prevented inspection. Metadata layout and
resource limits are explicit. This is not history import or permission to
initialize a live Git project.

|Action|Command|Authority/product behavior|Core function|
|---|---|---|---|
|Protect a new directory|`start [--store EXTERNAL-PATH] [--exclude PATH]...`|Explicit owner setup; exclusions precede capture; repeat preserves valid binding and unsaved bytes. 0.6.6 (`parallel-hashing`): files are read, hashed, captured and stored on up to 16 threads with the sequential result and error|`engine::initialization::start_requested`, `scan_batch::Batch`, `Store::install_all`, `parallel::ordered`|
|Save progress|`save "intent"`|Current view; allowed changes only; with `stat-cache` only new content is read (0.6.6: in parallel batches, `scan_batch::Batch`), stored and listed in the transaction (a file changed mid-save fails `STALE_VIEW`, retry); every referenced stored object is checked, and a lost or damaged one fails `INTEGRITY` (exit 1) unless the scanned file can restore it|`Context::save`, `scan::scan_tree_filtered`, `save::{without_stored,missing_content}`, `Store::{present_blob_size,checked_blob_size,object_stamp}`|
|Preserve history while undoing|`undo` (humans: preview and ask; see 0.6.5 table)|Current view; Undo authority for workers; logical history, captures dirt, selected paths preserve unrelated edits; `changed`, `request_id`, `version`; exhaustion exit 1 (with `undo-window`, beyond the newest 4096 steps too); an obstructed plan (e.g. nested `.git` in a folder becoming a file) exits 1 `IGNORED_COLLISION`, and one that would bring a file back under an ignore rule exits 1 `IGNORED_RETURNS` (0.9.0), before any safety snapshot or journal|`Context::undo`, `navigation_history`, `navigation_apply`, `navigation::Store::navigation_record`, `navigation::Store::install_navigation`/`step_changes`, `Navigation::trim`, `hash_cache`, `save::missing_content`, `Context::precheck_materialization`, `materialization::precheck`|
|Reapply undone work|`redo`|Same Undo authority; scoped dirt exits 1 `UNSAVED_CHANGES`; saved baseline/unsaved redo preserved; same JSON result; obstructed plans refused up front|`Context::redo`, `undo::navigate`, `navigation_apply`, `Context::precheck_materialization`|
|Complete exact prepared operation|`resume`|Owner only, no request/expectation flags; `resumed`, `recovery_pending`, `requires_request_retry`, `kept_edits`, 0.6.5 `pending_access_replacements` (work names; continue or decide with `work handoff inspect WORK`); pending exit 5 and, for owners, failure `data.blocked_paths` (absolute paths of files that changed meanwhile or obstruct the plan) with `data.keep_edits_available` (best effort; omitted when the store is busy); only when `requires_request_retry` is true, repeat the interrupted command for the remaining logical phase (0.6.5 reuses its request automatically when the CLI allocated the ID; an explicit original UUID still works); when resume reports the operation finished, do not repeat it (a repeated undo would be a second undo); replay first removes this journal's own interrupted `.ntv-tmp-locator-<id>` temporary (0.6.3; anything else at that name is preserved and blocks)|`engine::resume::resume`, `locator_temp::remove_interrupted`, `locator_temp::write`, `engine::resume::recovery_blockers`, `Context::discover_resume`, `Store::recover`, `Store::recovery_blockers`, `materialization::blockers`|
|Finish blocked recovery keeping edits|`resume --keep-edits`|Owner only; feature `resume-keep-edits`; owner-view plans only (work/task directories stay blocked); blocking paths and paths above/below them are left as found and listed in `kept_edits`, then show as unsaved changes; success exit 0|`engine::resume::resume_keeping_edits`, `materialization::apply` (`keep`)|
|Start work|`work "intent" --with PRINCIPAL [--name NAME]`|Owner; returns `data.work.directory`|`Context::work`|
|Combine saved proposal|`combine NAME`|Owner; safety-preserves dirty source first|`Context::combine`|
|Refresh work|`refresh NAME`|Owner; dirty/revoked work remains recoverable|`Context::refresh`|
|Close without deleting|`close NAME`|Owner or assigned principal; retains directory/history|`Context::close`|
|Grant access|`share PATH --with PRINCIPAL --read [--write]`|Owner; permissions scoped to principal|`Context::share`|
|Deny access|`share PATH --with PRINCIPAL --read --write --deny`|Owner; relevant work requires refresh|`Context::share`|
|Exclude unversioned output|`ignore PATH` / `ignore PATH --remove`|Owner; refuse currently versioned overlap|`Context::ignore`|
|List exclusions|`ignore --list`|Owner inspection; no mutation flags|`Context::ignored_paths`|

Native `start --exclude PATH` is implemented in the current source; installed
0.2.0 does not provide it. Select the supplied binary's interface first. Exclusions
are literal normalized file/subtree paths, never globs or implicit secret rules.
They apply before initial scanning and persist in initial policy. Exact `.ntv`
and `.git` components are always omitted at any
depth by `scan::include_entry` / `path::is_exact_metadata_component`, independently
of explicit exclusions. Preserve needed fixture metadata in ordinary archives;
compare native restores against the captured source scope. This is not Git
adoption support. JSON retains
`data.protected`; failures use existing typed error/exit conventions. Repeating
with conflicting explicit exclusions/store options fails; omitting exclusions
preserves existing policy. Retain the request UUID and exact options on interruption.
Other unfinished bootstrap requests must finish first. Replaced roots/stores or
symlink components are rejected; preserve bytes and investigate the original
binding rather than retrying with new authority. Core APIs: `start_check` performs
read-only preflight; `start_requested(directory, store, request_id, exclusions)`
accepts `None` to preserve omitted native options or `Some(&[])` for an explicit
empty setup exclusion set. `start` remains the no-option convenience API.
Linux directory resolution is in `data_location::{home_directory,default_data_root}`;
explicit `NTV_DATA_DIR`, XDG data home, and HOME/account resolution are preserved.
The native offline `ntv-setup` contract is documented in [setup.md](setup.md).

Sharing requires at least one of `--read`/`--write`; `--principal-type agent`
labels a principal and confers no additional authority. No `submit` command
exists yet: save the proposal and report its work name for owner combination.

## Conflict decisions

All resolution commands are owner actions. Inspect the conflict before selecting
one of these mutually exclusive forms:

- `resolve NAME PATH --choose project`: keep the captured project side.
- `resolve NAME PATH --choose work`: keep the captured work side.
- `resolve NAME PATH --from-file FILE`: capture the supplied bytes and executable
  flag immutably. FILE is a local input path. This does not support namespace groups.
- `resolve NAME PATH --delete`: delete that conflict entry or whole namespace group.

Choosing a namespace side preserves that side's complete file/subtree shape.
These map to `Context::resolve` or `Context::resolve_file`. A resolution records
an input-bound decision; `combine NAME` subsequently applies completed decisions.
Project advancement can require refresh; changed inputs invalidate old choices.

## Explicit recovery and output edges

Use only when included in the authorized task, with a fresh empty destination.

|Goal|Command|Scope/core function|
|---|---|---|
|Restore saved content elsewhere|`restore [STATE] [--path PATH...] --to DEST`|Authorized projection; `publish_paths("restore", ...)`, `restore_paths`|
|Materialize current saved files|`artifact --to DEST`|Authorized projection; `publish("artifact", ...)`|
|Copy verified history before upgrade|`backup --pre-upgrade --output FILE`|Owner; existing external parent required; formats 1–5; `Context::backup`; locked copy, no new store operation/request replay; unsaved files excluded; existing entries (including dangling links) preserved|
|Create complete native backup|`backup --output FILE`|Owner; `publish("backup", ...)`, locked selection; any size since 0.10.0 ([above](#backups-of-any-size-0100))|
|Restore a native bundle|`admin backup restore BUNDLE --store EXTERNAL-DEST`|Trusted-host owner recovery; `restore_backup_requested`, shared `bundle_validation::load` before extraction; restores with prior execution authority reset; returns `data.restored: true`, `data.project_id` and `data.recoverable_by_id` (`registry_selects`: whether that ID leads to the restored store here; false when the project is already registered to another store, and then `admin recover` would use that other store). For recovery from the restored copy, use a fresh data directory and a new `--store`, and run `admin recover PROJECT_ID --to NEW_DIR` in the same data directory|
|Recover an owner directory|`admin recover PROJECT-ID --to DEST`|Explicit owner recovery; use the ID from backup restore or admin projects; `recover_project_requested`|
|Upgrade old store|`upgrade`|Owner; verified prior native backup; `Context::upgrade`|
|Upgrade detached restored store|`upgrade --store STORE`|Explicit owner/unbound recovery; failed/restricted discovery cannot elevate|
|Verify full store|`verify`|Owner; re-reads every stored object (never trusts `stat-cache`); `Context::verify`, `Store::verified_blob_size`|
|Set or disable parallel hashing|`NTV_HASH_WORKERS=N ntv …` (1 to 16; 1 = sequential)|Diagnostics and timing only; default is the machine's parallelism, capped at 16. Applies to every `scan::scan_tree_*` working-tree scan: direct scans (start, save, `diff --unsaved`, undo/redo, in-place restore, work combine/refresh, handoff capture unless `--saved-only`, `backup-coverage --unsaved`, backup rehearsal) and the materialization scans before and after every materialization (also `work new`, access issue/replace, `admin recover`, resume); and to a new store's first-state installation (start, adoption execution). Any other value, or a failed parallelism query, fails every command that reaches them; `status`, `verify`, `doctor`, `interface` and adoption preview ignore it. Results, errors and stores are the same for every N|`parallel::{workers,workers_from,ordered}`, `scan_batch::Batch::new`, `Store::install_all`|
|Reset the speed cache|delete `<data dir>/stat-cache/`|Same account; safe at any time, the next command re-reads files; `ntv` writes it after each command (failure: stderr notice only)|`hash_cache::persist`, `hash_cache_file::{load,store}`, `ntv_core::persist_digest_cache`|
|Export saved files to Git|`export-git DEST`|Authorized saved snapshot in one Git commit; `publish("export-git", ...)`; no remote publication; use native backup for saved history|

For the qualified 2026-09-28 source, capture uses `scan::scan_tree_filtered` to
record the executable flag of regular files. `Context::save` stores it in the
manifest; `Context::work`, `Context::restore_paths`, and `Context::artifact` use
`materialization::apply` or `engine::work::materialize_new` with descriptor-based
`0700`/`0600` publication. `Context::backup` stores manifests inside the private
bundle; `restore_backup_requested` and `recover_project_requested` retain the flag.
`Context::export_git` materializes the projection and runs Git with a private
`0077` child umask. No JSON field, authority, or error/recovery contract changed.
Absent legacy executable metadata still means non-executable; symlinks remain
inadmissible. The installed binary must be checked separately.
From 0.7.0, format 5 saves also record the full mode and these outputs restore
`mode & 0o755` (rehearsal proof copies stay `0700`/`0600`); see
[Store format 5](#store-format-5-070).

Whole-store `forget` remains disabled. Archive-copy deletion is a separate owner
operation below; never substitute direct filesystem deletion of store objects.

## History retirement (format 4)

Read [archive workflows](archive.md) for exact preservation, authority and limits.

|Action|CLI|Authority / JSON / recovery|Core function|
|---|---|---|---|
|Preview older selected history|`archive --keep-from STATE (--all or --path PATH...) --output FILE --preview`|Owner; plan, resolved boundary, scope, raw/reclaimable bytes; no new mutation|`Context::archive_preview`|
|Execute exact preview|same selectors with `--plan PLAN`|Owner; archive ID; stale plan exit4, durable request replay|`Context::archive`, `archive_execute_plan`|
|Authorize one session|`archive-authorize` with same selectors, `--plan PLAN --session ID`|Owner; grant UUID; binds exact plan and active execution|`Context::archive_authorize`|
|Execute delegated plan|`archive-run GRANT`|Only matching active, unrevoked session; minimal archive receipt, no inventory; revoked replay denied|`Context::archive_run`, `archive_check_grant`|
|Revoke archive grant|`archive-revoke GRANT`|Owner; revoked boolean; does not alter saved work|`Context::archive_revoke`|
|Inspect archive receipts|`archives`|Owner; archive ID, boundary, scope, original location, checksum, disposition, pending cleanup and deletion_pending|`Context::archives`|
|Reconnect history|`unarchive FILE`|Owner; archive ID; verify matching project/checksum, preserve current files and policy|`Context::unarchive`|
|Preview permanent archive-copy deletion|`archive-delete FILE --preview`|Owner; current checksum, bytes, file, archive ID|`Context::archive_delete_preview`|
|Cancel unfinished archive deletion|`archive-delete-cancel`|Owner; cancels remaining authority without unlink; old request replay denied; no recovery of already-deleted bytes|`Context::discover_archive_cancel`, `Context::archive_delete_cancel`|
|Delete selected archive copy|`archive-delete FILE --checksum HASH`|Owner; separate authorization; exact identity/bytes, durable retry and tombstone|`Context::archive_delete`, `Store::finish_archive_deletion`|

Core support: `retention.rs` models, `retention_store.rs` occurrence checks and
conservative pins, `archive_pack.rs` bounded private portable packs,
`archive_cleanup.rs` recovery; generation acknowledgments in `work`, `refresh` and
`combine`. Old undo/full restore across a retired boundary reports `HISTORY_ARCHIVED`.
Library archive-run request users must call `archive_check_grant` before request
acceptance/replay. Revocation is checked again during execution and replay.

## JSON and retries

Result envelope: `schema_version`, `command`, `outcome`, `data`, `error`.
Failures have `error.code`, `message`, `retryable`, `next_action`. Successful
conflict outcomes can have `error: null`; inspect outcome and exit status together.
Do not rely on a single success body's exact shape across request/non-request
variants: work creation reliably returns `data.work.name` and `directory`, saves
return `changed`, inspections return their mapped data, and view results carry
opaque `version`. A token belongs to the calling view: an owner's `work` or
`inspect NAME` response is not the new worker directory's token. Read `status`
inside the work directory before using a worker expectation. Keep the complete
recorded result when replaying.

`--request-id UUID` applies to mutations. Preserve it, exact arguments and working
directory across a lost-response retry. `--expected-version TOKEN` applies to
mutations in existing views; start, recover and restore-backup reject it. Neither
flag belongs on inspection commands. Policy changes can deny an old result replay;
retained history is not permission to disclose it to a replacement worker.

Core replay entrypoints: `Context::request`, `expect_version`, `request_result`;
CLI completion also calls `finish_noop_request`. Do not call private store
functions or manually edit metadata to bypass the CLI contract.

For maintainers, command parsing is in `crates/ntv-cli/src/args.rs`, dispatch in
`actions.rs`/`read_actions.rs`/`main.rs`, and the listed operations in
`crates/ntv-core/src/engine/`. Paths are relative to the NTV source root.

## Format-3 task/session commands

|Action|Command|Authority/result|Core function|
|---|---|---|---|
|Project operation ceiling|`capabilities PRINCIPAL [--set inspect,save,...]`|Owner; complete operation set|`Context::capabilities`|
|Task scope|`scope NAME [--from-file FILE]`|Owner; versioned rules and operations|`Context::task_scope`|
|Discover executions|`sessions NAME`, `session inspect ID`|Workers see only their own session; no canonical projection IDs|`execution_sessions`, `inspect_execution`|
|Revoke execution|`session revoke ID`|Owner; terminal revocation, no directory cleanup|`revoke_execution`|
|Issue/replace|`session issue NAME`, `session replace ID`|Owner; fresh directory, saved/unsaved states separate; retain request_id|`issue_execution`|
|Inspect paused handoff|`handoff inspect REQUEST-ID`|Owner; saved/unsaved conflict phases and preserved bytes|`inspect_handoff`|
|Resolve handoff|`handoff resolve REQUEST-ID PATH --phase saved\|unsaved --choose refreshed\|captured`|Owner; repeat original issuance after resolution|`resolve_handoff`|
|Supply handoff content|Same resolve command with `--from-file FILE` or `--delete` instead of choose|Namespace groups require whole side/deletion|`resolve_handoff_file`, `resolve_handoff`|

Issue/replace accept `--scope-file`, `--executor`, `--provider`, `--model`; owner
`--saved-only` is for unavailable historical roots and retains only saved backup
progress. Creation also accepts scope/audit options. Initial task rules snapshot
the principal's rules; later project grants do not silently expand stored scopes.
Default inspect/save capabilities exclude undo, close and output edges; authorize
optional powers at every ceiling before using them. Format-3 close/combine retires
the execution; later worker access/replay is denied. Owner inspection recovers its
terminal outcome. Legacy upgrades require explicit session issuance.

Scope JSON has format=1, rules with path/effect/read/write, and operations using
inspect/save/undo/close/restore/artifact/export-git. Store records and canonical
identifiers are not scope-file input. See the actual command help for flags.

## Cancel an incomplete handoff

`handoff cancel ID` is owner-only and calls `Context::cancel_handoff` in
`engine/handoff_conflicts.rs`. It clears the pending issuance pointer while
retaining the handoff capture, source/destination directories and A's revocation.
`handoff inspect ID` returns `cancelled: true` and a next action to issue using a
new request ID. Completed issuance cannot be cancelled. Use this route to correct
saved-only/scope options; never mutate a persisted request's arguments in place.

`namespace_authorization::require_change` checks worker save/undo path changes
against effective scope boundaries. New undelivered prefixes require parent
namespace authority; descendant and portable-case boundaries are checked even
when no hidden entry exists. Existing exact-file edits remain allowed. Refresh
uses `Context::bound_work_locator` before capture; transactions check locators
before materialization and at publication. Close updates metadata only.

Scope/share paths use literal prefixes, not globs. `ntv share src --with PRINCIPAL
--read --write` authorizes the src subtree at project-policy level. A task/session
still needs its own matching ceiling; later project grants do not widen existing
scopes. Use `src`, not `src/**`. `read` JSON content is `bytes_base64`; decode it
before comparing source bytes. These clarifications follow the real worker and
skill forward-use trials.

## Local release installation

`ntv-setup --project PATH` or `ntv-setup --install-only` installs an explicitly
trusted offline package. The developer `scripts/install_local.py --package PATH`
wrapper executes this same installer in install-only JSON mode; the old `--binary`
entrypoint is retired. See [setup.md](setup.md) for flags, authority, phases and recovery.
Core functions: `ntv_setup::run::execute`, `preflight::{check,installation,binding}`,
`Installation::{prepare,verify,verify_package,activate}`, `request::{load,save}`,
`ntv_core::start_bound`, `start_recovery_check`, and `start_check`. The initializer
uses `engine::bootstrap::finish_bootstrap` and `setup_paths::SafeDir` to retain
validated directory identities through publication.

Doctor's `READY` applies to its named check. `NOT_RUN` verification and restricted
global recovery remain untested. Pending recovery returns exit 5 without applying
it; 0.6.0 owner `resume` completes the prepared operation with existing authority. Older clients may resume during `status`.
`INVALID_BINDING` includes checking the original `NTV_DATA_DIR`, registered directory
and owner recovery route. Never edit a locator to silence a diagnostic.

Adoption execution uses the [execution contract](../../../docs/adoption-execution.md):
exit 2 invalid arguments, exit 4 stale plan/bindings, exit 5 `BUSY` or pending
recovery, and exit 1 integrity/request/path/authority refusal. Copy/store/data
ancestry is checked without following links. A successful retry returns identical
JSON and never captures later edits. No other command may resume its receipt.

In 0.4.1, adoption exclusions may name an exact symlink leaf without following
it (`start_options::adoption_exclusions`, `adopt_scan::scan`). Symlink ancestors,
unexcluded links, reserved metadata and special-file capture remain refused.
Execution still verifies complete preservation including literal link targets.
Ordinary `start` keeps its existing symlink-exclusion refusal.

## Selective in-place recovery (0.5.0)

| Action | CLI and authority | Results and implementation |
|---|---|---|
| Preview selected recovery | `restore STATE --in-place --path PATH... --preview`; owner only, no request/expectation | `plan`, `paths`, content `changes`, `saved_changes`, `preserved_unsaved`, `version`; `engine::selective_preview::selective_preview`, `Context::prepare_selected` |
| Apply exact recovery | Same state/paths, `--plan TOKEN`; owner, request UUID allocated if absent, optional expected version | `changed`, `in_place`, `version`, `request_id`; `Context::{discover_selected,restore_selected}`, `selective_apply::{apply_selected,finish_selected}`, `Context::precheck_materialization` (obstruction refused before the safety save) |
| Undo latest selected recovery | `undo`; owner; UUID allocated if absent | Selected inverse with safety capture; unrelated dirt stays unsaved; `Context::undo`, `navigation_apply`, `selective_records` |

Invalid syntax exits 2; unsafe/excluded/denied/archived paths exit 1; stale plans
exit 4; pending recovery exits 5. Preview never resumes recovery. Apply and undo
use exact request replay, frozen materialization and retained preparation after
safety capture. Existing output restore retains its serialized request arguments.
Old clients verify format-4 data but use whole-state undo. See the
[workflow](selective-recovery.md) and [contract](../../../docs/selective-recovery.md).

## Development reliability implementation

Require corresponding interface features; [workflow](reliability.md),
[contract](../../../docs/reliability.md). `save` adds `unchanged` alongside `changed`,
request/version results. An unchanged receipt advances audit metadata without a new
saved head or logical step (`Context::save_unchanged`). `scan_tree_scoped` uses
`streaming::{open,copy,Fence}`, `CapturedBlob` and `Store::{install_captured,verified_reader,verified_blob_size}`.
`materialization::{apply,write_named,recheck}`, `materialization_temps::cleanup` and
`fsinstall::secure_install_stream` retain exact journal custody.
New capture reserves temporary prefixes; historical manifest validation does not.
`Context::export_git` uses `git_process::{git,run}` and `git_supervisor::{spawn,OwnedChild}`
for raw object/index verification, timeout/cancellation and unpublished-output retention.
`share` adds a human-only trusted-host/sandbox warning; JSON permissions stay unchanged.
Inspection discovery uses `Context::discover`; mutations use explicit
`Context::discover_mutation`. Both check fresh binding/authority before any recovery.
`backup --pre-upgrade` also refuses prepared recovery in this candidate.

New temporary custody: `temporary_custody::register/check` binds journal plan,
view directory and exact created file identity. `materialization_temps::cleanup`
checks this identity for new namespace protocols before cleanup. Legacy journals
retain prior exact-name/content-prefix behavior. `Context::scan_view_mutation_readonly`
preflights all mutation obstructions without staging; worker failures are opaque.
