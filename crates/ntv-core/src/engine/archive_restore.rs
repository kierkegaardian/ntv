use super::*;
use crate::retention::*;

impl Context {
    pub fn unarchive(&self, file: &Path) -> Result<String> {
        self.require_owner()?;
        let _lock = self.store.lock()?;
        self.store.recover()?;
        self.require_writable()?;
        let (pack, checksum) = crate::archive_pack::read(file)?;
        let mut catalog = self.store.retention()?;
        let record = catalog
            .archives
            .get_mut(&pack.plan.id)
            .ok_or(Error::Unavailable)?;
        if pack.plan.project_id != self.project.id || record.checksum != checksum {
            return Err(Error::Integrity(
                "archive does not match this project's record".into(),
            ));
        }
        for (digest, encoded) in &pack.objects {
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(encoded)
                .map_err(|_| Error::Integrity("invalid archive encoding".into()))?;
            self.store.install_blob(digest, &bytes)?;
            crate::fault::point("archive_restore_object")?;
        }
        record.disposition = ArchiveDisposition::Restored;
        record.cleanup = false;
        self.archive_metadata(
            "unarchive",
            vec![Store::mutable_update(
                "retention/catalog.json".into(),
                &catalog,
            )?],
            serde_json::json!({"archive":pack.plan.id}),
        )?;
        Ok(pack.plan.id)
    }

    pub fn archive_delete_preview(&self, file: &Path) -> Result<serde_json::Value> {
        self.require_owner()?;
        let _lock = self.store.lock()?;
        self.store.recover()?;
        let file = crate::archive_pack::destination(&self.store, file)?;
        let (pack, checksum) = crate::archive_pack::read(&file)?;
        let catalog = self.store.retention()?;
        let record = catalog
            .archives
            .get(&pack.plan.id)
            .ok_or(Error::Unavailable)?;
        if pack.plan.project_id != self.project.id || checksum != record.checksum || record.cleanup
        {
            return Err(Error::Integrity("archive is not ready for deletion".into()));
        }
        self.store.verify_data()?;
        Ok(
            serde_json::json!({"archive":pack.plan.id,"checksum":checksum,"file":file,
            "bytes":fs::metadata(&file)?.len(),"permanent":true}),
        )
    }

    pub fn archive_delete(&self, file: &Path, expected_checksum: &str) -> Result<()> {
        self.require_owner()?;
        let _lock = self.store.lock()?;
        self.store.recover()?;
        if self.store.archive_deletion_pending()? {
            return Err(Error::RecoveryPending);
        }
        let preview = self.archive_delete_preview(file)?;
        if preview["checksum"].as_str() != Some(expected_checksum) {
            return Err(Error::StaleView);
        }
        let path: PathBuf = serde_json::from_value(preview["file"].clone())?;
        let id = preview["archive"].as_str().ok_or(Error::Unavailable)?;
        use std::os::unix::fs::MetadataExt;
        let meta = fs::symlink_metadata(&path)?;
        let deletion = crate::archive_cleanup::ArchiveDeletion {
            path,
            checksum: expected_checksum.into(),
            device: meta.dev(),
            inode: meta.ino(),
            instance_id: self.project.instance_id.ok_or(Error::Unavailable)?,
            done: false,
            request_id: self.store.request.borrow().as_ref().map(|r| r.id),
        };
        self.archive_metadata(
            "archive-delete",
            vec![Store::mutable_update(
                "retention/deletion.json".into(),
                &deletion,
            )?],
            serde_json::json!({"archive":id,"deleted":true}),
        )?;
        self.store.finish_archive_deletion()?;
        if self.store.archive_deletion_pending()? {
            return Err(Error::RecoveryPending);
        }
        Ok(())
    }
}

impl Context {
    pub fn archive_deletion_pending(&self) -> Result<bool> {
        self.require_owner()?;
        self.store.archive_deletion_pending()
    }

    pub fn archive_delete_cancel(&self) -> Result<()> {
        self.require_owner()?;
        let _lock = self.store.lock()?;
        let previous = self.store.defer_archive_deletion.replace(true);
        let result = (|| {
            self.store.recover()?;
            let mut record: crate::archive_cleanup::ArchiveDeletion =
                self.store.read_json("retention/deletion.json")?;
            if record.done || Some(record.instance_id) != self.project.instance_id {
                return Err(Error::Unavailable);
            }
            record.done = true;
            let mut updates = vec![Store::mutable_update(
                "retention/deletion.json".into(),
                &record,
            )?];
            if let Some(id) = record.request_id {
                updates.push(Store::mutable_update(
                    format!("retention/cancelled-deletions/{id}.json"),
                    &record,
                )?);
            }
            self.archive_metadata(
                "archive-delete-cancel",
                updates,
                serde_json::json!({"cancelled":true}),
            )
        })();
        self.store.defer_archive_deletion.set(previous);
        result
    }
}
