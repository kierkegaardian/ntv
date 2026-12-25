use super::*;
use super::{
    adopt_request::{AdoptionOptions, Request},
    bootstrap::Bootstrap,
};
use crate::setup_paths::SafeDir;

#[derive(Debug, serde::Serialize)]
pub struct AdoptionResult {
    pub protected: bool,
    pub request_id: Uuid,
    pub plan: String,
    pub directory: PathBuf,
    pub store: PathBuf,
    pub preservation: super::adopt_preservation::Preservation,
}

pub struct AdoptionExecutionGuard {
    caller: Option<InspectionGuard>,
    target: Option<InspectionGuard>,
    directories: Vec<SafeDir>,
    _locks: Vec<fs::File>,
}
impl AdoptionExecutionGuard {
    pub fn revalidate(&self) -> Result<()> {
        if let Some(guard) = &self.caller {
            guard.revalidate()?;
        }
        if let Some(guard) = &self.target {
            guard.revalidate()?;
        }
        for directory in &self.directories {
            directory.revalidate()?;
        }
        Ok(())
    }
}

pub fn adoption_execute(
    from: &Path,
    target: &Path,
    options: &AdoptionOptions,
) -> Result<(AdoptionResult, AdoptionExecutionGuard)> {
    let request = Request::parse(from, target, options)?;
    let caller = super::adopt_preview::caller_owner(from)?;
    crate::fault::point("adopt_owner_checked")?;
    for path in [&request.copy, &request.store, &request.data] {
        super::adopt_request::require_unbound(path)?;
    }
    let root = SafeDir::open(&request.root, false)?;
    root.require_owned()?;
    for ancestor in root.path.ancestors().skip(1) {
        if super::adopt_preview::has_locator(ancestor)? {
            return Err(Error::OwnerOnly);
        }
    }
    let copy = SafeDir::open(&request.copy, false)?;
    copy.require_owned()?;
    if root.identity()? == copy.identity()? {
        return Err(Error::UnsafePath("preservation aliases source".into()));
    }
    // Locks are the first external writes; invalid requests never publish a
    // store, registry entry or project locator. Pending records serialize setup.
    let path = bootstrap::bootstrap_path(&root.path, Some(request.id))?;
    let data = SafeDir::open(&request.data, true)?;
    data.require_owned()?;
    match super::adopt_frozen::read(&data, "registry.json", super::adopt_frozen::METADATA_LIMIT) {
        Ok(bytes) => {
            let registry: Registry = serde_json::from_slice(&bytes)?;
            if registry.format != FORMAT_VERSION {
                return Err(Error::Integrity("unsupported registry format".into()));
            }
        }
        Err(Error::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    if [root.identity()?, copy.identity()?].contains(&data.identity()?) {
        return Err(Error::UnsafePath("data root aliases an input tree".into()));
    }
    let records = SafeDir::open(path.parent().ok_or(Error::InvalidLocator)?, true)?;
    let lock = super::adopt_request::try_lock(records.open_file("lock", true, true)?)?;
    let all = SafeDir::open(records.path.parent().ok_or(Error::InvalidLocator)?, false)?;
    let setup = super::adopt_request::try_lock(all.open_file("lock", true, true)?)?;
    let mut locks = vec![lock, setup];
    let name = path
        .file_name()
        .and_then(|v| v.to_str())
        .ok_or(Error::InvalidLocator)?;
    let mut target_guard = None;
    let (mut record, parent) = match fs::symlink_metadata(records.anchored().join(name)) {
        Ok(_) => {
            let record: Bootstrap = serde_json::from_slice(&super::adopt_frozen::read(
                &records,
                name,
                super::adopt_frozen::METADATA_LIMIT,
            )?)?;
            request.matches(&record)?;
            let held = super::adopt_replay::lock(&record, &root, caller.as_ref())?;
            target_guard = held.owner;
            if let Some(lock) = held.store {
                locks.push(lock);
            }
            super::adopt_record::validate_frozen(&record)?;
            let parent = SafeDir::open(record.store.parent().ok_or(Error::InvalidLocator)?, false)?;
            (record, parent)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            super::adopt_request::pending_others(&records)?;
            if super::adopt_preview::has_locator(&root.path)? {
                return Err(Error::AlreadyStarted);
            }
            super::setup_overlap::refuse_overlap(&root.path)?;
            let prepared = super::adopt_initial::prepare(&request, &root, &copy, &data)?;
            records.revalidate()?;
            records.replace(name, &serde_json::to_vec_pretty(&prepared.record)?)?;
            crate::fault::point("adopt_receipt_written")?;
            locks.push(prepared.lock);
            (prepared.record, prepared.parent)
        }
        Err(e) => return Err(e.into()),
    };
    if let Some(guard) = &caller {
        guard.revalidate()?;
    }
    if let Some(guard) = &target_guard {
        guard.revalidate()?;
    }
    copy.revalidate()?;
    if !record.complete {
        crate::fault::point("adopt_before_publication")?;
        bootstrap::finish_bootstrap(&path, &mut record)?;
    }
    let store = SafeDir::open(&record.store, false)?;
    if Some(store.identity()?) != record.store_identity {
        return Err(Error::StaleView);
    }
    let proof = record.adoption.as_ref().ok_or(Error::RequestMismatch)?;
    let result = AdoptionResult {
        protected: true,
        request_id: request.id,
        plan: proof.plan.clone(),
        directory: record.root.clone(),
        store: record.store.clone(),
        preservation: proof.preservation.clone(),
    };
    let guard = AdoptionExecutionGuard {
        caller,
        target: target_guard,
        directories: vec![root, copy, data, records, parent, store],
        _locks: locks,
    };
    guard.revalidate()?;
    Ok((result, guard))
}
