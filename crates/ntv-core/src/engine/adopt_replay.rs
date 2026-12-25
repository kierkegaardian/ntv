use super::*;
use crate::setup_paths::SafeDir;

pub(super) struct ReplayLock {
    pub owner: Option<InspectionGuard>,
    pub store: Option<fs::File>,
}

pub(super) fn lock(
    record: &bootstrap::Bootstrap,
    root: &SafeDir,
    caller: Option<&InspectionGuard>,
) -> Result<ReplayLock> {
    bootstrap::validate_identities(record)?;
    if super::adopt_preview::has_locator(&root.path)? {
        let locator: Locator =
            serde_json::from_slice(&super::adopt_frozen::read(root, ".ntv", 16384)?)?;
        if locator.project_id != record.locator.project_id
            || locator.view_id != record.locator.view_id
            || locator.store_path.as_ref() != Some(&record.store)
        {
            return Err(Error::InvalidLocator);
        }
        // Reusing the same open-file description prevents self-deadlock. A
        // distinct target store is acquired nonblockingly to avoid A/B inversion.
        let (_, guard) = owner_inspection::try_open_reusing(&root.path, caller)?;
        Ok(ReplayLock {
            owner: Some(guard),
            store: None,
        })
    } else {
        if record.complete {
            return Err(Error::RecoveryPending);
        }
        let path = if fs::symlink_metadata(&record.store).is_ok() {
            &record.store
        } else {
            &record.temporary
        };
        let directory = SafeDir::open(path, false)?;
        let lock = super::adopt_request::try_lock(directory.open_file("lock", false, false)?)?;
        directory.revalidate()?;
        Ok(ReplayLock {
            owner: None,
            store: Some(lock),
        })
    }
}
