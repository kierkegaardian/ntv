use crate::args::Command;
use crate::output::{Output, escaped};
use crate::session_args::{SessionCommand, SessionOptions};
use ntv_core::authorization::{AuditIdentity, ExecutionSession, TaskScope};
use ntv_core::{Context, Error};
use serde_json::{Value, json};
use std::path::Path;

pub fn scope_file(path: Option<&Path>) -> ntv_core::Result<Option<TaskScope>> {
    path.map(|p| {
        let scope: TaskScope =
            serde_json::from_slice(&std::fs::read(p)?).map_err(|_| Error::InvalidScope)?;
        scope.validate()?;
        Ok(scope)
    })
    .transpose()
}
pub fn identity(o: &SessionOptions) -> AuditIdentity {
    AuditIdentity {
        executor: o.executor.clone(),
        provider: o.provider.clone(),
        model: o.model.clone(),
    }
}

pub fn session_json(c: &Context, e: &ExecutionSession) -> ntv_core::Result<Value> {
    // Canonical projections, store identities and hidden scope rules never enter
    // restricted JSON. The owner has the complete scope administration interface.
    let mut value = json!({"id":e.id,"work":e.work_name,"status":e.status,"directory":e.root,
        "identity":e.identity,"created_at":e.created_at,"operations":c.execution_capabilities(e.id)?});
    if c.is_owner() {
        value["scope"] = json!(e.scope);
    }
    Ok(value)
}

pub fn run(c: &mut Context, command: &Command) -> ntv_core::Result<Output> {
    if let Command::Session {
        command:
            SessionCommand::Issue {
                name,
                options,
                saved_only,
            },
    } = command
    {
        return issue(c, name, None, options, *saved_only);
    }
    if let Command::Session {
        command:
            SessionCommand::Replace {
                id,
                options,
                saved_only,
            },
    } = command
    {
        let name = c.inspect_execution(*id)?.work_name;
        return issue(c, &name, Some(*id), options, *saved_only);
    }
    if let Command::Handoff { command } = command {
        return handoff(c, command);
    }
    let (data, text) = match command {
        Command::Scope { name, from_file } => {
            let scope = c.task_scope(name, scope_file(from_file.as_deref())?)?;
            (
                json!({"scope":scope}),
                format!("Work limits for {}.", escaped(name)),
            )
        }
        Command::Capabilities { principal, set } => {
            let set = set
                .as_ref()
                .map(|s| {
                    serde_json::from_value(json!(
                        s.split(',').filter(|s| !s.is_empty()).collect::<Vec<_>>()
                    ))
                    .map_err(|_| Error::InvalidScope)
                })
                .transpose()?;
            (
                json!({"operations":c.capabilities(principal,set)?}),
                format!("Allowed commands for {}.", escaped(principal)),
            )
        }
        Command::Sessions { name } => {
            let sessions = c
                .execution_sessions(name)?
                .iter()
                .map(|e| session_json(c, e))
                .collect::<ntv_core::Result<Vec<_>>>()?;
            (
                json!({"sessions":sessions}),
                format!("{} access grant(s) for {}.", sessions.len(), escaped(name)),
            )
        }
        Command::Session {
            command: SessionCommand::Inspect { id },
        } => (
            json!({"session":session_json(c,&c.inspect_execution(*id)?)?}),
            format!(
                "Access for work {}.",
                escaped(&c.inspect_execution(*id)?.work_name)
            ),
        ),
        Command::Session {
            command: SessionCommand::Revoke { id },
        } => {
            c.revoke_execution(*id)?;
            (
                json!({"revoked":id}),
                "Withdrew the access; the directory and history are kept.".into(),
            )
        }
        _ => return Err(Error::OperationDenied),
    };
    Ok(Output::done(data, text))
}

fn issue(
    c: &Context,
    name: &str,
    replace: Option<uuid::Uuid>,
    options: &SessionOptions,
    saved_only: bool,
) -> ntv_core::Result<Output> {
    let r = c.issue_execution(
        name,
        replace,
        ntv_core::IssueOptions {
            scope: scope_file(options.scope_file.as_deref())?,
            identity: identity(options),
            saved_only,
        },
    )?;
    let mut data = serde_json::to_value(&r)?;
    data["handoff_pending"] = json!(r.pending_conflicts);
    let mut output = Output::done(
        data,
        if r.pending_conflicts {
            format!(
                "Replacing the access for {} needs decisions. See them with: ntv work handoff inspect {}",
                escaped(name),
                escaped(name)
            )
        } else {
            format!(
                "Issued new access. Work directory: {}. Saved and unsaved progress are kept separately.",
                escaped(&r.directory.to_string_lossy())
            )
        },
    );
    if r.pending_conflicts {
        output.outcome = "conflicts";
    }
    Ok(output)
}

/// The request of an access replacement still waiting for this work, so a
/// plain repeat of `work access issue|replace` continues it.
pub fn pending_access_request(
    c: &Context,
    command: &Command,
) -> ntv_core::Result<Option<uuid::Uuid>> {
    let name = match command {
        Command::Session {
            command: SessionCommand::Issue { name, .. },
        } => name.clone(),
        Command::Session {
            command: SessionCommand::Replace { id, .. },
        } => c.inspect_execution(*id)?.work_name,
        _ => return Ok(None),
    };
    Ok(c.inspect(&name)?.pending_handoff)
}

/// A replacement is named by its work (or, as in 0.6.4, by its request ID).
/// An existing work name always wins, even if it looks like an ID.
fn handoff_id(c: &Context, reference: &str) -> ntv_core::Result<uuid::Uuid> {
    if let Some(w) = c.works()?.into_iter().find(|w| w.name == reference) {
        return w.pending_handoff.ok_or_else(|| {
            Error::Message(format!(
                "no access replacement is waiting for {}",
                escaped(reference)
            ))
        });
    }
    reference
        .parse()
        .map_err(|_| Error::UnknownWork(reference.into()))
}

/// The work a replacement belongs to, from its own record.
fn handoff_work(record: &Value) -> ntv_core::Result<String> {
    record["work"]
        .as_str()
        .map(escaped)
        .ok_or_else(|| Error::Integrity("access replacement without its work".into()))
}

fn handoff(c: &Context, command: &crate::session_args::HandoffCommand) -> ntv_core::Result<Output> {
    use crate::session_args::{HandoffChoice, HandoffCommand, Phase};
    match command {
        HandoffCommand::Cancel { id } => {
            let id = handoff_id(c, id)?;
            let work = handoff_work(&c.inspect_handoff(id)?)?;
            c.cancel_handoff(id)?;
            Ok(Output::done(
                json!({"request_id":id,"cancelled":true}),
                format!(
                    "Cancelled the access replacement for {work}; directories and history are kept. Issue access again: ntv work access issue {work}"
                ),
            ))
        }
        HandoffCommand::Inspect { id: reference } => {
            let record = c.inspect_handoff(handoff_id(c, reference)?)?;
            let work = handoff_work(&record)?;
            let text = if record["cancelled"] == true {
                format!(
                    "The access replacement for {work} was cancelled. Issue access again: ntv work access issue {work}"
                )
            } else if record["completed"] == true {
                format!("The access replacement for {work} is complete.")
            } else {
                format!(
                    "Replacing the access for {work}: decide each file (ntv work handoff resolve {work} PATH ...), then run the same access command again."
                )
            };
            Ok(Output::done(record, text))
        }
        HandoffCommand::Resolve {
            id,
            path,
            phase,
            choose,
            from_file,
            delete,
        } => {
            let id = &handoff_id(c, id)?;
            let work = handoff_work(&c.inspect_handoff(*id)?)?;
            let phase = match phase {
                Phase::Saved => ntv_core::HandoffPhase::Saved,
                Phase::Unsaved => ntv_core::HandoffPhase::Unsaved,
            };
            if let Some(file) = from_file {
                c.resolve_handoff_file(*id, phase, path, file)?;
            } else {
                let decision = if *delete {
                    ntv_core::ConflictResolution::Delete
                } else {
                    match choose {
                        Some(HandoffChoice::Refreshed) => ntv_core::ConflictResolution::Project,
                        Some(HandoffChoice::Captured) => ntv_core::ConflictResolution::Work,
                        None => return Err(Error::InvalidScope),
                    }
                };
                c.resolve_handoff(*id, phase, path, decision)?;
            }
            Ok(Output::done(
                json!({"request_id":id}),
                format!(
                    "Recorded the decision for {work}. When all are decided, run the same access command again; NTV continues the replacement."
                ),
            ))
        }
    }
}
