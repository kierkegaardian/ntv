#![allow(dead_code)]
use super::Fixture;
use ntv_core::{AdoptionOptions, adoption_execute, adoption_preview};
use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::PathBuf,
};

pub struct Candidate {
    pub root: PathBuf,
    pub options: AdoptionOptions,
}
impl Candidate {
    pub fn new(f: &Fixture) -> Self {
        let root = f.temp.path().join("candidate");
        let copy = f.temp.path().join("preserved");
        let canary = format!("FAKE-ADOPT-{}", uuid::Uuid::new_v4());
        for path in [&root, &copy] {
            fs::create_dir(path).unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
            fs::write(path.join("file"), b"approved source\n").unwrap();
            fs::create_dir(path.join("runtime")).unwrap();
            fs::write(path.join("runtime/secret.fixture"), &canary).unwrap();
            symlink("/unavailable-fake-adoption", path.join("runtime/link")).unwrap();
        }
        let exclusions = vec!["runtime".into()];
        let plan = adoption_preview(&f.root, &root, &exclusions)
            .unwrap()
            .0
            .plan;
        Self {
            root,
            options: AdoptionOptions {
                plan,
                preserved_copy: copy,
                store: f.temp.path().join("adopt-store"),
                request_id: uuid::Uuid::new_v4(),
                exclusions,
            },
        }
    }
    pub fn execute(&self, from: &std::path::Path) -> ntv_core::Result<serde_json::Value> {
        let (result, guard) = adoption_execute(from, &self.root, &self.options)?;
        guard.revalidate()?;
        Ok(serde_json::to_value(result).unwrap())
    }
    pub fn pending(&self, f: &Fixture, point: &str) -> (PathBuf, serde_json::Value) {
        unsafe {
            std::env::set_var("NTV_TEST_FAILPOINT", point);
        }
        assert!(self.execute(&f.root).is_err());
        unsafe {
            std::env::remove_var("NTV_TEST_FAILPOINT");
        }
        let path = f
            .temp
            .path()
            .join("data/bootstrap")
            .join(
                blake3::hash(self.root.as_os_str().as_encoded_bytes())
                    .to_hex()
                    .as_str(),
            )
            .join(format!("{}.json", self.options.request_id));
        let receipt = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        (path, receipt)
    }
}
