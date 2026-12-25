//! A command name NTV does not have, typed out of habit from another
//! versioning tool: say which NTV command does that job instead of only
//! "unrecognized subcommand". Guidance only; nothing runs.

/// (words people type, what to do instead, one line of why).
#[rustfmt::skip]
const HABITS: &[(&[&str], &str, &str)] = &[
    (&["commit", "ci", "checkpoint", "snapshot"],
     "To save your work: ntv save \"what works now\"",
     "One save keeps every changed file; there is nothing to stage first."),
    (&["add", "stage"],
     "Nothing to add: ntv save \"what works now\" keeps every changed file.",
     "To leave generated files out of saves: ntv ignore PATH"),
    (&["init", "track", "protect", "begin", "new"],
     "To start protecting this directory: ntv start",
     "It saves the files here as the starting point."),
    (&["log", "saves", "reflog", "timeline"],
     "To list your saves: ntv history",
     "Filter with --text WORDS or --path FILE."),
    (&["st", "stat", "info", "changes"],
     "To see where you are: ntv status",
     "It shows the last save and what has changed since."),
    (&["show", "cat", "view"],
     "To print a file from an earlier save: ntv read FILE --at SAVE",
     "To see what changed between two saves: ntv diff --from EARLIER --to LATER"),
    (&["checkout", "reset", "revert", "stash", "back", "rollback", "discard"],
     "To go back one step: ntv undo",
     "To bring back one file from an earlier save: ntv restore SAVE --path FILE. Both show what will change and ask first; nothing is lost."),
    (&["branch", "switch", "merge", "rebase", "cherry-pick", "worktree"],
     "NTV has no branches. Save, try the idea, and run ntv undo if it does not work out.",
     "To copy an earlier save into a separate directory: ntv restore SAVE --to NEW_DIR"),
    (&["push", "pull", "fetch", "clone", "remote"],
     "Nothing to push or pull: once a project is shared, ntv save sends your save and brings in the others'.",
     "To share it the first time: ntv sync --to HOST:FOLDER. To get it on another computer: ntv sync get HOST:FOLDER NEW_DIR. For Git users: ntv export-git NEW_DIR"),
    (&["secret", "secrets", "env", "dotenv", "vault"],
     "To keep a file with secrets on this computer only: ntv private PATH",
     "NTV does that by itself for new files such as .env; ntv private lists them."),
    (&["blame", "annotate", "who"],
     "To see which save each line came from: ntv read FILE --saves",
     "To list the saves that changed a file: ntv history --path FILE"),
    (&["bisect"],
     "To find the save that broke something: ntv find-break -- YOUR_TEST_COMMAND",
     "It runs the test on earlier saves, in a private copy; your files are not touched."),
    (&["rm", "mv", "delete", "remove", "rename", "move"],
     "Delete, move or rename files the ordinary way, then: ntv save \"what works now\"",
     "NTV notices on its own; ntv status shows what changed."),
    (&["tag", "label", "name"],
     "A save's description is its name: ntv restore \"words from the description\" --path FILE",
     "ntv history shows each save's number (#N), which works too."),
    (&["grep", "find"],
     "To search saved files for text: ntv search TEXT",
     "To find a save by its description: ntv history --text WORDS"),
    (&["ls", "files", "tree"],
     "To list saved files: ntv list",
     "ntv status shows what changed since the last save."),
    (&["clean", "gc", "prune"],
     "NTV never deletes saved work on its own, so there is nothing to clean.",
     "To leave generated files out of saves: ntv ignore PATH"),
    (&["fsck"],
     "To check this directory: ntv doctor",
     "To re-read all saved history: ntv admin verify"),
    (&["test", "build", "verify-build", "actions", "pipeline"],
     "To have NTV tell whether the project works: ntv check -- YOUR_TEST_COMMAND",
     "From then on it runs after each save, and before agent work goes in."),
    (&["tell", "talk", "message", "chat", "comment", "discuss", "ask", "pr", "issue"],
     "To talk to everybody who works on this project: ntv say \"...\"",
     "To look at finished agent work: ntv review"),
    (&["unsave", "uncommit", "amend"],
     "To take back the last save: ntv undo",
     "Then change what you need and save again; the earlier save stays in history."),
    (&["ignored", "exclude", "untrack", "gitignore"],
     "To leave a file or folder out of saves: ntv ignore PATH",
     "ntv ignore --list shows what is left out."),
];

/// Guidance for `word` typed as the command, or `None` for an ordinary typo
/// (the parser's own "similar subcommand" tip handles those).
pub fn guidance(word: &str) -> Option<String> {
    let lower = word.to_lowercase();
    HABITS
        .iter()
        .find(|(words, _, _)| words.contains(&lower.as_str()))
        .map(|(_, instead, why)| {
            format!(
                "ntv: there is no `ntv {}` command.\n{instead}\n{why}\nAll commands: ntv --help",
                crate::output::escaped(word)
            )
        })
}

/// Report a command line that did not parse (or asked for help); returns
/// the exit status.
pub fn parse_failure(e: &clap::Error, raw: &[std::ffi::OsString], json_mode: bool) -> u8 {
    use clap::error::ErrorKind;
    use serde_json::{Value, json};
    use std::io::{self, Write};
    let success = matches!(e.kind(), ErrorKind::DisplayHelp | ErrorKind::DisplayVersion);
    let written = if json_mode {
        let reply = json!({"schema_version":1,"command":"parse","outcome":if success{"completed"}else{"failed"},"data":if success{json!({"help":e.to_string()})}else{Value::Null},"error":if success{Value::Null}else{json!({"code":"INVALID_ARGUMENTS","message":e.to_string(),"retryable":false,"next_action":"correct the command arguments"})}});
        crate::output::say(format!("{reply}\n").as_bytes())
    } else if let Some(text) = for_error(e, raw) {
        crate::output::tell(&text);
        Ok(())
    } else {
        crate::output::unless_closed(e.print().and_then(|()| io::stdout().flush()))
    };
    match written {
        _ if !success => 2,
        Ok(()) => 0,
        Err(e) => {
            crate::output::tell(&format!("ntv: this could not be written: {e}"));
            1
        }
    }
}

/// Guidance when the unknown command is a habit from another tool.
fn for_error(e: &clap::Error, raw: &[std::ffi::OsString]) -> Option<String> {
    use clap::error::{ContextKind, ContextValue, ErrorKind};
    if e.kind() != ErrorKind::InvalidSubcommand {
        return None;
    }
    let Some(ContextValue::String(word)) = e.get(ContextKind::InvalidSubcommand) else {
        return None;
    };
    // Only as the command itself, never as a word inside `ntv work ...`.
    let typed = raw.get(crate::legacy_work::command_index(raw)?)?.to_str()?;
    (typed == word).then(|| guidance(word)).flatten()
}

#[cfg(test)]
mod tests {
    use super::{HABITS, guidance};
    use clap::CommandFactory;

    #[test]
    fn habit_words_never_shadow_a_real_command() {
        let cmd = crate::args::Cli::command();
        for (words, _, _) in HABITS {
            for word in *words {
                assert!(
                    cmd.find_subcommand(word).is_none(),
                    "`{word}` is a real command"
                );
            }
        }
    }

    #[test]
    fn every_suggested_command_exists() {
        let cmd = crate::help::command();
        for (_, instead, why) in HABITS {
            for text in [instead, why] {
                for part in text.split("ntv ").skip(1) {
                    let name = part
                        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
                        .next()
                        .unwrap();
                    if name.is_empty() || name.starts_with('-') {
                        continue;
                    }
                    assert!(
                        cmd.find_subcommand(name).is_some(),
                        "`ntv {name}` in {text:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn git_words_get_the_ntv_command_and_typos_do_not() {
        let text = guidance("commit").unwrap();
        assert!(text.contains("ntv save"), "{text}");
        assert!(guidance("Log").unwrap().contains("ntv history"));
        assert!(guidance("sav").is_none());
        // A control character in the word is never printed raw.
        assert!(guidance("\u{1b}[31m").is_none());
    }
}
