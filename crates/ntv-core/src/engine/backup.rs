//! Writing a native backup of a project's history, and restoring one.
use super::*;
use crate::backup_envelope::Writer;

impl Context {
    pub fn backup(&self, output: &Path) -> Result<()> {
        self.require_owner()?;
        crate::backup_output::require_absent(output)?;
        // Require an existing parent: containment refusal must not first create
        // directories inside a protected store or source view.
        let output = {
            let parent = output
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."));
            fs::canonicalize(parent)?.join(output.file_name().ok_or(Error::Unavailable)?)
        };
        if output.starts_with(&self.store.root)
            || self.store.root.starts_with(&output)
            || output.starts_with(&self.root)
            || self.root.starts_with(&output)
        {
            return Err(Error::StoreInsideView);
        }
        let _lock = self.store.lock()?;
        self.store.require_settled()?;
        self.backup_locked(&output)
    }

    pub(super) fn backup_locked(&self, output: &Path) -> Result<()> {
        self.store.verify_data()?;
        let retention = self.store.retention()?;
        let mut files = self.backup_sources()?;
        for record in retention.archives.values() {
            if record.disposition != crate::retention::ArchiveDisposition::Archived {
                continue;
            }
            // Read now, so that a missing archive is refused before writing;
            // kept only while it is written.
            let pack = crate::archive_pack::verified_record(&self.store, record)?;
            let path = format!("retention/packs/{}.ntva", record.plan.id);
            let size = serde_json::to_vec(&pack)?.len() as u64;
            files.entry(path).or_insert(Source::Archive(record, size));
        }
        let size = |s: &Source| match s {
            Source::Stored(size) | Source::Archive(_, size) => *size,
        };
        // Headers and padding take less than 2 KiB each.
        let needed = files.values().map(|s| size(s) + 2048).sum::<u64>() + 8192;
        crate::backup_output::create_with(output, needed, |out| {
            let mut backup = Writer::begin(out, self.project.id)?;
            for (path, source) in &files {
                match source {
                    Source::Stored(_) => self.back_up_stored(&mut backup, path)?,
                    Source::Archive(record, size) => {
                        let pack = crate::archive_pack::verified_record(&self.store, record)?;
                        let bytes = serde_json::to_vec(&pack)?;
                        backup.entry(path, *size, &mut bytes.as_slice())?;
                    }
                }
            }
            backup.finish()?;
            Ok(())
        })
    }

    /// Every file of the history store that a backup holds, by path.
    fn backup_sources(&self) -> Result<BTreeMap<String, Source<'_>>> {
        let mut files = BTreeMap::new();
        for result in WalkDir::new(&self.store.root).follow_links(false) {
            let entry =
                result.map_err(|error| Error::Message(format!("bundle scan failed: {error}")))?;
            if entry.file_type().is_dir() {
                continue;
            }
            // A link or special file would be left out silently (review
            // round 9): stop instead, as verify-before-backup does elsewhere.
            let unexpected = || Error::Integrity("unexpected entry in the store".into());
            if !entry.file_type().is_file() {
                return Err(unexpected());
            }
            let relative = entry
                .path()
                .strip_prefix(&self.store.root)
                .map_err(|_| Error::UnsafePath(entry.path().display().to_string()))?;
            let path = relative.to_str().ok_or_else(unexpected)?;
            if path == "lock"
                || path == "transaction.json"
                || path.starts_with("materialized/")
                || path.contains(".ntv-tmp-")
            {
                continue;
            }
            // Every entry must be one a restore accepts.
            if !crate::backup_names::valid(path) {
                return Err(unexpected());
            }
            let size = entry.metadata().map_err(|_| Error::Unavailable)?.len();
            crate::backup_envelope::check_size(path, size)?;
            files.insert(path.to_owned(), Source::Stored(size));
        }
        Ok(files)
    }

    /// Anchored, no-follow and fenced (review round 10); content must still
    /// be what its name says.
    fn back_up_stored(&self, backup: &mut Writer<impl std::io::Write>, path: &str) -> Result<()> {
        let mut file = crate::streaming::open(&self.store.root, Path::new(path))?;
        let fence = crate::streaming::Fence {
            file: file.try_clone()?,
            root: self.store.root.clone(),
            relative: path.into(),
            before: file.metadata()?,
        };
        let digest = backup.entry(path, fence.before.len(), &mut file)?;
        fence.check()?;
        if let Some(name) = path.strip_prefix("objects/")
            && name.replace('/', "") != digest.to_hex().as_str()
        {
            return Err(Error::Integrity("content checksum mismatch".into()));
        }
        Ok(())
    }
}

/// Where the bytes of one backup entry come from, and how many there are.
enum Source<'a> {
    Stored(u64),
    Archive(&'a crate::retention::ArchiveRecord, u64),
}

pub fn restore_backup(bundle_path: &Path, store_path: &Path) -> Result<Uuid> {
    restore_backup_requested(bundle_path, store_path, None)
}

pub fn restore_backup_requested(
    bundle_path: &Path,
    store_path: &Path,
    request_id: Option<Uuid>,
) -> Result<Uuid> {
    let requested_store = canonical_target(store_path)?;
    let fingerprint = blake3::hash(&serde_json::to_vec(&(
        "restore-backup",
        bundle_path,
        &requested_store,
    ))?)
    .to_hex()
    .to_string();
    let request_path = request_id
        .map(|id| restore_request::restore_request_path(&requested_store, id))
        .transpose()?;
    let _request_lock = request_path
        .as_ref()
        .map(|p| bootstrap::bootstrap_lock(p))
        .transpose()?;
    if let Some(path) = &request_path
        && path.exists()
    {
        let mut record: restore_request::RestoreRequest = serde_json::from_slice(&fs::read(path)?)?;
        if record.fingerprint != fingerprint {
            return Err(Error::RequestMismatch);
        }
        restore_request::finish_restore_request(path, &mut record)?;
        return Ok(record.project_id);
    }
    let validated = super::bundle_validation::load(bundle_path, None)?;
    let project_id = validated.store.project()?.id;
    let files = validated.store.bundle_files.ok_or(Error::Unavailable)?;
    let store_path = requested_store;
    let parent = store_path
        .parent()
        .ok_or_else(|| Error::UnsafePath(store_path.display().to_string()))?;
    let there = store_path.exists();
    if there && (!store_path.is_dir() || fs::read_dir(&store_path)?.next().is_some()) {
        return Err(Error::StoreNotEmpty(store_path));
    }
    crate::backup_output::require_space(parent, files.space())?;
    if there {
        fs::remove_dir(&store_path)?;
    }
    let temporary = parent.join(format!(".ntv-restore-{}", Uuid::new_v4()));
    let store = Store::new(temporary.clone());
    let install = (|| -> Result<Project> {
        store.create_layout()?;
        files.extract(&temporary)?;
        crate::fault::point("restore_extracted")?;
        let project = store.project()?;
        if project.id != project_id {
            return Err(Error::Integrity("bundle project identity mismatch".into()));
        }
        store.verify_permissions()?;
        store.verify_data()?;
        store.reset_restored_authorization()?;
        store.verify_data()?;
        sync_dir(&temporary)?;
        Ok(project)
    })();
    let project = match install {
        Ok(project) => project,
        Err(error) => {
            if temporary.exists() {
                let _ = fs::remove_dir_all(&temporary);
            }
            return Err(error);
        }
    };
    if let Some(path) = &request_path {
        let digest = crate::publication::fingerprint(&temporary)?;
        let mut record = restore_request::RestoreRequest {
            fingerprint,
            project_id: project.id,
            publication: crate::model::Publication {
                staging: temporary,
                destination: store_path,
                digest,
            },
            complete: false,
        };
        atomic_write(path, &serde_json::to_vec_pretty(&record)?, 0o600)?;
        restore_request::finish_restore_request(path, &mut record)?;
        return Ok(project.id);
    }
    fs::rename(&temporary, &store_path)?;
    sync_dir(parent)?;
    set_mode(&store_path, 0o700)?;
    if read_registry()?
        .projects
        .get(&project.id)
        .is_none_or(|path| path == &store_path)
    {
        update_registry(project.id, Some(&store_path))?;
    }
    Ok(project.id)
}
