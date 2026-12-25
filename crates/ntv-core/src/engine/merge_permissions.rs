//! Permission side of the three-way merge (format 5 records full modes).
use crate::model::ManifestEntry;

/// Permission identity for the three-way merge: the executable flag, and the
/// recorded mode when there is one.
fn permissions(e: &ManifestEntry) -> (bool, Option<u32>) {
    (e.executable.unwrap_or(false), e.mode)
}

pub(in crate::engine) fn same_permissions(a: &ManifestEntry, b: &ManifestEntry) -> bool {
    let ((ax, am), (bx, bm)) = (permissions(a), permissions(b));
    ax == bx && crate::modes::same_mode(am, bm)
}

/// Why both sides' permission changes cannot be combined: `executable` when
/// the two sides' executable flags differ, `permissions` when only other bits
/// do (the sides then show their modes in `conflicts`).
pub(super) fn conflict_reason(p: &ManifestEntry, w: &ManifestEntry) -> &'static str {
    if permissions(p).0 == permissions(w).0 {
        "permissions"
    } else {
        "executable"
    }
}
