use super::*;

impl Context {
    pub fn upgrade(&mut self) -> Result<Option<PathBuf>> {
        self.require_owner()?;
        let _lock = self.store.lock()?;
        self.store.recover()?;
        if self.store.project()?.format == crate::model::STORE_FORMAT_VERSION {
            return Ok(None);
        }
        let backup = data_root()?
            .join("backups")
            .join(self.project.id.to_string())
            .join(format!("before-upgrade-{}.ntvb", Uuid::new_v4()));
        self.backup_locked(&backup)?;
        // The whole file validates as a backup of this project (including
        // archive packs a backup embeds from outside the store).
        let bundle = super::bundle_validation::load(&backup, Some(self.project.id))?;
        let files = bundle.store.bundle_files.ok_or(Error::Unavailable)?;
        for path in files.paths() {
            if path.starts_with("retention/packs/") && !self.store.root.join(path).exists() {
                continue; // an embedded copy of an external archive (checked above)
            }
            let mut stored = crate::streaming::open(&self.store.root, Path::new(path))?;
            let (digest, _) = crate::streaming::copy(&mut stored, None)?;
            if digest != files.digest(path)?.to_hex().as_str() {
                return Err(Error::Integrity(
                    "pre-upgrade backup differs from store".into(),
                ));
            }
        }
        crate::fault::point("upgrade_backup_verified")?;
        // Every saved file list must read back intact before the format
        // changes (a full verify, as `ntv verify` runs it).
        self.store.verify_data()?;
        crate::fault::point("upgrade_verified")?;
        *self.store.request_data.borrow_mut() = Some(serde_json::json!({"backup":backup}));
        let state = self.store.state()?;
        let (state_after, mut required) = self.install_metadata_operation(
            &state,
            &self.project.owner,
            "upgrade",
            "upgrade after verified native backup",
            Vec::new(),
        )?;
        let mut project = self.store.project()?;
        project.format = crate::model::STORE_FORMAT_VERSION;
        if project.instance_id.is_none() {
            project.instance_id = Some(Uuid::new_v4());
        }
        let mut updates = vec![Store::mutable_update("project.json".into(), &project)?];
        let policy = self.store.policy()?;
        let mut migrated = Vec::new();
        // Format 4 -> 5 changes nothing already written: work records,
        // access and every saved file list stay exactly as they are.
        let sessions = if self.project.format < 4 {
            crate::verify_links::json_files(&self.store.root.join("sessions"))?
        } else {
            Vec::new()
        };
        for path in sessions {
            let mut work: Session = serde_json::from_slice(&fs::read(path)?)?;
            if work.delivered_manifest.is_none() {
                // V1's base projection predates later saves. Freeze the saved
                // projection that was actually present before unsaved edits.
                let delivered = delivered_project(
                    &self.store.snapshot_manifest(work.current_snapshot)?,
                    &policy,
                    &project.owner,
                    &work.principal,
                );
                let (digest, path) = self.store.install_manifest(&delivered)?;
                required.push(path);
                work.delivered_manifest = Some(digest);
            }
            if self.project.format < 3 {
                work.authorization = Some(crate::authorization::AssignmentAuthorization {
                    scope: crate::authorization::TaskScope::from_policy(&policy, &work.principal),
                    revision: 1,
                    active_session: None,
                    pending_handoff: None,
                    root_instance: if project.historical_work_roots {
                        None
                    } else {
                        project.instance_id
                    },
                });
            }
            migrated.push(work.name.clone());
            updates.push(Store::mutable_update(
                format!("sessions/{}.json", work.name),
                &work,
            )?);
        }
        *self.store.request_data.borrow_mut() = Some(if self.project.format < 4 {
            serde_json::json!({"backup":backup,
            "inactive_work":migrated,"next_action":"issue agent access (ntv work access issue NAME) to resume work; default commands are inspect and save"})
        } else {
            serde_json::json!({"backup":backup,"format":project.format})
        });
        self.store.apply_transaction(JournalPayload {
            publication: None,
            format: FORMAT_VERSION,
            base_transaction_version: state.transaction_version,
            resulting_state: state_after,
            required_files: required,
            updates,
            materialization: None,
            locator_updates: Vec::new(),
        })?;
        self.project = project;
        Ok(Some(backup))
    }
}

impl Context {
    /// Explicit owner recovery entrypoint for a restored store whose former
    /// materialized owner directory no longer exists. Trusted-host boundary.
    pub fn owner_for_upgrade(path: &Path) -> Result<Self> {
        let store = Store::new(fs::canonicalize(path)?);
        store.verify_permissions()?;
        {
            let _lock = store.lock()?;
            store.recover()?;
        }
        let project = store.project()?;
        for entry in crate::verify_links::json_files(&store.root.join("views"))? {
            let view: ViewRecord = serde_json::from_slice(&fs::read(entry)?)?;
            if view.kind == ViewKind::Owner
                && view.principal == project.owner
                && view.project_id == project.id
            {
                let root = view.root.clone();
                let locator = Locator {
                    format: FORMAT_VERSION,
                    project_id: project.id,
                    view_id: view.id,
                    view_version: view.version,
                    store_path: Some(store.root.clone()),
                };
                return Ok(Self {
                    locator_path: root.join(".ntv"),
                    root,
                    locator,
                    store,
                    project,
                    view,
                });
            }
        }
        Err(Error::InvalidLocator)
    }
}
