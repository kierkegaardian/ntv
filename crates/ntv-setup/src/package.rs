use ntv_core::{Error, Result, setup_paths::SafeDir};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, path::Path};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FileEntry {
    pub sha256: String,
    pub size: u64,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub schema_version: u32,
    pub release_version: String,
    pub target: String,
    pub minimum_glibc: String,
    pub source_blake3: String,
    pub source_sha256: String,
    pub files: BTreeMap<String, FileEntry>,
}
pub struct Package {
    pub raw: Vec<u8>,
    pub manifest: Manifest,
    pub identity: String,
    pub files: BTreeMap<String, Vec<u8>>,
}

pub fn sha(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
pub fn hex(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
pub fn elf(bytes: &[u8]) -> Result<()> {
    if bytes.len() < 64 || &bytes[..6] != b"\x7fELF\x02\x01" || &bytes[18..20] != b"\x3e\0" {
        return Err(Error::Integrity("unsupported executable target".into()));
    }
    Ok(())
}
pub fn runtime(minimum: &str) -> Result<()> {
    if std::env::consts::OS != "linux" || std::env::consts::ARCH != "x86_64" {
        return Err(Error::Message("this package requires Linux x86_64".into()));
    }
    let version =
        unsafe { std::ffi::CStr::from_ptr(libc::gnu_get_libc_version()) }.to_string_lossy();
    fn parse(s: &str) -> Result<Vec<u32>> {
        s.split('.')
            .map(|p| {
                p.parse()
                    .map_err(|_| Error::Integrity("invalid runtime requirement".into()))
            })
            .collect()
    }
    if parse(&version)? < parse(minimum)? {
        return Err(Error::Message(format!(
            "this package requires glibc {minimum} or newer"
        )));
    }
    Ok(())
}
impl Package {
    pub fn load(directory: &Path) -> Result<Self> {
        let dir = SafeDir::open(directory, false)?;
        dir.require_owned()?;
        let raw = dir.read("package.json")?;
        let manifest: Manifest = serde_json::from_slice(&raw)?;
        if manifest.schema_version != 1
            || manifest.target != "x86_64-unknown-linux-gnu"
            || manifest.target != env!("NTV_BUILD_TARGET")
            || manifest.release_version != env!("CARGO_PKG_VERSION")
            || manifest.source_blake3 != env!("NTV_SOURCE_DIGEST")
            || manifest.source_sha256 != env!("NTV_SOURCE_SHA256")
        {
            return Err(Error::Integrity(
                "package does not match this setup executable".into(),
            ));
        }
        runtime(&manifest.minimum_glibc)?;
        let expected = [
            "LICENSE",
            "README.txt",
            "THIRD_PARTY_NOTICES.txt",
            "components.json",
            "ntv",
            "ntv-setup",
        ];
        if manifest
            .files
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>()
            != expected
        {
            return Err(Error::Integrity("unexpected package file set".into()));
        }
        let mut files = BTreeMap::new();
        for (name, entry) in &manifest.files {
            if !hex(&entry.sha256) || entry.size > 128 * 1024 * 1024 {
                return Err(Error::Integrity("invalid package entry".into()));
            }
            let bytes = dir.read(name)?;
            if bytes.len() as u64 != entry.size || sha(&bytes) != entry.sha256 {
                return Err(Error::Integrity(format!(
                    "package file failed verification: {name}"
                )));
            }
            if name == "ntv" || name == "ntv-setup" {
                elf(&bytes)?;
            }
            files.insert(name.clone(), bytes);
        }
        dir.revalidate()?;
        Ok(Self {
            raw: raw.clone(),
            manifest,
            identity: sha(&raw),
            files,
        })
    }
    pub fn binary(&self) -> &[u8] {
        &self.files["ntv"]
    }
    pub fn bytes(&self) -> u64 {
        self.files.values().map(|b| b.len() as u64).sum()
    }
    pub fn check_interface(&self, value: &Value) -> Result<()> {
        if value["release_version"] != self.manifest.release_version
            || value["build"]["source_blake3"] != self.manifest.source_blake3
            || value["build"]["target"] != self.manifest.target
        {
            return Err(Error::Integrity(
                "release interface does not match package".into(),
            ));
        }
        Ok(())
    }
}
