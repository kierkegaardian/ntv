//! Before a mutation runs: preview-only undo/redo, the interrupted request to
//! finish, replay of a finished one, then preview-and-ask for a new change.
use crate::args::{Cli, Command};
use crate::confirm;
use crate::output::{self, Output};
use ntv_core::{Context, NavigationPreview};
use serde_json::json;

pub enum Next {
    /// Run the command (with the undo/redo preview the user accepted, if any).
    Run(Option<NavigationPreview>),
    /// Already answered: print nothing more and exit with this code.
    Exit(u8),
}

pub fn prepare(c: &Context, cli: &mut Cli, allocated: bool) -> ntv_core::Result<Next> {
    let redo = matches!(cli.command, Command::Redo { .. });
    if let Command::Undo { confirm } | Command::Redo { confirm } = &cli.command
        && confirm.preview
    {
        let p = c.navigation_preview(redo)?;
        let o = Output::done(
            serde_json::to_value(&p)?,
            confirm::navigation_text(&p, redo),
        );
        return output::print(&o.receipt(cli.command.name()), &o.text, None, cli.json)
            .map(Next::Exit);
    }
    // Recorded before any plan is filled in, so a confirmed restore that is
    // interrupted matches when the same command is run again.
    let arguments =
        json!({"command":cli.command.recorded()?,"expected_version":cli.expected_version});
    let mut resumed = false;
    let interrupted = match allocated {
        true => match c.resumable_request(cli.command.name(), &arguments)? {
            Some(id) => Some(id),
            None => crate::session_actions::pending_access_request(c, &cli.command)?,
        },
        false => None,
    };
    if let Some(id) = interrupted {
        cli.request_id = Some(id);
        resumed = true;
        if !cli.json {
            let what = cli.command.name().replace("session_", "access ");
            output::tell(&format!("Finishing the interrupted {what} first."));
        }
    }
    if let Some(id) = cli.request_id
        && let Some(receipt) = c.request(cli.command.name(), id, &arguments)?
    {
        return output::print(
            &receipt,
            &["This request already finished; showing its recorded result.".into()],
            None,
            cli.json,
        )
        .map(Next::Exit);
    }
    // An explicit original ID can also name a request that already progressed.
    resumed |= cli.request_id.is_some() && c.request_in_progress()?;
    // Preview and ask only for a new change; an interrupted one was confirmed
    // and finishes from its retained plan, without resolving the save again.
    let mut accepted = None;
    match &mut cli.command {
        Command::Undo { confirm } | Command::Redo { confirm }
            if !cli.json && !confirm.yes && !resumed =>
        {
            match confirm::navigation(c, redo)? {
                Ok(p) => accepted = Some(p),
                Err(code) => return Ok(Next::Exit(code)),
            }
        }
        Command::Restore { options } if options.needs_confirmation() && !resumed => {
            if let Err(code) = confirm::restore(c, options)? {
                return Ok(Next::Exit(code));
            }
        }
        Command::Reviewed { action }
            if !cli.json && action.confirm().is_some_and(|x| !x.yes && !x.preview) && !resumed =>
        {
            if let Err(code) = confirm::review(c, action)? {
                return Ok(Next::Exit(code));
            }
        }
        _ => {}
    }
    if allocated
        && cli.verbose
        && let Some(id) = cli.request_id
    {
        // Before running, as 0.6.4 always did: if the outcome is unclear (the
        // process was killed), repeating with this ID is exactly-once.
        output::tell(&format!(
            "Request ID: {id} (if unsure whether it finished, repeat with --request-id)"
        ));
    }
    Ok(Next::Run(accepted))
}
