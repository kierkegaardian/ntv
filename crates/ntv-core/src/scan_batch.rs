//! One scan pass's file reads, done in bounded parallel batches.
//!
//! The walk itself (listing, path validation, symlink and file-type refusal,
//! stat-cache lookup and stability-pass reuse) stays sequential and in walk
//! order. Only opening, reading, hashing and capturing files run on worker
//! threads (`parallel`), at most `CHUNK` files at a time. Results are folded
//! back in walk order, so entries, blobs, stat-cache updates and the reported
//! error are exactly those of a sequential pass: the first failure in walk
//! order wins, and nothing after it is recorded. Captures that a sequential
//! pass would never have made (started after the failure) are released.
use std::collections::{BTreeMap, HashSet};
use std::fs::Metadata;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use crate::captured_blob::CapturedBlob;
use crate::error::{Error, Result};
use crate::model::ManifestEntry;
use crate::scan_reuse::Known;

/// Files read per batch: bounds open files, in-flight results and the
/// walk's lead over reading.
const CHUNK: usize = 1024;

pub(crate) enum Item {
    /// Taken over from the first pass by stat comparison.
    Reused {
        entry: ManifestEntry,
        relative: PathBuf,
        listed: Metadata,
    },
    /// A regular file whose path was validated; read unless its stamp is cached.
    File {
        normalized: String,
        relative: PathBuf,
        listed: Metadata,
        cached: bool,
    },
}

pub(crate) struct Batch<'a> {
    root: &'a Path,
    capture: bool,
    first_pass: bool,
    threads: usize,
    pending: Vec<Item>,
    pub entries: Vec<ManifestEntry>,
    pub blobs: BTreeMap<String, CapturedBlob>,
    pub known: Known,
}

/// A read file, and whether its stamp was settled when it was validated
/// (the cache and the stability pass may trust only that decision: a later
/// rewrite within the same timestamp tick would keep the stamp).
pub(crate) struct Read {
    data: CapturedBlob,
    digest: String,
    size: u64,
    before: Metadata,
    settled: bool,
}

impl<'a> Batch<'a> {
    pub fn new(root: &'a Path, capture: bool, first_pass: bool) -> Result<Self> {
        Ok(Self {
            root,
            capture,
            first_pass,
            threads: crate::parallel::workers()?,
            pending: Vec::new(),
            entries: Vec::new(),
            blobs: BTreeMap::new(),
            known: Known::default(),
        })
    }

    pub fn push(&mut self, item: Item) -> Result<()> {
        self.pending.push(item);
        if self.pending.len() >= CHUNK {
            self.flush()?;
        }
        Ok(())
    }

    /// Reads what is pending, then reports the walk's own result: a read
    /// failure comes before (in walk order) any failure that ended the walk.
    pub fn finish(mut self, walked: Result<()>) -> Result<Self> {
        self.flush()?;
        walked?;
        Ok(self)
    }

    fn flush(&mut self) -> Result<()> {
        let items = std::mem::take(&mut self.pending);
        // A later path with the stamp of an earlier unread one (a hard link)
        // is not read here: sequentially it would hit the cache entry the
        // earlier read leaves, so it is decided when folded.
        let mut stamps = HashSet::new();
        let mut linked = vec![false; items.len()];
        let mut reads: Vec<(usize, &Path)> = Vec::new();
        for (index, item) in items.iter().enumerate() {
            if let Item::File {
                relative,
                listed,
                cached: false,
                ..
            } = item
            {
                if stamps.insert(crate::streaming::stamp(listed)) {
                    reads.push((reads.len(), relative.as_path()));
                } else {
                    linked[index] = true;
                }
            }
        }
        let (root, capture) = (self.root, self.capture);
        // Captures of failed reads, so that only the failure a sequential
        // pass stops at keeps its partial capture in custody.
        let partials = std::sync::Mutex::new(Vec::new());
        let outcome = crate::parallel::ordered(&reads, self.threads, |&(index, relative)| {
            let mut partial = None;
            let result = read(root, relative, capture, &mut partial);
            if let (Err(_), Some(partial), Ok(mut held)) = (&result, partial, partials.lock()) {
                held.push((index, partial));
            }
            result
        });
        drop(reads);
        release(outcome.after);
        let mut kept = None;
        let mut results = outcome.done.into_iter();
        let mut error = outcome.error;
        for (item, linked) in items.into_iter().zip(linked) {
            match self.fold(item, linked, &mut results) {
                Ok(true) => {}
                // The read that failed first belongs here.
                Ok(false) => {
                    kept = outcome.failed_at;
                    error.get_or_insert(Error::Message("scan read was incomplete".into()));
                    break;
                }
                Err(failed) => {
                    error = Some(failed);
                    break;
                }
            }
        }
        // Nothing after the first failure counts.
        release(results);
        for (index, partial) in partials.into_inner().unwrap_or_default() {
            if Some(index) != kept {
                partial.release();
            }
        }
        match error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    /// Records one item in walk order; `false` when it is the read that
    /// failed first (no result is left for it).
    fn fold(
        &mut self,
        item: Item,
        linked: bool,
        results: &mut impl Iterator<Item = Read>,
    ) -> Result<bool> {
        let root = self.root;
        let (normalized, relative, listed, cached) = match item {
            Item::Reused {
                entry,
                relative,
                listed,
            } => {
                self.blobs
                    .entry(entry.blob.clone())
                    .or_insert_with(|| CapturedBlob::from_source(root, &relative, listed));
                self.entries.push(entry);
                return Ok(true);
            }
            Item::File {
                normalized,
                relative,
                listed,
                cached,
            } => (normalized, relative, listed, cached),
        };
        // `get` marks the entry used, in walk order. A linked path is looked
        // up only now, after the earlier link's result was recorded.
        let hit = (cached || linked)
            .then(|| crate::hash_cache::get(root, &listed))
            .flatten();
        let was_read = hit.is_none();
        let read = match hit {
            Some((digest, size)) => Read {
                data: CapturedBlob::from_source(root, &relative, listed.clone()),
                digest,
                size,
                settled: crate::hash_cache::settled(&listed),
                before: listed,
            },
            None if cached => return Err(Error::StaleView),
            // The earlier link was not cacheable: read this one in turn.
            None if linked => read(root, &relative, self.capture, &mut None)?,
            None => match results.next() {
                Some(read) => read,
                None => return Ok(false),
            },
        };
        if was_read {
            crate::hash_cache::put_validated(
                root,
                &read.before,
                &read.digest,
                read.size,
                read.settled,
            );
        }
        if self.first_pass {
            // Only the first pass is compared against.
            let index = self.entries.len();
            self.known
                .record_validated(&relative, &read.before, read.settled, index);
        }
        self.entries.push(ManifestEntry {
            path: normalized,
            blob: read.digest.clone(),
            size: read.size,
            executable: Some(read.before.permissions().mode() & 0o111 != 0),
            mode: Some(crate::modes::captured(&read.before)),
        });
        if let std::collections::btree_map::Entry::Vacant(e) = self.blobs.entry(read.digest) {
            e.insert(read.data);
        } else {
            read.data.installed();
        }
        Ok(true)
    }
}

/// Releases captures that a sequential pass would never have made.
fn release(reads: impl IntoIterator<Item = Read>) {
    for read in reads {
        read.data.installed();
    }
}

/// Opens (anchored, no-follow), reads and hashes one file; in capture mode
/// its bytes are also copied to the private spool. A fence checks that the
/// file did not change while it was read; settlement is decided right after
/// it passes.
pub(crate) fn read(
    root: &Path,
    relative: &Path,
    capture: bool,
    partial: &mut Option<crate::captured_blob::Partial>,
) -> Result<Read> {
    let before = crate::streaming::open(root, relative)?.metadata()?;
    let (data, digest, size, settled) = if capture {
        CapturedBlob::capture(root, relative, before.clone(), partial)?
    } else {
        let data = CapturedBlob::from_source(root, relative, before.clone());
        let (mut reader, fence) = data.reader()?;
        let (digest, size) = crate::streaming::copy(reader.as_mut(), None)?;
        crate::fault::point("scan_file_hashed")?;
        if let Some(f) = fence {
            f.check()?;
        }
        (data, digest, size, crate::hash_cache::settled(&before))
    };
    #[cfg(test)]
    tests::count_read(root);
    Ok(Read {
        data,
        digest,
        size,
        before,
        settled,
    })
}

#[cfg(test)]
#[path = "scan_batch_tests.rs"]
mod tests;
