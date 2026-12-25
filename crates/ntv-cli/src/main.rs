mod actions;
mod admin_args;
mod adoption;
mod archive_actions;
mod archive_args;
mod args;
mod check_actions;
mod checks;
mod command_meta;
mod confirm;
mod dispatch;
mod error_codes;
mod find_break;
mod habits;
mod help;
mod help_args;
mod help_text;
mod here;
mod history_args;
mod interface;
mod legacy_work;
mod mcp;
mod mcp_args;
mod mcp_broker;
mod mcp_call;
#[cfg(test)]
mod mcp_protocol_tests;
mod mcp_relay;
mod mcp_review;
mod mcp_schemas;
#[cfg(test)]
mod mcp_tests;
mod mcp_tools;
mod mcp_wire;
mod operational;
mod origins_view;
mod output;
mod private_actions;
mod projects;
mod read_actions;
mod recovery_actions;
mod request_flow;
mod restore_actions;
mod restore_args;
mod review_args;
mod review_preview;
#[cfg(test)]
mod review_tests;
mod review_view;
mod run_actions;
mod run_errors;
mod save_view;
mod saved_note;
mod say_actions;
mod session_actions;
mod session_args;
mod share;
mod start_links;
mod start_view;
mod status_view;
mod sync_actions;
mod sync_args;
mod work_args;

use args::{Cli, Command};
use clap::FromArgMatches;
use ntv_core::{Context, Error};
use output::Output;
use serde_json::json;
use std::process::ExitCode;

fn main() -> ExitCode {
    let raw = legacy_work::rewrite(std::env::args_os().collect());
    let json_mode = raw
        .iter()
        .take_while(|a| a.as_os_str() != "--")
        .any(|a| a.as_os_str() == "--json");
    let parsed = help::command()
        .try_get_matches_from(&raw)
        .and_then(|m| Cli::from_arg_matches(&m));
    let mut cli = match parsed {
        Ok(c) => c,
        Err(e) => return ExitCode::from(habits::parse_failure(&e, &raw, json_mode)),
    };
    cli.command = std::mem::replace(&mut cli.command, Command::Status).normalize();
    if let Command::Mcp { connect } = cli.command {
        if let Some(message) = checks::invalid(&cli) {
            output::tell(&format!("ntv: {message}"));
            return ExitCode::from(2);
        }
        return ExitCode::from(mcp::main(connect));
    }
    ExitCode::from(dispatch::run(&mut cli, &dispatch::Scope::default()))
}

pub(crate) fn execute(
    cli: &mut Cli,
    allocated: bool,
    scope: &dispatch::Scope,
) -> ntv_core::Result<u8> {
    if let Command::Interface = cli.command {
        return interface::print(cli.json);
    }
    let cwd = match &scope.cwd {
        Some(cwd) => cwd.clone(),
        None => std::env::current_dir()?,
    };
    // Attachments name files as the caller sees them.
    if let Command::Save { evidence, .. } = &mut cli.command
        && !evidence.project_paths
    {
        for file in &mut evidence.attach {
            if file.is_relative() {
                *file = cwd.join(&*file);
            }
        }
    }
    if let Command::Resume { keep_edits } = cli.command {
        return recovery_actions::resume(&cwd, keep_edits, cli.json);
    }
    if let Command::Restore { options } = &cli.command
        && options.preview
    {
        return restore_actions::preview(&cwd, options, cli.json);
    }
    if let Command::Projects { data_directories } = &cli.command {
        return projects::run(&cwd, data_directories, cli.json);
    }
    if let Command::WorkRun { options } = &cli.command {
        return run_actions::run(&cwd, options, cli.json);
    }
    if let Command::Sync { sub, options } = &cli.command {
        return sync_actions::run(&cwd, options, sub.as_ref(), cli.json);
    }
    if let Command::FindBreak { worked_at, command } = &cli.command {
        return find_break::run(&cwd, worked_at.as_deref(), command, cli.json);
    }
    if let Command::Check { off, command } = &cli.command {
        return check_actions::run(&cwd, *off, command, cli.json);
    }
    if let Command::Doctor = cli.command {
        return interface::doctor(&cwd, cli.json);
    }
    if let Command::RehearseBackup { file, to } = &cli.command {
        let (r, _guard) =
            ntv_core::rehearse_backup(&cwd, file, to, cli.request_id.ok_or(Error::Unavailable)?)?;
        let text = format!(
            "Rehearsal restored and checked {} saved files ({} bytes).\nReport: {}\n{}",
            r.files,
            r.bytes,
            output::escaped(&to.join("REPORT.md").display().to_string()),
            r.limits
        );
        let o = Output::done(serde_json::to_value(r)?, text);
        return output::print(&o.receipt("rehearse-backup"), &o.text, None, cli.json);
    }
    if matches!(cli.command, Command::Adopt { .. }) {
        return adoption::run(&cwd, &cli.command, cli.request_id, cli.json);
    }
    if matches!(
        cli.command,
        Command::Usage | Command::CheckBackup { .. } | Command::BackupCoverage { .. }
    ) {
        return operational::run(&cwd, &cli.command, cli.json);
    }
    if !cli.command.mutates() && (cli.request_id.is_some() || cli.expected_version.is_some()) {
        return Err(Error::Message(
            "request identifiers and expected versions apply to mutations".into(),
        ));
    }
    // Check the calling view before any bootstrap replay or target-store access.
    // A restricted or failed binding cannot acquire owner recovery authority by
    // choosing an output directory or supplying its public project identifier.
    if matches!(
        cli.command,
        Command::RestoreBackup { .. } | Command::Recover { .. }
    ) {
        match Context::discover_mutation_for(&cwd, cli.command.name()) {
            Ok(c) if !c.is_owner() => return Err(Error::OwnerOnly),
            // A work view is denied before recovery state (NTV-018).
            Err(Error::OperationDenied) => return Err(Error::OwnerOnly),
            Ok(_) | Err(Error::NotStarted) => {}
            Err(e) => return Err(e),
        }
    }
    let bootstrap = match &cli.command {
        Command::Start { store, exclusions } => Some(start_view::run(
            &cwd,
            store.as_deref(),
            exclusions,
            cli.request_id,
            cli.json,
        )?),
        Command::RestoreBackup { bundle, store } => {
            let project_id = ntv_core::restore_backup_requested(bundle, store, cli.request_id)?;
            // Recovery finds a project by its ID. Give the command only when
            // that ID leads to the store just restored, not to another one.
            let selected = ntv_core::registry_selects(project_id, store);
            let next = if matches!(selected, Ok(true)) {
                format!(
                    "With the same NTV data directory, recover the files with:\n  ntv admin recover {project_id} --to NEW_DIR\nReplace NEW_DIR with a new directory for the recovered files."
                )
            } else if selected.is_ok() {
                "This computer already has that project in another history store, so ntv admin recover would use that one, not this backup. To get files from this backup, restore it again with NTV_DATA_DIR set to a new, empty directory and --store set to a new location.".to_owned()
            } else {
                "The restore is complete, but NTV could not check which history store this project ID leads to here. Run ntv admin projects before using ntv admin recover.".to_owned()
            };
            Some(Output::done(
                json!({"restored":true,"project_id":project_id,"recoverable_by_id":selected.unwrap_or(false)}),
                format!(
                    "Restored the backup into the new history store. Project ID: {project_id}.\n{next}"
                ),
            ))
        }
        Command::Recover { project_id, to } => {
            ntv_core::recover_project_requested(*project_id, to, cli.request_id)?;
            Some(Output::done(
                json!({"destination":to}),
                "Recovered the project into the new directory.",
            ))
        }
        _ => None,
    };
    if let Some(o) = bootstrap {
        return output::print(
            &o.receipt(cli.command.name()),
            &o.text,
            o.raw.as_deref(),
            cli.json,
        );
    }
    let fit = match scope.pin {
        Some(_) => None,
        None => match check_actions::before_combine(&cwd, cli)? {
            check_actions::Before::GoOn(fit) => fit,
            check_actions::Before::Exit(code) => return Ok(code),
        },
    };
    // What the others said is brought in before it is shown.
    let heard = match cli.command {
        Command::Say { text: None } => say_actions::exchange(&cwd, scope),
        _ => None,
    };
    let mut c = if let Some(view) = scope.pin {
        Context::discover_pinned_for(
            &cwd,
            view,
            cli.command.mutates(),
            scope.link.as_deref(),
            cli.command.name(),
        )?
    } else if let Command::Upgrade { store: Some(store) } = &cli.command {
        match Context::discover_mutation_for(&cwd, cli.command.name()) {
            Ok(current) if !current.is_owner() => return Err(Error::OwnerOnly),
            Err(Error::OperationDenied) => return Err(Error::OwnerOnly),
            Ok(_) | Err(Error::NotStarted) => {}
            Err(error) => return Err(error),
        }
        Context::owner_for_upgrade(store)?
    } else if matches!(cli.command, Command::ArchiveDeleteCancel) {
        Context::discover_archive_cancel(&cwd)?
    } else if matches!(&cli.command, Command::Restore { options } if options.in_place) {
        Context::discover_selected(&cwd)?
    } else if cli.command.mutates() {
        Context::discover_mutation_for(&cwd, cli.command.name())?
    } else {
        Context::discover_for(&cwd, cli.command.name())?
    };
    c.authorize_command(cli.command.name())?;
    let tried = fit;
    if let Some(fit) = fit {
        c.combine_only(fit);
    }
    // Keep request acceptance, replay and stdout disclosure serialized with
    // revocation. Nested library operations reuse this Store's held lock.
    let command_guard = c.read_guard()?;
    if let Command::Backup {
        output,
        pre_upgrade: true,
    } = &cli.command
    {
        c.backup(output)?;
        let o = Output::done(
            json!({"destination":output,"pre_upgrade":true}),
            "Copied the checked history. Unsaved edits here are not in it; copy them separately.",
        );
        return output::print(&o.receipt("backup"), &o.text, None, cli.json);
    }
    if let Command::ArchiveRun { grant } = &cli.command {
        c.archive_check_grant(*grant)?;
    }
    save_view::describe(&c, &mut cli.command)?;
    let heading = read_actions::bare_diff(&c, &mut cli.command, cli.json)?;
    let accepted = match request_flow::prepare(&c, cli, allocated)? {
        request_flow::Next::Run(accepted) => accepted,
        request_flow::Next::Exit(code) => return Ok(code),
    };
    if let Some(v) = &cli.expected_version {
        c.expect_version(v);
    }
    // An upgrade says for itself what it did.
    let shares = scope.pin.is_none()
        && c.is_owner()
        && cli.command.mutates()
        && !matches!(cli.command, Command::Upgrade { .. });
    let head = match shares {
        true => Some(c.newest()?),
        false => None,
    };
    let o = match actions::run(&mut c, &cli.command, accepted.as_ref()) {
        Ok(mut o) => {
            o.text.splice(0..0, heading);
            o
        }
        Err(Error::RequestReplayed) => {
            let receipt = c
                .request_result()
                .map_err(ran)?
                .ok_or(Error::RecoveryPending)?;
            return output::print(
                &receipt,
                &["This request already finished; showing its recorded result.".into()],
                None,
                cli.json,
            );
        }
        // Its record tells whether the change was made before this went wrong.
        Err(e @ (Error::Io(_) | Error::Json(_)))
            if cli.command.mutates() && !matches!(c.request_result(), Ok(None)) =>
        {
            return Err(ran(e));
        }
        Err(e) => return Err(e),
    };
    let mut receipt = receipt(&c, cli, &o)?;
    // Read and search answer from the last save; say so when the files here differ.
    let note = (!cli.json)
        .then(|| saved_note::note(&c, &cli.command))
        .flatten();
    let changed = head.is_some_and(|before| c.newest().is_ok_and(|now| now != before));
    if changed {
        // This can take long: a person first sees that the change is made,
        // and nobody waits for the history meanwhile.
        drop(command_guard);
        drop(c);
        if !cli.json {
            output::print(&receipt, &o.text, None, false)?;
        }
        // What was tried before it went in has been told.
        let wanted = share::Wanted {
            check: tried.is_none() && !cli.command.no_check(),
            sync: !cli.no_sync,
        };
        let after = share::after_change(&cwd, &wanted, cli.json);
        for (key, value) in [("check", after.check), ("sync", after.sync)] {
            if let Some(value) = value {
                receipt.data[key] = value;
            }
        }
        if let Some(messages) = after.messages {
            receipt.data["messages"] = messages;
        }
        if let Some(version) = after.version {
            receipt.data["version"] = json!(version);
        }
        return output::print(&receipt, &after.text, None, cli.json);
    }
    let marked = shares && !cli.no_sync && private_actions::marked(&cli.command, &receipt.data);
    if marked {
        drop(command_guard);
        drop(c);
        let mut text = o.text;
        text.extend(share::pass_on(&cwd, &mut receipt.data));
        return output::print(&receipt, &text, None, cli.json);
    }
    if let Command::Say { text } = &cli.command {
        drop(command_guard);
        let went = match text {
            Some(_) => say_actions::exchange(&cwd, scope),
            None => heard,
        };
        let text = say_actions::told(o.text, text.is_some(), went, &mut receipt.data);
        return output::print(&receipt, &text, None, cli.json);
    }
    let code = output::print(&receipt, &o.text, o.raw.as_deref(), cli.json)?;
    if let Some(note) = note {
        output::tell(&note);
    }
    Ok(code)
}

/// The recorded result of a command that has run.
fn receipt(c: &Context, cli: &Cli, o: &Output) -> ntv_core::Result<ntv_core::RequestReceipt> {
    let pending = o.data.get("handoff_pending").and_then(|v| v.as_bool()) == Some(true);
    if cli.request_id.is_some() && !pending {
        return c
            .finish_noop_request(o.data.clone(), o.outcome)?
            .ok_or(Error::RecoveryPending);
    }
    let mut receipt = o.receipt(cli.command.name());
    receipt.data["version"] = json!(match c.version_token() {
        Err(e) if cli.command.mutates() => return Err(ran(e)),
        version => version?,
    });
    Ok(receipt)
}

/// A failure after the change was made must not read as a failed change. One
/// that asks for recovery, or to wait, already says what to do.
pub(crate) fn ran(error: Error) -> Error {
    match error {
        Error::RecoveryPending | Error::Busy | Error::NotShown(_) => error,
        other => Error::NotShown(Box::new(other)),
    }
}
