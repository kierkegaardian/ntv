//! Shared read surface for on-disk verification and write-free native bundle checks.
use crate::{Error, Result, store::Store};
use std::{
    fs,
    path::{Component, Path, PathBuf},
};

impl Store {
    pub(crate) fn from_bundle(files: crate::backup_files::BackupFiles) -> Self {
        // This root is only a namespace for validator path comparisons. Reads
        // from this store never fall through to the filesystem.
        let mut store = Self::new(PathBuf::from("/__ntv_bundle_memory__"));
        store.bundle_files = Some(files);
        store
    }

    fn read_relative<'a>(&self, path: &'a Path) -> Result<&'a Path> {
        let path = if path.is_absolute() {
            path.strip_prefix(&self.root)
                .map_err(|_| Error::Unavailable)?
        } else {
            path
        };
        if path
            .components()
            .any(|p| !matches!(p, Component::Normal(_)))
        {
            return Err(Error::UnsafePath("invalid store read path".into()));
        }
        Ok(path)
    }

    pub(crate) fn read_bytes(&self, path: impl AsRef<Path>) -> Result<Vec<u8>> {
        let relative = self.read_relative(path.as_ref())?;
        if let Some(files) = &self.bundle_files {
            return files.bytes(relative.to_str().ok_or(Error::Unavailable)?);
        }
        crate::fsutil::read_regular_no_follow(&self.root, relative)
    }

    pub(crate) fn has_path(&self, path: impl AsRef<Path>) -> Result<bool> {
        let relative = self.read_relative(path.as_ref())?;
        if let Some(files) = &self.bundle_files {
            return Ok(files.has(relative.to_str().ok_or(Error::Unavailable)?));
        }
        match fs::symlink_metadata(self.root.join(relative)) {
            Ok(m) if m.file_type().is_symlink() => Err(Error::Symlink("protected data".into())),
            Ok(_) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e.into()),
        }
    }

    pub(crate) fn data_files(&self, directory: &Path, recursive: bool) -> Result<Vec<PathBuf>> {
        let relative = self.read_relative(directory)?;
        let mut paths = Vec::new();
        if let Some(files) = &self.bundle_files {
            for key in files.paths() {
                let path = Path::new(key);
                if let Ok(tail) = path.strip_prefix(relative)
                    && (recursive || tail.components().count() == 1)
                {
                    paths.push(self.root.join(path));
                }
            }
        } else {
            for entry in walkdir::WalkDir::new(self.root.join(relative))
                .follow_links(false)
                .min_depth(1)
                .max_depth(if recursive { usize::MAX } else { 1 })
            {
                let entry =
                    entry.map_err(|_| Error::Integrity("cannot inspect protected data".into()))?;
                if entry.file_type().is_dir() {
                    continue;
                }
                if !entry.file_type().is_file() {
                    return Err(Error::Integrity("non-regular protected data".into()));
                }
                paths.push(entry.path().to_owned());
            }
        }
        paths.sort();
        Ok(paths)
    }

    pub(crate) fn json_files(&self, directory: &Path) -> Result<Vec<PathBuf>> {
        Ok(self
            .data_files(directory, false)?
            .into_iter()
            .filter(|p| {
                p.file_name()
                    .and_then(|p| p.to_str())
                    .is_some_and(|p| p.ends_with(".json") && !p.starts_with(".ntv-tmp-"))
            })
            .collect())
    }
}
