//! Explicit historical availability; never inferred from missing filesystem bytes.
use crate::model::ManifestEntry;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::PathBuf};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ArchiveSelection {
    pub keep_from: String,
    pub paths: Vec<String>,
    pub all: bool,
    pub output: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArchivePlan {
    pub id: String,
    pub project_id: Uuid,
    pub instance_id: Uuid,
    pub transaction: u64,
    pub boundary: u64,
    pub selection: ArchiveSelection,
    pub entries: Vec<ArchivedState>,
    pub objects: BTreeMap<String, u64>,
    pub reclaim: BTreeMap<String, u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ArchivedState {
    /// Explicit path coverage includes absence before introduction or after deletion.
    pub paths: Vec<String>,
    pub state: Uuid,
    pub sequence: u64,
    pub entries: Vec<ManifestEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArchivePack {
    pub format: u32,
    pub plan: ArchivePlan,
    pub objects: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ArchiveDisposition {
    Archived,
    Restored,
    Deleted,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArchiveRecord {
    pub plan: ArchivePlan,
    pub checksum: String,
    pub disposition: ArchiveDisposition,
    pub cleanup: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RetentionCatalog {
    pub generation: u64,
    pub acknowledged: BTreeMap<Uuid, u64>,
    pub archives: BTreeMap<String, ArchiveRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArchiveGrant {
    pub id: Uuid,
    pub session: Uuid,
    pub instance_id: Uuid,
    pub plan: ArchivePlan,
    pub revoked: bool,
    pub completed: bool,
}

pub(crate) fn selected(selection: &ArchiveSelection, path: &str) -> bool {
    selection.all
        || selection.paths.iter().any(|p| {
            path == p
                || path
                    .strip_prefix(p)
                    .is_some_and(|tail| tail.starts_with('/'))
        })
}

pub(crate) fn plan_id(plan: &ArchivePlan) -> crate::Result<String> {
    let mut unsigned = plan.clone();
    unsigned.id.clear();
    Ok(blake3::hash(&serde_json::to_vec(&unsigned)?)
        .to_hex()
        .to_string())
}
