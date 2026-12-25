#![allow(dead_code)]
use ntv_core::{Context, PrincipalKind, RuleEffect};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub struct Fixture {
    pub temp: tempfile::TempDir,
    pub root: PathBuf,
    pub store: PathBuf,
    previous: Option<std::ffi::OsString>,
}

impl Fixture {
    pub fn new(files: &[(&str, &str)]) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("project");
        fs::create_dir(&root).unwrap();
        let store = temp.path().join("store");
        let previous = std::env::var_os("NTV_DATA_DIR");
        unsafe {
            std::env::set_var("NTV_DATA_DIR", temp.path().join("data"));
        }
        for (name, bytes) in files {
            Self::write_at(&root, name, bytes);
        }
        ntv_core::start(&root, Some(&store)).unwrap();
        Self {
            temp,
            root,
            store,
            previous,
        }
    }
    pub fn owner(&self) -> Context {
        Context::discover(&self.root).unwrap()
    }
    pub fn write(&self, path: &str, value: &str) {
        Self::write_at(&self.root, path, value);
    }
    pub fn write_at(root: &Path, path: &str, value: &str) {
        let file = root.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, value).unwrap();
    }
    pub fn grant(&self, path: &str) {
        self.owner()
            .share(
                Path::new(path),
                "agent",
                PrincipalKind::Agent,
                RuleEffect::Allow,
                true,
                true,
            )
            .unwrap();
    }
    pub fn work(&self, name: &str) -> PathBuf {
        self.owner().work(name, "agent", Some(name)).unwrap().path
    }
    pub fn save(root: &Path, intent: &str) {
        Context::discover(root).unwrap().save(intent).unwrap();
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        match self.previous.take() {
            Some(value) => unsafe { std::env::set_var("NTV_DATA_DIR", value) },
            None => unsafe { std::env::remove_var("NTV_DATA_DIR") },
        }
        unsafe {
            std::env::remove_var("NTV_TEST_FAILPOINT");
        }
    }
}

pub fn work_with_operations(
    owner: &Context,
    intent: &str,
    principal: &str,
    name: &str,
    capabilities: &[ntv_core::authorization::Capability],
) -> ntv_core::WorkResult {
    owner
        .capabilities(principal, Some(capabilities.iter().copied().collect()))
        .unwrap();
    let mut scope =
        ntv_core::authorization::TaskScope::from_policy(&owner.store.policy().unwrap(), principal);
    scope.operations = capabilities.iter().copied().collect();
    owner
        .work_scoped(
            intent,
            principal,
            Some(name),
            Some(scope),
            Default::default(),
        )
        .unwrap()
}
