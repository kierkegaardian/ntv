use crate::{Error, Result, setup_paths::SafeDir};
use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    os::unix::fs::{DirBuilderExt, MetadataExt},
};

pub(super) struct Scratch {
    pub root: SafeDir,
}
impl Scratch {
    pub fn new() -> Result<Self> {
        let parent = SafeDir::open(std::path::Path::new("/var/tmp"), false)?;
        let name = format!(
            "ntv-adopt-inspect-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        );
        fs::DirBuilder::new()
            .mode(0o700)
            .create(parent.anchored().join(&name))?;
        let root = parent.child(&name, false)?;
        parent.revalidate()?;
        root.child("metadata", true)?;
        root.child("work", true)?;
        Ok(Self { root })
    }
    pub fn cleanup(self) -> Result<()> {
        self.root.revalidate()?;
        fs::remove_dir_all(&self.root.path)?;
        Ok(())
    }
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

pub(super) fn read(dir: &SafeDir, name: &str, limit: u64) -> Result<Vec<u8>> {
    let mut file = dir.open_file(name, false, false)?;
    let before = file.metadata()?;
    if before.len() > limit {
        return Err(Error::Message(
            "Git inventory metadata limit exceeded".into(),
        ));
    }
    let mut bytes = Vec::new();
    file.by_ref().take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(Error::Message(
            "Git inventory metadata limit exceeded".into(),
        ));
    }
    if stamp(&before) != stamp(&file.metadata()?)
        || stamp(&before) != stamp(&fs::symlink_metadata(dir.anchored().join(name))?)
    {
        return Err(Error::StaleView);
    }
    Ok(bytes)
}

pub(super) fn snapshot(source: &SafeDir, destination: Option<&SafeDir>) -> Result<String> {
    let mut manifest = BTreeMap::<String, String>::new();
    let mut total = 0;
    copy(source, destination, "", 0, &mut total, &mut manifest)?;
    source.revalidate()?;
    Ok(blake3::hash(&serde_json::to_vec(&manifest)?)
        .to_hex()
        .to_string())
}

fn copy(
    source: &SafeDir,
    destination: Option<&SafeDir>,
    prefix: &str,
    depth: usize,
    total: &mut u64,
    manifest: &mut BTreeMap<String, String>,
) -> Result<()> {
    if depth > 64 {
        return Err(Error::Message("Git metadata depth limit exceeded".into()));
    }
    let mut names = Vec::new();
    for e in fs::read_dir(source.anchored())? {
        let n = e?
            .file_name()
            .into_string()
            .map_err(|_| Error::UnsafePath("non-UTF8 Git metadata".into()))?;
        if (prefix.is_empty() && ["commondir", "gitdir", "config.worktree"].contains(&n.as_str()))
            || (prefix == "info" && n == "sparse-checkout")
        {
            return Err(Error::Integrity(
                "linked or sparse Git layout is unsupported".into(),
            ));
        }
        if prefix.is_empty()
            && !matches!(
                n.as_str(),
                "HEAD"
                    | "index"
                    | "objects"
                    | "refs"
                    | "packed-refs"
                    | "shallow"
                    | "info"
                    | "config"
            )
            && !n.starts_with("sharedindex.")
        {
            continue;
        }
        if prefix == "info" && n != "exclude" {
            continue;
        }
        if n == "alternates" || n == "http-alternates" || n.ends_with(".promisor") {
            return Err(Error::Integrity(
                "external/partial Git object storage is unsupported".into(),
            ));
        }
        names.push(n);
        if names.len() + manifest.len() > 100_000 {
            return Err(Error::Message("Git metadata entry limit exceeded".into()));
        }
    }
    names.sort();
    for name in names {
        if manifest.len() >= 100_000 {
            return Err(Error::Message("Git metadata entry limit exceeded".into()));
        }
        let path = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        let m = fs::symlink_metadata(source.anchored().join(&name))?;
        if m.is_dir() {
            let child = source.child(&name, false)?;
            child.require_owned()?;
            let output = destination.map(|d| d.child(&name, true)).transpose()?;
            manifest.insert(path.clone(), "directory".into());
            copy(&child, output.as_ref(), &path, depth + 1, total, manifest)?;
        } else {
            let bytes = read(
                source,
                &name,
                (256 * 1024 * 1024 - *total).min(128 * 1024 * 1024),
            )?;
            *total += bytes.len() as u64;
            manifest.insert(path, blake3::hash(&bytes).to_hex().to_string());
            if let Some(output) = destination {
                // Original config is inert input to --no-includes parsing only.
                let selected = if prefix.is_empty() && name == "config" {
                    "source-config"
                } else {
                    &name
                };
                output.write_new(selected, &bytes, false)?;
            }
        }
    }
    source.revalidate()
}

pub(super) fn configure(scratch: &Scratch) -> Result<()> {
    let root = &scratch.root;
    let metadata = root.child("metadata", false)?;
    // A real standalone repository needs these, even with an unborn HEAD.
    metadata.child("objects", false)?;
    metadata.child("refs", false)?;
    metadata.open_file("HEAD", false, false)?;
    let raw = super::adopt_git_process::run(
        &root.path,
        &[
            "config",
            "--null",
            "--file",
            "metadata/source-config",
            "--no-includes",
            "--list",
        ],
        vec![],
        &[0],
    )?;
    let mut format = "sha1";
    let mut ignore_case = false;
    for entry in raw.split(|b| *b == 0).filter(|b| !b.is_empty()) {
        let value = std::str::from_utf8(entry)
            .map_err(|_| Error::Integrity("unsupported Git config encoding".into()))?;
        let (key, value) = value.split_once('\n').unwrap_or((value, ""));
        if key == "extensions.objectformat" {
            format = match value {
                "sha1" => "sha1",
                "sha256" => "sha256",
                _ => return Err(Error::Integrity("unsupported Git object format".into())),
            };
        } else if key == "core.ignorecase" {
            ignore_case = match value.to_ascii_lowercase().as_str() {
                "" | "true" | "yes" | "on" | "1" => true,
                "false" | "no" | "off" | "0" => false,
                _ => {
                    return Err(Error::Integrity(
                        "unsupported Git ignore-case setting".into(),
                    ));
                }
            };
        } else if key.starts_with("extensions.")
            || (key == "core.repositoryformatversion" && !["0", "1"].contains(&value))
            || (key == "core.sparsecheckout" && !["false", "no", "off", "0"].contains(&value))
        {
            return Err(Error::Integrity(
                "unsupported Git repository extension".into(),
            ));
        }
    }
    let config = if format == "sha256" {
        "[core]\nrepositoryFormatVersion = 1\nbare = false\n[extensions]\nobjectFormat = sha256\n"
    } else {
        "[core]\nrepositoryFormatVersion = 0\nbare = false\n"
    };
    let config = format!("{config}[core]\nignoreCase = {ignore_case}\n");
    metadata.write_new("config", config.as_bytes(), false)
}
