//! Helpers shared by the tree tests.
use crate::model::{Manifest, ManifestEntry, Project};
use crate::store::Store;
use crate::trees::relative;
use std::fs;

pub(crate) fn store(format: u32) -> (tempfile::TempDir, Store) {
    let temp = tempfile::tempdir().unwrap();
    let store = Store::new(temp.path().join("store"));
    store.create_layout().unwrap();
    store
        .write_json(
            "project.json",
            &Project {
                historical_work_roots: false,
                shared_owner: None,
                instance_id: Some(uuid::Uuid::new_v4()),
                format,
                id: uuid::Uuid::new_v4(),
                owner: "owner".into(),
                created_at: Store::now(),
            },
        )
        .unwrap();
    (temp, store)
}

pub(crate) fn file(path: &str, content: &str, mode: Option<u32>) -> ManifestEntry {
    ManifestEntry {
        path: path.into(),
        blob: blake3::hash(content.as_bytes()).to_hex().to_string(),
        size: content.len() as u64,
        executable: Some(mode.is_some_and(|m| m & 0o111 != 0)),
        mode,
    }
}

/// `folders` x `files` entries, file `(d, f)` holding `seed`.
pub(crate) fn tree(folders: usize, files: usize, change: Option<(usize, usize)>) -> Manifest {
    let mut entries = Vec::new();
    for d in 0..folders {
        for f in 0..files {
            let text = if change == Some((d, f)) {
                "changed"
            } else {
                "same"
            };
            entries.push(file(
                &format!("d{d:03}/sub/f{f:03}.txt"),
                &format!("{text} {d} {f}"),
                Some(0o644),
            ));
        }
    }
    entries.push(file("a.txt", "top", Some(0o755)));
    entries.push(file("a/b", "nested", None));
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    Manifest {
        format: crate::model::MANIFEST_FORMAT_VERSION,
        entries,
    }
}

pub(crate) fn node_bytes(store: &Store) -> u64 {
    fs::read_dir(store.root.join("trees"))
        .map(|d| d.map(|e| e.unwrap().metadata().unwrap().len()).sum())
        .unwrap_or(0)
}

/// Writes a node and returns its digest.
pub(crate) fn plant(store: &Store, text: &str) -> String {
    let d = blake3::hash(text.as_bytes()).to_hex().to_string();
    fs::create_dir_all(store.root.join("trees")).unwrap();
    fs::write(store.root.join(relative(&d)), text).unwrap();
    d
}
