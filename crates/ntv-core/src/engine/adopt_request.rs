use super::*;
use crate::setup_paths::SafeDir;

#[derive(Debug)]
pub struct AdoptionOptions {
    pub plan: String,
    pub preserved_copy: PathBuf,
    pub store: PathBuf,
    pub request_id: Uuid,
    pub exclusions: Vec<String>,
}

pub(super) struct Request {
    pub root: PathBuf,
    pub copy: PathBuf,
    pub store: PathBuf,
    pub data: PathBuf,
    pub plan: String,
    pub id: Uuid,
    pub exclusions: Vec<String>,
}

fn literal(from: &Path, path: &Path) -> Result<PathBuf> {
    bundle_validation::validate_input_path(path)?;
    crate::setup_paths::absolute(&if path.is_absolute() {
        path.to_owned()
    } else {
        from.join(path)
    })
}

fn overlaps(a: &Path, b: &Path) -> bool {
    a.starts_with(b) || b.starts_with(a)
}

impl Request {
    /// Lexical validation only: all authorization precedes filesystem probes.
    pub fn parse(from: &Path, target: &Path, options: &AdoptionOptions) -> Result<Self> {
        if options.plan.len() != 64 || !options.plan.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Err(Error::UnsafePath("invalid adoption plan".into()));
        }
        let root = super::adopt_preview::target_path(from, target)?;
        let copy = literal(from, &options.preserved_copy)?;
        let store = literal(from, &options.store)?;
        let data = literal(from, &data_root()?)?;
        let mut exclusions = options.exclusions.clone();
        for p in &exclusions {
            if normalize_relative(Path::new(p), false)? != *p {
                return Err(Error::UnsafePath(p.clone()));
            }
        }
        exclusions.sort();
        exclusions.dedup();
        crate::path::validate_portable_collisions(exclusions.iter().map(String::as_str))?;
        if overlaps(&root, &copy)
            || overlaps(&root, &store)
            || overlaps(&root, &data)
            || overlaps(&copy, &store)
            || overlaps(&copy, &data)
            || data.starts_with(&store)
        {
            return Err(Error::UnsafePath("adoption locations overlap".into()));
        }
        Ok(Self {
            root,
            copy,
            store,
            data,
            plan: options.plan.clone(),
            id: options.request_id,
            exclusions,
        })
    }

    pub fn matches(&self, record: &super::bootstrap::Bootstrap) -> Result<()> {
        let proof = record.adoption.as_ref().ok_or(Error::RequestMismatch)?;
        if record.root != self.root
            || record.store != self.store
            || record.exclusions != self.exclusions
            || proof.request_id != self.id
            || proof.plan != self.plan
            || proof.preservation.directory != self.copy
            || proof.format != 1
            || record.fingerprint != super::adopt_record::fingerprint(record)?
        {
            return Err(Error::RequestMismatch);
        }
        Ok(())
    }
}

pub(super) fn try_lock(file: fs::File) -> Result<fs::File> {
    file.try_lock_exclusive().map_err(|e| {
        if e.kind() == std::io::ErrorKind::WouldBlock {
            Error::Busy
        } else {
            e.into()
        }
    })?;
    Ok(file)
}

/// Inspect existing prefixes through descriptors, never through a link alias.
/// Missing descendants are allowed for fresh output destinations.
pub(super) fn require_unbound(path: &Path) -> Result<()> {
    let mut directory = SafeDir::open(Path::new("/"), false)?;
    for component in path.components() {
        if let std::path::Component::Normal(name) = component {
            directory = match directory.child(name.to_str().ok_or(Error::InvalidLocator)?, false) {
                Ok(child) => child,
                Err(Error::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
                Err(e) => return Err(e),
            };
            if super::adopt_preview::has_locator(&directory.anchored())? {
                return Err(Error::OwnerOnly);
            }
        }
    }
    directory.revalidate()
}

pub(super) fn pending_others(records: &SafeDir) -> Result<()> {
    for entry in fs::read_dir(records.anchored())? {
        let name = entry?.file_name();
        if name.to_str().is_some_and(|s| s.ends_with(".json")) {
            let record: super::bootstrap::Bootstrap =
                serde_json::from_slice(&super::adopt_frozen::read(
                    records,
                    name.to_str().ok_or(Error::InvalidLocator)?,
                    super::adopt_frozen::METADATA_LIMIT,
                )?)?;
            if !record.complete {
                return Err(Error::RecoveryPending);
            }
        }
    }
    Ok(())
}
