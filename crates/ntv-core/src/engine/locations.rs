use super::*;

pub(super) fn data_root() -> Result<PathBuf> {
    crate::data_location::default_data_root()
}

pub(super) fn registry_path() -> Result<PathBuf> {
    Ok(data_root()?.join("registry.json"))
}

pub(super) fn read_registry() -> Result<Registry> {
    let path = registry_path()?;
    if !path.exists() {
        return Ok(Registry::default());
    }
    let registry: Registry = serde_json::from_slice(&fs::read(path)?)?;
    if registry.format != FORMAT_VERSION {
        return Err(Error::Integrity("unsupported registry format".into()));
    }
    Ok(registry)
}

pub(super) fn update_registry(project_id: Uuid, store: Option<&Path>) -> Result<()> {
    let dir = crate::setup_paths::SafeDir::open(&data_root()?, true)?;
    update_registry_pinned(&dir, project_id, store)
}

pub(super) fn update_registry_pinned(
    dir: &crate::setup_paths::SafeDir,
    project_id: Uuid,
    store: Option<&Path>,
) -> Result<()> {
    update_registry_limited(dir, project_id, store, None)
}

pub(super) fn update_registry_limited(
    dir: &crate::setup_paths::SafeDir,
    project_id: Uuid,
    store: Option<&Path>,
    limit: Option<u64>,
) -> Result<()> {
    dir.require_owned()?;
    let lock = dir.open_file("registry.lock", true, true)?;
    lock.lock_exclusive()?;
    let bytes = match limit {
        Some(limit) => super::adopt_frozen::read(dir, "registry.json", limit),
        None => dir.read("registry.json"),
    };
    let mut registry: Registry = match bytes {
        Ok(bytes) => serde_json::from_slice(&bytes)?,
        Err(Error::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => Registry::default(),
        Err(e) => return Err(e),
    };
    if registry.format != FORMAT_VERSION {
        return Err(Error::Integrity("unsupported registry format".into()));
    }
    match store {
        Some(path) => {
            if let Some(existing) = registry.projects.get(&project_id)
                && existing != path
            {
                return Err(Error::AlreadyStarted);
            }
            registry.projects.insert(project_id, path.to_path_buf());
        }
        None => {
            registry.projects.remove(&project_id);
        }
    }
    dir.revalidate()?;
    let bytes = serde_json::to_vec_pretty(&registry)?;
    if limit.is_some_and(|limit| bytes.len() as u64 > limit) {
        return Err(Error::Integrity("adoption registry exceeds limit".into()));
    }
    dir.replace("registry.json", &bytes)
}

pub(super) fn owner_name() -> String {
    env::var("USER")
        .ok()
        .filter(|name| valid_principal(name))
        .unwrap_or_else(|| "owner".into())
}

pub(crate) fn valid_principal(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
}

pub(super) fn slug(value: &str) -> String {
    let mut output = String::new();
    let mut dash = false;
    for character in value.chars() {
        if character.is_ascii_alphanumeric() {
            output.push(character.to_ascii_lowercase());
            dash = false;
        } else if !dash && !output.is_empty() {
            output.push('-');
            dash = true;
        }
        if output.len() == 40 {
            break;
        }
    }
    while output.ends_with('-') {
        output.pop();
    }
    if output.is_empty() {
        "work".into()
    } else {
        output
    }
}

pub(super) fn canonical_target(path: &Path) -> Result<PathBuf> {
    if path.exists() {
        return Ok(fs::canonicalize(path)?);
    }
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    ensure_dir(parent, 0o700)?;
    Ok(fs::canonicalize(parent)?.join(
        path.file_name()
            .ok_or_else(|| Error::UnsafePath(path.display().to_string()))?,
    ))
}
