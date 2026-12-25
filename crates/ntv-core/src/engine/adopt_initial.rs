use super::*;
use super::{adopt_request::Request, bootstrap::Bootstrap};
use crate::setup_paths::SafeDir;

pub(super) struct Prepared {
    pub record: Bootstrap,
    pub parent: SafeDir,
    pub lock: fs::File,
}

pub(super) fn prepare(
    request: &Request,
    root: &SafeDir,
    copy: &SafeDir,
    data: &SafeDir,
) -> Result<Prepared> {
    let exclusions = start_options::adoption_exclusions(&root.path, &request.exclusions)?;
    let preview = super::adopt_preview::inspect(root, &exclusions)?;
    if !preview.capture_ready || preview.plan != request.plan {
        return Err(Error::StaleView);
    }
    let scan = super::adopt_capture::capture(root, &preview.entries)?;
    let preservation = super::adopt_preservation::compare(root, copy)?;
    if fs::symlink_metadata(&request.store).is_ok() {
        return Err(Error::StoreNotEmpty(request.store.clone()));
    }
    let parent = SafeDir::open(request.store.parent().ok_or(Error::InvalidLocator)?, true)?;
    parent.require_owned()?;
    if [root.identity()?, copy.identity()?].contains(&parent.identity()?) {
        return Err(Error::UnsafePath(
            "adoption store parent aliases an input tree".into(),
        ));
    }
    let temporary_name = format!(".ntv-init-{}", Uuid::new_v4());
    let temporary = parent.path.join(&temporary_name);
    let temp_store = Store::new(parent.anchored().join(&temporary_name));
    temp_store.create_layout()?;
    let temporary_guard = parent.child(&temporary_name, false)?;
    let lock = super::adopt_request::try_lock(temporary_guard.open_file("lock", false, false)?)?;
    let initial = super::initial_state::write(
        &root.path,
        &request.store,
        &temp_store,
        Uuid::new_v4(),
        &scan,
        &exclusions,
        &[],
    )?;
    temporary_guard.sync()?;
    let proof = super::adopt_record::AdoptionProof {
        format: 1,
        request_id: request.id,
        plan: request.plan.clone(),
        preservation: preservation.clone(),
        preservation_identity: copy.identity()?,
        snapshot_id: initial.snapshot_id,
        manifest_digest: initial.manifest_digest,
        locator_temporary: format!(".ntv-tmp-adopt-{}", request.id),
        initial_files: super::adopt_frozen::initial_files(
            &temporary_guard,
            initial.snapshot_id,
            initial.locator.view_id,
        )?,
    };
    if fs::symlink_metadata(root.anchored().join(&proof.locator_temporary)).is_ok() {
        return Err(Error::RecoveryPending);
    }
    crate::fault::point("adopt_before_input_recheck")?;
    if super::adopt_preview::inspect(root, &exclusions)?.plan != request.plan
        || super::adopt_preservation::compare(root, copy)? != preservation
    {
        return Err(Error::StaleView);
    }
    root.revalidate()?;
    copy.revalidate()?;
    parent.revalidate()?;
    data.revalidate()?;
    let mut record = Bootstrap {
        adoption: Some(proof),
        root_identity: Some(root.identity()?),
        store_parent_identity: Some(parent.identity()?),
        data_identity: Some(data.identity()?),
        store_identity: Some(temporary_guard.identity()?),
        exclusions,
        root: root.path.clone(),
        temporary,
        store: request.store.clone(),
        locator: initial.locator,
        fingerprint: String::new(),
        get: None,
        complete: false,
    };
    record.fingerprint = super::adopt_record::fingerprint(&record)?;
    super::adopt_frozen::validate(&record, &temporary_guard)?;
    Ok(Prepared {
        record,
        parent,
        lock,
    })
}
