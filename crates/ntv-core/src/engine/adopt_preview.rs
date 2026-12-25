//! Read-only capture inspection; explicit execution is a separate workflow.
use super::*;
use crate::setup_paths::SafeDir;

pub const PREVIEW_FILE_LIMIT: u64 = 128 * 1024 * 1024;
pub const PREVIEW_TOTAL_LIMIT: u64 = 256 * 1024 * 1024;

#[derive(Debug, PartialEq, Eq, serde::Serialize)]
pub struct AdoptionEntry {
    pub path: String,
    pub kind: &'static str,
    pub disposition: &'static str,
    pub bytes: Option<u64>,
    pub executable: Option<bool>,
    pub blake3: Option<String>,
    pub reason: Option<&'static str>,
}

#[derive(Debug, serde::Serialize)]
pub struct AdoptionPreview {
    pub preview_version: u32,
    pub directory: PathBuf,
    pub capture_ready: bool,
    pub plan: String,
    pub exclusions: Vec<String>,
    pub capture_files: usize,
    pub capture_bytes: u64,
    pub entries: Vec<AdoptionEntry>,
    pub git: Option<super::adopt_git::GitInventory>,
    pub limits: &'static str,
}

pub struct AdoptionGuard {
    owner: Option<InspectionGuard>,
    directory: SafeDir,
}

impl AdoptionGuard {
    pub fn revalidate(&self) -> Result<()> {
        if let Some(owner) = &self.owner {
            owner.revalidate()?;
        }
        self.directory.revalidate()
    }
}

/// Target is a literal directory path; `.` alone denotes the calling directory.
pub(super) fn target_path(from: &Path, target: &Path) -> Result<PathBuf> {
    let current = target.as_os_str() == std::ffi::OsStr::new(".");
    if !current {
        bundle_validation::validate_input_path(target).map_err(|_| {
            Error::UnsafePath("use a literal directory path without aliases or traversal".into())
        })?;
    }
    crate::setup_paths::absolute(&if current {
        from.to_owned()
    } else if target.is_absolute() {
        target.to_owned()
    } else {
        from.join(target)
    })
}

pub(super) fn has_locator(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path.join(".ntv")) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

pub(super) fn caller_owner(from: &Path) -> Result<Option<InspectionGuard>> {
    let caller = SafeDir::open(from, false)?;
    for ancestor in caller.path.ancestors() {
        if has_locator(ancestor)? {
            return Ok(Some(owner_inspection::open(from)?.1));
        }
    }
    Ok(None)
}

/// Bound callers need fresh owner authority before any target existence probe.
/// Unbound callers act as the trusted Unix owner, as with initial setup.
pub fn adoption_preview(
    from: &Path,
    target: &Path,
    excludes: &[String],
) -> Result<(AdoptionPreview, AdoptionGuard)> {
    let target = target_path(from, target)?;
    for value in excludes {
        if normalize_relative(Path::new(value), false)? != *value {
            return Err(Error::UnsafePath(value.clone()));
        }
    }
    let owner = caller_owner(from)?;
    let directory = SafeDir::open(&target, false)?;
    directory.require_owned()?;
    for ancestor in directory.path.ancestors() {
        if has_locator(ancestor)? {
            return Err(Error::OwnerOnly);
        }
    }
    let exclusions = start_options::adoption_exclusions(&directory.path, excludes)?;
    let guard = AdoptionGuard { owner, directory };
    let report = inspect(&guard.directory, &exclusions)?;
    guard.revalidate()?;
    Ok((report, guard))
}

pub(super) fn inspect(directory: &SafeDir, exclusions: &[String]) -> Result<AdoptionPreview> {
    let target = directory.path.clone();
    let entries = super::adopt_scan::scan(directory, exclusions)?;
    let git = super::adopt_git::inspect(directory, &entries, exclusions)?;
    if entries != super::adopt_scan::scan(directory, exclusions)? {
        return Err(Error::StaleView);
    }
    directory.revalidate()?;
    let capture: Vec<_> = entries
        .iter()
        .filter(|e| e.disposition == "capture")
        .collect();
    let capture_bytes = capture.iter().filter_map(|e| e.bytes).sum();
    let capture_files = capture.len();
    let capture_ready = !entries.iter().any(|e| e.disposition == "blocked");
    let identity = directory.identity()?;
    let bytes = serde_json::to_vec(&serde_json::json!({
        "version":2,"directory":target,"identity":identity,
        "exclusions":exclusions,"entries":entries,"git":git,
        "file_limit":PREVIEW_FILE_LIMIT,"total_limit":PREVIEW_TOTAL_LIMIT
    }))?;
    let report = AdoptionPreview {
        preview_version: 2,
        directory: target,
        capture_ready,
        plan: blake3::hash(&bytes).to_hex().to_string(),
        exclusions: exclusions.to_vec(),
        capture_files,
        capture_bytes,
        entries,
        git,
        limits: "Preview only; no adoption or history import. Bytes are captured regular-file lengths, not disk allocation or backup size. Git inventory uses isolated raw saved/index/content inspection; it never applies Git ignore rules as capture exclusions. Excluded working directories remain opaque and need separate preservation. Git metadata is copied privately for inspection, not imported or fully verified. Null Git inventory means no standalone Git directory or inspection skipped because capture is blocked. The plan binds inspected entries, exclusions, directory identity and Git inventory; execution separately requires authority and complete verified preservation. No secret detection. Preview limits: 128 MiB/file, 256 MiB captured content, 100000 entries, depth64. Concurrent writers must be paused before later adoption.",
    };
    Ok(report)
}
