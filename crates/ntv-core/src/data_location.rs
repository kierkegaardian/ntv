//! Linux directory conventions; no external directory-helper dependency.
use crate::{Error, Result};
use std::{
    env,
    path::{Path, PathBuf},
};

pub fn home_directory() -> Result<PathBuf> {
    // The standard library uses HOME when nonempty, then the Unix account record.
    #[allow(deprecated)]
    std::env::home_dir()
        .ok_or_else(|| Error::Message("cannot locate the user home directory".into()))
}

pub fn default_data_root() -> Result<PathBuf> {
    if let Some(path) = env::var_os("NTV_DATA_DIR") {
        return Ok(PathBuf::from(path));
    }
    let home = home_directory()?;
    #[cfg(target_os = "linux")]
    let base = env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home.join(".local/share"));
    #[cfg(not(target_os = "linux"))]
    let base = {
        let _ = home;
        return Err(Error::Message(
            "default data directory is supported on Linux only".into(),
        ));
    };
    Ok(base.join("ntv"))
}

/// The same, for looking only: reading through a link is fine, and `status`
/// has to work to say that the link is there.
pub(crate) fn data_root_to_read() -> Result<PathBuf> {
    let data = default_data_root()?;
    Ok(std::fs::canonicalize(&data).unwrap_or(data))
}

/// NTV writes nothing through a symbolic link. Say so before a change
/// begins, not half way; any other fault is left to the write itself.
pub(crate) fn real_path(data: &Path) -> Result<()> {
    if crate::setup_paths::SafeDir::open(data, false).is_ok() {
        return Ok(());
    }
    match std::fs::canonicalize(data) {
        Ok(real) if real != data => Err(Error::DataDirectoryPath(data.into(), real)),
        _ => Ok(()),
    }
}
