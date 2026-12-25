//! Compare a complete independent preservation tree without following links.
use crate::{Error, Result, setup_paths::SafeDir};
use serde::{Deserialize, Serialize};
use std::{fs, io::Read, os::unix::fs::MetadataExt, path::PathBuf};

const FILE_LIMIT: u64 = 8 * 1024 * 1024 * 1024;
const TOTAL_LIMIT: u64 = 64 * 1024 * 1024 * 1024;
const ENTRY_LIMIT: usize = 1_000_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Preservation {
    pub directory: PathBuf,
    pub fingerprint: String,
    pub files: u64,
    pub bytes: u64,
    pub symlinks: u64,
    pub directories: u64,
}

#[derive(PartialEq, Eq, Serialize)]
struct Entry {
    path: String,
    kind: &'static str,
    mode: u32,
    size: u64,
    content: String,
}

fn stamp(m: &fs::Metadata) -> (u64, u64, u64, u32, u32, u64, i64, i64, i64, i64) {
    (
        m.dev(),
        m.ino(),
        m.len(),
        m.mode(),
        m.uid(),
        m.nlink(),
        m.mtime(),
        m.mtime_nsec(),
        m.ctime(),
        m.ctime_nsec(),
    )
}

fn file_hash(dir: &SafeDir, name: &str, m: &fs::Metadata) -> Result<String> {
    let mut file = dir
        .open_file(name, false, false)
        .map_err(|_| Error::UnsafePath("unsupported preservation file".into()))?;
    if stamp(m) != stamp(&file.metadata()?) {
        return Err(Error::StaleView);
    }
    let mut hash = blake3::Hasher::new();
    let mut bytes = 0u64;
    let mut buffer = [0u8; 65536];
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        bytes += count as u64;
        if bytes > m.len() || bytes > FILE_LIMIT {
            return Err(Error::StaleView);
        }
        hash.update(&buffer[..count]);
    }
    if bytes != m.len() || stamp(m) != stamp(&file.metadata()?) {
        return Err(Error::StaleView);
    }
    Ok(hash.finalize().to_hex().to_string())
}

fn walk(
    dir: &SafeDir,
    prefix: &str,
    depth: usize,
    entries: &mut Vec<Entry>,
    total: &mut u64,
) -> Result<()> {
    if depth > 64 {
        return Err(Error::Message("preservation depth limit exceeded".into()));
    }
    dir.require_owned()?;
    let before = fs::metadata(dir.anchored())?;
    let mut names = Vec::new();
    for item in fs::read_dir(dir.anchored())? {
        let name = item?
            .file_name()
            .into_string()
            .map_err(|_| Error::UnsafePath("non-UTF8 preservation name".into()))?;
        // A complete scan cannot use opaque exclusions to enter another NTV view.
        if name.eq_ignore_ascii_case(".ntv") {
            return Err(Error::Unavailable);
        }
        names.push(name);
        if entries.len() + names.len() > ENTRY_LIMIT {
            return Err(Error::Message("preservation entry limit exceeded".into()));
        }
    }
    names.sort();
    for name in names {
        if entries.len() >= ENTRY_LIMIT {
            return Err(Error::Message("preservation entry limit exceeded".into()));
        }
        let path = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        let m = fs::symlink_metadata(dir.anchored().join(&name))?;
        if m.uid() != unsafe { libc::geteuid() } {
            return Err(Error::UnsafePath("foreign preservation entry".into()));
        }
        let mut entry = Entry {
            path: path.clone(),
            kind: "directory",
            mode: m.mode() & 0o7777,
            size: 0,
            content: String::new(),
        };
        if m.is_dir() {
            entries.push(entry);
            walk(&dir.child(&name, false)?, &path, depth + 1, entries, total)?;
        } else {
            if m.nlink() != 1 {
                return Err(Error::UnsafePath("hardlinked preservation entry".into()));
            }
            if m.file_type().is_symlink() {
                entry.kind = "symlink";
                entry.content = fs::read_link(dir.anchored().join(&name))?
                    .into_os_string()
                    .into_string()
                    .map_err(|_| Error::UnsafePath("non-UTF8 preservation link".into()))?;
            } else if m.is_file() {
                if m.len() > FILE_LIMIT || *total > TOTAL_LIMIT - m.len() {
                    return Err(Error::Message("preservation byte limit exceeded".into()));
                }
                *total += m.len();
                entry.kind = "file";
                entry.size = m.len();
                entry.content = file_hash(dir, &name, &m)?;
            } else {
                return Err(Error::UnsafePath("special preservation entry".into()));
            }
            entries.push(entry);
        }
        if stamp(&m) != stamp(&fs::symlink_metadata(dir.anchored().join(&name))?) {
            return Err(Error::StaleView);
        }
    }
    if stamp(&before) != stamp(&fs::metadata(dir.anchored())?) {
        return Err(Error::StaleView);
    }
    dir.revalidate()
}

pub(super) fn inspect(root: &SafeDir) -> Result<Preservation> {
    let mut entries = Vec::new();
    let mut bytes = 0;
    walk(root, "", 0, &mut entries, &mut bytes)?;
    // Root-directory mode is not part of content equivalence: a preservation
    // root may be more restrictive than the original directory.
    let fingerprint = blake3::hash(&serde_json::to_vec(&entries)?)
        .to_hex()
        .to_string();
    Ok(Preservation {
        directory: root.path.clone(),
        fingerprint,
        files: entries.iter().filter(|e| e.kind == "file").count() as u64,
        bytes,
        symlinks: entries.iter().filter(|e| e.kind == "symlink").count() as u64,
        directories: entries.iter().filter(|e| e.kind == "directory").count() as u64,
    })
}

pub(super) fn compare(source: &SafeDir, copy: &SafeDir) -> Result<Preservation> {
    require_private(copy)?;
    if source.identity()? == copy.identity()?
        || source.path.starts_with(&copy.path)
        || copy.path.starts_with(&source.path)
    {
        return Err(Error::UnsafePath(
            "preservation must be an independent tree".into(),
        ));
    }
    let initial = inspect(source)?;
    let preserved = inspect(copy)?;
    if initial.fingerprint != preserved.fingerprint {
        return Err(Error::Integrity(
            "preservation does not match the complete source tree".into(),
        ));
    }
    if initial != inspect(source)? || preserved != inspect(copy)? {
        return Err(Error::StaleView);
    }
    Ok(preserved)
}

pub(super) fn require_private(copy: &SafeDir) -> Result<()> {
    copy.require_owned()?;
    if fs::metadata(copy.anchored())?.mode() & 0o077 != 0 {
        return Err(Error::UnsafePath(
            "preservation root must be private to its owner".into(),
        ));
    }
    Ok(())
}
