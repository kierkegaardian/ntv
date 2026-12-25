use super::*;
#[derive(Debug, serde::Serialize)]
pub struct ResumeResult {
    pub resumed: bool,
    pub recovery_pending: bool,
    pub requires_request_retry: bool,
    /// Works whose access replacement is still pending (decide or continue it
    /// with `ntv work handoff inspect WORK`); not a reason to repeat anything else.
    pub pending_access_replacements: Vec<String>,
    /// Files left exactly as found by `keep_edits`; now unsaved changes.
    pub kept_edits: Vec<PathBuf>,
}
/// Owner-only completion of the exact prepared operation; never invents a request.
pub fn resume(from: &Path) -> Result<ResumeResult> {
    resume_mode(from, false)
}
/// As `resume`, but files that changed during the operation (or obstruct it)
/// are left as they are and reported instead of blocking. Owner views only.
pub fn resume_keeping_edits(from: &Path) -> Result<ResumeResult> {
    resume_mode(from, true)
}
fn resume_mode(from: &Path, keep_edits: bool) -> Result<ResumeResult> {
    let c = Context::discover_resume(from)?;
    c.require_owner()?;
    let _lock = c.store.lock()?;
    let resumed = c.store.recovery_pending()?;
    c.store.keep_edits.set(keep_edits);
    let mut result = c.store.recover();
    // Replay may first put a displaced edit back at its name; one more pass
    // then keeps it.
    if keep_edits && matches!(result, Err(Error::RecoveryPending)) {
        result = c.store.recover();
    }
    c.store.keep_edits.set(false);
    result?;
    // Only an unfinished request of this (owner) view that can still continue.
    // Unrelated work views' records, completed requests and access
    // replacements waiting for decisions (shown by status/doctor) never ask
    // for a repeat.
    let requires_request_retry = c.store.continuable_requests(c.view.id)? > 0;
    Ok(ResumeResult {
        resumed,
        recovery_pending: c.store.recovery_pending()?,
        requires_request_retry,
        pending_access_replacements: c
            .works()?
            .into_iter()
            .filter(|w| w.pending_handoff.is_some())
            .map(|w| w.name)
            .collect(),
        kept_edits: {
            let mut kept = c.store.kept_edits.take();
            kept.sort();
            kept.dedup();
            kept
        },
    })
}
#[derive(Debug, Default, serde::Serialize)]
pub struct RecoveryBlockers {
    /// Absolute paths that changed meanwhile or obstruct the pending plan.
    pub paths: Vec<PathBuf>,
    /// Whether `resume --keep-edits` can settle it (owner directories only).
    pub keep_edits_available: bool,
}
/// Owner-only, read-only, best effort: files that block pending recovery.
/// Fails `Busy` without waiting when another process holds the store lock.
pub fn recovery_blockers(from: &Path) -> Result<RecoveryBlockers> {
    let c = Context::discover_resume_nonblocking(from)?;
    c.require_owner()?;
    let _lock = c.store.lock_for_replay()?;
    let (paths, keep_edits_available) = c.store.recovery_blockers()?;
    Ok(RecoveryBlockers {
        paths,
        keep_edits_available,
    })
}
