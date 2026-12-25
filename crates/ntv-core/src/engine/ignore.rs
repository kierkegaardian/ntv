use super::*;

impl Context {
    pub fn ignored_paths(&self) -> Result<Vec<String>> {
        self.require_owner()?;
        Ok(self.view_policy()?.ignores)
    }

    /// Leaves a file or folder out of saves from now on, or no longer. If it
    /// was saved, one more save is without it, and the number of its files is
    /// returned; they stay on the disk.
    pub fn ignore(&mut self, path: &Path, remove: bool) -> Result<usize> {
        self.require_owner()?;
        self.require_writable()?;
        let path = normalize_relative(path, false)?;
        let _lock = self.store.lock()?;
        self.store.recover()?;
        let state = self.store.state()?;
        let mut policy = self.view_policy()?;
        let mut ignores = policy.ignores.clone();
        ignores.retain(|p| p != &path);
        if !remove {
            let tip = self.store.snapshot_manifest(state.head)?;
            // What an agent added there would be lost without a word.
            if self.added_in_work(&path, &tip)? {
                return Err(Error::IgnoreCoversSaved);
            }
            ignores.push(path.clone());
            ignores.sort();
            if super::sync_ignores::hides(&path, &tip) {
                policy.stopped.push(path.clone());
            }
        }
        policy.set_ignores(ignores);
        self.leave_out(
            &path,
            policy,
            ("ignore", "update generated-output exclusions"),
        )
    }
}
