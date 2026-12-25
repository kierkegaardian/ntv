use super::*;

impl Context {
    pub fn forget_preview(&self) -> Result<String> {
        self.require_owner()?;
        Ok(format!(
            "Would permanently delete protected history for project {} from {}. Re-run with --confirm {} only after a separate backup.",
            self.project.id,
            self.store.root.display(),
            self.project.id
        ))
    }
}

impl Context {
    pub fn forget_confirm(self, confirmation: &str) -> Result<()> {
        self.require_owner()?;
        self.require_writable()?;
        if confirmation != self.project.id.to_string() {
            return Err(Error::Message(
                "confirmation must exactly match the project identity".into(),
            ));
        }
        let store_root = self.store.root.clone();
        let locator = self.locator_path.clone();
        update_registry(self.project.id, None)?;
        fs::remove_file(locator)?;
        fs::remove_dir_all(store_root)?;
        Ok(())
    }
}

impl Context {
    pub fn verify(&self) -> Result<VerifyResult> {
        self.require_owner()?;
        let _lock = self.store.lock()?;
        self.store.require_settled()?;
        let (snapshots, manifests, objects) = self.store.verify_data()?;
        Ok(VerifyResult {
            snapshots,
            manifests,
            objects,
        })
    }
}
