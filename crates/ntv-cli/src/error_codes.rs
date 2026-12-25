//! Each failure's result code, exit status, whether repeating can help,
//! and the next thing to do.
use ntv_core::Error;

/// (code, exit status, retryable, next action).
pub fn classify(error: &Error) -> (&'static str, u8, bool, &'static str) {
    match error {
        Error::Busy => (
            "BUSY",
            5,
            true,
            "try again when the other NTV command finishes",
        ),
        Error::BundleTooLarge => (
            "BUNDLE_TOO_LARGE",
            1,
            false,
            "archive less history at a time",
        ),
        Error::BackupFileTooLarge(_) => (
            "BUNDLE_TOO_LARGE",
            1,
            false,
            "this is not about the size of your files; owner: run ntv admin verify in the owner directory",
        ),
        Error::BackupTotalTooLarge(_) | Error::BackupEncodingTooLarge(_) => (
            "BUNDLE_TOO_LARGE",
            1,
            false,
            "NTV never wrote such a file; use another backup, or make a new one with ntv backup --output FILE",
        ),
        Error::DiskFull(..) => (
            "DISK_FULL",
            1,
            false,
            "free some space there or choose another place, then run the same command again",
        ),
        Error::HistoryArchived => (
            "HISTORY_ARCHIVED",
            1,
            false,
            "owner: reconnect the archive with ntv admin archive reconnect FILE",
        ),
        Error::NotStarted => (
            "NOT_STARTED",
            1,
            false,
            "run ntv start here if NTV should protect this directory",
        ),
        Error::IgnoreCoversSaved => (
            "FAILED",
            1,
            false,
            "see the open agent work with ntv work list; combine or close what added files there, then run the same command again",
        ),
        Error::Symlink(_) => (
            "FAILED",
            1,
            false,
            "leave the link out by name: ntv ignore PATH (when starting: ntv start --exclude PATH), or replace it with a real file",
        ),
        Error::AlreadyStarted => (
            "FAILED",
            1,
            false,
            "check ntv status here; this folder is inside a protected project or already linked to one",
        ),
        Error::InvalidLocator => (
            "INVALID_BINDING",
            1,
            false,
            "if this folder was moved or renamed, put it back at its registered location; for a copy, use the original directory. Keep the original NTV_DATA_DIR. If the original cannot be put back, ask the owner about ntv admin recover. Do not edit .ntv",
        ),
        // The code this always had; what it says is new (0.9.1).
        Error::OtherDataDirectory(_) => (
            "INVALID_BINDING",
            1,
            false,
            "set NTV_DATA_DIR to the data directory this project was started with (unset it if that was the usual one), then run the command again. Do not edit .ntv for this",
        ),
        Error::DataDirectoryPath(..) => (
            "FAILED",
            1,
            false,
            "set NTV_DATA_DIR to that real path, then run the command again",
        ),
        Error::NotShown(_) => (
            "FAILED",
            1,
            false,
            "if this command changes something, it already has, or it waits for your decision: look at ntv status and ntv history before you run it again",
        ),
        Error::SessionRevoked => (
            "SESSION_REVOKED",
            1,
            false,
            "ask the owner for new access: ntv work access issue NAME",
        ),
        Error::OperationDenied => (
            "OPERATION_DENIED",
            1,
            false,
            "ask the owner to allow this command (ntv work capabilities)",
        ),
        Error::InvalidScope => ("INVALID_SCOPE", 2, false, "fix the work limits file"),
        Error::ScopeExpansion => (
            "SCOPE_EXCEEDED",
            1,
            false,
            "ask for limits within what the owner allowed",
        ),
        Error::Conflicted => (
            "CONFLICTS",
            3,
            false,
            "see the conflicts with ntv work show NAME and decide each with ntv work resolve",
        ),
        Error::StaleView | Error::StaleWork => {
            ("STALE_STATE", 4, true, "check ntv status, then try again")
        }
        Error::RefreshRequired => (
            "REFRESH_REQUIRED",
            4,
            false,
            "ask the owner to update this work: ntv work refresh NAME",
        ),
        Error::SyncNotSet => (
            "SYNC_NOT_SET",
            1,
            false,
            "choose a folder for this project once: ntv sync --to HOST:FOLDER",
        ),
        Error::SyncPlace(..) => (
            "SYNC_UNREACHABLE",
            1,
            true,
            "check that the other computer answers and the folder name is right, then run the same command again",
        ),
        Error::SyncDamaged(_) => (
            "SYNC_DAMAGED",
            1,
            false,
            "rename that folder there, then run ntv sync on a computer that has the whole project (with --to if it does not use that folder yet); it sends everything again. After that, run the same command here again",
        ),
        Error::SyncBoth(..) => (
            "SYNC_BOTH_CHANGED",
            3,
            false,
            "choose a version of each file: ntv sync --mine PATH for the one here, ntv sync --theirs PATH for the other computer's (more than one in the same command). The one you do not choose stays in history",
        ),
        Error::SyncReturns(..) => (
            "SYNC_LEFT_OUT",
            3,
            false,
            "to go on with the project as it is here, sync with a new folder: ntv sync --to HOST:NEW_FOLDER. To get files of those saves: ntv restore '#N' --to NEW_DIR, then copy in and save what you want",
        ),
        Error::SyncUnsaved(_) => (
            "UNSAVED_CHANGES",
            1,
            false,
            "move those files out of the project, run the same command again, then put back what you want to keep",
        ),
        Error::SyncPartly(..) => (
            "SYNC_UNFINISHED",
            1,
            true,
            "run the same command again, without --take-theirs, to finish",
        ),
        Error::IgnoredReturns(..) => (
            "IGNORED_RETURNS",
            1,
            false,
            "stop ignoring it with ntv ignore PATH --remove, naming that rule, then run the same command again",
        ),
        Error::GitTimeout => (
            "GIT_TIMEOUT",
            1,
            true,
            "check the kept output and run the same command again",
        ),
        Error::HistoryLimit => (
            "HISTORY_LIMIT",
            1,
            false,
            "save your work, then bring files back with ntv restore SAVE --path PATH",
        ),
        Error::NoEarlierChange => (
            "NO_EARLIER_CHANGE",
            1,
            false,
            "see earlier saves with ntv history",
        ),
        Error::NoRedo => ("NO_REDO", 1, false, "see saves with ntv history"),
        Error::UnsavedChanges => (
            "UNSAVED_CHANGES",
            1,
            false,
            "save the changes in the way first: ntv save \"what works now\"",
        ),
        Error::RecoveryPending => (
            "RECOVERY_PENDING",
            5,
            true,
            "owner: stop other NTV commands here and run ntv admin resume (or ntv admin resume --keep-edits to keep files changed meanwhile)",
        ),
        Error::UpgradeRequired => (
            "UPGRADE_REQUIRED",
            1,
            false,
            "ask the owner to run ntv admin upgrade",
        ),
        Error::Unavailable | Error::OwnerOnly => (
            "UNAVAILABLE",
            1,
            false,
            "use a directory where you have access",
        ),
        Error::RequestMismatch => (
            "REQUEST_ID_REUSED",
            1,
            false,
            "use a new request ID for different arguments",
        ),
        Error::AmbiguousSave(..) => (
            "AMBIGUOUS_SAVE",
            1,
            false,
            "choose one of the listed saves by its number, for example #12",
        ),
        Error::UnknownState(_) => (
            "UNKNOWN_SAVE",
            1,
            false,
            "list saves with ntv history; refer to one as #N, \"2 saves ago\", a time, or words from its description",
        ),
        Error::IgnoredCollision => (
            "IGNORED_COLLISION",
            1,
            false,
            "move the ignored files that are in the way aside",
        ),
        Error::Integrity(_) => (
            "INTEGRITY",
            1,
            false,
            "owner: run ntv doctor and ntv admin verify in the owner directory",
        ),
        e if crate::run_errors::outcome(e).is_some() => {
            crate::run_errors::outcome(e).expect("checked by the guard")
        }
        _ => ("FAILED", 1, false, "correct the command and try again"),
    }
}
