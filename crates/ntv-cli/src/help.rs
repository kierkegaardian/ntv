//! Applies help_text.rs/help_args.rs to the parser: one-line help on every
//! command, tiered top-level help, and hidden earlier names.
use crate::args::Cli;
use crate::help_text::{ABOUT, ALIASES, ARGS, EVERYDAY, MORE, SAVE_REFERENCES, TOOLS};
use clap::{Command, CommandFactory};

const EVERYWHERE: [&str; 5] = [
    "json",
    "expected_version",
    "request_id",
    "verbose",
    "no_sync",
];

fn at(cmd: Command, path: &str, f: &dyn Fn(Command) -> Command) -> Command {
    match path.split_once(' ') {
        _ if path.is_empty() => f(cmd),
        None => cmd.mut_subcommand(path, f),
        Some((head, rest)) => cmd.mut_subcommand(head, |c| at(c, rest, f)),
    }
}

fn arg_help(cmd: Command, table: &[(&str, &str, &'static str, Option<&'static str>)]) -> Command {
    table.iter().fold(cmd, |cmd, &(path, id, help, value)| {
        at(cmd, path, &|c| {
            c.mut_arg(id, |a| {
                let a = a.help(help);
                match value {
                    Some(v) => a.value_name(v),
                    None => a,
                }
            })
        })
    })
}

fn listing(cmd: &Command, title: &str, names: &[&str]) -> String {
    let mut text = format!("{title}:\n");
    for name in names {
        let about = cmd
            .find_subcommand(name)
            .and_then(|c| c.get_about())
            .map(ToString::to_string)
            .expect("every tiered command has one-line help (help_text.rs)");
        text.push_str(&format!("  {name:<11} {about}\n"));
    }
    text
}

/// The full parser with help applied; used for parsing and `interface`.
pub fn command() -> Command {
    let mut cmd = Cli::command();
    for &(path, about) in ABOUT {
        cmd = at(cmd, path, &|c| c.about(about));
    }
    for &(old, new) in ALIASES {
        let about = format!("Earlier name for `ntv {new}`");
        cmd = at(cmd, old, &|c| c.about(about.clone()).hide(true));
    }
    cmd = cmd.mut_subcommand("forget", |c| c.hide(true));
    cmd = arg_help(cmd, ARGS);
    cmd = arg_help(cmd, crate::help_args::ARGS);
    cmd = arg_help(cmd, crate::help_args::REVIEW);
    for &(path, id) in crate::help_args::HIDDEN {
        cmd = at(cmd, path, &|c| c.mut_arg(id, |a| a.hide(true)));
    }
    cmd = cmd.mut_subcommand("work", |c| c.override_usage("ntv work <COMMAND>"));
    cmd = cmd.mut_subcommand("review", |c| {
        c.override_usage("ntv review [NAME]\n       ntv review <COMMAND>")
    });
    cmd = cmd.mut_subcommand("ignore", |c| c.after_help(crate::help_text::IGNORE_AFTER));
    cmd = cmd.mut_subcommand("private", |c| c.after_help(crate::help_text::PRIVATE_AFTER));
    cmd = cmd.mut_subcommand("check", |c| c.after_help(crate::help_text::CHECK_AFTER));
    cmd = cmd.mut_subcommand("sync", |c| c.after_help(crate::help_text::SYNC_AFTER));
    cmd = cmd.mut_subcommand("find-break", |c| {
        c.after_help(crate::help_text::FIND_BREAK_AFTER)
    });
    cmd = at(cmd, "work run", &|c| {
        c.after_help(crate::help_text::RUN_AFTER)
    });
    cmd = at(cmd, "export-git", &|c| {
        c.after_help("The Git repository contains a snapshot of the current saved files.")
    });
    cmd = at(cmd, "backup", &|c| {
        c.after_help("The file holds the whole saved history, whatever its size, and takes about as much space. Unsaved changes are not in it. NTV 0.10.0 or newer reads it; without NTV, tar unpacks it.")
    });
    for path in ["admin backup rehearse", "rehearse-backup"] {
        cmd = at(cmd, path, &|c| {
            c.override_usage("ntv --request-id UUID admin backup rehearse FILE --to NEW_DIR")
                .after_help(
                    "Supply a UUID and keep it with the same arguments to retry a rehearsal.",
                )
        });
    }
    cmd = at(cmd, "admin backup restore", &|c| {
        c.after_help("For recovery from this backup, set NTV_DATA_DIR to a fresh data directory before restoring. Keep that setting for ntv admin recover.")
    });
    cmd = cmd.mut_subcommand("restore", |c| {
        c.mut_arg("state", |a| a.hide_default_value(true))
    });
    // Listed by hand in the top-level help; hidden in each command's own.
    let mut script = String::new();
    for id in EVERYWHERE {
        let arg = cmd
            .get_arguments()
            .find(|a| a.get_id() == id)
            .expect("script options are global arguments");
        let name = match arg.get_value_names() {
            Some(v) if arg.get_action().takes_values() => {
                format!("--{} <{}>", arg.get_long().unwrap_or(id), v[0])
            }
            _ => format!("--{}", arg.get_long().unwrap_or(id)),
        };
        let help = arg.get_help().map(ToString::to_string).unwrap_or_default();
        script.push_str(&format!("      {name:<29} {help}\n"));
        cmd = cmd.mut_arg(id, |a| a.hide(true));
    }
    let template = format!(
        "{{about-with-newline}}\n{{usage-heading}} {{usage}}\n\n{}\n{}\n{}\nOptions:\n{{options}}\n\nMostly for scripts and agents (these work with every command):\n{script}\nRefer to a save as {SAVE_REFERENCES}.\nRun `ntv COMMAND --help` for details.\n",
        listing(&cmd, "Everyday", EVERYDAY),
        listing(&cmd, "More", MORE),
        listing(&cmd, "Agent work and owner tools", TOOLS),
    );
    let mut cmd = cmd
        .about("Save, undo and restore your work by what it does")
        .help_template(template);
    note_script_options(&mut cmd);
    cmd
}

/// Options for scripts and agents work with every command but are listed
/// once, in `ntv --help`; each command's own help names them in one line.
fn note_script_options(cmd: &mut Command) {
    const NOTE: &str = "Scripts and agents: --json, --request-id, --expected-version, --verbose and --no-sync work here too (see ntv --help).";
    for sub in cmd.get_subcommands_mut() {
        let c = std::mem::take(sub);
        let after = match c.get_after_help() {
            Some(text) => format!("{text}\n\n{NOTE}"),
            None => NOTE.to_owned(),
        };
        let mut c = c.after_help(after);
        note_script_options(&mut c);
        *sub = c;
    }
}

#[cfg(test)]
mod tests {
    use clap::error::ErrorKind;

    fn paths(cmd: &clap::Command, prefix: &[String], out: &mut Vec<Vec<String>>) {
        for sub in cmd.get_subcommands() {
            let mut path = prefix.to_vec();
            path.push(sub.get_name().to_owned());
            paths(sub, &path, out);
            out.push(path);
        }
    }

    /// `--help` must print help on every command, never run it.
    #[test]
    fn help_is_help_on_every_command() {
        let mut all = Vec::new();
        paths(&super::command(), &[], &mut all);
        assert!(all.len() > 60, "{}", all.len());
        for path in all {
            for flag in ["--help", "-h"] {
                let mut line = vec!["ntv".to_owned()];
                line.extend(path.iter().cloned());
                line.push(flag.to_owned());
                let error = super::command()
                    .try_get_matches_from(&line)
                    .expect_err("help is reported as an error kind");
                assert_eq!(error.kind(), ErrorKind::DisplayHelp, "{line:?}");
            }
        }
    }

    #[test]
    fn script_options_are_listed_once_and_still_parse_everywhere() {
        let top = super::command().render_help().to_string();
        for option in [
            "--json",
            "--request-id <ID>",
            "--expected-version <VERSION>",
            "--verbose",
            "--no-sync",
        ] {
            assert_eq!(top.matches(option).count(), 1, "{option}\n{top}");
        }
        let mut cmd = super::command();
        cmd.build();
        let save = cmd
            .find_subcommand("save")
            .unwrap()
            .clone()
            .render_help()
            .to_string();
        assert!(!save.contains("--request-id <ID>"), "{save}");
        assert!(save.contains("Scripts and agents: --json"), "{save}");
        let id = "7f2c1f0e-52b4-4b53-9d1e-0a4b8a3a2a11";
        for line in [
            vec![
                "ntv",
                "save",
                "x",
                "--json",
                "--request-id",
                id,
                "--verbose",
            ],
            vec!["ntv", "--json", "--expected-version", "v", "save", "x"],
            vec!["ntv", "work", "list", "--json"],
        ] {
            assert!(
                super::command().try_get_matches_from(&line).is_ok(),
                "{line:?}"
            );
        }
    }
}
