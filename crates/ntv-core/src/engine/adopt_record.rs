use super::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct AdoptionProof {
    pub format: u32,
    pub request_id: Uuid,
    pub plan: String,
    pub preservation: super::adopt_preservation::Preservation,
    pub preservation_identity: (u64, u64),
    pub snapshot_id: Uuid,
    pub manifest_digest: String,
    pub locator_temporary: String,
    pub initial_files: super::adopt_frozen::InitialFiles,
}

pub(super) fn fingerprint(record: &super::bootstrap::Bootstrap) -> Result<String> {
    Ok(blake3::hash(&serde_json::to_vec(&serde_json::json!({
        "action":"ntv-adoption-v1", "root":record.root, "store":record.store,
        "temporary":record.temporary,
        "exclusions":record.exclusions, "root_identity":record.root_identity,
        "store_parent_identity":record.store_parent_identity,
        "data_identity":record.data_identity, "store_identity":record.store_identity,
        "locator":record.locator, "proof":record.adoption
    }))?)
    .to_hex()
    .to_string())
}

/// Preserve any unexpected temporary file; only exact safe bytes may be reused.
pub(super) fn publish_locator(
    root: &crate::setup_paths::SafeDir,
    record: &super::bootstrap::Bootstrap,
) -> Result<()> {
    let proof = record.adoption.as_ref().ok_or(Error::RequestMismatch)?;
    let expected_name = format!(".ntv-tmp-adopt-{}", proof.request_id);
    if proof.locator_temporary != expected_name {
        return Err(Error::RequestMismatch);
    }
    let bytes = serde_json::to_vec_pretty(&record.locator)?;
    match fs::symlink_metadata(root.anchored().join(&expected_name)) {
        Ok(_) => {
            if super::adopt_frozen::read(root, &expected_name, bytes.len() as u64)? != bytes {
                return Err(Error::RecoveryPending);
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            root.write_new(&expected_name, &bytes, false)?
        }
        Err(e) => return Err(e.into()),
    }
    crate::fault::point("adopt_locator_temporary_written")?;
    root.revalidate()?;
    root.publish(&expected_name, ".ntv", false)
}

pub(super) fn validate_frozen(record: &super::bootstrap::Bootstrap) -> Result<()> {
    let proof = record.adoption.as_ref().ok_or(Error::RequestMismatch)?;
    if proof.format != 1 || record.fingerprint != fingerprint(record)? {
        return Err(Error::RequestMismatch);
    }
    super::bootstrap::validate_identities(record)?;
    let copy = crate::setup_paths::SafeDir::open(&proof.preservation.directory, false)?;
    super::adopt_preservation::require_private(&copy)?;
    if copy.identity()? != proof.preservation_identity
        || super::adopt_preservation::inspect(&copy)? != proof.preservation
    {
        return Err(Error::Integrity("adoption preservation changed".into()));
    }
    let path = if fs::symlink_metadata(&record.store).is_ok() {
        &record.store
    } else {
        &record.temporary
    };
    let store = crate::setup_paths::SafeDir::open(path, false)?;
    super::adopt_frozen::validate(record, &store)?;
    if super::adopt_preservation::inspect(&copy)? != proof.preservation {
        return Err(Error::StaleView);
    }
    copy.revalidate()
}

pub(super) fn validate_published_locator(
    record: &super::bootstrap::Bootstrap,
    stored: &crate::setup_paths::SafeDir,
    locator: &Locator,
) -> Result<()> {
    let limit = super::adopt_frozen::METADATA_LIMIT;
    let project: Project =
        serde_json::from_slice(&super::adopt_frozen::read(stored, "project.json", limit)?)?;
    let view: ViewRecord = serde_json::from_slice(&super::adopt_frozen::read(
        stored,
        &format!("views/{}.json", record.locator.view_id),
        limit,
    )?)?;
    let mut expected = record.locator.clone();
    expected.view_version = view.version;
    if locator != &expected
        || project.id != record.locator.project_id
        || !crate::model::writable_format(project.format)
    {
        return Err(Error::InvalidLocator);
    }
    super::adopt_current::validate(stored, record, &project)
}
