//! Durable identity for new journal temporaries; missing creation custody refuses cleanup.
use crate::{Error, Result, model::Materialization, setup_paths::SafeDir, store::Store};
use std::{
    fs::{File, Metadata},
    io::Read,
    os::unix::fs::MetadataExt,
    path::Path,
};
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Identity {
    device: u64,
    inode: u64,
    root_device: u64,
    root_inode: u64,
    path: String,
}
pub(crate) struct Binding<'a> {
    pub store: &'a Store,
    pub plan: &'a Materialization,
    pub path: &'a str,
}
fn name(binding: &Binding<'_>) -> String {
    format!(
        "materialization-temp-{}-{}.json",
        binding.plan.id,
        blake3::hash(binding.path.as_bytes()).to_hex()
    )
}
fn identity(root: &Path, path: &str, file: &Metadata) -> Result<Identity> {
    let root = std::fs::symlink_metadata(root)?;
    Ok(Identity {
        device: file.dev(),
        inode: file.ino(),
        root_device: root.dev(),
        root_inode: root.ino(),
        path: path.into(),
    })
}
pub(crate) fn register(binding: &Binding<'_>, file: &File) -> Result<()> {
    let dir = SafeDir::open(&binding.store.root.join("recovery"), true)?;
    dir.replace(
        &name(binding),
        &serde_json::to_vec(&identity(
            &binding.plan.root,
            binding.path,
            &file.metadata()?,
        )?)?,
    )
}
pub(crate) fn check(binding: &Binding<'_>, file: &Metadata) -> Result<()> {
    if binding.plan.namespace_protocol.is_none() {
        return Ok(());
    }
    let dir = SafeDir::open(&binding.store.root.join("recovery"), false)?;
    let mut bytes = Vec::new();
    dir.open_file(&name(binding), false, false)
        .map_err(|_| Error::RecoveryPending)?
        .take(4097)
        .read_to_end(&mut bytes)?;
    if bytes.len() > 4096 {
        return Err(Error::RecoveryPending);
    }
    let expected: Identity = serde_json::from_slice(&bytes).map_err(|_| Error::RecoveryPending)?;
    let actual = identity(&binding.plan.root, binding.path, file)?;
    if expected.path != actual.path
        || expected.device != actual.device
        || expected.inode != actual.inode
        || expected.root_device != actual.root_device
        || expected.root_inode != actual.root_inode
    {
        return Err(Error::RecoveryPending);
    }
    Ok(())
}
