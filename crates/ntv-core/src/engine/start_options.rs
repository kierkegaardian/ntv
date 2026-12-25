use super::*;
use crate::setup_paths::SafeDir;

#[derive(Debug, serde::Serialize)]
pub struct StartCheck {
    pub already_protected: bool,
    pub store: Option<PathBuf>,
    pub exclusions: Vec<String>,
    pub capture_bytes: u64,
}

/// Start may leave out a symlink by name (0.8.0, as adoption since 0.4.1):
/// the link is never read, followed or captured, and a link as an ancestor
/// of a named path is still refused. The same state was already reachable
/// with `ntv ignore LINK` after start.
pub(super) fn exclusions(root: &Path, values: Option<&[String]>) -> Result<Vec<String>> {
    checked_exclusions(root, values, true)
}

/// Adoption may omit a symlink node, never traverse it or capture its target.
pub(super) fn adoption_exclusions(root: &Path, values: &[String]) -> Result<Vec<String>> {
    checked_exclusions(root, Some(values), true)
}

fn checked_exclusions(
    root: &Path,
    values: Option<&[String]>,
    allow_link_leaf: bool,
) -> Result<Vec<String>> {
    let mut result = Vec::new();
    for value in values.unwrap_or_default() {
        let normalized = normalize_relative(Path::new(value), false)?;
        if normalized != *value {
            return Err(Error::UnsafePath(value.clone()));
        }
        let mut at = root.to_path_buf();
        for part in Path::new(value).components() {
            at.push(part);
            match fs::symlink_metadata(&at) {
                Ok(m) if m.file_type().is_symlink() => {
                    if !allow_link_leaf || at != root.join(value) {
                        return Err(Error::Symlink(value.clone()));
                    }
                }
                Ok(_) => (),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
                Err(e) => return Err(e.into()),
            }
        }
        result.push(normalized);
    }
    result.sort();
    result.dedup();
    crate::path::validate_portable_collisions(result.iter().map(String::as_str))?;
    Ok(result)
}

/// Files that look private in a folder that is no project yet.
pub(super) fn private(root: &Path, ignores: &[String]) -> Result<Vec<String>> {
    let policy = Policy {
        capabilities: BTreeMap::new(),
        format: FORMAT_VERSION,
        principals: BTreeMap::new(),
        rules: Vec::new(),
        revisions: BTreeMap::new(),
        ignores: ignores.to_vec(),
        stopped: Vec::new(),
        private: Vec::new(),
        not_private: Vec::new(),
    };
    crate::secrets::found(root, &policy, &BTreeSet::new(), &mut |_| Ok(false))
}

/// Read-only setup validation. Never calls Context::discover or resumes recovery.
pub fn start_check(
    root: &Path,
    store: Option<&Path>,
    ignores: Option<&[String]>,
) -> Result<StartCheck> {
    let dir = SafeDir::open(root, false)?;
    dir.require_owned()?;
    let root = &dir.path;
    let selected = exclusions(root, ignores)?;
    for ancestor in root.ancestors() {
        if ancestor != root && fs::symlink_metadata(ancestor.join(".ntv")).is_ok() {
            return Err(Error::AlreadyStarted);
        }
    }
    if fs::symlink_metadata(root.join(".ntv")).is_ok() {
        let (report, _lock) = doctor(root)?;
        if report.scope != "owner_store" {
            return Err(Error::OwnerOnly);
        }
        for c in report.checks {
            if c.code == "UPGRADE_REQUIRED" {
                return Err(Error::UpgradeRequired);
            }
            if c.exit != 0 {
                return Err(Error::RecoveryPending);
            }
        }
        let locator: Locator = serde_json::from_slice(&dir.read(".ntv")?)?;
        let bound = locator.store_path.ok_or(Error::OwnerOnly)?;
        let policy = Store::new(bound.clone()).policy()?;
        if let Some(requested) = store {
            let requested = crate::setup_paths::absolute(&if requested.is_absolute() {
                requested.to_owned()
            } else {
                root.join(requested)
            })?;
            if requested != bound {
                return Err(Error::AlreadyStarted);
            }
        }
        if ignores.is_some() && selected != policy.ignores {
            return Err(Error::RequestMismatch);
        }
        dir.revalidate()?;
        return Ok(StartCheck {
            already_protected: true,
            store: Some(bound),
            exclusions: policy.ignores,
            capture_bytes: 0,
        });
    }
    let left_out = [selected.as_slice(), &private(root, &selected)?].concat();
    let scan = crate::scan::scan_tree_readonly(root, &left_out)?;
    dir.revalidate()?;
    Ok(StartCheck {
        already_protected: false,
        store: store.map(Path::to_path_buf),
        exclusions: selected,
        capture_bytes: scan.manifest.entries.iter().map(|e| e.size).sum(),
    })
}

/// Check pending bootstrap/store occupancy without creating locks or resuming it.
pub fn start_recovery_check(
    root: &Path,
    request: Option<Uuid>,
    store: Option<&Path>,
) -> Result<()> {
    let root = crate::setup_paths::absolute(root)?;
    if fs::symlink_metadata(root.join(".ntv")).is_ok() {
        return Ok(());
    }
    let path = bootstrap::bootstrap_path(&root, request)?;
    let parent = path.parent().ok_or(Error::InvalidLocator)?;
    let dir = match SafeDir::open(parent, false) {
        Ok(d) => Some(d),
        Err(Error::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    let mut own = false;
    if let Some(dir) = dir {
        let name = path.file_name().and_then(|n| n.to_str());
        let name = name.ok_or(Error::InvalidLocator)?;
        super::sync_pending::refuse_unfinished(&dir, name)?;
        match dir.read(name) {
            Ok(bytes) => {
                let record: bootstrap::Bootstrap = serde_json::from_slice(&bytes)?;
                bootstrap::validate_identities(&record)?;
                if let Some(expected) = store
                    && crate::setup_paths::absolute(expected)? != record.store
                {
                    return Err(Error::RequestMismatch);
                }
                own = true;
            }
            Err(Error::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    if !own
        && let Some(store) = store
        && fs::symlink_metadata(store).is_ok()
    {
        return Err(Error::StoreNotEmpty(store.to_owned()));
    }
    Ok(())
}
