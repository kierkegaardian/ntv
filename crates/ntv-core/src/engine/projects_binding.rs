//! Owner identity proof is independent of metadata readiness diagnostics.
use super::projects_guard::{METADATA_LIMIT, REGISTRY_LIMIT, Watch, presence};
use super::*;

pub(super) struct Binding {
    pub root: Watch,
    pub view_version: u64,
    pub locator_version: u64,
}
pub(super) struct HeldStore {
    pub watch: Watch,
    lock: fs::File,
    pub project: Project,
    pub bindings: Vec<Binding>,
}
impl HeldStore {
    pub fn open(path: &Path, id: Uuid, held: Option<&Self>, budget: &mut u64) -> Result<Self> {
        // Registry values must be literal absolute paths, not normalized aliases.
        bundle_validation::validate_input_path(path)?;
        if !path.is_absolute() {
            return Err(Error::Unavailable);
        }
        let mut watch = Watch::open(path)?;
        Store::new(path.to_owned()).verify_permissions()?;
        let identity = watch.directory.identity()?;
        let lock = if let Some(previous) =
            held.filter(|s| s.watch.directory.identity().ok() == Some(identity))
        {
            // Final ProjectsGuard validation checks every caller observation.
            // Rechecking all metadata here would amplify IO for duplicate keys.
            previous.watch.directory.revalidate()?;
            previous.lock.try_clone()?
        } else {
            let file = watch.directory.open_file("lock", false, false)?;
            file.try_lock_exclusive().map_err(|_| Error::Unavailable)?;
            file
        };
        let project: Project = watch.read("project.json", METADATA_LIMIT, budget)?;
        if project.id != id || !crate::model::readable_format(project.format) {
            return Err(Error::Unavailable);
        }
        Ok(Self {
            watch,
            lock,
            project,
            bindings: Vec::new(),
        })
    }
    pub fn binding(&mut self, id: Uuid, budget: &mut u64) -> Result<Binding> {
        let view: ViewRecord =
            self.watch
                .read(&format!("views/{id}.json"), METADATA_LIMIT, budget)?;
        if view.format != FORMAT_VERSION
            || view.id != id
            || view.project_id != self.project.id
            || view.kind != ViewKind::Owner
            || view.principal != self.project.owner
            || view.work_name.is_some()
            || view.execution_session.is_some()
            || !view.root.is_absolute()
        {
            return Err(Error::Unavailable);
        }
        bundle_validation::validate_input_path(&view.root)?;
        let mut root = Watch::open(&view.root)?;
        let locator: Locator = root.read(".ntv", 16384, budget)?;
        if locator.format != FORMAT_VERSION
            || locator.project_id != self.project.id
            || locator.view_id != id
            || locator.store_path.as_ref() != Some(&self.watch.directory.path)
        {
            return Err(Error::Unavailable);
        }
        Ok(Binding {
            root,
            view_version: view.version,
            locator_version: locator.view_version,
        })
    }
    pub fn revalidate(&self) -> Result<()> {
        self.watch.revalidate()?;
        Store::new(self.watch.directory.path.clone()).verify_permissions()?;
        for binding in &self.bindings {
            binding.root.revalidate()?;
        }
        Ok(())
    }
}

pub(super) enum Caller {
    Unbound(Watch),
    Owner {
        registry: Watch,
        store: Box<HeldStore>,
    },
}
impl Caller {
    pub fn store(&self) -> Option<&HeldStore> {
        match self {
            Self::Owner { store, .. } => Some(store),
            _ => None,
        }
    }
    pub fn revalidate(&self) -> Result<()> {
        match self {
            Self::Unbound(root) => {
                root.revalidate()?;
                for ancestor in root.directory.path.ancestors() {
                    if presence(&ancestor.join(".ntv"))? {
                        return Err(Error::Unavailable);
                    }
                }
            }
            Self::Owner { registry, store } => {
                registry.revalidate()?;
                store.revalidate()?;
            }
        }
        Ok(())
    }
}

pub(super) fn caller(from: &Path, configured: &Path, budget: &mut u64) -> Result<Caller> {
    admit(from, configured, budget).map_err(|_| Error::Unavailable)
}
fn admit(from: &Path, configured: &Path, budget: &mut u64) -> Result<Caller> {
    let caller = Watch::open(from)?;
    for ancestor in caller.directory.path.ancestors() {
        if !presence(&ancestor.join(".ntv"))? {
            continue;
        }
        let mut root = Watch::open(ancestor)?;
        let locator: Locator = root.read(".ntv", 16384, budget)?;
        // Work views are denied before reading any registry.
        let path = locator.store_path.as_ref().ok_or(Error::Unavailable)?;
        if locator.format != FORMAT_VERSION {
            return Err(Error::Unavailable);
        }
        let (registry, registered) = registry(configured, budget)?;
        if registered.projects.get(&locator.project_id) != Some(path) {
            return Err(Error::Unavailable);
        }
        let mut store = HeldStore::open(path, locator.project_id, None, budget)?;
        let binding = store.binding(locator.view_id, budget)?;
        if binding.root.directory.path != ancestor {
            return Err(Error::Unavailable);
        }
        if store.watch.present("transaction.json")? {
            return Err(Error::Unavailable);
        }
        let (_, head_version) = super::projects_metadata::saved(&mut store, budget)?;
        if binding.view_version != binding.locator_version || binding.view_version != head_version {
            return Err(Error::Unavailable);
        }
        root.revalidate()?;
        store.bindings.push(binding);
        return Ok(Caller::Owner {
            registry,
            store: Box::new(store),
        });
    }
    Ok(Caller::Unbound(caller))
}

pub(super) fn registry(path: &Path, budget: &mut u64) -> Result<(Watch, Registry)> {
    let mut watch = Watch::open(path)?;
    let registry: Registry = watch.read("registry.json", REGISTRY_LIMIT, budget)?;
    if registry.format != FORMAT_VERSION || registry.projects.len() > 1024 {
        return Err(Error::Unavailable);
    }
    Ok((watch, registry))
}
