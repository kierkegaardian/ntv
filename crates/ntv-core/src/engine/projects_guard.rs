//! Bounded stable observations retained until project overview disclosure.
use super::*;
use crate::setup_paths::SafeDir;

pub(super) const METADATA_LIMIT: u64 = 1024 * 1024;
pub(super) const REGISTRY_LIMIT: u64 = 4 * METADATA_LIMIT;
pub(super) const TOTAL_LIMIT: u64 = 64 * METADATA_LIMIT;

pub(super) struct Watch {
    pub directory: SafeDir,
    files: BTreeMap<String, (u64, blake3::Hash)>,
    presence: BTreeMap<String, bool>,
}
impl Watch {
    pub fn open(path: &Path) -> Result<Self> {
        let directory = SafeDir::open(path, false)?;
        directory.require_owned()?;
        Ok(Self {
            directory,
            files: BTreeMap::new(),
            presence: BTreeMap::new(),
        })
    }
    pub fn read<T: serde::de::DeserializeOwned>(
        &mut self,
        name: &str,
        limit: u64,
        budget: &mut u64,
    ) -> Result<T> {
        if *budget == 0 {
            return Err(Error::Unavailable);
        }
        // Reserve before IO: the reader can consume its allowance and then fail
        // its race checks. Include the one-byte growth probe. Refund only a
        // successful read's unused allowance; failures conservatively consume it.
        let allowance = limit.min(*budget - 1);
        let reserved = allowance + 1;
        *budget -= reserved;
        let bytes = super::adopt_frozen::read(&self.directory, name, allowance)?;
        *budget += reserved - bytes.len() as u64;
        self.files
            .insert(name.into(), (bytes.len() as u64, blake3::hash(&bytes)));
        Ok(serde_json::from_slice(&bytes)?)
    }
    pub fn present(&mut self, name: &str) -> Result<bool> {
        let present = presence(&self.directory.path.join(name))?;
        self.presence.insert(name.into(), present);
        Ok(present)
    }
    pub fn revalidate(&self) -> Result<()> {
        self.directory.revalidate()?;
        self.directory.require_owned()?;
        for (name, (length, hash)) in &self.files {
            let bytes = super::adopt_frozen::read(&self.directory, name, *length)?;
            if bytes.len() as u64 != *length || blake3::hash(&bytes) != *hash {
                return Err(Error::Unavailable);
            }
        }
        for (name, expected) in &self.presence {
            if presence(&self.directory.path.join(name))? != *expected {
                return Err(Error::Unavailable);
            }
        }
        Ok(())
    }
}
pub(super) fn presence(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

pub struct ProjectsGuard {
    pub(super) caller: super::projects_binding::Caller,
    pub(super) registries: Vec<Watch>,
    pub(super) stores: Vec<super::projects_binding::HeldStore>,
}
impl ProjectsGuard {
    pub fn revalidate(&self) -> Result<()> {
        // Do not expose which binding changed while building a partial report.
        self.check().map_err(|_| Error::Unavailable)
    }
    fn check(&self) -> Result<()> {
        self.caller.revalidate()?;
        for registry in &self.registries {
            registry.revalidate()?;
        }
        for store in &self.stores {
            store.revalidate()?;
        }
        Ok(())
    }
}
