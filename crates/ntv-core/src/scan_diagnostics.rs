//! Bounded status diagnostics. Refused entries never imply deletion of saved data.
use crate::{
    Error, Result,
    model::{Manifest, ManifestEntry},
    path,
    scan_scope::Scope,
    streaming,
};
use std::{
    os::unix::{ffi::OsStrExt, fs::PermissionsExt},
    path::{Path, PathBuf},
};
#[derive(Debug, PartialEq, serde::Serialize)]
pub struct Diagnostic {
    pub path: String,
    pub code: &'static str,
    pub reason: &'static str,
}
pub(crate) struct Report {
    pub manifest: Manifest,
    pub diagnostics: Vec<Diagnostic>,
    pub blocked: Vec<PathBuf>,
    pub truncated: bool,
    /// Nested `.git`/`.ntv` entries below the top level: never saved. Notices
    /// only; they do not make status incomplete.
    pub excluded: Vec<Diagnostic>,
    /// Settled files seen by this pass, for the stability pass to compare.
    known: crate::scan_reuse::Known,
}
fn escaped(path: &Path) -> String {
    if let Some(s) = path.to_str() {
        return s.chars().flat_map(char::escape_debug).collect();
    }
    path.as_os_str()
        .as_bytes()
        .iter()
        .map(|b| {
            if (32..127).contains(b) && *b != b'\\' {
                (*b as char).to_string()
            } else {
                format!("\\x{b:02x}")
            }
        })
        .collect()
}
/// With `prior`, this is the stability pass: a settled file whose stat data
/// matches the earlier pass is taken from it without being re-validated or
/// re-read; anything else is inspected again in full.
pub(crate) fn scan(root: &Path, scope: &Scope<'_>, prior: Option<&Report>) -> Result<Report> {
    let mut report = Report {
        manifest: Manifest {
            format: crate::model::MANIFEST_FORMAT_VERSION,
            entries: Vec::new(),
        },
        diagnostics: Vec::new(),
        blocked: Vec::new(),
        truncated: false,
        excluded: Vec::new(),
        known: Default::default(),
    };
    let mut excluded = Vec::new();
    for result in walkdir::WalkDir::new(root)
        .follow_links(false)
        .sort_by_file_name()
        .into_iter()
        .filter_entry(|e| {
            if e.depth() == 0 {
                return true;
            }
            let relative = path::below(root, e.path()).unwrap_or(e.path());
            let ignored = scope
                .policy
                .ignores
                .iter()
                .any(|p| relative.to_str().is_some_and(|r| path::rule_covers(p, r)));
            if e.file_name()
                .to_str()
                .is_some_and(path::is_exact_metadata_component)
            {
                if e.depth() > 1
                    && !ignored
                    && scope.include(relative, e.file_type().is_dir())
                    && excluded.len() < 64
                {
                    excluded.push(Diagnostic {
                        path: escaped(relative),
                        code: "NESTED_METADATA",
                        reason: "nested .git and .ntv entries are never saved; exclude the folder to silence this",
                    });
                }
                return false;
            }
            !ignored && scope.include(relative, e.file_type().is_dir())
        })
    {
        let entry = match result {
            Ok(e) => e,
            Err(e) => {
                let relative = e
                    .path()
                    .and_then(|p| p.strip_prefix(root).ok())
                    .unwrap_or(Path::new(""));
                record(
                    &mut report,
                    relative,
                    "UNREADABLE",
                    "directory could not be inspected",
                );
                continue;
            }
        };
        if entry.depth() == 0 {
            continue;
        }
        let relative = path::below(root, entry.path()).ok_or(Error::Unavailable)?;
        if report.blocked.iter().any(|p| relative.starts_with(p)) {
            continue;
        }
        let inspected = (|| -> Result<Option<(ManifestEntry, std::fs::Metadata)>> {
            if let Some(prior) = prior
                && entry.file_type().is_file()
                && let Ok(listed) = entry.metadata()
                && let Some(earlier) = prior
                    .known
                    .reuse(&prior.manifest.entries, relative, &listed)
            {
                return Ok(Some((earlier.clone(), listed)));
            }
            let path = path::normalize_relative(relative, false)?;
            path::validate_capture_path(&path)?;
            if entry.file_type().is_symlink() {
                return Err(Error::Symlink(path));
            }
            if entry.file_type().is_dir() {
                return Ok(None);
            }
            if !entry.file_type().is_file() {
                return Err(Error::NonRegular(path));
            }
            let listed = entry.metadata().map_err(|_| Error::Unavailable)?;
            if let Some((blob, size)) = crate::hash_cache::get(root, &listed) {
                let entry = ManifestEntry {
                    path,
                    blob,
                    size,
                    executable: Some(listed.permissions().mode() & 0o111 != 0),
                    mode: Some(crate::modes::captured(&listed)),
                };
                return Ok(Some((entry, listed)));
            }
            let mut reader = streaming::open(root, relative)?;
            let before = reader.metadata()?;
            let fence = streaming::Fence {
                file: reader.try_clone()?,
                root: root.into(),
                relative: relative.into(),
                before: before.clone(),
            };
            let (blob, size) = streaming::copy(&mut reader, None)?;
            fence.check()?;
            crate::hash_cache::put(root, &before, &blob, size);
            let entry = ManifestEntry {
                path,
                blob,
                size,
                executable: Some(before.permissions().mode() & 0o111 != 0),
                mode: Some(crate::modes::captured(&before)),
            };
            Ok(Some((entry, before)))
        })();
        match inspected {
            Ok(Some((e, metadata))) => {
                let index = report.manifest.entries.len();
                if prior.is_none() {
                    // Only the first pass is compared against.
                    report.known.record(relative, &metadata, index);
                }
                report.manifest.entries.push(e);
            }
            Ok(None) => {}
            Err(Error::UnsafePath(_)) => record(
                &mut report,
                relative,
                "UNSAFE_PATH",
                "unsupported or reserved name; preserve and rename it, or explicitly exclude it",
            ),
            Err(Error::Symlink(_)) => record(
                &mut report,
                relative,
                "SYMLINK",
                "symbolic links cannot be captured",
            ),
            Err(Error::NonRegular(_)) => record(
                &mut report,
                relative,
                "NON_REGULAR",
                "only regular files can be captured",
            ),
            Err(Error::StaleView) => return Err(Error::StaleView),
            Err(_) => record(
                &mut report,
                relative,
                "UNREADABLE",
                "file could not be inspected",
            ),
        }
    }
    report.excluded = excluded;
    if report.truncated {
        report.manifest.entries.clear();
    }
    crate::scan_reuse::sort_entries(&mut report.manifest.entries, &mut report.known);
    if path::validate_manifest(&report.manifest).is_err() {
        record(
            &mut report,
            Path::new(""),
            "PATH_COLLISION",
            "portable names collide; preserve and rename the files",
        );
        report.manifest.entries.clear();
    }
    if report.manifest.entries.is_empty() {
        report.known.clear();
    }
    Ok(report)
}
fn record(report: &mut Report, path: &Path, code: &'static str, reason: &'static str) {
    if report.blocked.len() < 64 {
        report.blocked.push(path.into());
    } else {
        report.blocked.clear();
        report.blocked.push(PathBuf::new());
        report.truncated = true;
    }
    if report.diagnostics.len() < 64 {
        report.diagnostics.push(Diagnostic {
            path: escaped(path),
            code,
            reason,
        });
    } else {
        report.truncated = true;
    }
}
