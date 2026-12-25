//! `ntv work run NAME -- COMMAND`: run a command sandboxed in its work
//! directory, then (with --save, after success) save what it changed as the
//! work. The command's exit status is passed through.
use crate::output::{Output, escaped};
use crate::work_args::RunOptions;
use ntv_core::sandbox::{self, RunRequest};
use ntv_core::{Context, Error};
use serde_json::json;
use std::io::Write;
use std::path::Path;

pub fn run(cwd: &Path, options: &RunOptions, json_mode: bool) -> ntv_core::Result<u8> {
    // Closed standard streams are filled first, so no descriptor NTV opens
    // (the run lock, the ruleset, grants) can take their numbers.
    let closed = sandbox::fill_standard_streams()?;
    // Checked before anything runs, as `save` would after.
    if options.save.as_deref().is_some_and(|s| s.trim().is_empty()) {
        return Err(Error::Message("a save description is required".into()));
    }
    // With --save, Inspect and Save are checked together before anything
    // runs (NTV-018): a work missing either is refused the same way whatever
    // the owner store's recovery state, and never runs a command whose save
    // would be refused.
    let needed = if options.save.is_some() {
        "work-run-save"
    } else {
        "work-run"
    };
    let resolve = || -> ntv_core::Result<_> {
        let c = Context::discover_for(cwd, needed)?;
        let _guard = c.read_guard()?;
        c.run_target(&options.name)
    };
    // Lock the work, then resolve it again: the second result, taken while
    // no other run can start, is the one used.
    let first = resolve()?;
    #[cfg(debug_assertions)]
    test_pause_before_lock()?;
    let one_run = sandbox::hold_work(&first.directory)?;
    let mut target = resolve()?;
    if target.directory != first.directory {
        return Err(Error::Busy);
    }
    let (program, args) = options
        .command
        .split_first()
        .ok_or_else(|| Error::Message("name the command to run after --".into()))?;
    // With --mcp the broker starts once the private TMPDIR exists (its
    // socket lives there) and before the command does.
    let protected = std::mem::take(&mut target.protected);
    let broker = std::cell::RefCell::new(None);
    let start = |temporary: &Path| -> ntv_core::Result<()> {
        *broker.borrow_mut() = Some(start_broker(&target, temporary)?);
        Ok(())
    };
    let request = RunRequest {
        work: &target.directory,
        read: &options.read,
        write: &options.write,
        program,
        args,
        cwd,
        stdout_to_stderr: json_mode,
        lock: std::os::fd::AsRawFd::as_raw_fd(&one_run),
        broker: options.mcp.then_some(&start as sandbox::BrokerStart<'_>),
    };
    let ran = sandbox::run(&request, protected);
    // The command and everything it started have ended: close the broker
    // (after a call in progress) before the link check and any save.
    let served = broker.take().map(crate::mcp_broker::Broker::finish);
    if let Some(served) = &served {
        target.locator = served.locator.clone();
    }
    let result =
        ran.and_then(|report| finish(options, json_mode, closed, &target, report, served.as_ref()));
    // A failure after the command started whose result goes nowhere (closed or
    // /dev/null JSON output) is still announced on stderr.
    if let Err(e) = &result
        && json_mode
        && closed[1]
        && crate::run_errors::ran(e)
    {
        let _ = writeln!(
            std::io::stderr(),
            "ntv: the command ran; its result could not be delivered: {e}"
        );
    }
    result
}

/// The broker for `--mcp`, listening in the run's private TMPDIR.
fn start_broker(
    target: &ntv_core::RunTarget,
    temporary: &Path,
) -> ntv_core::Result<crate::mcp_broker::Broker> {
    let unavailable =
        |e: std::io::Error| Error::SandboxUnavailable(format!("cannot start the MCP broker: {e}"));
    let socket =
        std::os::unix::net::UnixListener::bind(ntv_core::mcp_channel::socket_path(temporary))
            .map_err(unavailable)?;
    crate::mcp_broker::Broker::start(
        socket,
        &target.name,
        target.directory.clone(),
        target.view,
        target.store.clone(),
        target.locator.clone(),
    )
    .map_err(unavailable)
}

/// After the command: check the link, save if asked, report.
fn finish(
    options: &RunOptions,
    json_mode: bool,
    closed: [bool; 3],
    target: &ntv_core::RunTarget,
    report: sandbox::RunReport,
    served: Option<&crate::mcp_broker::Served>,
) -> ntv_core::Result<u8> {
    let dir = &target.directory;
    let shown = escaped(&dir.display().to_string());
    let ended = match report.signal {
        _ if report.exit_code == 0 => "The command finished.".to_string(),
        Some(signal) => format!("The command was stopped by signal {signal}."),
        None => format!("The command ended with exit status {}.", report.exit_code),
    };
    // Failures below still report a temporary directory left behind.
    let left = report.temporary_left.clone();
    let ended = match &report.temporary_left {
        Some(left) => format!(
            "{ended} Its temporary directory could not be removed: {}.",
            escaped(&left.display().to_string())
        ),
        None => ended,
    };
    // The command could write its directory's .ntv link; never save through
    // a link that changed while it ran.
    let locator = dir.join(".ntv");
    let unchanged = served.is_none_or(|s| !s.poisoned)
        && std::fs::symlink_metadata(&locator).is_ok_and(|m| m.file_type().is_file())
        && std::fs::read(&locator).is_ok_and(|bytes| bytes == target.locator);
    if !unchanged {
        let why = if served.is_some_and(|s| s.poisoned) {
            "The work directory's .ntv link could not be confirmed after an MCP call."
        } else {
            "It changed the work directory's .ntv link."
        };
        return Err(Error::RanNotSaved(format!("{ended} {why}"), left.clone()));
    }
    // Built fallibly: the command already ran, so a failure here must say so.
    let sandbox_value = serde_json::to_value(&report)
        .map_err(|e| Error::RanNotSaved(format!("{ended} Reporting failed: {e}."), left.clone()))?;
    let mut data = json!({"work": target.name, "directory": dir.to_string_lossy(),
        "exit_code": report.exit_code, "signal": report.signal,
        "saved": false, "changed": null, "save_skipped": null, "sandbox": sandbox_value});
    if let Some(served) = served {
        data["mcp"] = json!({"connections": served.connections, "calls": served.calls});
    }
    let mut text = vec![ended.clone()];
    match &options.save {
        Some(intent) if report.exit_code == 0 => {
            let saved = save_after(dir, intent, program(options)).map_err(|e| match e {
                // Interrupted after it may have been recorded: never claim
                // that nothing was saved.
                Error::RecoveryPending => Error::RanSaveIncomplete(ended.clone(), left.clone()),
                e => Error::RanNotSaved(format!("{ended} Saving failed: {e}."), left.clone()),
            })?;
            let (saved, version) = saved;
            data["saved"] = json!(saved.changed > 0);
            data["changed"] = json!(saved.changed);
            data["version"] = json!(version);
            if version.is_none() {
                text.push("Saved, but its new version could not be read; check ntv status there.".into());
            }
            text.push(if saved.changed == 0 {
                "Nothing changed, so nothing new was saved.".into()
            } else {
                format!(
                    "Saved its {} file change(s) in the work as: {}\nReview: ntv diff --work {name}   Combine: ntv work combine {name}",
                    saved.changed,
                    escaped(intent),
                    name = escaped(&target.name)
                )
            });
        }
        Some(_) => {
            data["save_skipped"] = json!("command_failed");
            text.push(format!(
                "Nothing was saved because it did not succeed. Its changes are unsaved in:\n  {shown}"
            ));
        }
        None => text.push(format!(
            "Its changes are unsaved in the work directory:\n  {shown}\nSave them there with ntv save \"what works\", or add --save next time."
        )),
    }
    let saved = data["saved"].as_bool() == Some(true);
    let o = Output::done(data, text.join("\n"));
    // The command ran (and maybe saved): a failure to report that must not
    // turn into an ordinary failure a caller would retry.
    let delivered = if json_mode && closed[1] {
        Err(Error::Message(
            "standard output was closed or /dev/null".into(),
        ))
    } else if json_mode {
        serde_json::to_string(&o.receipt("work-run"))
            .map_err(ntv_core::Error::from)
            .and_then(|json| {
                let mut out = std::io::stdout().lock();
                writeln!(out, "{json}")
                    .and_then(|()| out.flush())
                    .map_err(Into::into)
            })
    } else {
        // Standard output belongs to the command; NTV reports on stderr.
        let mut err = std::io::stderr().lock();
        o.text
            .iter()
            .try_for_each(|line| writeln!(err, "{line}"))
            .map_err(Into::into)
    };
    if let Err(e) = delivered {
        let what = if saved {
            "ran and its changes were saved"
        } else {
            "ran"
        };
        // Best effort: if stderr fails too, the exit status still carries it.
        let _ = writeln!(
            std::io::stderr(),
            "ntv: the command {what}, but the result could not be written: {e}"
        );
    }
    Ok(u8::try_from(report.exit_code).unwrap_or(1))
}

/// The ordinary work save, in the work directory, with the work's authority.
/// Once the save succeeded, failing to read the new version only leaves the
/// version out: the save is never reported as missing.
fn save_after(
    dir: &Path,
    intent: &str,
    program: Option<String>,
) -> ntv_core::Result<(ntv_core::SaveResult, Option<String>)> {
    let mut c = Context::discover_mutation_for(dir, "save")?;
    c.authorize_command("save")?;
    let _guard = c.read_guard()?;
    let evidence = ntv_core::SaveEvidence {
        paths: Vec::new(),
        program,
        ..Default::default()
    };
    let (saved, _) = c.save_with(intent, evidence)?;
    #[cfg(debug_assertions)]
    if std::env::var_os("NTV_TEST_VERSION_FAIL").is_some() {
        return Ok((saved, None));
    }
    Ok((saved, c.version_token().ok()))
}

/// The program the run started (its file name), recorded as a label.
fn program(options: &RunOptions) -> Option<String> {
    let first = Path::new(options.command.first()?);
    Some(first.file_name()?.to_string_lossy().into_owned())
}

/// Test hook (debug builds): pause between resolving the work and locking it.
#[cfg(debug_assertions)]
fn test_pause_before_lock() -> ntv_core::Result<()> {
    let (Some(ready), Some(resume)) = (
        std::env::var_os("NTV_TEST_RUN_READY_FILE"),
        std::env::var_os("NTV_TEST_RUN_RESUME_FILE"),
    ) else {
        return Ok(());
    };
    std::fs::write(&ready, b"resolved")?;
    while !Path::new(&resume).exists() {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    Ok(())
}
