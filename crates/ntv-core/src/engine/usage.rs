use super::*;
use crate::retention::ArchiveDisposition;
use serde::Serialize;

#[derive(Debug, Default, Serialize)]
pub struct FileUsage {
    pub files: u64,
    pub bytes: u64,
}

#[derive(Debug, Serialize)]
pub struct ArchiveReferences {
    pub archived_records: usize,
    pub restored_records: usize,
    pub deleted_records: usize,
    pub referenced_objects: usize,
    pub referenced_content_bytes: u64,
    pub availability: &'static str,
}

#[derive(Debug, Serialize)]
pub struct Usage {
    pub measurement: &'static str,
    pub local: FileUsage,
    pub local_by_category: BTreeMap<&'static str, FileUsage>,
    pub archive_references: ArchiveReferences,
    pub limits: &'static str,
}

pub fn usage(from: &Path) -> Result<(Usage, super::owner_inspection::InspectionGuard)> {
    let (store, guard) = super::owner_inspection::open(from)?;
    let mut local = FileUsage::default();
    let mut categories: BTreeMap<_, _> = [
        "content",
        "history",
        "metadata",
        "recovery",
        "work_copies",
        "archive_packs",
        "other",
    ]
    .into_iter()
    .map(|s| (s, FileUsage::default()))
    .collect();
    for result in WalkDir::new(&store.root)
        .follow_links(false)
        .sort_by_file_name()
    {
        let entry = result.map_err(|_| Error::Integrity("cannot measure local store".into()))?;
        if entry.file_type().is_dir() {
            continue;
        }
        if !entry.file_type().is_file() {
            return Err(Error::Integrity("non-regular local store entry".into()));
        }
        let metadata = fs::symlink_metadata(entry.path())?;
        if !metadata.is_file() {
            return Err(Error::StaleView);
        }
        let bytes = metadata.len();
        let relative = entry
            .path()
            .strip_prefix(&store.root)
            .map_err(|_| Error::Unavailable)?;
        let name = relative.to_str().ok_or(Error::Unavailable)?;
        let category = if name.starts_with("retention/packs/") {
            "archive_packs"
        } else {
            match name.split('/').next().unwrap_or_default() {
                "objects" => "content",
                "snapshots" | "manifests" | "trees" | "operations" => "history",
                "materialized" => "work_copies",
                "recovery" | "handoffs" | "conflicts" | "requests" => "recovery",
                "project.json" | "state.json" | "lock" | "policies" | "sessions" | "executions"
                | "views" | "retention" => "metadata",
                _ => "other",
            }
        };
        let group = categories.get_mut(category).ok_or(Error::Unavailable)?;
        group.files += 1;
        group.bytes = group
            .bytes
            .checked_add(bytes)
            .ok_or_else(|| Error::Integrity("size overflow".into()))?;
        local.files += 1;
        local.bytes = local
            .bytes
            .checked_add(bytes)
            .ok_or_else(|| Error::Integrity("size overflow".into()))?;
    }
    let catalog = store.retention()?;
    let mut objects = BTreeMap::new();
    let mut references = ArchiveReferences {
        archived_records: 0,
        restored_records: 0,
        deleted_records: 0,
        referenced_objects: 0,
        referenced_content_bytes: 0,
        availability: "not_checked",
    };
    for record in catalog.archives.values() {
        match record.disposition {
            ArchiveDisposition::Archived => references.archived_records += 1,
            ArchiveDisposition::Restored => references.restored_records += 1,
            ArchiveDisposition::Deleted => references.deleted_records += 1,
        }
        for (digest, size) in &record.plan.objects {
            if objects
                .insert(digest, *size)
                .is_some_and(|old| old != *size)
            {
                return Err(Error::Integrity(
                    "inconsistent archive size reference".into(),
                ));
            }
        }
    }
    references.referenced_objects = objects.len();
    for size in objects.values() {
        references.referenced_content_bytes = references
            .referenced_content_bytes
            .checked_add(*size)
            .ok_or_else(|| Error::Integrity("archive size overflow".into()))?;
    }
    guard.revalidate()?;
    Ok((
        Usage {
            measurement: "sum_of_regular_file_lengths",
            local,
            local_by_category: categories,
            archive_references: references,
            limits: "Local bytes sum file lengths per directory entry, including bookkeeping, temporary files and work copies under the store. Excludes directories, filesystem overhead, allocated-block accounting, project directories outside the store and external archive files. Archive references deduplicate content across all recorded dispositions, may overlap local content and are not added to local bytes. No availability, deletion or reclaimability conclusion. Filesystem access times may change; pause non-NTV writers.",
        },
        guard,
    ))
}
