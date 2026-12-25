use crate::{
    inspect,
    package::{self, Package},
};
use ntv_core::{Error, Result, setup_paths::SafeDir};
use serde_json::{Value, json};
use std::{
    fs,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
};
use uuid::Uuid;

pub struct Installation {
    pub releases: SafeDir,
    pub bin: SafeDir,
}
impl Installation {
    pub fn open(prefix: &Path) -> Result<Self> {
        let base = SafeDir::open(prefix, true)?;
        base.require_owned()?;
        let releases = base
            .child("share", true)?
            .child("ntv", true)?
            .child("releases", true)?;
        let bin = base.child("bin", true)?;
        releases.require_owned()?;
        bin.require_owned()?;
        Ok(Self { releases, bin })
    }
    pub fn previous(&self) -> Result<(Option<PathBuf>, Option<String>, Option<String>)> {
        let link = self.bin.anchored().join("ntv");
        let target = match fs::read_link(&link) {
            Ok(p) => {
                if p.is_absolute() {
                    p
                } else {
                    self.bin.path.join(p)
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((None, None, None)),
            Err(_) => {
                return Err(Error::Message(
                    "existing ntv is not a managed link; choose another prefix".into(),
                ));
            }
        };
        if target.parent().and_then(Path::parent) != Some(self.releases.path.as_path())
            || target.file_name().and_then(|n| n.to_str()) != Some("ntv")
        {
            return Err(Error::Message(
                "existing ntv link is not managed by this installer".into(),
            ));
        }
        let selected = target
            .parent()
            .and_then(Path::file_name)
            .and_then(|v| v.to_str())
            .ok_or(Error::InvalidLocator)?;
        if !package::hex(selected) {
            return Err(Error::InvalidLocator);
        }
        let integrity = match SafeDir::open(target.parent().ok_or(Error::InvalidLocator)?, false)
            .and_then(|d| d.read("ntv"))
        {
            Ok(bytes) => {
                if package::sha(&bytes) == selected {
                    "matches"
                } else {
                    "damaged"
                }
            }
            Err(Error::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => "missing",
            Err(_) => "unreadable",
        };
        Ok((
            Some(target.clone()),
            Some(selected.into()),
            Some(integrity.into()),
        ))
    }
    pub fn prepare(&self, package: &Package) -> Result<String> {
        let selected = package::sha(package.binary());
        if fs::symlink_metadata(self.releases.anchored().join(&selected)).is_err() {
            let name = format!(".prepared-{}", Uuid::new_v4());
            let stage = self.releases.child(&name, true)?;
            for (name, bytes) in &package.files {
                stage.write_new(name, bytes, name == "ntv" || name == "ntv-setup")?;
            }
            let info = inspect::interface(package.binary())?;
            package.check_interface(&info)?;
            stage.write_new(
                "receipt.json",
                &serde_json::to_vec_pretty(
                    &json!({"schema_version":1,"sha256":selected,"interface":info}),
                )?,
                false,
            )?;
            stage.sync()?;
            self.releases.revalidate()?;
            self.releases.publish(&name, &selected, false)?;
        }
        self.verify(&selected, true)?;
        self.retain_package(package)?;
        Ok(selected)
    }
    pub fn retain_package(&self, package: &Package) -> Result<()> {
        let selected = package::sha(package.binary());
        let root = self
            .releases
            .child(&selected, false)?
            .child("packages", true)?;
        if fs::symlink_metadata(root.anchored().join(&package.identity)).is_err() {
            let name = format!(".package-{}", Uuid::new_v4());
            let stage = root.child(&name, true)?;
            for (name, bytes) in &package.files {
                stage.write_new(name, bytes, name == "ntv" || name == "ntv-setup")?;
            }
            stage.write_new("package.json", &package.raw, false)?;
            stage.sync()?;
            root.revalidate()?;
            root.publish(&name, &package.identity, false)?;
        }
        self.verify_package(package)
    }
    pub fn verify_package(&self, package: &Package) -> Result<()> {
        let root = self
            .releases
            .child(&package::sha(package.binary()), false)?
            .child("packages", false)?
            .child(&package.identity, false)?;
        if package::sha(&root.read("package.json")?) != package.identity {
            return Err(Error::Integrity("retained package metadata changed".into()));
        }
        for (name, entry) in &package.manifest.files {
            if package::sha(&root.read(name)?) != entry.sha256 {
                return Err(Error::Integrity("retained package material changed".into()));
            }
        }
        root.revalidate()
    }
    pub fn verify(&self, selected: &str, execute: bool) -> Result<Value> {
        if !package::hex(selected) {
            return Err(Error::Message(
                "activation requires a retained release identifier".into(),
            ));
        }
        let dir = self.releases.child(selected, false)?;
        let metadata: Value = serde_json::from_slice(&dir.read("receipt.json")?)?;
        let bytes = dir.read("ntv")?;
        if metadata["schema_version"] != 1
            || metadata["sha256"] != selected
            || package::sha(&bytes) != selected
        {
            return Err(Error::Integrity(
                "retained release failed verification".into(),
            ));
        }
        package::elf(&bytes)?;
        if execute && inspect::interface(&bytes)? != metadata["interface"] {
            return Err(Error::Integrity(
                "retained interface differs from receipt".into(),
            ));
        }
        dir.revalidate()?;
        Ok(metadata)
    }
    pub fn activate(&self, selected: &str, observed: &mut Option<Value>) -> Result<Value> {
        let metadata = self.verify(selected, true)?;
        let (previous_path, previous, integrity) = self.previous()?;
        let expected_link = if previous_path.is_some() {
            Some(fs::read_link(self.bin.anchored().join("ntv"))?)
        } else {
            None
        };
        if expected_link.as_ref().map(|p| {
            if p.is_absolute() {
                p.clone()
            } else {
                self.bin.path.join(p)
            }
        }) != previous_path
        {
            return Err(Error::StaleView);
        }
        let target = self.releases.path.join(selected).join("ntv");
        let activation = json!({"schema_version":1,"previous":previous,"selected":selected,"previous_integrity":integrity,
            "binary":target,"link":self.bin.path.join("ntv"),"release_version":metadata["interface"]["release_version"]});
        let name = format!("activation-{}.json", Uuid::new_v4());
        self.releases
            .write_new(&name, &serde_json::to_vec_pretty(&activation)?, false)?;
        self.bin.revalidate()?;
        self.releases.revalidate()?;
        if self.previous()?.0 != previous_path {
            return Err(Error::StaleView);
        }
        *observed = Some(json!({"activation_state":"attempted", "selected":selected,
            "binary":target,"link":self.bin.path.join("ntv"),"receipt":self.releases.path.join(&name)}));
        if previous_path.as_ref() != Some(&target) {
            let temp = format!(".ntv-link-{}", Uuid::new_v4());
            symlink(&target, self.bin.anchored().join(&temp))?;
            // A changed unrelated target is retained under temp by exchange, never unlinked.
            if previous_path.is_some() {
                crate::link_swap::exchange(
                    &self.bin,
                    &temp,
                    "ntv",
                    expected_link.as_deref().ok_or(Error::StaleView)?,
                )?;
            } else {
                self.bin.publish(&temp, "ntv", false)?;
            }
        }
        self.bin.revalidate()?;
        self.releases.revalidate()?;
        *observed = Some(activation.clone());
        Ok(activation)
    }
}
