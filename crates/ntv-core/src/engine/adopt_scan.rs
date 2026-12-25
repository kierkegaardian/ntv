use super::adopt_preview::{AdoptionEntry, PREVIEW_FILE_LIMIT, PREVIEW_TOTAL_LIMIT};
use crate::{Error, Result, setup_paths::SafeDir};
use std::{fs, io::Read, os::unix::fs::MetadataExt};

pub(super) fn scan(root: &SafeDir, excludes: &[String]) -> Result<Vec<AdoptionEntry>> {
    let mut entries = Vec::new();
    let mut total = 0;
    visit(root, "", excludes, &mut entries, &mut total, 0)?;
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(entries)
}

fn stamp(m: &fs::Metadata) -> (u64, u64, u64, u32, i64, i64, i64, i64) {
    (
        m.dev(),
        m.ino(),
        m.len(),
        m.mode(),
        m.mtime(),
        m.mtime_nsec(),
        m.ctime(),
        m.ctime_nsec(),
    )
}

fn visit(
    dir: &SafeDir,
    prefix: &str,
    excludes: &[String],
    entries: &mut Vec<AdoptionEntry>,
    total: &mut u64,
    depth: usize,
) -> Result<()> {
    if depth > 64 {
        return Err(Error::Message(
            "adoption preview exceeds depth limit 64".into(),
        ));
    }
    let mut names = Vec::new();
    for entry in fs::read_dir(dir.anchored())? {
        let name = entry?
            .file_name()
            .into_string()
            .map_err(|_| Error::UnsafePath("non-UTF8 filename".into()))?;
        if name == ".ntv" {
            return Err(Error::OwnerOnly);
        }
        names.push(name);
        if names.len() + entries.len() > 100_000 {
            return Err(Error::Message(
                "adoption preview exceeds entry limit 100000".into(),
            ));
        }
    }
    names.sort();
    crate::path::validate_portable_collisions(names.iter().map(String::as_str))?;
    for name in names {
        if entries.len() >= 100_000 {
            return Err(Error::Message(
                "adoption preview exceeds entry limit 100000".into(),
            ));
        }
        let path = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        let m = fs::symlink_metadata(dir.anchored().join(&name))?;
        let kind = if m.file_type().is_symlink() {
            "symlink"
        } else if m.is_dir() {
            "directory"
        } else if m.is_file() {
            "file"
        } else {
            "special"
        };
        let mut entry = AdoptionEntry {
            path: path.clone(),
            kind,
            disposition: "blocked",
            bytes: None,
            executable: None,
            blake3: None,
            reason: None,
        };
        if name == ".git" && prefix.is_empty() && m.is_dir() {
            entry.disposition = "external_metadata";
            entry.reason = Some(
                "Git inventory is separate from native capture; preserve complete metadata separately",
            );
        } else if name == ".git" {
            entry.reason = Some("nested or linked Git metadata requires separate planning");
        } else if crate::path::validate_component(&name).is_err() {
            entry.reason = Some("unsupported or reserved filename");
        } else if m.file_type().is_symlink() && excludes.iter().any(|rule| rule == &path) {
            entry.disposition = "excluded";
            entry.reason = Some("explicit literal exclusion; link target not inspected");
        } else if m.file_type().is_symlink() {
            entry.reason = Some("symlink is not followed; exclude the link or a safe parent");
        } else if !m.is_file() && !m.is_dir() {
            entry.reason = Some("special file is unsupported");
        } else if excludes
            .iter()
            .any(|rule| crate::path::rule_covers(rule, &path))
        {
            entry.disposition = "excluded";
            entry.reason = Some("explicit literal exclusion; contents not inspected");
        } else if m.is_dir() {
            entry.disposition = "directory";
            let child = dir.child(&name, false)?;
            child.require_owned()?;
            entries.push(entry);
            visit(&child, &path, excludes, entries, total, depth + 1)?;
            continue;
        } else if m.len() > PREVIEW_FILE_LIMIT || m.len() > PREVIEW_TOTAL_LIMIT - *total {
            entry.bytes = Some(m.len());
            entry.reason = Some("preview content limit exceeded; select explicit exclusions");
        } else {
            let mut file = dir.open_file(&name, false, false)?;
            if stamp(&m) != stamp(&file.metadata()?) {
                return Err(Error::StaleView);
            }
            let mut hasher = blake3::Hasher::new();
            let mut bytes = 0;
            let mut buffer = [0; 65536];
            loop {
                let n = file.read(&mut buffer)?;
                if n == 0 {
                    break;
                }
                bytes += n as u64;
                if bytes > m.len() {
                    return Err(Error::StaleView);
                }
                hasher.update(&buffer[..n]);
            }
            if bytes != m.len()
                || stamp(&m) != stamp(&file.metadata()?)
                || stamp(&m) != stamp(&fs::symlink_metadata(dir.anchored().join(&name))?)
            {
                return Err(Error::StaleView);
            }
            *total += bytes;
            entry.disposition = "capture";
            entry.bytes = Some(bytes);
            entry.executable = Some(m.mode() & 0o111 != 0);
            entry.blake3 = Some(hasher.finalize().to_hex().to_string());
        }
        entries.push(entry);
    }
    dir.revalidate()
}
