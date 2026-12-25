use super::*;
use crate::retention::*;

impl Context {
    pub fn archive_preview(&self, mut selection: ArchiveSelection) -> Result<ArchivePlan> {
        self.require_owner()?;
        let _lock = self.store.lock()?;
        self.store.require_settled()?;
        self.require_writable()?;
        if selection.all != selection.paths.is_empty() {
            return Err(Error::InvalidScope);
        }
        selection.paths = selection
            .paths
            .iter()
            .map(|p| normalize_relative(Path::new(p), false))
            .collect::<Result<_>>()?;
        selection.paths.sort();
        selection.paths.dedup();
        selection.output = crate::archive_pack::destination(&self.store, &selection.output)?;
        crate::backup_output::require_absent(&selection.output)?;
        let state = self.store.state()?;
        let boundary_id = self.resolve_state(&selection.keep_from)?;
        let boundary = self.store.snapshot(boundary_id)?.sequence;
        let mut cursor = Some(state.head);
        let mut found = false;
        while let Some(id) = cursor {
            if id == boundary_id {
                found = true;
                break;
            }
            cursor = self.store.snapshot(id)?.parent;
        }
        if !found {
            return Err(Error::UnknownState(selection.keep_from));
        }
        selection.keep_from = boundary.to_string();
        self.store.verify_data()?;
        let main = self.store.main_lineage()?;
        let catalog = self.store.retention()?;
        let mut universe = BTreeSet::new();
        for id in &main {
            let s = self.store.snapshot(*id)?;
            if s.sequence <= boundary {
                universe.extend(
                    self.store
                        .manifest(&s.manifest)?
                        .entries
                        .into_iter()
                        .filter(|e| selected(&selection, &e.path))
                        .map(|e| e.path),
                );
            }
        }
        let mut entries = Vec::new();
        let mut objects = BTreeMap::new();
        for file in crate::verify_links::json_files(&self.store.root.join("snapshots"))? {
            let snapshot: Snapshot = serde_json::from_slice(&fs::read(file)?)?;
            if snapshot.sequence >= boundary || !main.contains(&snapshot.id) {
                continue;
            }
            let paths: Vec<String> = universe
                .iter()
                .filter(|p| {
                    !catalog.archives.values().any(|r| {
                        r.disposition != ArchiveDisposition::Restored
                            && r.plan
                                .entries
                                .iter()
                                .any(|s| s.state == snapshot.id && s.paths.contains(p))
                    })
                })
                .cloned()
                .collect();
            if paths.is_empty() {
                continue;
            }
            let selected_entries: Vec<_> = self
                .store
                .manifest(&snapshot.manifest)?
                .entries
                .into_iter()
                .filter(|e| paths.contains(&e.path))
                .collect();
            for e in &selected_entries {
                objects.insert(e.blob.clone(), e.size);
            }
            entries.push(ArchivedState {
                paths,
                state: snapshot.id,
                sequence: snapshot.sequence,
                entries: selected_entries,
            });
        }
        if entries.is_empty() {
            return Err(Error::Message(
                "no newly selected older history to archive".into(),
            ));
        }
        entries.sort_by_key(|s| s.sequence);
        let reclaim = self.store.reclaimable(&selection, boundary, &objects)?;
        let mut plan = ArchivePlan {
            id: String::new(),
            project_id: self.project.id,
            instance_id: self.project.instance_id.ok_or(Error::UpgradeRequired)?,
            transaction: state.transaction_version,
            boundary,
            selection,
            entries,
            objects,
            reclaim,
        };
        plan.id = plan_id(&plan)?;
        Ok(plan)
    }

    pub fn archive(&self, selection: ArchiveSelection, expected_plan: &str) -> Result<String> {
        self.require_owner()?;
        let _lock = self.store.lock()?;
        self.store.recover()?;
        let plan = self.archive_preview(selection)?;
        if plan.id != expected_plan {
            return Err(Error::StaleView);
        }
        self.archive_execute_plan(plan, None)
    }

    pub(super) fn archive_execute_plan(
        &self,
        plan: ArchivePlan,
        grant: Option<ArchiveGrant>,
    ) -> Result<String> {
        self.require_writable()?;
        if plan_id(&plan)? != plan.id
            || plan.project_id != self.project.id
            || Some(plan.instance_id) != self.project.instance_id
        {
            return Err(Error::OperationDenied);
        }
        let state = self.store.state()?;
        let expected = if grant.is_some() {
            plan.transaction + 1
        } else {
            plan.transaction
        };
        if state.transaction_version != expected {
            return Err(Error::StaleView);
        }
        let output = crate::archive_pack::destination(&self.store, &plan.selection.output)?;
        crate::backup_output::require_absent(&output)?;
        let bytes = crate::archive_pack::encode(&self.store, &plan)?;
        let (_, checksum) = crate::archive_pack::decode(&bytes)?;
        let staging = output
            .parent()
            .ok_or(Error::Unavailable)?
            .join(format!(".ntv-archive-{}", Uuid::new_v4()));
        crate::backup_output::create(&staging, &bytes)?;
        let (_, staged_checksum) = crate::archive_pack::read(&staging)?;
        if staged_checksum != checksum {
            return Err(Error::Integrity("archive staging mismatch".into()));
        }
        crate::fault::point("archive_verified")?;
        let mut catalog = self.store.retention()?;
        catalog.generation = catalog
            .generation
            .checked_add(1)
            .ok_or(Error::Unavailable)?;
        catalog.archives.insert(
            plan.id.clone(),
            ArchiveRecord {
                plan: plan.clone(),
                checksum,
                disposition: ArchiveDisposition::Archived,
                cleanup: true,
            },
        );
        let action = if grant.is_some() {
            "archive-run"
        } else {
            "archive"
        };
        let mut updates = vec![Store::mutable_update(
            "retention/catalog.json".into(),
            &catalog,
        )?];
        if let Some(mut grant) = grant {
            grant.completed = true;
            updates.push(Store::mutable_update(
                format!("retention/grants/{}.json", grant.id),
                &grant,
            )?);
        }
        *self.store.request_data.borrow_mut() = Some(serde_json::json!({"archive":plan.id}));
        let (after, required) = self.install_metadata_operation(
            &state,
            &self.view.principal,
            action,
            "archive owner-selected older history",
            Vec::new(),
        )?;
        let digest = crate::publication::fingerprint(&staging)?;
        self.store.apply_transaction(JournalPayload {
            format: 1,
            base_transaction_version: state.transaction_version,
            resulting_state: after,
            required_files: required,
            updates,
            materialization: None,
            locator_updates: Vec::new(),
            publication: Some(crate::model::Publication {
                staging,
                destination: output,
                digest,
            }),
        })?;
        crate::fault::point("archive_catalog_committed")?;
        self.store.finish_archive_cleanup()?;
        Ok(plan.id)
    }
}
