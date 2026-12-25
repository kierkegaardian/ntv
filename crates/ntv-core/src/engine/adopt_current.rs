//! Validate bounded current metadata after a lost setup response and later edits.
use super::adopt_frozen::{METADATA_LIMIT, read};
use super::*;
use crate::setup_paths::SafeDir;

pub(super) fn validate(
    root: &SafeDir,
    record: &bootstrap::Bootstrap,
    project: &Project,
) -> Result<()> {
    let state: State = serde_json::from_slice(&read(root, "state.json", METADATA_LIMIT)?)?;
    let policy: Policy =
        serde_json::from_slice(&read(root, "policies/current.json", METADATA_LIMIT)?)?;
    let view: ViewRecord = serde_json::from_slice(&read(
        root,
        &format!("views/{}.json", record.locator.view_id),
        METADATA_LIMIT,
    )?)?;
    if state.format != FORMAT_VERSION
        || state.transaction_version == 0
        || state.head_version == 0
        || state.head_version != view.version
        || state.transaction_version < state.head_version
        || state.next_operation < 2
        || policy.format != FORMAT_VERSION
        || !policy
            .principals
            .get(&project.owner)
            .is_some_and(|p| p.name == project.owner && p.kind == PrincipalKind::Human)
        || view.format != FORMAT_VERSION
        || view.id != record.locator.view_id
        || view.project_id != project.id
        || view.kind != ViewKind::Owner
        || view.principal != project.owner
        || view.root != record.root
        || view.version == 0
        || view.work_name.is_some()
        || view.execution_session.is_some()
    {
        return Err(Error::Integrity("invalid adoption current metadata".into()));
    }
    for path in &policy.left_out() {
        normalize_relative(Path::new(path), false)?;
    }
    for rule in &policy.rules {
        normalize_relative(Path::new(&rule.path), true)?;
        if !policy.principals.contains_key(&rule.principal) {
            return Err(Error::Integrity("invalid adoption current policy".into()));
        }
    }
    let head: Snapshot = serde_json::from_slice(&read(
        root,
        &format!("snapshots/{}.json", state.head),
        METADATA_LIMIT,
    )?)?;
    if head.format != FORMAT_VERSION
        || head.id != state.head
        || head.sequence == 0
        || head.sequence >= state.next_operation
    {
        return Err(Error::Integrity("invalid adoption current head".into()));
    }
    Store::new(root.path.clone()).object_relative_path(&head.manifest)?;
    let bytes = read(
        root,
        &format!("manifests/{}.json", head.manifest),
        METADATA_LIMIT,
    )?;
    if blake3::hash(&bytes).to_hex().as_str() != head.manifest {
        return Err(Error::Integrity(
            "adoption current manifest checksum mismatch".into(),
        ));
    }
    crate::trees::manifest_from_bytes(&bytes, project.format, &|path| {
        read(root, path, METADATA_LIMIT)
    })
    .map(|_| ())
}
