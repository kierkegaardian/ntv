//! Argument checks made before any project or store is opened.
use crate::args::{Cli, Command};
use crate::session_args::SessionCommand;

/// A usage error message, or `None` when the flags fit the command.
pub fn invalid(cli: &Cli) -> Option<&'static str> {
    if cli.request_id.is_none() && matches!(cli.command, Command::RehearseBackup { .. }) {
        return Some(
            "rehearsal requires --request-id UUID: ntv --request-id UUID admin backup rehearse FILE --to NEW_DIR; keep the same UUID and arguments to retry",
        );
    }
    if let Command::Restore { options } = &cli.command {
        if options.in_place && options.paths.is_empty() {
            return Some(
                "choose the files to bring back with --path, or copy the whole save with --to DIR",
            );
        }
        if !options.valid(cli.json) {
            return Some(
                "with --json, restoring in place requires --preview, --plan TOKEN or --yes",
            );
        }
    }
    if let Command::Save {
        description: None, ..
    } = &cli.command
        && cli.json
    {
        return Some("with --json, describe the save: ntv --json save \"what works now\"");
    }
    // A retried request must name the same save; an automatic description
    // would be made again from whatever has changed by then.
    if let Command::Save {
        description: None, ..
    } = &cli.command
        && cli.request_id.is_some()
    {
        return Some("with --request-id, describe the save: ntv save \"what works now\"");
    }
    if let Command::Reviewed { action } = &cli.command
        && cli.json
        && action.confirm().is_some_and(|c| !c.yes && !c.preview)
    {
        return Some("with --json, review decisions require --preview or --yes");
    }
    if cli.request_id.is_none() && matches!(cli.command, Command::Adopt { preview: false, .. }) {
        return Some("this output operation requires --request-id UUID");
    }
    if (!cli.command.mutates() && (cli.request_id.is_some() || cli.expected_version.is_some()))
        || (cli.expected_version.is_some()
            && matches!(
                cli.command,
                Command::Start { .. }
                    | Command::Recover { .. }
                    | Command::RestoreBackup { .. }
                    | Command::Adopt { .. }
                    | Command::RehearseBackup { .. }
            ))
    {
        return Some(
            "--request-id and --expected-version apply only to changes in an existing project",
        );
    }
    None
}

/// Commands that get a request ID when none is given, so an interrupted run
/// can be finished by running it again.
pub fn allocates_request(cli: &Cli) -> bool {
    match &cli.command {
        Command::Restore { options } => options.in_place && !options.preview,
        Command::Undo { confirm } | Command::Redo { confirm } => !confirm.preview,
        Command::Session {
            command: SessionCommand::Issue { .. } | SessionCommand::Replace { .. },
        } => true,
        _ => false,
    }
}
