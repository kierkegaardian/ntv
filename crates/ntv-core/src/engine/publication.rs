use super::*;

impl Context {
    pub fn publish(&self, kind: &str, selector: Option<&str>, destination: &Path) -> Result<()> {
        self.publish_paths(kind, selector, destination, &[])
    }

    pub fn publish_paths(
        &self,
        kind: &str,
        selector: Option<&str>,
        destination: &Path,
        paths: &[String],
    ) -> Result<()> {
        self.authorize_command(kind)?;
        self.require_writable()?;
        if kind == "backup" {
            self.require_owner()?;
        }
        let _lock = self.store.lock()?;
        self.store.recover()?;
        // Resolved once, before canonical_target creates the destination's
        // parents: an unknown or ambiguous save changes nothing.
        let snapshot = match kind {
            "restore" => Some(self.resolve_state(selector.unwrap_or("current"))?),
            _ => None,
        };
        let destination = canonical_target(destination)?;
        // Output trees never receive the digest sidecar.
        crate::hash_cache::protect(&destination);
        if destination.starts_with(&self.store.root) || self.store.root.starts_with(&destination) {
            return Err(Error::StoreInsideView);
        }
        if destination.exists()
            && (!destination.is_dir() || fs::read_dir(&destination)?.next().is_some())
        {
            return Err(Error::DestinationNotEmpty(destination));
        }
        let parent = destination.parent().ok_or(Error::Unavailable)?;
        let staging = parent.join(format!(".ntv-output-{}", Uuid::new_v4()));
        match kind {
            "backup" => self.backup_locked(&staging)?,
            "artifact" => self.artifact(&staging)?,
            "restore" => {
                self.restore_snapshot_paths(snapshot.ok_or(Error::Unavailable)?, paths, &staging)?
            }
            "export-git" => self.export_git(&staging)?,
            _ => return Err(Error::Message("unsupported output kind".into())),
        }
        let digest = crate::publication::fingerprint(&staging)?;
        *self.store.request_data.borrow_mut() =
            Some(serde_json::json!({"destination":destination}));
        let state = self.store.state()?;
        let (after, required) = self.install_metadata_operation(
            &state,
            &self.view.principal,
            kind,
            "create authorized output",
            Vec::new(),
        )?;
        self.store.apply_transaction(JournalPayload {
            format: FORMAT_VERSION,
            base_transaction_version: state.transaction_version,
            resulting_state: after,
            required_files: required,
            updates: Vec::new(),
            materialization: None,
            locator_updates: Vec::new(),
            publication: Some(crate::model::Publication {
                staging,
                destination,
                digest,
            }),
        })
    }
}
