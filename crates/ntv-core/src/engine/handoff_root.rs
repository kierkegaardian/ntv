use super::*;

impl Context {
    pub(super) fn handoff_root_bound(&self, task: &Session) -> Result<bool> {
        Ok(self.bound_work_locator(task)?.is_some())
    }

    pub(super) fn bound_work_locator(&self, task: &Session) -> Result<Option<Locator>> {
        if task.authorization.as_ref().and_then(|a| a.root_instance) != self.project.instance_id {
            return Ok(None);
        }
        match fs::symlink_metadata(&task.root) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink() => {}
            _ => return Err(Error::RecoveryPending),
        }
        if read_registry()?.projects.get(&self.project.id) != Some(&self.store.root) {
            return Err(Error::RecoveryPending);
        }
        let bytes = crate::fsutil::read_regular_no_follow(&task.root, Path::new(".ntv"))
            .map_err(|_| Error::RecoveryPending)?;
        let locator: Locator =
            serde_json::from_slice(&bytes).map_err(|_| Error::RecoveryPending)?;
        if locator.format != FORMAT_VERSION
            || locator.project_id != self.project.id
            || locator.view_id != task.view_id
            || locator.view_version != task.version
            || locator.store_path.is_some()
        {
            return Err(Error::RecoveryPending);
        }
        Ok(Some(locator))
    }
}
