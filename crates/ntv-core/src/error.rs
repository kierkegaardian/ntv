use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("undo history is at its limit; save your work and use ntv restore")]
    HistoryLimit,
    #[error("there is nothing earlier to undo")]
    NoEarlierChange,
    #[error("there is nothing to redo")]
    NoRedo,
    #[error("unsaved changes are in the way of redo; save them first")]
    UnsavedChanges,
    #[error("another NTV command is running here; try again when it finishes")]
    Busy,
    #[error("that history is archived; ask the owner to reconnect its archive")]
    HistoryArchived,
    #[error("the work limits file is invalid")]
    InvalidScope,
    #[error("the requested limits go beyond what the owner allowed")]
    ScopeExpansion,
    #[error("this agent access was withdrawn or replaced; ask the owner for new access")]
    SessionRevoked,
    #[error("this command is not allowed here")]
    OperationDenied,
    #[error("this request already completed; replay its recorded result")]
    RequestReplayed,
    #[error("this history needs an owner upgrade before changes: ntv admin upgrade")]
    UpgradeRequired,
    #[error(
        "permissions or history changed for this work; ask the owner to run `ntv work refresh NAME`"
    )]
    RefreshRequired,
    #[error(
        "an earlier operation was interrupted; finish it with `ntv admin resume` in the owner directory"
    )]
    RecoveryPending,
    #[error("an ignored file is in the way; move it aside and try again")]
    IgnoredCollision,
    #[error("that request ID was already used with different arguments")]
    RequestMismatch,

    #[error("an agent added files there in work that is still open, and they would be lost")]
    IgnoreCoversSaved,
    #[error("NTV is not protecting this directory yet")]
    NotStarted,
    #[error("this directory's .ntv link is invalid or does not match its history")]
    InvalidLocator,
    /// The data directory in use.
    #[error("NTV is using the data directory {}, which is not the one this project belongs to", .0.display())]
    OtherDataDirectory(PathBuf),
    /// The data directory as given, and where it really is.
    #[error("NTV writes nothing through a symbolic link, and the data directory {} is really {}", .0.display(), .1.display())]
    DataDirectoryPath(PathBuf, PathBuf),
    /// The command did its work; only its result was not delivered.
    #[error("the command ran, but its result could not be reported: {0}")]
    NotShown(Box<Error>),
    #[error("this folder already belongs to an NTV project")]
    AlreadyStarted,
    #[error("the history store directory is not empty: {0}")]
    StoreNotEmpty(PathBuf),
    #[error("the history store would be inside a project directory")]
    StoreInsideView,
    #[error("that is not available here")]
    Unavailable,
    #[error("only the project owner can perform this action")]
    OwnerOnly,
    #[error("the path is unsafe or unsupported: {0}")]
    UnsafePath(String),
    #[error("NTV does not save or follow symbolic links: {0}")]
    Symlink(String),
    #[error("NTV v0 only stores regular files: {0}")]
    NonRegular(String),
    #[error("a portable filename collision was found: {0}")]
    PathCollision(String),
    #[error("stored data failed its integrity check: {0}")]
    Integrity(String),
    #[error(
        "files or history changed while this was being prepared; check ntv status and try again"
    )]
    StaleView,
    #[error("this work started from an older project save; start new work before combining")]
    StaleWork,
    #[error("this work has undecided conflicts; see them with ntv work show")]
    Conflicted,
    #[error("the destination must be a new empty directory: {0}")]
    DestinationNotEmpty(PathBuf),
    #[error("no save matches `{0}`; list saves with `ntv history`")]
    UnknownState(String),
    #[error("several saves match `{0}`; choose one by its number, for example `#{n}`", n = .1.first().map_or(0, |c| c.number))]
    AmbiguousSave(String, Vec<SaveCandidate>),
    #[error("no work named `{0}` exists")]
    UnknownWork(String),
    #[error("that person or agent name is invalid")]
    InvalidPrincipal,
    #[error("the work name is invalid or already in use")]
    InvalidWork,
    #[error("the backup is larger than the v0 safety limit")]
    BundleTooLarge,
    /// A record of the history itself; saved files may have any size.
    #[error("a history record is too large for a native backup ({0} bytes; the limit is 128 MiB)")]
    BackupFileTooLarge(u64),
    #[error(
        "this backup, made by NTV 0.9 or older, holds more than its format's 512 MiB ({0} bytes so far)"
    )]
    BackupTotalTooLarge(u64),
    #[error("this backup, made by NTV 0.9 or older, is larger than its format's 1 GiB ({0} bytes)")]
    BackupEncodingTooLarge(u64),
    /// Bytes needed, and bytes free there.
    #[error(
        "there is not enough free disk space: this needs about {} MiB, and {} MiB is free there",
        .0.div_ceil(1 << 20),
        .1 >> 20
    )]
    DiskFull(u64, u64),
    #[error(
        "this project is not synced with anything yet; choose where: ntv sync --to HOST:FOLDER"
    )]
    SyncNotSet,
    /// The place, and why.
    #[error("cannot sync with {0}: {1}")]
    SyncPlace(String, String),
    /// What is wrong with the files read from a sync folder.
    #[error("the sync folder is damaged or incomplete: {0}. Nothing was changed here")]
    SyncDamaged(String),
    /// The place, the saves only here, the descriptions of those only there,
    /// and the files whose changes cannot be combined without a decision.
    #[error(
        "both computers changed the same part of {files} file(s) since the last sync with {0}. Nothing was changed",
        files = .3.len()
    )]
    SyncBoth(
        String,
        Vec<crate::engine::SyncedSave>,
        Vec<String>,
        Vec<crate::engine::SyncOverlap>,
    ),
    /// The place, and the numbers here of saves this project went on without.
    #[error(
        "{0} has save(s) that this project went on without here: {saves}. Nothing was changed",
        saves = .1.iter().map(|n| format!("#{n}")).collect::<Vec<_>>().join(", ")
    )]
    SyncReturns(String, Vec<u64>),
    #[error(
        "new saves came in, but you have unsaved changes to the same files: {}. Nothing was changed",
        .0.join(", ")
    )]
    SyncUnsaved(Vec<String>),
    /// What a sync did before it failed, and why it failed.
    #[error("{1}. What this sync did before that stays")]
    SyncPartly(Box<crate::engine::SyncReport>, Box<Error>),
    /// The saved path, and the rule that covers it.
    #[error("`{0}` would come back, but the rule `{1}` ignores it now. Nothing was changed")]
    IgnoredReturns(String, String),
    #[error("Git export timed out; unpublished output was retained")]
    GitTimeout,
    #[error("Git export failed: {0}")]
    Git(String),
    #[error("the sandbox cannot be applied, so nothing was run: {0}")]
    SandboxUnavailable(String),
    #[error("{0}")]
    SandboxPath(String),
    #[error("the command ran, but {0}; nothing was saved")]
    SandboxCleanup(String, Option<PathBuf>),
    #[error("{0} Nothing was saved; its changes stay unsaved in the work directory")]
    RanNotSaved(String, Option<PathBuf>),
    #[error("{0} Saving was interrupted and may have finished")]
    RanSaveIncomplete(String, Option<PathBuf>),
    #[error("{0}")]
    Message(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

/// One possible match for an ambiguous save reference (visible history only).
#[derive(Debug, Clone, serde::Serialize)]
pub struct SaveCandidate {
    pub number: u64,
    pub time: String,
    pub intent: String,
}

pub type Result<T> = std::result::Result<T, Error>;
