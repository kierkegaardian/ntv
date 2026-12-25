//! Checks of stored format 5 folder nodes: bounded reads, required-node
//! re-verification from disk, the `trees/` namespace, and format 4's
//! no-mode rule for every record.
use crate::store::Store;
use crate::trees::{Root, inner, parse_node, relative};
use crate::{Error, Result};

#[cfg(test)]
thread_local! {
    /// Tests only: runs between a bounded read and its fence check.
    pub(crate) static AFTER_READ: std::cell::RefCell<Option<Box<dyn Fn()>>> =
        std::cell::RefCell::new(None);
}

impl Store {
    /// A stored record's bytes, read through the no-follow anchored reader:
    /// refused by its size before reading, never more than `limit` + 1 bytes
    /// read, and fenced (the file and its name unchanged while read).
    pub(crate) fn bounded_bytes(&self, path: &std::path::Path, limit: u64) -> Result<Vec<u8>> {
        use std::io::Read;
        let too_large = || Error::Integrity("a stored record exceeds NTV's size limit".into());
        let relative = path
            .strip_prefix(&self.root)
            .map_err(|_| Error::Unavailable)?;
        if let Some(files) = &self.bundle_files {
            let relative = relative.to_str().ok_or(Error::Unavailable)?;
            return if files.size(relative)? > limit {
                Err(too_large())
            } else {
                files.bytes(relative)
            };
        }
        let file = crate::streaming::open(&self.root, relative)?;
        let before = file.metadata()?;
        if !before.is_file() || before.len() > limit {
            return Err(too_large());
        }
        let fence = crate::streaming::Fence {
            file: file.try_clone()?,
            root: self.root.clone(),
            relative: relative.into(),
            before,
        };
        let mut bytes = Vec::new();
        file.take(limit + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > limit {
            return Err(too_large());
        }
        #[cfg(test)]
        AFTER_READ.with(|hook| hook.borrow().as_ref().map(|f| f()));
        fence.check()?;
        Ok(bytes)
    }

    /// A folder node's bytes: `bounded_bytes` with `MAX_NODE_BYTES`, opened
    /// relative to the `trees` folder handle this process opened once through
    /// the same no-follow walk (as object shards are), then fenced by
    /// descriptor and by name.
    pub(crate) fn node_bytes(&self, path: &std::path::Path) -> Result<Vec<u8>> {
        use std::io::Read;
        use std::os::fd::{AsRawFd, FromRawFd};
        let limit = crate::trees_limits::MAX_NODE_BYTES as u64;
        let name = path.file_name().and_then(|n| n.to_str());
        let (Some(name), true, None) = (
            name,
            path.parent() == Some(self.root.join("trees").as_path()),
            self.bundle_files.as_ref(),
        ) else {
            return self.bounded_bytes(path, limit);
        };
        let too_large = || Error::Integrity("a stored record exceeds NTV's size limit".into());
        let folder = self
            .shard("trees")?
            .ok_or_else(|| Error::Integrity("saved folders are missing".into()))?;
        let leaf = std::ffi::CString::new(name).map_err(|_| Error::Unavailable)?;
        let flags = libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK;
        let fd = unsafe { libc::openat(folder.as_raw_fd(), leaf.as_ptr(), flags) };
        if fd < 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        let file = unsafe { std::fs::File::from_raw_fd(fd) };
        let before = file.metadata()?;
        if !before.is_file() || before.len() > limit {
            return Err(too_large());
        }
        let mut bytes = Vec::new();
        (&file).take(limit + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > limit {
            return Err(too_large());
        }
        #[cfg(test)]
        AFTER_READ.with(|hook| hook.borrow().as_ref().map(|f| f()));
        let stamp = crate::streaming::stamp(&before);
        let named = self.object_stamp(&format!("trees/{name}"))?.map(|(s, _)| s);
        if crate::streaming::stamp(&file.metadata()?) != stamp || named != Some(stamp) {
            return Err(Error::StaleView);
        }
        Ok(bytes)
    }

    /// Re-reads every node `root` reaches from disk (no memo), through the
    /// no-follow store reader, checking each checksum and structure: a
    /// transaction never settles on a node changed after this process read it.
    pub(crate) fn verify_tree_files(&self, root: &Root) -> Result<()> {
        let mut seen = std::collections::HashSet::new();
        let mut pending = vec![(root.tree.clone(), 0)];
        while let Some((digest, depth)) = pending.pop() {
            if !seen.insert(digest.clone()) {
                continue;
            }
            let fresh = |d: &str| parse_node(d, &self.node_bytes(&self.root.join(relative(d)))?);
            let node = inner(&fresh, &digest, depth)?;
            for entry in &node.entries {
                if let Some(tree) = &entry.tree
                    && !seen.contains(tree)
                {
                    pending.push((tree.clone(), depth + 1));
                }
            }
        }
        Ok(())
    }

    /// `verify`: every stored folder node is intact (orphans from an
    /// interrupted save are allowed, as for content), and only format 5
    /// stores have any.
    pub(crate) fn verify_tree_nodes(&self) -> Result<()> {
        let folder = self.root.join("trees");
        if !self.has_path(&folder)? {
            return Ok(());
        }
        // `trees` itself must be a real folder (review round 9).
        if self.bundle_files.is_none() && !std::fs::symlink_metadata(&folder)?.file_type().is_dir()
        {
            return Err(Error::Integrity(
                "unexpected entry among saved folders".into(),
            ));
        }
        let format = self.project()?.format;
        // Every file below `trees/` (review round 3): format 4 has none;
        // format 5 only `<digest>.json` directly inside, or a temporary.
        for path in self.data_files(&folder, true)? {
            let name = path
                .file_name()
                .and_then(|p| p.to_str())
                .unwrap_or_default();
            let top = path.parent() == Some(folder.as_path());
            if top && name.starts_with(".ntv-tmp-") && crate::model::records_modes(format) {
                continue;
            }
            let digest = name.strip_suffix(".json").filter(|_| top);
            match digest {
                Some(digest) if crate::model::records_modes(format) => {
                    parse_node(digest, &self.node_bytes(&path)?)?;
                }
                _ => {
                    return Err(Error::Integrity(
                        "unexpected file among saved folders".into(),
                    ));
                }
            }
        }
        Ok(())
    }

    /// Format 4 only: no record anywhere in the store carries a file mode
    /// (retention catalogs and packs, conflicts, selective plans, work
    /// records...): retained clients re-serialize several of them.
    pub(crate) fn verify_no_modes_before_format_5(&self) -> Result<()> {
        let format = self.project()?.format;
        if crate::model::records_modes(format) {
            return Ok(());
        }
        for path in self.data_files(&self.root, true)? {
            let relative = path.strip_prefix(&self.root).unwrap_or(&path);
            let record = matches!(
                relative.extension().and_then(|e| e.to_str()),
                Some("json" | "ntva")
            );
            if relative.starts_with("objects") || relative.starts_with("materialized") || !record {
                continue;
            }
            let bytes = self.bounded_bytes(&path, crate::trees_limits::MAX_RECORD_BYTES)?;
            if let Ok(value) = serde_json::from_slice::<serde_json::Value>(&bytes) {
                crate::modes::refuse_json_in_format(format, &value)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "trees_verify_tests.rs"]
mod tests;
