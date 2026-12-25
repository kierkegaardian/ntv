use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::path::{Component, Path};

use unicode_normalization::UnicodeNormalization;

use crate::error::{Error, Result};

const RESERVED: &[&str] = &[".ntv", ".git", ".ntv-store", ".ntv-tmp"];

pub fn is_exact_metadata_component(component: &str) -> bool {
    component == ".ntv" || component == ".git"
}

pub fn validate_component(component: &str) -> Result<()> {
    if component.is_empty() || component == "." || component == ".." {
        return Err(Error::UnsafePath(component.to_owned()));
    }
    if component.contains('\\') || component.contains('\0') {
        return Err(Error::UnsafePath(component.to_owned()));
    }
    // ASCII text is always in NFC form.
    if !component.is_ascii() && !component.nfc().eq(component.chars()) {
        return Err(Error::UnsafePath(component.to_owned()));
    }
    let folded = lowercase(component);
    if RESERVED.iter().any(|reserved| folded == *reserved) {
        return Err(Error::UnsafePath(component.to_owned()));
    }
    Ok(())
}

/// A path as given on a command line, as NTV names it; the top folder is "".
pub fn project_path(path: &Path) -> Result<String> {
    normalize_relative(path, true)
}

pub fn normalize_relative(path: &Path, allow_root: bool) -> Result<String> {
    if path.is_absolute() {
        return Err(Error::UnsafePath(path.display().to_string()));
    }
    let raw = path.to_string_lossy();
    if raw.contains("//") || raw.contains('\\') {
        return Err(Error::UnsafePath(raw.into_owned()));
    }
    let mut parts = Vec::new();
    for component in path.components() {
        match component {
            Component::Normal(value) => {
                let value = value
                    .to_str()
                    .ok_or_else(|| Error::UnsafePath(path.display().to_string()))?;
                validate_component(value)
                    .map_err(|_| Error::UnsafePath(path.display().to_string()))?;
                parts.push(value);
            }
            Component::CurDir if allow_root && parts.is_empty() => {}
            _ => return Err(Error::UnsafePath(path.display().to_string())),
        }
    }
    if parts.is_empty() {
        if allow_root {
            Ok(String::new())
        } else {
            Err(Error::UnsafePath(path.display().to_string()))
        }
    } else {
        Ok(parts.join("/"))
    }
}

/// True if `path` is already a canonical project-relative path (what every
/// command accepts unchanged): the MCP argument check uses it.
pub fn is_canonical_relative(path: &str) -> bool {
    normalize_relative(Path::new(path), false).is_ok_and(|n| n == path)
}

pub fn validate_portable_collisions<'a>(paths: impl IntoIterator<Item = &'a str>) -> Result<()> {
    let mut seen = HashMap::<Cow<'a, str>, &'a str>::new();
    for path in paths {
        if let Some(existing) = seen.insert(lowercase(path), path)
            && existing != path
        {
            return Err(Error::PathCollision(format!("{existing} and {path}")));
        }
    }
    Ok(())
}

pub fn rule_covers(rule_path: &str, candidate: &str) -> bool {
    rule_path.is_empty()
        || rule_path == candidate
        || candidate
            .strip_prefix(rule_path)
            .is_some_and(|tail| tail.starts_with('/'))
}

/// `str::to_lowercase`, without allocating for ASCII text that is already
/// lowercase (for ASCII the result is the same as `to_ascii_lowercase`).
fn lowercase(text: &str) -> Cow<'_, str> {
    if !text.is_ascii() {
        Cow::Owned(text.to_lowercase())
    } else if text.bytes().any(|b| b.is_ascii_uppercase()) {
        Cow::Owned(text.to_ascii_lowercase())
    } else {
        Cow::Borrowed(text)
    }
}

/// Every path is canonical and unique, every object identity well formed, no
/// two path prefixes differ only by case, and no file sits where another
/// entry needs a directory. Linear in the total path length.
pub fn validate_manifest(manifest: &crate::model::Manifest) -> Result<()> {
    if ![1, 2].contains(&manifest.format) {
        return Err(Error::Integrity("unsupported manifest format".into()));
    }
    // A pure function of the content: one command checks the same manifests
    // several times (plan, precheck, survey), so successes are remembered by
    // a BLAKE3 fingerprint of everything checked.
    let fingerprint = fingerprint(manifest);
    if VALIDATED.lock().is_ok_and(|v| v.contains(&fingerprint)) {
        return Ok(());
    }
    check_manifest(manifest)?;
    if let Ok(mut validated) = VALIDATED.lock() {
        if validated.len() >= 16 {
            validated.remove(0);
        }
        validated.push(fingerprint);
    }
    Ok(())
}

static VALIDATED: std::sync::Mutex<Vec<[u8; 32]>> = std::sync::Mutex::new(Vec::new());

/// Records a manifest assembled from folder nodes that each passed
/// `trees::check_node`: valid components, strictly ordered and case-distinct
/// siblings. Those imply every rule `check_manifest` applies (canonical and
/// unique paths, no case-only prefix collision, no file above another entry).
pub(crate) fn mark_validated(manifest: &crate::model::Manifest) {
    let fingerprint = fingerprint(manifest);
    if let Ok(mut validated) = VALIDATED.lock()
        && !validated.contains(&fingerprint)
    {
        if validated.len() >= 16 {
            validated.remove(0);
        }
        validated.push(fingerprint);
    }
}

/// The case folding collision checks use.
pub(crate) fn fold(text: &str) -> Cow<'_, str> {
    lowercase(text)
}

fn fingerprint(manifest: &crate::model::Manifest) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(&manifest.format.to_le_bytes());
    for entry in &manifest.entries {
        hasher.update(&(entry.path.len() as u64).to_le_bytes());
        hasher.update(entry.path.as_bytes());
        hasher.update(&(entry.blob.len() as u64).to_le_bytes());
        hasher.update(entry.blob.as_bytes());
    }
    *hasher.finalize().as_bytes()
}

fn check_manifest(manifest: &crate::model::Manifest) -> Result<()> {
    let count = manifest.entries.len();
    let mut seen = HashSet::with_capacity(count);
    // Exact prefixes already recorded; a repeat cannot collide again.
    let mut prefixes = HashSet::with_capacity(count * 2);
    let mut components: HashMap<Cow<'_, str>, &str> = HashMap::with_capacity(count * 2);
    let mut last_directory = None;
    for entry in &manifest.entries {
        if normalize_relative(Path::new(&entry.path), false)? != entry.path
            || !seen.insert(entry.path.as_str())
        {
            return Err(Error::Integrity(
                "noncanonical or duplicate manifest path".into(),
            ));
        }
        if entry.blob.len() != 64 || !entry.blob.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(Error::Integrity("invalid object identity".into()));
        }
        // Siblings share every directory prefix; those were recorded already.
        let directory = directory_of(&entry.path);
        let new_directories = (last_directory != Some(directory))
            .then(|| prefixes_of(&entry.path))
            .into_iter()
            .flatten();
        last_directory = Some(directory);
        for prefix in new_directories.chain([entry.path.as_str()]) {
            if !prefixes.insert(prefix) {
                continue;
            }
            if let Some(existing) = components.insert(lowercase(prefix), prefix)
                && existing != prefix
            {
                return Err(Error::PathCollision(format!("{existing} and {prefix}")));
            }
        }
    }
    // The first path, in sorted order, with a saved file as an ancestor. The
    // answer depends only on the directory, so siblings reuse it.
    let mut last: Option<(&str, bool)> = None;
    let mut first = None;
    for path in manifest.entries.iter().map(|e| e.path.as_str()) {
        let directory = directory_of(path);
        let blocked = match last {
            Some((d, blocked)) if d == directory => blocked,
            _ => prefixes_of(path).any(|p| seen.contains(p)),
        };
        last = Some((directory, blocked));
        if blocked && first.is_none_or(|f| path < f) {
            first = Some(path);
        }
    }
    if let Some(path) = first {
        return Err(Error::PathCollision(path.to_owned()));
    }
    Ok(())
}

/// `path` relative to `root`, for paths a directory walk of `root` produced.
/// Byte-based (`Path::strip_prefix` compares component by component); `None`
/// unless `path` is `root` itself or lies below it.
pub(crate) fn below<'a>(root: &Path, path: &'a Path) -> Option<&'a Path> {
    use std::os::unix::ffi::OsStrExt;
    let root = root.as_os_str().as_bytes();
    let root = root
        .strip_suffix(b"/")
        .filter(|r| !r.is_empty())
        .unwrap_or(root);
    let rest = path.as_os_str().as_bytes().strip_prefix(root)?;
    let rest = match rest {
        [] => rest,
        [b'/', tail @ ..] => tail,
        _ if root == b"/" => rest,
        _ => return None,
    };
    Some(Path::new(std::ffi::OsStr::from_bytes(rest)))
}

/// The directory part of a relative path (`""` at the top level).
fn directory_of(path: &str) -> &str {
    path.rfind('/').map_or("", |i| &path[..i])
}

/// Proper directory prefixes of a relative path: `a`, `a/b` for `a/b/c`.
fn prefixes_of(path: &str) -> impl Iterator<Item = &str> {
    path.match_indices('/').map(move |(i, _)| &path[..i])
}

/// New capture and live replacement reserve temporary prefixes; historical manifests do not.
pub(crate) fn validate_capture_path(path: &str) -> Result<()> {
    const RESERVED_PREFIX: &[u8] = b".ntv-tmp-";
    if path.split('/').any(|p| {
        p.as_bytes()
            .get(..RESERVED_PREFIX.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(RESERVED_PREFIX))
    }) {
        return Err(Error::UnsafePath(path.into()));
    }
    Ok(())
}

pub(crate) fn validate_live_manifest(manifest: &crate::model::Manifest) -> Result<()> {
    validate_manifest(manifest)?;
    for entry in &manifest.entries {
        validate_capture_path(&entry.path)?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "path_tests.rs"]
mod tests;
