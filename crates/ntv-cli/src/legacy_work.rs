//! `ntv work INTENT --with NAME` (0.6.4 form) keeps its meaning when INTENT is
//! also a `work` subcommand name (`ntv work list --with bot`): such argument
//! lists are rewritten to `ntv work new INTENT --with NAME` before parsing.
use std::ffi::OsString;

const SUBCOMMANDS: &[&str] = &[
    "new",
    "list",
    "show",
    "combine",
    "resolve",
    "refresh",
    "close",
    "share",
    "scope",
    "capabilities",
    "access",
    "session",
    "handoff",
    "run",
    "help",
];
/// Options that take a separate value (global and legacy `work` options).
const VALUED: &[&str] = &[
    "--with",
    "--name",
    "--scope-file",
    "--executor",
    "--provider",
    "--model",
    "--expected-version",
    "--request-id",
];
const GLOBAL_FLAGS: &[&str] = &["--json", "--verbose"];

/// Index of the subcommand token: the first argument that is not a global option.
pub(crate) fn command_index(args: &[OsString]) -> Option<usize> {
    let mut i = 1;
    while i < args.len() {
        let a = args[i].to_str()?;
        if GLOBAL_FLAGS.contains(&a) {
            i += 1;
        } else if VALUED.contains(&a) {
            i += 2;
        } else if a.starts_with("--") && a.contains('=') {
            i += 1;
        } else {
            return Some(i);
        }
    }
    None
}

/// Rewrite a legacy `work` creation whose intent collides with a subcommand.
pub fn rewrite(mut args: Vec<OsString>) -> Vec<OsString> {
    let Some(work) = command_index(&args) else {
        return args;
    };
    if args[work] != "work" {
        return args;
    }
    let Some(intent) = args.get(work + 1).and_then(|a| a.to_str()) else {
        return args;
    };
    if !SUBCOMMANDS.contains(&intent) {
        return args;
    }
    // Legacy shape: `--with` given and no positional argument after the intent.
    let (mut with, mut positional) = (false, false);
    let mut i = work + 2;
    while i < args.len() {
        // A non-UTF-8 argument is positional data (never an option name).
        let a = args[i].to_str().unwrap_or("");
        if a == "--" {
            positional |= i + 1 < args.len();
            break;
        } else if VALUED.contains(&a) {
            with |= a == "--with";
            i += 2;
            continue;
        } else if a.starts_with("--with=") {
            with = true;
        } else if !a.starts_with('-') {
            positional = true;
        }
        i += 1;
    }
    if with && !positional {
        args.insert(work + 1, OsString::from("new"));
    }
    args
}

#[cfg(test)]
mod tests {
    use super::rewrite;
    use std::ffi::OsString;

    fn run(line: &str) -> String {
        let args: Vec<OsString> = line.split(' ').map(OsString::from).collect();
        rewrite(args)
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn legacy_intents_named_like_subcommands_keep_their_meaning() {
        for name in super::SUBCOMMANDS {
            assert_eq!(
                run(&format!("ntv work {name} --with bot")),
                format!("ntv work new {name} --with bot")
            );
            assert_eq!(
                run(&format!("ntv --json work {name} --name t --with=bot")),
                format!("ntv --json work new {name} --name t --with=bot")
            );
        }
    }

    #[test]
    fn new_forms_are_left_alone() {
        for line in [
            "ntv work new list --with bot",
            "ntv work share src --with bot --read",
            "ntv work list",
            "ntv work show list",
            "ntv work fix-parser --with bot",
            "ntv --request-id x work list --json",
            "ntv status --with bot",
        ] {
            assert_eq!(run(line), line);
        }
    }
}
