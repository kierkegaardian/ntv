//! Two computers, each with its own NTV data directory, and a folder that
//! stands for the server between them. NTV_DATA_DIR and the fault hooks are
//! process-wide: tests using this are serial.
#![allow(dead_code)]
use crate::common::Fixture;
use ntv_core::{Context, Error, SyncOptions, SyncPlace, SyncReport, sync_get};
use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

pub struct Computer {
    pub data: PathBuf,
    pub root: PathBuf,
}

pub struct World {
    pub temp: tempfile::TempDir,
    pub a: Computer,
    pub b: Computer,
    pub server: PathBuf,
}

impl Computer {
    pub fn on<T>(&self, f: impl FnOnce() -> T) -> T {
        let previous = std::env::var_os("NTV_DATA_DIR");
        unsafe { std::env::set_var("NTV_DATA_DIR", &self.data) };
        let result = f();
        match previous {
            Some(value) => unsafe { std::env::set_var("NTV_DATA_DIR", value) },
            None => unsafe { std::env::remove_var("NTV_DATA_DIR") },
        }
        result
    }
    pub fn write(&self, path: &str, value: &str) {
        Fixture::write_at(&self.root, path, value);
    }
    pub fn read(&self, path: &str) -> String {
        fs::read_to_string(self.root.join(path)).unwrap()
    }
    pub fn save(&self, intent: &str) -> u64 {
        self.on(|| self.context().save(intent).unwrap().sequence)
    }
    pub fn edit(&self, path: &str, value: &str) {
        self.write(path, value);
        self.save(&format!("{path}: {}", value.trim()));
    }
    /// Not text: changed on both sides, somebody has to choose one.
    pub fn picture(&self, value: &str) {
        self.write("picture", &format!("\0{value}"));
        self.save(&format!("picture: {value}"));
    }
    pub fn context(&self) -> Context {
        Context::discover_mutation(&self.root).unwrap()
    }
    pub fn sync(&self) -> Result<SyncReport, Error> {
        self.sync_with(SyncOptions::default())
    }
    pub fn sync_with(&self, options: SyncOptions) -> Result<SyncReport, Error> {
        self.on(|| Context::discover_mutation(&self.root)?.sync(&options))
    }
    pub fn sync_status(&self) -> ntv_core::SyncStatus {
        self.on(|| self.context().sync_status().unwrap().unwrap())
    }
    pub fn ignore(&self, path: &str, remove: bool) {
        self.on(|| self.context().ignore(Path::new(path), remove).unwrap());
    }
    pub fn ignored(&self) -> Vec<String> {
        self.on(|| self.context().ignored_paths().unwrap())
    }
    /// Number of the last record in the history.
    pub fn records(&self) -> u64 {
        self.on(|| self.context().store.state().unwrap().next_operation - 1)
    }
    /// Complete history check, and nothing unsaved.
    pub fn sound(&self) {
        self.on(|| {
            self.context().verify().unwrap();
            assert_eq!(self.context().status().unwrap(), []);
        });
    }
    /// Descriptions along the project's own line of saves, oldest first.
    pub fn line(&self) -> Vec<String> {
        self.on(|| {
            let c = self.context();
            let mut cursor = Some(c.store.state().unwrap().head);
            let mut line = Vec::new();
            while let Some(id) = cursor {
                let s = c.store.snapshot(id).unwrap();
                line.push(s.intent);
                cursor = s.parent;
            }
            line.reverse();
            line
        })
    }
    /// Every file with its permissions, `.ntv` left out.
    pub fn files(&self) -> BTreeMap<String, (Vec<u8>, u32)> {
        fn walk(root: &Path, at: &Path, out: &mut BTreeMap<String, (Vec<u8>, u32)>) {
            for entry in fs::read_dir(at).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(root, &path, out);
                } else if path.file_name().unwrap() != ".ntv" {
                    let name = path.strip_prefix(root).unwrap().to_str().unwrap().into();
                    let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
                    out.insert(name, (fs::read(&path).unwrap(), mode));
                }
            }
        }
        let mut out = BTreeMap::new();
        walk(&self.root, &self.root, &mut out);
        out
    }
}

impl World {
    /// A project on A with only its starting point.
    pub fn fresh() -> Self {
        Self::with(&[])
    }
    /// The same, with these files too.
    pub fn with(files: &[&str]) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().canonicalize().unwrap();
        let computer = |name: &str| Computer {
            data: path.join(name).join("data"),
            root: path.join(name).join("project"),
        };
        let (a, b) = (computer("a"), computer("b"));
        a.write("readme", "one\n");
        a.write("src/deep/er/file", "nested\n");
        a.write("run.sh", "#!/bin/sh\n");
        files.iter().for_each(|path| a.write(path, "text\n"));
        fs::set_permissions(a.root.join("run.sh"), fs::Permissions::from_mode(0o755)).unwrap();
        a.on(|| ntv_core::start(&a.root, None).unwrap());
        let server = path.join("server/project");
        Self { temp, a, b, server }
    }
    /// A project on A with a second save. Nothing is synced yet.
    pub fn new() -> Self {
        let w = Self::fresh();
        w.a.edit("readme", "two\n");
        w
    }
    pub fn computer(&self, name: &str) -> Computer {
        let path = self.temp.path().canonicalize().unwrap().join(name);
        Computer {
            data: path.join("data"),
            root: path.join("project"),
        }
    }
    pub fn place(&self) -> SyncPlace {
        SyncPlace::parse(self.server.to_str().unwrap(), None, Path::new("/")).unwrap()
    }
    /// Another folder beside that server's.
    pub fn folder(&self, name: &str) -> SyncPlace {
        let folder = self.temp.path().canonicalize().unwrap().join(name);
        SyncPlace::parse(folder.to_str().unwrap(), None, Path::new("/")).unwrap()
    }
    pub fn to(&self) -> SyncOptions {
        SyncOptions {
            to: Some(self.place()),
            take_theirs: false,
            ..SyncOptions::default()
        }
    }
    /// A has synced and B has the project.
    pub fn both() -> Self {
        let w = Self::new();
        w.a.sync_with(w.to()).unwrap();
        w.get().unwrap();
        w
    }
    pub fn get(&self) -> Result<ntv_core::SyncGetResult, Error> {
        self.b.on(|| sync_get(&self.place(), &self.b.root))
    }
    pub fn same(&self) {
        self.a.sound();
        self.b.sound();
        assert_eq!(self.a.files(), self.b.files());
        assert_eq!(self.a.line(), self.b.line());
    }
    /// As `same`, where each has files of its own that are not saved.
    pub fn same_project(&self) {
        self.a.sound();
        self.b.sound();
        let saved = |c: &Computer| c.on(|| c.context().list(None).unwrap());
        assert_eq!(saved(&self.a), saved(&self.b));
        assert_eq!(self.a.line(), self.b.line());
    }
    /// As `same`, for format 4, which records only whether a file runs.
    pub fn same_but_modes(&self) {
        let runs = |c: &Computer| -> BTreeMap<_, _> {
            let files = c.files().into_iter();
            files.map(|(p, (b, m))| (p, (b, m & 0o100))).collect()
        };
        self.a.sound();
        self.b.sound();
        assert_eq!(runs(&self.a), runs(&self.b));
        assert_eq!(self.a.line(), self.b.line());
    }
    /// The same folder through a program in place of ssh. `script` runs
    /// first, in the folder above it, for every command; `$1` is the command.
    pub fn through(&self, script: &str) -> SyncOptions {
        let program = self.temp.path().join("fake-ssh");
        let above = self.server.parent().unwrap();
        fs::create_dir_all(above).unwrap();
        let above = above.display();
        let text = format!("#!/bin/sh\ncd '{above}' || exit 1\n{script}\nexec sh -c \"$1\"\n");
        fs::write(&program, text).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        let place = SyncPlace::parse("s:project", program.to_str(), Path::new("/")).unwrap();
        SyncOptions {
            to: Some(place),
            take_theirs: false,
            ..SyncOptions::default()
        }
    }
    pub fn numbers(&self) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(&self.server)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}

pub fn to(place: &SyncPlace) -> SyncOptions {
    SyncOptions {
        to: Some(place.clone()),
        take_theirs: false,
        ..SyncOptions::default()
    }
}

pub fn take_theirs() -> SyncOptions {
    SyncOptions {
        to: None,
        take_theirs: true,
        ..SyncOptions::default()
    }
}

pub fn intents(saves: &[ntv_core::SyncedSave]) -> Vec<&str> {
    saves.iter().map(|s| s.intent.as_str()).collect()
}

pub fn with_fault<T>(point: &str, f: impl FnOnce() -> T) -> T {
    unsafe { std::env::set_var("NTV_TEST_FAILPOINT", point) };
    let result = f();
    unsafe { std::env::remove_var("NTV_TEST_FAILPOINT") };
    result
}

/// Rewrites one file of the folder as a valid one with changed contents:
/// `edit` gets the header and the content that follows it.
pub fn forge(path: &Path, edit: impl FnOnce(&mut serde_json::Value, &mut Vec<Vec<u8>>)) {
    let bytes = fs::read(path).unwrap();
    let length: usize = std::str::from_utf8(&bytes[11..27])
        .unwrap()
        .parse()
        .unwrap();
    let mut header: serde_json::Value = serde_json::from_slice(&bytes[28..28 + length]).unwrap();
    let mut at = 28 + length;
    let mut contents: Vec<Vec<u8>> = Vec::new();
    for file in header["files"].as_array().unwrap() {
        let size = file["size"].as_u64().unwrap() as usize;
        contents.push(bytes[at..at + size].to_vec());
        at += size;
    }
    edit(&mut header, &mut contents);
    let head = serde_json::to_vec(&header).unwrap();
    let mut out = format!("ntv-sync 1\n{:016}\n", head.len()).into_bytes();
    out.extend(head);
    contents.iter().for_each(|c| out.extend(c));
    let digest = blake3::hash(&out).to_hex().to_string();
    out.extend(digest.as_bytes());
    fs::write(path, out).unwrap();
}
