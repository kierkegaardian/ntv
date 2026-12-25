use crate::{Error, Result, model::*, retention::*, store::Store};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

impl Store {
    pub(crate) fn main_lineage(&self) -> Result<BTreeSet<Uuid>> {
        let mut ids = BTreeSet::new();
        let mut cursor = Some(self.state()?.head);
        while let Some(id) = cursor {
            if !ids.insert(id) {
                return Err(Error::Integrity("cyclic history".into()));
            }
            cursor = self.snapshot(id)?.parent;
        }
        Ok(ids)
    }

    pub(crate) fn retention(&self) -> Result<RetentionCatalog> {
        let path = self.root.join("retention/catalog.json");
        if !self.has_path(&path)? {
            return Ok(RetentionCatalog::default());
        }
        if self.project()?.format < 4 {
            return Err(Error::Integrity("retention requires format 4".into()));
        }
        let catalog: RetentionCatalog = self.read_json("retention/catalog.json")?;
        for (id, record) in &catalog.archives {
            if id != &record.plan.id
                || plan_id(&record.plan)? != *id
                || record.plan.project_id != self.project()?.id
            {
                return Err(Error::Integrity("invalid archive record".into()));
            }
        }
        Ok(catalog)
    }

    pub(crate) fn archive_missing(&self, digest: &str, size: u64) -> Result<bool> {
        Ok(self.retention()?.archives.values().any(|r| {
            r.disposition != ArchiveDisposition::Restored
                && r.plan.objects.get(digest) == Some(&size)
        }))
    }

    pub(crate) fn verify_historical_entry(&self, entry: &ManifestEntry) -> Result<()> {
        if self.has_path(self.object_path(&entry.blob)?)? {
            if self.verified_blob_size(&entry.blob)? == entry.size {
                return Ok(());
            }
        } else if self.archive_missing(&entry.blob, entry.size)? {
            return Ok(());
        }
        Err(Error::Integrity(
            "historical content is missing or invalid".into(),
        ))
    }

    pub(crate) fn check_history_boundary(&self, sequence: u64, paths: &[String]) -> Result<()> {
        for record in self.retention()?.archives.values() {
            if record.disposition != ArchiveDisposition::Restored
                && record
                    .plan
                    .entries
                    .iter()
                    .any(|s| s.sequence == sequence && paths.iter().any(|p| s.paths.contains(p)))
            {
                return Err(Error::HistoryArchived);
            }
        }
        Ok(())
    }

    pub(crate) fn require_refreshed_history(&self, task: &Session) -> Result<()> {
        let catalog = self.retention()?;
        if catalog.acknowledged.get(&task.id).copied().unwrap_or(0) < catalog.generation {
            return Err(Error::RefreshRequired);
        }
        Ok(())
    }

    pub(crate) fn acknowledge_history(&self, task: Uuid) -> Result<MutableUpdate> {
        let mut catalog = self.retention()?;
        catalog.acknowledged.insert(task, catalog.generation);
        Store::mutable_update("retention/catalog.json".into(), &catalog)
    }

    // Metadata pins include revoked execution/handoff custody. They may retain
    // extra bytes, but must never lose a recovery input to gain space.
    pub(crate) fn retention_pins(&self) -> Result<BTreeSet<String>> {
        let mut pins = BTreeSet::new();
        let mut manifests = BTreeSet::new();
        for directory in [
            "sessions",
            "executions",
            "handoffs",
            "conflicts",
            "recovery",
            "requests",
        ] {
            if !self.has_path(self.root.join(directory))? {
                continue;
            }
            for path in self.data_files(&self.root.join(directory), true)? {
                if path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .starts_with(".ntv-tmp-")
                {
                    continue;
                }
                if directory == "recovery"
                    && path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .starts_with("navigation-state-")
                {
                    let relative = path
                        .strip_prefix(&self.root)
                        .map_err(|_| Error::Unavailable)?
                        .to_str()
                        .ok_or(Error::Unavailable)?;
                    let nav: crate::navigation::Navigation =
                        serde_json::from_slice(&self.navigation_bytes(relative)?)?;
                    nav.bounds()?;
                    if path.file_name().unwrap_or_default().to_string_lossy()
                        != format!("navigation-state-{}.json", nav.head)
                    {
                        return Err(Error::Integrity(
                            "invalid navigation custody identity".into(),
                        ));
                    }
                    if self.has_path(self.root.join(format!("snapshots/{}.json", nav.head)))? {
                        self.navigation_custody(&self.snapshot(nav.head)?)?
                            .ok_or_else(|| {
                                Error::Integrity("navigation custody marker missing".into())
                            })?;
                    }
                    for digest in &nav.content_pins {
                        self.object_relative_path(digest)?;
                        pins.insert(digest.clone());
                    }
                    for step in nav.past.iter().chain(&nav.future) {
                        let mut inputs = vec![
                            self.snapshot_manifest(step.before)?,
                            self.snapshot_manifest(step.after)?,
                        ];
                        if let Some(m) = &step.work_after {
                            inputs.push(self.manifest(m)?);
                        }
                        for input in inputs {
                            for entry in input.entries {
                                if step.paths.as_ref().is_some_and(|paths| {
                                    !paths
                                        .iter()
                                        .any(|p| crate::path::rule_covers(p, &entry.path))
                                }) {
                                    continue;
                                }
                                self.verify_historical_entry(&entry)?;
                                if self.has_path(self.object_path(&entry.blob)?)? {
                                    pins.insert(entry.blob);
                                }
                            }
                        }
                    }
                    continue;
                }
                let value: serde_json::Value =
                    serde_json::from_slice(&self.read_bytes(path.as_path())?)?;
                self.pin_value(&value, &mut pins, &mut manifests)?;
            }
        }
        for digest in manifests {
            pins.extend(self.manifest(&digest)?.entries.into_iter().map(|e| e.blob));
        }
        Ok(pins)
    }

    fn pin_value(
        &self,
        value: &serde_json::Value,
        pins: &mut BTreeSet<String>,
        manifests: &mut BTreeSet<String>,
    ) -> Result<()> {
        match value {
            serde_json::Value::String(s) => {
                if s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit()) {
                    if self.has_path(self.root.join(format!("manifests/{s}.json")))? {
                        manifests.insert(s.clone());
                    }
                    if self.has_path(self.object_path(s)?)?
                        || self
                            .retention()?
                            .archives
                            .values()
                            .any(|r| r.plan.objects.contains_key(s))
                    {
                        pins.insert(s.clone());
                    }
                }
                if let Ok(id) = Uuid::parse_str(s)
                    && self.has_path(self.root.join(format!("snapshots/{id}.json")))?
                {
                    manifests.insert(self.snapshot(id)?.manifest);
                }
            }
            serde_json::Value::Array(a) => {
                for v in a {
                    self.pin_value(v, pins, manifests)?;
                }
            }
            serde_json::Value::Object(o) => {
                for v in o.values() {
                    self.pin_value(v, pins, manifests)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    pub(crate) fn reclaimable(
        &self,
        selection: &ArchiveSelection,
        boundary: u64,
        candidates: &BTreeMap<String, u64>,
    ) -> Result<BTreeMap<String, u64>> {
        let mut needed = self.retention_pins()?;
        // Attachments are not in any saved file list; archiving keeps them.
        needed.extend(self.attachment_blobs()?);
        let catalog = self.retention()?;
        let main = self.main_lineage()?;
        for path in self.json_files(&self.root.join("snapshots"))? {
            let s: Snapshot = serde_json::from_slice(&self.read_bytes(path)?)?;
            for e in self.manifest(&s.manifest)?.entries {
                let already_retired = catalog.archives.values().any(|r| {
                    r.disposition != ArchiveDisposition::Restored
                        && r.plan
                            .entries
                            .iter()
                            .any(|a| a.state == s.id && a.entries.contains(&e))
                });
                if !main.contains(&s.id)
                    || s.id == self.state()?.head
                    || (!already_retired
                        && (s.sequence >= boundary || !selected(selection, &e.path)))
                {
                    needed.insert(e.blob);
                }
            }
        }
        Ok(candidates
            .iter()
            .filter(|(d, _)| !needed.contains(*d))
            .map(|(d, n)| (d.clone(), *n))
            .collect())
    }

    pub(crate) fn verify_retained_content(&self) -> Result<()> {
        let catalog = self.retention()?;
        let pins = self.retention_pins()?;
        for d in pins {
            self.verified_blob_size(&d)?;
        }
        for path in self.json_files(&self.root.join("snapshots"))? {
            let s: Snapshot = serde_json::from_slice(&self.read_bytes(path)?)?;
            for e in self.manifest(&s.manifest)?.entries {
                let archived = catalog.archives.values().any(|r| {
                    r.disposition != ArchiveDisposition::Restored
                        && s.sequence < r.plan.boundary
                        && selected(&r.plan.selection, &e.path)
                        && r.plan.entries.iter().any(|a| {
                            a.state == s.id && a.sequence == s.sequence && a.entries.contains(&e)
                        })
                });
                if (s.id == self.state()?.head || !archived)
                    && self.verified_blob_size(&e.blob)? != e.size
                {
                    return Err(Error::Integrity("retained content is invalid".into()));
                }
            }
        }
        Ok(())
    }
}
