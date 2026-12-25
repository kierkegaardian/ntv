//! A parsed command from argument checks to its one result: shared by the
//! command line (`main`) and MCP tool calls, so both take the same steps.
use crate::args::Cli;
use crate::output;
use ntv_core::Error;
use serde_json::json;
use std::path::PathBuf;
use uuid::Uuid;

/// Where a command runs. The command line uses the process's directory and
/// ordinary discovery; an MCP broker names the work directory and pins
/// discovery to the work's own view.
#[derive(Default)]
pub struct Scope {
    pub cwd: Option<PathBuf>,
    pub pin: Option<Uuid>,
    /// With `pin`: the exact `.ntv` bytes the broker expects there.
    pub link: Option<Vec<u8>>,
}

/// Run a parsed, normalized command; returns its exit status.
pub fn run(cli: &mut Cli, scope: &Scope) -> u8 {
    if let Some(message) = crate::checks::invalid(cli) {
        if cli.json {
            // Best effort, as before: the exit status carries the outcome.
            let _ = output::emit(
                json!({"schema_version":1,"command":cli.command.name(),"outcome":"failed","data":null,"error":{"code":"INVALID_ARGUMENTS","message":message,"retryable":false,"next_action":"remove unsupported flags"}})
                    .to_string(),
            );
        } else {
            output::tell(&format!("ntv: {message}"));
        }
        return 2;
    }
    let allocated = crate::checks::allocates_request(cli) && cli.request_id.is_none();
    if allocated {
        cli.request_id = Some(Uuid::new_v4());
    }
    // Below the top folder, say which path a person's command uses: before a
    // change is confirmed, after a read-only command succeeds (NTV-021).
    let cwd = (!cli.json && scope.pin.is_none())
        .then(|| std::env::current_dir().ok())
        .flatten();
    let noted = cwd
        .as_ref()
        .is_some_and(|cwd| crate::here::changes(&cli.command) && print_note(cwd, &cli.command));
    let result = crate::execute(cli, allocated, scope);
    if let (Ok(0), Some(cwd)) = (&result, &cwd)
        && !noted
    {
        print_note(cwd, &cli.command);
    }
    // The digest cache is a rebuildable speed-up; failing to keep it never
    // changes the command's outcome.
    if let Err(e) = ntv_core::persist_digest_cache() {
        // Best effort: an unwritable warning must not change the exit status.
        let _ = std::io::Write::write_fmt(
            &mut std::io::stderr(),
            format_args!("ntv: speed cache not kept (next command re-reads files): {e}\n"),
        );
    }
    match result {
        Ok(code) => code,
        Err(e) => {
            // Name what blocks recovery (owner only; silently omitted
            // otherwise, and never looked up for a pinned broker call).
            let blocked = if matches!(e, Error::RecoveryPending | Error::IgnoredCollision)
                && scope.pin.is_none()
            {
                scope
                    .cwd
                    .clone()
                    .or_else(|| std::env::current_dir().ok())
                    .and_then(|cwd| ntv_core::recovery_blockers(&cwd).ok())
                    .unwrap_or_default()
            } else {
                ntv_core::RecoveryBlockers::default()
            };
            let code = output::failure(cli.command.name(), &e, cli.json, cli.request_id, &blocked);
            if !noted && let Some(cwd) = &cwd {
                for line in crate::here::hint(cwd, &cli.command) {
                    output::tell(&line);
                }
            }
            code
        }
    }
}

/// The path note on standard error; whether anything was printed.
fn print_note(cwd: &std::path::Path, command: &crate::args::Command) -> bool {
    let lines = crate::here::note(cwd, command);
    for line in &lines {
        output::tell(line);
    }
    !lines.is_empty()
}
