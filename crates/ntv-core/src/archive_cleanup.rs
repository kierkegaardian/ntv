use crate::{Error, Result, retention::*, store::Store};
use std::fs;

#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct ArchiveDeletion {
    pub path: std::path::PathBuf,
    pub checksum: String,
    pub device: u64,
    pub inode: u64,
    pub instance_id: uuid::Uuid,
    pub done: bool,
    pub request_id: Option<uuid::Uuid>,
}

impl Store {
    pub(crate) fn archive_deletion_pending(&self) -> Result<bool> {
        if !self.root.join("retention/deletion.json").try_exists()? {
            return Ok(false);
        }
        let record: ArchiveDeletion = self.read_json("retention/deletion.json")?;
        Ok(!record.done && Some(record.instance_id) == self.project()?.instance_id)
    }

    pub(crate) fn finish_archive_deletion(&self) -> Result<()> {
        if self.defer_archive_deletion.get() {
            return Ok(());
        }
        let path = self.root.join("retention/deletion.json");
        if !path.try_exists()? {
            return Ok(());
        }
        let mut record: ArchiveDeletion = self.read_json("retention/deletion.json")?;
        if record.done || Some(record.instance_id) != self.project()?.instance_id {
            return Ok(());
        }
        // External storage may be offline. Keep exact destructive intent pending;
        // normal local work must remain usable and a replacement is never unlinked.
        let destination = match crate::archive_pack::destination(self, &record.path) {
            Ok(path) => path,
            Err(_) => return Ok(()),
        };
        match fs::symlink_metadata(&destination) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Ok(()),
            Ok(meta) => {
                use std::os::unix::fs::MetadataExt;
                if meta.dev() != record.device
                    || meta.ino() != record.inode
                    || meta.file_type().is_symlink()
                {
                    return Ok(());
                }
                let (_, checksum) = match crate::archive_pack::read(&destination) {
                    Ok(pack) => pack,
                    Err(_) => return Ok(()),
                };
                if checksum != record.checksum {
                    return Ok(());
                }
                if fs::remove_file(&destination).is_err() {
                    return Ok(());
                }
                if crate::fsutil::sync_dir(destination.parent().ok_or(Error::Unavailable)?).is_err()
                {
                    return Ok(());
                }
                crate::fault::point("archive_deleted")?;
            }
        }
        if crate::fsutil::sync_dir(destination.parent().ok_or(Error::Unavailable)?).is_err() {
            return Ok(());
        }
        // Only a completed unlink (or verified absence at the reachable parent)
        // changes archive custody. Cancelling pending intent must not claim deletion.
        let mut catalog = self.retention()?;
        for archive in catalog.archives.values_mut() {
            if archive.checksum == record.checksum
                && archive.disposition != ArchiveDisposition::Restored
            {
                archive.disposition = ArchiveDisposition::Deleted;
            }
        }
        crate::fsutil::atomic_write(
            &self.root.join("retention/catalog.json"),
            &serde_json::to_vec(&catalog)?,
            0o600,
        )?;
        record.done = true;
        crate::fsutil::atomic_write(&path, &serde_json::to_vec(&record)?, 0o600)
    }

    pub(crate) fn finish_archive_cleanup(&self) -> Result<()> {
        if !self.root.join("retention/catalog.json").try_exists()?
            && !self.root.join("retention/deletion.json").try_exists()?
        {
            return Ok(());
        }
        if self.project()?.format < 4 {
            return Ok(());
        }
        let mut catalog = self.retention()?;
        let mut changed = false;
        for record in catalog.archives.values_mut() {
            if !record.cleanup {
                continue;
            }
            changed = true;
            if Some(record.plan.instance_id) != self.project()?.instance_id {
                // A restored store has no authority to mutate source-store paths.
                record.cleanup = false;
                continue;
            }
            if record.disposition != ArchiveDisposition::Archived {
                return Err(Error::Integrity("invalid archive cleanup state".into()));
            }
            // External packs may be offline or damaged. Keep cleanup pending and
            // all remaining local bytes; explicit unarchive can supply a valid copy.
            if crate::archive_pack::verified_record(self, record).is_err() {
                continue;
            }
            let candidates = self.reclaimable(
                &record.plan.selection,
                record.plan.boundary,
                &record.plan.reclaim,
            )?;
            for (digest, size) in candidates {
                let path = self.object_path(&digest)?;
                match fs::symlink_metadata(&path) {
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                    Err(e) => return Err(e.into()),
                    Ok(m) if !m.is_file() || m.file_type().is_symlink() => {
                        return Err(Error::Integrity("unexpected archive cleanup entry".into()));
                    }
                    _ => {}
                }
                if self.verified_blob_size(&digest)? != size {
                    return Err(Error::Integrity("archive cleanup size mismatch".into()));
                }
                fs::remove_file(&path)?;
                crate::fsutil::sync_dir(path.parent().ok_or(Error::Unavailable)?)?;
                crate::fault::point("archive_object_removed")?;
            }
            record.cleanup = false;
        }
        if changed {
            crate::fsutil::atomic_write(
                &self.root.join("retention/catalog.json"),
                &serde_json::to_vec(&catalog)?,
                0o600,
            )?;
        }
        self.finish_archive_deletion()
    }
}
