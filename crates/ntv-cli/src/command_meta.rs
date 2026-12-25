use crate::args::Command;
use serde_json::{Value, json};

impl Command {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Interface => "interface",
            Self::Doctor => "doctor",
            Self::Check { .. } => "check",
            Self::Say { text: Some(_) } => "say",
            Self::Say { text: None } => "messages",
            Self::Projects { .. } => "projects",
            Self::Usage => "usage",
            Self::CheckBackup { .. } => "check-backup",
            Self::BackupCoverage { .. } => "backup-coverage",
            Self::RehearseBackup { .. } => "rehearse-backup",
            Self::Adopt { .. } => "adopt",
            Self::Start { .. } => "start",
            Self::Save { .. } => "save",
            Self::Archive { .. } => "archive",
            Self::ArchiveAuthorize { .. } => "archive-authorize",
            Self::ArchiveRun { .. } => "archive-run",
            Self::ArchiveRevoke { .. } => "archive-revoke",
            Self::Unarchive { .. } => "unarchive",
            Self::ArchiveDelete { .. } => "archive-delete",
            Self::ArchiveDeleteCancel => "archive-delete-cancel",
            Self::Archives => "archives",
            Self::Status => "status",
            Self::Undo { .. } => "undo",
            Self::Redo { .. } => "redo",
            Self::Resume { .. } => "resume",
            Self::Upgrade { .. } => "upgrade",
            Self::Share { .. } => "share",
            Self::Work { .. } => "work",
            Self::Admin { .. } => "admin",
            Self::Handoff { command } => command.name(),
            Self::Scope { .. } => "scope",
            Self::Capabilities { .. } => "capabilities",
            Self::Sessions { .. } => "sessions",
            Self::Session { command } => command.name(),
            Self::Works => "works",
            Self::Inspect { .. } => "inspect",
            Self::Refresh { .. } => "refresh",
            Self::Close { .. } => "close",
            Self::Combine { .. } => "combine",
            Self::Conflicts { .. } => "conflicts",
            Self::Resolve { .. } => "resolve",
            Self::Ignore { .. } => "ignore",
            Self::Private { .. } => "private",
            Self::List { .. } => "list",
            Self::Read { .. } => "read",
            Self::FindBreak { .. } => "find-break",
            Self::Search { .. } => "search",
            Self::Diff { .. } => "diff",
            Self::History { .. } => "history",
            Self::Restore { .. } => "restore",
            Self::Artifact { .. } => "artifact",
            Self::Backup { .. } => "backup",
            Self::RestoreBackup { .. } => "restore-backup",
            Self::Recover { .. } => "recover",
            Self::ExportGit { .. } => "export-git",
            Self::Sync { sub: None, .. } => "sync",
            Self::Sync { sub: Some(_), .. } => "sync-get",
            Self::Verify => "verify",
            Self::WorkRun { .. } => "work-run",
            Self::Mcp { .. } => "mcp",
            Self::Forget { .. } => "forget",
            Self::Review { .. } => "review",
            Self::Reviewed { action } => action.name(),
        }
    }
    /// The project's check was asked not to run.
    pub fn no_check(&self) -> bool {
        match self {
            Self::Save { evidence, .. } => evidence.no_check,
            Self::Combine { no_check, .. }
            | Self::Reviewed {
                action: crate::review_args::Decision::Accept { no_check, .. },
            } => *no_check,
            _ => false,
        }
    }
    pub fn mutates(&self) -> bool {
        if let Self::Restore { options } = self {
            return !options.preview;
        }
        if let Self::Undo { confirm } | Self::Redo { confirm } = self {
            return !confirm.preview;
        }
        if let Self::Handoff { command } = self {
            return command.mutates();
        }
        if let Self::Session { command } = self {
            return command.mutates();
        }
        if let Self::Reviewed { action } = self {
            return action.mutates();
        }
        !matches!(
            self,
            Self::Backup {
                pre_upgrade: true,
                ..
            } | Self::Archive { preview: true, .. }
                | Self::ArchiveDelete { preview: true, .. }
                | Self::Archives
                | Self::Interface
                | Self::Doctor
                | Self::Check { .. }
                | Self::Say { text: None }
                | Self::Private { path: None, .. }
                | Self::Projects { .. }
                | Self::Usage
                | Self::CheckBackup { .. }
                | Self::BackupCoverage { .. }
                | Self::Adopt { preview: true, .. }
                | Self::Scope {
                    from_file: None,
                    ..
                }
                | Self::Capabilities { set: None, .. }
                | Self::Sessions { .. }
                | Self::Resume { .. }
                | Self::Status
                | Self::Works
                | Self::Inspect { .. }
                | Self::Conflicts { .. }
                | Self::List { .. }
                | Self::Read { .. }
                | Self::FindBreak { .. }
                | Self::Search { .. }
                | Self::Diff { .. }
                | Self::History { .. }
                | Self::Verify
                | Self::Ignore { list: true, .. }
                | Self::Forget { preview: true, .. }
                | Self::Sync { .. }
                | Self::WorkRun { .. }
                | Self::Mcp { .. }
                | Self::Review { .. }
        )
    }
}

impl Command {
    /// Map `ntv work …`/`ntv admin …` onto the original commands and fill in
    /// defaults, so every later step sees one form.
    pub fn normalize(self) -> Self {
        match self {
            Self::Work { sub: Some(sub), .. } => sub.into_command(),
            Self::Admin { command } => command.into_command(),
            Self::Review { sub: Some(sub), .. } => sub.into_command(),
            Self::Restore { mut options } => {
                options.normalize();
                Self::Restore { options }
            }
            other => other,
        }
    }
    /// The arguments recorded with a request; unchanged since 0.6.4 so a
    /// retry made with either release matches.
    pub fn recorded(&self) -> serde_json::Result<Value> {
        Ok(match self {
            Self::Undo { .. } => json!("Undo"),
            Self::Redo { .. } => json!("Redo"),
            Self::Reviewed { action } => action.recorded()?,
            other => serde_json::to_value(other)?,
        })
    }
}
