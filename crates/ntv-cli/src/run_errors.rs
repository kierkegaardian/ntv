//! Error codes, exit statuses and next actions of `ntv work run` failures.
use ntv_core::Error;

/// (code, exit status, retryable, next action) for a `work run` error.
pub fn outcome(error: &Error) -> Option<(&'static str, u8, bool, &'static str)> {
    Some(match error {
        Error::SandboxUnavailable(_) => (
            "SANDBOX_UNAVAILABLE",
            1,
            false,
            "nothing ran; fix the cause the message names (for example a kernel without Landlock version 9 or newer, or terminal typing enabled), then run it again",
        ),
        Error::SandboxCleanup(..) => (
            "SANDBOX_CLEANUP_FAILED",
            1,
            false,
            "the command ran and its effects stay; nothing was saved; once its leftover processes are gone, review the work directory and save it there",
        ),
        Error::RanSaveIncomplete(..) => (
            "RUN_SAVE_INCOMPLETE",
            5,
            false,
            "the command ran and its effects stay; do not rerun it; the owner finishes the save with ntv admin resume, then check ntv status in the work directory",
        ),
        Error::RanNotSaved(..) => (
            "RUN_NOT_SAVED",
            1,
            false,
            "the command ran and its effects stay; do not rerun it just to save: fix the cause, then review the work directory and save there",
        ),
        Error::SandboxPath(_) => (
            "SANDBOX_PATH_REFUSED",
            2,
            false,
            "nothing ran; give --read/--write paths that hold no NTV history, data or project directories",
        ),
        _ => return None,
    })
}

/// Errors that occur after a `work run` command started.
pub fn ran(error: &Error) -> bool {
    matches!(
        error,
        Error::RanNotSaved(..) | Error::RanSaveIncomplete(..) | Error::SandboxCleanup(..)
    )
}
