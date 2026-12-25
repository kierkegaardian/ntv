use super::*;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
pub(super) struct RestoreRequest {
    pub fingerprint: String,
    pub project_id: Uuid,
    pub publication: crate::model::Publication,
    pub complete: bool,
}

pub(super) fn restore_request_path(destination: &Path, id: Uuid) -> Result<PathBuf> {
    Ok(data_root()?
        .join("restore-requests")
        .join(
            blake3::hash(destination.as_os_str().as_encoded_bytes())
                .to_hex()
                .to_string(),
        )
        .join(format!("{id}.json")))
}

/// Whether the registry maps this project ID to this history store, so that
/// recovery by ID uses it.
pub fn registry_selects(project_id: Uuid, store: &Path) -> Result<bool> {
    let Ok(store) = fs::canonicalize(store) else {
        return Ok(false);
    };
    Ok(read_registry()?
        .projects
        .get(&project_id)
        .is_some_and(|path| fs::canonicalize(path).is_ok_and(|p| p == store)))
}

pub(super) fn finish_restore_request(path: &Path, record: &mut RestoreRequest) -> Result<()> {
    if !record.complete {
        crate::publication::apply(&record.publication)?;
        if read_registry()?
            .projects
            .get(&record.project_id)
            .is_none_or(|p| p == &record.publication.destination)
        {
            update_registry(record.project_id, Some(&record.publication.destination))?;
        }
        crate::fault::point("restore_registry_updated")?;
        record.complete = true;
        atomic_write(path, &serde_json::to_vec_pretty(record)?, 0o600)?;
    }
    if Store::new(record.publication.destination.clone())
        .project()?
        .id
        != record.project_id
    {
        return Err(Error::InvalidLocator);
    }
    Ok(())
}
