//! The locations NTV records (by absolute path) that a sandboxed command must
//! not reach: project directories, stores, archives, backups, copies and
//! pending outputs, from every known data location and registered store.
use super::*;

/// Fields that name project directories (registered or historical) or
/// external history archives (`output`, `destination`).
const ROOT_KEYS: &[&str] = &["root", "source_root", "directory", "output", "destination"];
/// Store record folders that name such locations; `retention` holds the
/// archive catalog and grants.
const RECORD_KINDS: &[&str] = &[
    "views",
    "sessions",
    "executions",
    "handoffs",
    "retention",
    "requests",
    "recovery",
];
/// Folders whose records keep command results and plans: every absolute path
/// in them (backup files, export and copy destinations, adoption copies) is
/// protected, whatever its field.
const ANY_KEY_KINDS: &[&str] = &["requests", "recovery"];

fn collect_roots(value: &serde_json::Value, any_key: bool, out: &mut Vec<PathBuf>) {
    match value {
        serde_json::Value::Object(map) => {
            for (key, item) in map {
                match item {
                    serde_json::Value::String(s)
                        if any_key || ROOT_KEYS.contains(&key.as_str()) =>
                    {
                        let path = PathBuf::from(s);
                        if path.is_absolute() {
                            out.push(path);
                        }
                    }
                    _ => collect_roots(item, any_key, out),
                }
            }
        }
        serde_json::Value::Array(items) => {
            items.iter().for_each(|i| collect_roots(i, any_key, out))
        }
        serde_json::Value::String(s) if any_key && s.starts_with('/') => out.push(PathBuf::from(s)),
        _ => {}
    }
}

/// Whether a record is one of the selected work's own current records: its
/// view, its work record, or an execution of that view (in its own store).
pub(super) struct Own<'a> {
    pub store: &'a Path,
    pub view: Uuid,
    pub name: &'a str,
}

impl Own<'_> {
    fn owns(&self, store: &Path, kind: &str, value: &serde_json::Value) -> bool {
        let text = |key: &str| value.get(key).and_then(|v| v.as_str()).map(str::to_owned);
        let view = self.view.to_string();
        store == self.store
            && match kind {
                "views" => text("id").as_deref() == Some(view.as_str()),
                "sessions" => text("name").as_deref() == Some(self.name),
                "executions" => text("view_id").as_deref() == Some(view.as_str()),
                // A completed access replacement names this work's current
                // directory as its target.
                "handoffs" => {
                    value.pointer("/target/view_id").and_then(|v| v.as_str()) == Some(view.as_str())
                        && text("work_name").as_deref() == Some(self.name)
                }
                _ => false,
            }
    }
}

/// Calls `each` with every JSON record in `directory` (at any depth). A
/// missing folder holds no records; any other error fails the run, as does
/// anything but a regular file (NTV's own store reader treats it as damage).
fn folder_records(
    directory: &Path,
    each: &mut dyn FnMut(&serde_json::Value) -> Result<()>,
) -> Result<()> {
    match fs::symlink_metadata(directory) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
        Ok(m) if !m.is_dir() => {
            return Err(Error::Integrity(
                "an NTV record folder is not a directory".into(),
            ));
        }
        Ok(_) => {}
    }
    for entry in walkdir::WalkDir::new(directory).follow_links(false) {
        // Reported without the path: it may name a protected location.
        let entry = entry.map_err(|_| {
            Error::SandboxPath("cannot verify NTV's protected locations completely".into())
        })?;
        let name = entry.file_name().to_str().unwrap_or("");
        if entry.file_type().is_dir() {
            continue;
        }
        if !entry.file_type().is_file() {
            return Err(Error::Integrity("non-regular protected data".into()));
        }
        if name.ends_with(".json") && !name.starts_with(".ntv-tmp-") {
            each(&serde_json::from_slice(&fs::read(entry.path())?)?)?;
        }
    }
    Ok(())
}

/// Every location named by one store's records, with whether it may be the
/// selected work's own directory. A store that does not exist contributes
/// nothing (its project cannot be located). A missing record folder holds no
/// records (older stores have no `executions` or `handoffs`). A pending
/// `transaction.json` counts with all its paths.
pub(super) fn store_roots(
    store: &Path,
    own: &Own<'_>,
    out: &mut Vec<(PathBuf, Exempt)>,
) -> Result<()> {
    match fs::symlink_metadata(store) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
        Ok(m) if !m.is_dir() => {
            return Err(Error::Integrity(
                "a registered store is not a directory".into(),
            ));
        }
        Ok(_) => {}
    }
    // Its records are read only in a format NTV knows (as `Store::project`).
    let damaged =
        || Error::Integrity("a registered store's project record is missing or damaged".into());
    let project_file = store.join("project.json");
    if !fs::symlink_metadata(&project_file)
        .map_err(|_| damaged())?
        .file_type()
        .is_file()
    {
        return Err(damaged());
    }
    let bytes = fs::read(&project_file).map_err(|_| damaged())?;
    let project: Project = serde_json::from_slice(&bytes).map_err(|_| damaged())?;
    if !crate::model::readable_format(project.format) {
        return Err(Error::Integrity("unsupported project format".into()));
    }
    for kind in RECORD_KINDS {
        let any_key = ANY_KEY_KINDS.contains(kind);
        folder_records(&store.join(kind), &mut |value| {
            // A command result of this project naming exactly the work's
            // directory (access issue/replace) is not someone else's claim.
            let mine = own.owns(store, kind, value) || (any_key && store == own.store);
            let mut roots = Vec::new();
            collect_roots(value, any_key, &mut roots);
            let exempt = if mine { Exempt::Exact } else { Exempt::No };
            out.extend(roots.into_iter().map(|r| (r, exempt)));
            Ok(())
        })?;
    }
    let journal = store.join("transaction.json");
    let present = match fs::symlink_metadata(&journal) {
        Ok(m) if m.file_type().is_file() => true,
        Ok(_) => return Err(Error::Integrity("non-regular protected data".into())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        Err(e) => return Err(e.into()),
    };
    if present {
        let value: serde_json::Value = serde_json::from_slice(&fs::read(&journal)?)?;
        let mut roots = Vec::new();
        collect_roots(&value, true, &mut roots);
        out.extend(roots.into_iter().map(|r| (r, Exempt::No)));
    }
    Ok(())
}

/// Bootstrap (start, adoption, upgrade) and recovery request records kept in
/// a data directory, with every path they name (preservation copies,
/// destinations).
pub(super) fn data_roots(data: &Path, out: &mut Vec<(PathBuf, Exempt)>) -> Result<()> {
    for kind in ["bootstrap", "recover-requests", "restore-requests"] {
        folder_records(&data.join(kind), &mut |value| {
            let mut roots = Vec::new();
            collect_roots(value, true, &mut roots);
            out.extend(roots.into_iter().map(|r| (r, Exempt::No)));
            Ok(())
        })?;
    }
    Ok(())
}

/// How a recorded location may be left out of protection.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Exempt {
    No,
    /// The selected work's own record: only its exact directory.
    Exact,
    /// The caller inside its own work: anything inside the work.
    Inside,
}

/// NTV's data locations: the configured one and the per-user default (which
/// also holds installed releases and other projects' stores).
pub(super) fn data_locations() -> Result<Vec<PathBuf>> {
    let mut found = vec![data_root()?];
    let home = crate::data_location::home_directory()?;
    found.push(home.join(".local/share/ntv"));
    if let Some(xdg) = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from)
        && xdg.is_absolute()
    {
        found.push(xdg.join("ntv"));
    }
    Ok(found)
}

/// Stores registered in every known data location (the configured one and the
/// per-user defaults). A missing registry lists nothing; any other error, or
/// a registry that is not a regular file, fails the run.
pub(super) fn registered_stores() -> Result<Vec<PathBuf>> {
    let mut stores = Vec::new();
    for data in data_locations()? {
        let path = data.join("registry.json");
        match fs::symlink_metadata(&path) {
            Ok(m) if m.file_type().is_file() => {}
            Ok(_) => {
                return Err(Error::Integrity(
                    "an NTV registry is not a regular file".into(),
                ));
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e.into()),
        }
        let registry: Registry = serde_json::from_slice(&fs::read(&path)?)?;
        // As ordinary registry loading: an unknown format is not guessed at.
        if registry.format != FORMAT_VERSION {
            return Err(Error::Integrity("unsupported registry format".into()));
        }
        stores.extend(registry.projects.into_values());
    }
    Ok(stores)
}
