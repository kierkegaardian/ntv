use crate::{Error, Result, model::Manifest, retention::*, store::Store};
use base64::Engine;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

pub(crate) const MAX_PACK: u64 = 128 * 1024 * 1024;

pub(crate) fn destination(store: &Store, path: &Path) -> Result<PathBuf> {
    let path = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()?.join(path)
    };
    let mut cursor = PathBuf::new();
    for component in path.components() {
        if matches!(component, std::path::Component::ParentDir) {
            return Err(Error::Unavailable);
        }
        cursor.push(component);
        if let Ok(meta) = fs::symlink_metadata(&cursor)
            && meta.file_type().is_symlink()
        {
            return Err(Error::Unavailable);
        }
    }
    let parent = fs::canonicalize(path.parent().ok_or(Error::Unavailable)?)?;
    let output = parent.join(path.file_name().ok_or(Error::Unavailable)?);
    if output.starts_with(&store.root) || store.root.starts_with(&output) {
        return Err(Error::StoreInsideView);
    }
    for file in crate::verify_links::json_files(&store.root.join("views"))? {
        let view: crate::model::ViewRecord = serde_json::from_slice(&fs::read(file)?)?;
        if output.starts_with(&view.root) || view.root.starts_with(&output) {
            return Err(Error::StoreInsideView);
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let meta = fs::metadata(&parent)?;
        if meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o022 != 0 {
            return Err(Error::Message(
                "archive destination parent must be owner-controlled and not group/world writable"
                    .into(),
            ));
        }
    }
    Ok(output)
}

pub(crate) fn encode(store: &Store, plan: &ArchivePlan) -> Result<Vec<u8>> {
    let mut objects = BTreeMap::new();
    let mut total = 0;
    for (digest, size) in &plan.objects {
        total += size;
        if total > MAX_PACK / 2 {
            return Err(Error::BundleTooLarge);
        }
        let bytes = store.blob(digest)?;
        if bytes.len() as u64 != *size {
            return Err(Error::Integrity("archive source size mismatch".into()));
        }
        objects.insert(
            digest.clone(),
            base64::engine::general_purpose::STANDARD.encode(bytes),
        );
    }
    let bytes = serde_json::to_vec(&ArchivePack {
        format: 1,
        plan: plan.clone(),
        objects,
    })?;
    if bytes.len() as u64 > MAX_PACK {
        return Err(Error::BundleTooLarge);
    }
    Ok(bytes)
}

pub(crate) fn read(path: &Path) -> Result<(ArchivePack, String)> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_file() || metadata.file_type().is_symlink() {
        return Err(Error::Unavailable);
    }
    if metadata.len() > MAX_PACK {
        return Err(Error::BundleTooLarge);
    }
    let bytes = crate::fsutil::read_regular_no_follow(
        path.parent().ok_or(Error::Unavailable)?,
        Path::new(path.file_name().ok_or(Error::Unavailable)?),
    )?;
    decode(&bytes)
}

pub(crate) fn decode(bytes: &[u8]) -> Result<(ArchivePack, String)> {
    if bytes.len() as u64 > MAX_PACK {
        return Err(Error::BundleTooLarge);
    }
    let pack: ArchivePack = serde_json::from_slice(bytes)?;
    if pack.format != 1
        || plan_id(&pack.plan)? != pack.plan.id
        || pack.objects.len() != pack.plan.objects.len()
    {
        return Err(Error::Integrity(
            "invalid archive identity or inventory".into(),
        ));
    }
    let mut used = BTreeMap::new();
    for state in &pack.plan.entries {
        if state.sequence >= pack.plan.boundary {
            return Err(Error::Integrity("invalid archive boundary".into()));
        }
        let mut coverage = std::collections::BTreeSet::new();
        for path in &state.paths {
            crate::path::normalize_relative(Path::new(path), false)?;
            if !selected(&pack.plan.selection, path) || !coverage.insert(path) {
                return Err(Error::Integrity("invalid archive coverage".into()));
            }
        }
        crate::path::validate_manifest(&Manifest {
            format: 2,
            entries: state.entries.clone(),
        })?;
        for entry in &state.entries {
            if !coverage.contains(&entry.path) || !selected(&pack.plan.selection, &entry.path) {
                return Err(Error::Integrity("archive exceeds selected paths".into()));
            }
            used.insert(entry.blob.clone(), entry.size);
        }
    }
    if used != pack.plan.objects {
        return Err(Error::Integrity(
            "archive inventory differs from history".into(),
        ));
    }
    for (digest, size) in &pack.plan.objects {
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(pack.objects.get(digest).ok_or(Error::Unavailable)?)
            .map_err(|_| Error::Integrity("invalid archive encoding".into()))?;
        if bytes.len() as u64 != *size || blake3::hash(&bytes).to_hex().as_str() != digest {
            return Err(Error::Integrity("archive content checksum mismatch".into()));
        }
    }
    Ok((pack, blake3::hash(bytes).to_hex().to_string()))
}

pub(crate) fn verified_record(store: &Store, record: &ArchiveRecord) -> Result<ArchivePack> {
    let embedded = store
        .root
        .join(format!("retention/packs/{}.ntva", record.plan.id));
    let path = if embedded.try_exists()? {
        embedded
    } else {
        if Some(record.plan.instance_id) != store.project()?.instance_id {
            return Err(Error::Message(
                "archive is external; supply it explicitly to unarchive".into(),
            ));
        }
        destination(store, &record.plan.selection.output)?
    };
    let (pack, checksum) = read(&path)?;
    if checksum != record.checksum || pack.plan.id != record.plan.id {
        return Err(Error::Integrity(
            "archive differs from recorded checksum".into(),
        ));
    }
    Ok(pack)
}
