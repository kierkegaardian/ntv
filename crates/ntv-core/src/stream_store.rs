//! Bounded object integrity and immutable stream installation.
use crate::{Error, Result, captured_blob::CapturedBlob, store::Store, streaming};
use std::{
    io::{Read, Seek, SeekFrom},
    path::Path,
};
/// Contents read in full during one verification: their stamp and size.
pub(crate) type Verified = std::collections::HashMap<String, (crate::hash_cache_file::Stamp, u64)>;

impl Store {
    pub(crate) fn verified_reader(&self, digest: &str) -> Result<(Box<dyn Read + Send>, u64)> {
        let relative = self.object_relative_path(digest)?;
        if let Some(files) = &self.bundle_files {
            // Hashed when the backup was opened.
            if files.digest(&relative)?.to_hex().as_str() != digest {
                return Err(Error::Integrity("content checksum mismatch".into()));
            }
            return Ok((files.reader(&relative)?, files.size(&relative)?));
        }
        let mut file = streaming::open(&self.root, Path::new(&relative))?;
        let fence = streaming::Fence {
            file: file.try_clone()?,
            root: self.root.clone(),
            relative: relative.into(),
            before: file.metadata()?,
        };
        let (actual, size) = streaming::copy(&mut file, None)?;
        fence.check()?;
        if actual != digest {
            return Err(Error::Integrity("content checksum mismatch".into()));
        }
        crate::hash_cache::put(&self.root, &fence.before, digest, size);
        if let Some(verified) = self.verified.borrow_mut().as_mut() {
            verified.insert(digest.to_owned(), (streaming::stamp(&fence.before), size));
        }
        file.seek(SeekFrom::Start(0))?;
        Ok((Box::new(file), size))
    }
    /// Reads the whole object, except again within one `verify_data`: there an
    /// object many saves share is read once, and must stay as it was then.
    pub(crate) fn verified_blob_size(&self, digest: &str) -> Result<u64> {
        let known = self
            .verified
            .borrow()
            .as_ref()
            .and_then(|v| v.get(digest))
            .copied();
        if let Some((stamp, size)) = known {
            let now = self.object_stamp(&self.object_relative_path(digest)?)?;
            if now == Some((stamp, true)) {
                return Ok(size);
            }
        }
        self.verified_reader(digest).map(|(_, size)| size)
    }
    /// Routine existence and size check for a stored object. An object file
    /// whose stamp was cached after a full verification is not re-read;
    /// anything else is verified in full. `verify`, backup and
    /// archive checks keep using `verified_blob_size`, which always re-reads.
    pub(crate) fn checked_blob_size(&self, digest: &str) -> Result<u64> {
        self.present_blob_size(digest)?
            .map_or_else(|| self.verified_blob_size(digest), Ok)
    }
    /// `None` if the store has no object for `digest`; otherwise its size,
    /// checked as by `checked_blob_size` (damage or a non-file fails).
    pub(crate) fn present_blob_size(&self, digest: &str) -> Result<Option<u64>> {
        let relative = self.object_relative_path(digest)?;
        if self.bundle_files.is_some() {
            if !self.has_path(self.root.join(&relative))? {
                return Ok(None);
            }
            return self.verified_blob_size(digest).map(Some);
        }
        let Some((stamp, regular)) = self.object_stamp(&relative)? else {
            return Ok(None);
        };
        if regular
            && let Some((cached, size)) = crate::hash_cache::get_stamp(&self.root, stamp)
            && cached == digest
        {
            return Ok(Some(size));
        }
        self.verified_blob_size(digest).map(Some)
    }
    pub(crate) fn install_captured(&self, digest: &str, blob: &CapturedBlob) -> Result<String> {
        let relative = self.install_retained(digest, blob)?;
        blob.installed();
        Ok(relative)
    }
    /// As `install_captured`, but a private capture stays in custody; the
    /// caller releases it.
    fn install_retained(&self, digest: &str, blob: &CapturedBlob) -> Result<String> {
        let relative = self.object_relative_path(digest)?;
        if self.has_path(self.root.join(&relative))? {
            self.checked_blob_size(digest)?;
            return Ok(relative);
        }
        let (mut input, fence) = blob.reader()?;
        self.install_reader(digest, input.as_mut(), None, fence)
    }

    /// Stores what `input` holds as `digest`, which it must match (and
    /// `size`, if known), unless the store has it already.
    pub(crate) fn install_reader(
        &self,
        digest: &str,
        input: &mut dyn Read,
        size: Option<u64>,
        fence: Option<streaming::Fence>,
    ) -> Result<String> {
        let relative = self.object_relative_path(digest)?;
        if self.has_path(self.root.join(&relative))? {
            self.checked_blob_size(digest)?;
            return Ok(relative);
        }
        let path = Path::new(&relative);
        let temp = path
            .parent()
            .ok_or(Error::Unavailable)?
            .join(format!(".ntv-tmp-{}", uuid::Uuid::new_v4()));
        match crate::fsutil::secure_install_stream(
            &self.root,
            path,
            &temp,
            input,
            crate::fsinstall::InstallOptions {
                custody: None,
                digest,
                size,
                fence,
                replace: crate::fsinstall::Replace::Never,
                mode: 0o600,
            },
        ) {
            Ok(()) => {}
            Err(Error::Io(e)) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                self.checked_blob_size(digest)?;
            }
            Err(e) => return Err(e),
        }
        Ok(relative)
    }
    /// Installs all `blobs` (a new store's first state) with bounded
    /// parallelism. Each worker takes one whole object shard at a time, in
    /// digest order, so no shard directory is created by two threads, and
    /// the error reported is the first a sequential loop would meet. Private
    /// captures are released afterwards, in digest order, up to the first
    /// failure only: later ones stay in custody, as if never reached.
    pub(crate) fn install_all(
        &self,
        blobs: &std::collections::BTreeMap<String, CapturedBlob>,
    ) -> Result<()> {
        use std::sync::atomic::{AtomicBool, Ordering};
        if self.bundle_files.is_some() {
            return Err(Error::Unavailable);
        }
        let all: Vec<(usize, &String, &CapturedBlob)> = blobs
            .iter()
            .enumerate()
            .map(|(index, (digest, blob))| (index, digest, blob))
            .collect();
        let shards: Vec<&[(usize, &String, &CapturedBlob)]> =
            all.chunk_by(|a, b| a.1.get(..2) == b.1.get(..2)).collect();
        let installed: Vec<AtomicBool> = all.iter().map(|_| AtomicBool::new(false)).collect();
        let root = &self.root;
        let outcome = crate::parallel::ordered(&shards, crate::parallel::workers()?, |shard| {
            // The store's per-command state is not shared between threads;
            // installation needs only its root.
            let store = Store::new(root.clone());
            for (index, digest, blob) in shard.iter() {
                store.install_retained(digest, blob)?;
                installed[*index].store(true, Ordering::SeqCst);
            }
            Ok(())
        });
        for (index, _, blob) in &all {
            if !installed[*index].load(Ordering::SeqCst) {
                break;
            }
            blob.installed();
        }
        match outcome.error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
#[path = "stream_store_tests.rs"]
mod tests;
