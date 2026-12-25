//! `ntv find-break` and `ntv check`: saved files put, one save after the
//! other, into one private folder where a command can try them. Nothing in
//! the project or its history changes, and the history is not locked while a
//! command runs.
use super::*;
use std::os::unix::fs::{MetadataExt, PermissionsExt};

/// A save on the project's line.
#[derive(Debug, Clone)]
pub struct LineSave {
    id: Uuid,
    manifest: String,
    pub number: u64,
    pub time: String,
    pub intent: String,
}

impl LineSave {
    pub fn same_files(&self, other: &Self) -> bool {
        self.manifest == other.manifest
    }
}

/// How a file looked right after it was written: a command that changes it
/// gets it back as saved for the next save tried.
type Written = (String, u32, (u64, u64, i64, i64, i64, i64));

/// What NTV put into the folder.
#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Contents {
    /// Every path that a save tried so far has.
    seen: BTreeSet<String>,
    written: BTreeMap<String, Written>,
    /// The second in which files were last written.
    second: i64,
    /// This computer's private files, there while the command runs.
    #[serde(default)]
    lent: BTreeSet<String>,
}

pub struct Tryout {
    pub directory: PathBuf,
    contents: Contents,
    /// The project's folder here, and its private files.
    pub(super) root: PathBuf,
    private: Vec<String>,
    /// Where `contents` is kept, for a folder that stays between runs.
    notes: Option<PathBuf>,
}

const PREFIX: &str = "find-break-";

fn cache() -> Result<PathBuf> {
    let from = |name: &str| env::var_os(name).map(PathBuf::from);
    let base = from("XDG_CACHE_HOME")
        .filter(|p| p.is_absolute())
        .or_else(|| from("HOME").map(|home| home.join(".cache")))
        .ok_or_else(|| Error::Message("HOME is not set".into()))?;
    Ok(base.join("ntv"))
}

/// Removes the folders of runs that were killed.
fn clear_abandoned(cache: &Path) -> Result<()> {
    for entry in fs::read_dir(cache)? {
        let entry = entry?;
        let name = entry.file_name();
        let process = name.to_str().and_then(|n| n.strip_prefix(PREFIX));
        let process = process.and_then(|n| n.split('-').next()?.parse::<u32>().ok());
        if let Some(process) = process
            && entry.file_type()?.is_dir()
            && !Path::new(&format!("/proc/{process}")).exists()
        {
            fs::remove_dir_all(entry.path())?;
        }
    }
    Ok(())
}

fn stamp(path: &Path) -> Option<(u64, u64, i64, i64, i64, i64)> {
    let m = fs::symlink_metadata(path).ok()?;
    let times = (m.mtime(), m.mtime_nsec(), m.ctime(), m.ctime_nsec());
    (m.is_file()).then_some((m.ino(), m.size(), times.0, times.1, times.2, times.3))
}

/// Removes whatever is at `path`; a link itself, never what it leads to.
fn remove(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Ok(m) if m.is_dir() => Ok(fs::remove_dir_all(path)?),
        Ok(_) => Ok(fs::remove_file(path)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotADirectory => Ok(()),
        Err(e) => Err(e.into()),
    }
}

fn create(directory: &Path) -> Result<()> {
    fs::create_dir(directory)?;
    fs::set_permissions(directory, fs::Permissions::from_mode(0o700))?;
    Ok(())
}

impl Tryout {
    /// The cache folder, which must be outside the project.
    fn cache(context: &Context) -> Result<PathBuf> {
        let cache = cache()?;
        fs::create_dir_all(&cache)?;
        let cache = fs::canonicalize(cache)?;
        let root = fs::canonicalize(&context.root)?;
        if cache.starts_with(&root) || cache.starts_with(&context.store.root) {
            return Err(Error::Message(format!(
                "the cache folder {} is inside this project; set XDG_CACHE_HOME to another one",
                cache.display()
            )));
        }
        Ok(cache)
    }

    /// A new folder, private to this user.
    pub fn new(context: &Context) -> Result<Self> {
        let cache = Self::cache(context)?;
        clear_abandoned(&cache)?;
        let name = format!("{PREFIX}{}-{}", std::process::id(), Uuid::new_v4());
        let directory = cache.join(name);
        create(&directory)?;
        Ok(Self {
            directory,
            contents: Contents::default(),
            root: context.root.clone(),
            private: context.files_kept_private()?,
            notes: None,
        })
    }

    /// The project's own folder, which stays, so that a build only does what
    /// is new. The caller sees to it that one command uses it at a time.
    pub(super) fn kept(context: &Context) -> Result<Self> {
        let directory = Self::cache(context)?.join(format!("check-{}", context.project.id));
        let notes = directory.with_extension("json");
        let known = fs::read(&notes).ok();
        let known = known.and_then(|bytes| serde_json::from_slice(&bytes).ok());
        let present = fs::symlink_metadata(&directory).is_ok_and(|m| m.is_dir());
        let contents = match known {
            Some(contents) if present => contents,
            // Nobody knows what is in it: begin again.
            _ => {
                remove(&directory)?;
                create(&directory)?;
                Contents::default()
            }
        };
        Ok(Self {
            directory,
            contents,
            root: context.root.clone(),
            private: context.files_kept_private()?,
            notes: Some(notes),
        })
    }

    fn note(&self) -> Result<()> {
        match &self.notes {
            Some(notes) => atomic_write(notes, &serde_json::to_vec(&self.contents)?, 0o600),
            None => Ok(()),
        }
    }

    /// Makes the saved files those of `save`.
    pub fn put(&mut self, context: &Context, save: &LineSave) -> Result<()> {
        let _lock = context.read_guard()?;
        self.put_files(&context.store, &context.store.snapshot_manifest(save.id)?)
    }

    /// Makes the saved files those of `manifest`. What a command made beside
    /// them (installed packages, build output) stays, for speed; but not at
    /// a path that another save has and this one does not.
    pub(super) fn put_files(&mut self, store: &Store, manifest: &Manifest) -> Result<()> {
        self.take_back()?;
        let entries = manifest.entries.iter();
        let wanted: BTreeMap<&str, _> = entries.map(|e| (e.path.as_str(), e)).collect();
        let Contents { seen, written, .. } = &mut self.contents;
        for path in seen.iter().filter(|p| !wanted.contains_key(p.as_str())) {
            // Its folder now, but a file in the save tried before.
            let was_file = written.remove(path).is_some();
            let inside = format!("{path}/");
            let from = (
                std::ops::Bound::Included(inside.as_str()),
                std::ops::Bound::Unbounded,
            );
            let mut below = wanted.range::<str, _>(from);
            if was_file || !below.next().is_some_and(|(p, _)| p.starts_with(&inside)) {
                remove(&self.directory.join(path))?;
            }
        }
        // Some tools (Python's saved bytecode) tell a changed file by its size
        // and the second it was written: two saves never share one.
        while let (second, nanos) = self.time()?
            && second == self.contents.second
        {
            let rest = 1_000_000_000_u64.saturating_sub(nanos.unsigned_abs());
            std::thread::sleep(std::time::Duration::from_nanos(rest.max(1_000_000)));
        }
        let paths = wanted.keys().map(|p| p.to_string());
        self.contents.seen.extend(paths);
        // Before the first file: one left by a run that is killed is known.
        self.note()?;
        for (path, entry) in wanted {
            let target = self.directory.join(path);
            let mode = crate::modes::install_mode(entry);
            let known = self.contents.written.get(path);
            if known.is_some_and(|(blob, m, seen)| {
                *blob == entry.blob && *m == mode && stamp(&target) == Some(*seen)
            }) {
                continue;
            }
            self.clear_way(path)?;
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&target)?;
            let (mut reader, size) = store.verified_reader(&entry.blob)?;
            if size != entry.size || std::io::copy(&mut reader, &mut file)? != size {
                return Err(Error::Integrity("saved content has the wrong size".into()));
            }
            file.set_permissions(fs::Permissions::from_mode(mode))?;
            drop(file);
            let seen = stamp(&target).ok_or(Error::StaleView)?;
            let written = (entry.blob.clone(), mode, seen);
            self.contents.written.insert(path.to_owned(), written);
        }
        self.contents.second = self.time()?.0;
        self.lend(manifest)?;
        self.note()
    }

    /// Stands for what a command can depend on besides the saved files: the
    /// environment, and this computer's private files. Installed programs
    /// are not in it; `ntv check` itself always runs.
    pub(super) fn around(&self) -> String {
        /// Differ from one shell to the next, and say nothing.
        const SHELL: [&str; 4] = ["_", "OLDPWD", "PWD", "SHLVL"];
        let mut hash = blake3::Hasher::new();
        let mut add = |part: &[u8]| {
            hash.update(&(part.len() as u64).to_le_bytes());
            hash.update(part);
        };
        for (name, value) in env::vars_os().collect::<BTreeMap<_, _>>() {
            if !SHELL.iter().any(|s| name == *s) {
                add(name.as_encoded_bytes());
                add(value.as_encoded_bytes());
            }
        }
        for path in &self.private {
            add(path.as_bytes());
            add(format!("{:?}", stamp(&self.root.join(path))).as_bytes());
        }
        hash.finalize().to_hex().to_string()
    }

    /// The second, and the part of one, that a file written now is stamped
    /// with. That clock is a little behind the one programs are told.
    fn time(&self) -> Result<(i64, i64)> {
        let probe = self.directory.with_extension("time");
        remove(&probe)?;
        let file = fs::File::create_new(&probe)?;
        let written = file.metadata()?;
        fs::remove_file(probe)?;
        Ok((written.mtime(), written.mtime_nsec()))
    }

    /// Puts this computer's private files beside the saved ones: a project
    /// that needs a password works here with this person's own.
    fn lend(&mut self, manifest: &Manifest) -> Result<()> {
        use std::os::unix::fs::OpenOptionsExt;
        let covers = crate::path::rule_covers;
        let in_the_way = |path: &str| {
            let mut entries = manifest.entries.iter();
            entries.any(|e| covers(&e.path, path) || covers(path, &e.path))
        };
        let mut paths = self.private.clone();
        paths.retain(|path| !in_the_way(path));
        self.contents.lent.extend(paths.iter().cloned());
        // Known before the first is there, should this be killed.
        self.note()?;
        for path in paths {
            let mut from = match fs::File::open(self.root.join(&path)) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                other => other?,
            };
            let about = from.metadata()?;
            if !about.is_file() {
                continue;
            }
            self.clear_way(&path)?;
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600 | (about.mode() & 0o100))
                .open(self.directory.join(&path))?;
            std::io::copy(&mut from, &mut file)?;
        }
        Ok(())
    }

    pub(super) fn lent(&self) -> &BTreeSet<String> {
        &self.contents.lent
    }

    /// Removes what was lent.
    pub(super) fn take_back(&mut self) -> Result<()> {
        if self.contents.lent.is_empty() {
            return Ok(());
        }
        for path in &self.contents.lent {
            remove(&self.directory.join(path))?;
        }
        self.contents.lent.clear();
        self.note()
    }

    /// Makes room for a file: its folders exist and are folders, and
    /// nothing is in its place.
    fn clear_way(&self, path: &str) -> Result<()> {
        let mut at = self.directory.clone();
        let parts: Vec<_> = path.split('/').collect();
        let (name, folders) = parts.split_last().ok_or(Error::Unavailable)?;
        for folder in folders {
            at.push(folder);
            if !fs::symlink_metadata(&at).is_ok_and(|m| m.is_dir()) {
                remove(&at)?;
                fs::create_dir(&at)?;
            }
        }
        remove(&at.join(name))
    }

    /// A file for a command's output, gone when closed.
    pub(super) fn log(&self) -> Result<fs::File> {
        let path = self.directory.with_extension("log");
        remove(&path)?;
        let mut options = fs::OpenOptions::new();
        let file = options
            .read(true)
            .write(true)
            .create_new(true)
            .open(&path)?;
        fs::remove_file(path)?;
        Ok(file)
    }

    /// Removes the folder.
    pub fn finish(self) -> Result<()> {
        if let Some(notes) = &self.notes {
            remove(notes)?;
        }
        remove(&self.directory)
    }
}

impl Context {
    /// Takes back private files that a check or a search which was killed
    /// left in its folder. One that still runs keeps them.
    pub fn clear_stopped_runs(&self) {
        if self.is_owner()
            && let Err(e) = self.take_back_left()
        {
            crate::fsutil::warn(format_args!(
                "a check that was stopped may have left copies of private files in NTV's cache folder: {e}"
            ));
        }
    }

    fn take_back_left(&self) -> Result<()> {
        let cache = cache()?;
        if !cache.is_dir() {
            return Ok(());
        }
        clear_abandoned(&cache)?;
        let notes = cache.join(format!("check-{}.json", self.project.id));
        let left = fs::read(notes).is_ok_and(|bytes| {
            serde_json::from_slice::<Contents>(&bytes).is_ok_and(|c| !c.lent.is_empty())
        });
        if !left {
            return Ok(());
        }
        let _running = match crate::checks::CheckFile::open(self.project.id, false) {
            Err(Error::Busy) => return Ok(()),
            other => other?,
        };
        Tryout::kept(self)?.take_back()
    }

    /// The project's line of saves, newest first, and where on it `worked`
    /// is. Two that follow each other with the same files count once.
    pub fn saves_to_try(&self, worked: Option<&str>) -> Result<(Vec<LineSave>, Option<usize>)> {
        self.require_owner()?;
        let _lock = self.read_guard()?;
        self.store.require_settled()?;
        let worked = worked.map(|w| self.resolve_state(w)).transpose()?;
        let mut line: Vec<LineSave> = Vec::new();
        let mut at = None;
        let mut cursor = Some(self.store.state()?.head);
        while let Some(id) = cursor {
            let snapshot = self.store.snapshot(id)?;
            cursor = snapshot.parent;
            let save = LineSave {
                id,
                manifest: snapshot.manifest,
                number: snapshot.sequence,
                time: snapshot.created_at,
                intent: snapshot.intent,
            };
            match line.last_mut() {
                // The older one brought these files.
                Some(last) if last.same_files(&save) => *last = save,
                _ => line.push(save),
            }
            if worked == Some(id) {
                at = Some(line.len() - 1);
            }
        }
        if worked.is_some() && at.is_none() {
            return Err(Error::Message(
                "that save is not one the project was built on; choose one from ntv history".into(),
            ));
        }
        Ok((line, at))
    }
}
