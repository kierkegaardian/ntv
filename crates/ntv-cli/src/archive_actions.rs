use crate::{
    args::Command,
    output::{Output, escaped},
};
use ntv_core::{Context, Result};
use serde_json::json;

pub fn run(c: &Context, command: &Command) -> Option<Result<Output>> {
    if !matches!(
        command,
        Command::Archive { .. }
            | Command::ArchiveAuthorize { .. }
            | Command::ArchiveRun { .. }
            | Command::ArchiveRevoke { .. }
            | Command::Unarchive { .. }
            | Command::ArchiveDelete { .. }
            | Command::ArchiveDeleteCancel
            | Command::Archives
    ) {
        return None;
    }
    Some((|| {
        Ok(match command {
            Command::Archive {
                options,
                preview: true,
                ..
            } => {
                let plan = c.archive_preview(options.selection())?;
                let bytes: u64 = plan.objects.values().sum();
                let reclaim: u64 = plan.reclaim.values().sum();
                Output::done(
                    json!({"plan":plan.id,"keep_from":plan.boundary,"paths":plan.selection.paths,
                "all":plan.selection.all,"output":plan.selection.output,"archive_content_bytes":bytes,
                "reclaimable_bytes":reclaim,"metadata_retained":true}),
                    format!(
                        "Keep save #{} and later. Archive {} bytes of earlier content; frees up to {} bytes.\nPlan: {}\nTo run it: ntv admin archive run (same options) --plan PLAN",
                        plan.boundary, bytes, reclaim, plan.id
                    ),
                )
            }
            Command::Archive {
                options,
                plan: Some(plan),
                ..
            } => {
                let id = c.archive(options.selection(), plan)?;
                Output::done(
                    json!({"archive":id}),
                    "Archived earlier history. Current files and permissions were preserved.",
                )
            }
            Command::ArchiveAuthorize {
                options,
                plan,
                session,
            } => {
                let grant = c.archive_authorize(options.selection(), plan, *session)?;
                Output::done(
                    json!({"grant":grant}),
                    format!(
                        "Authorized this exact plan. The agent runs: ntv admin archive run-grant {grant}"
                    ),
                )
            }
            Command::ArchiveRun { grant } => {
                let id = c.archive_run(*grant)?;
                Output::done(
                    json!({"archive":id}),
                    "Completed the owner-authorized archive operation.",
                )
            }
            Command::ArchiveRevoke { grant } => {
                c.archive_revoke(*grant)?;
                Output::done(json!({"revoked":true}), "Revoked the archive grant.")
            }
            Command::Unarchive { file } => {
                let id = c.unarchive(file)?;
                Output::done(
                    json!({"archive":id}),
                    "Reconnected older history. Current files and permissions were preserved.",
                )
            }
            Command::ArchiveDelete {
                file,
                preview: true,
                ..
            } => {
                let data = c.archive_delete_preview(file)?;
                Output::done(
                    data.clone(),
                    format!(
                        "Permanently delete this archive copy ({} bytes).\nChecksum: {}\nRepeat with --checksum to execute.",
                        data["bytes"],
                        data["checksum"].as_str().unwrap_or_default()
                    ),
                )
            }
            Command::ArchiveDelete {
                file,
                checksum: Some(checksum),
                ..
            } => {
                c.archive_delete(file, checksum)?;
                Output::done(
                    json!({"deleted":true}),
                    "Permanently deleted the selected archive copy. Its audit receipt remains.",
                )
            }
            Command::ArchiveDeleteCancel => {
                c.archive_delete_cancel()?;
                Output::done(
                    json!({"cancelled":true}),
                    "Cancelled remaining deletion authority. Already-deleted bytes are not restored.",
                )
            }
            Command::Archives => {
                let catalog = c.archives()?;
                let rows: Vec<_> = catalog.archives.iter().map(|(id,r)|json!({"archive":id,"keep_from":r.plan.boundary,
                "paths":r.plan.selection.paths,"all":r.plan.selection.all,"output":r.plan.selection.output,
                "checksum":r.checksum,"disposition":r.disposition,"cleanup_pending":r.cleanup})).collect();
                let text = rows
                    .iter()
                    .map(|r| {
                        format!(
                            "{} | {} | {}",
                            r["archive"].as_str().unwrap_or_default(),
                            r["disposition"],
                            escaped(r["output"].as_str().unwrap_or_default())
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                Output::done(
                    json!({"archives":rows,"deletion_pending":c.archive_deletion_pending()?}),
                    text,
                )
            }
            _ => return Err(ntv_core::Error::Message("not an archive command".into())),
        })
    })())
}
