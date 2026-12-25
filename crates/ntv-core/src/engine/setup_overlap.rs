//! Setting up project folders (`ntv start`, adoption, `ntv sync get`), one
//! at a time for a data directory. Until a folder has its locator, its files
//! look like anybody's: a project started around it would take them in, and
//! it could not be finished inside that project.
use super::bootstrap::{Bootstrap, is_folder};
use super::sync_pending::abandoned;
use super::*;
use crate::setup_paths::SafeDir;

const PATIENCE: std::time::Duration = std::time::Duration::from_secs(10);

fn records() -> Result<PathBuf> {
    Ok(data_root()?.join("bootstrap"))
}

/// Held from the last look at the folders around until the locator is there.
/// Taken after the lock of the folder itself. A large folder can take a
/// while to be saved: after `PATIENCE` the other command is told to wait.
pub(super) fn setup_lock() -> Result<fs::File> {
    let records = SafeDir::open(&records()?, true)?;
    records.require_owned()?;
    let lock = records.open_file("lock", true, true)?;
    let begun = std::time::Instant::now();
    loop {
        match lock.try_lock_exclusive() {
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
            other => return other.map(|()| lock).map_err(Error::from),
        }
        if begun.elapsed() > PATIENCE {
            return Err(Error::Busy);
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// Every set-up that has not finished, with its record's path.
pub(super) fn unfinished() -> Result<Vec<(PathBuf, Bootstrap)>> {
    let mut found = Vec::new();
    for folder in fs::read_dir(records()?)? {
        let folder = folder?;
        if !folder.file_type()?.is_dir() {
            continue;
        }
        for file in fs::read_dir(folder.path())? {
            let path = file?.path();
            if path.extension().is_some_and(|e| e == "json") {
                let record: Bootstrap = serde_json::from_slice(&fs::read(&path)?)?;
                if !record.complete {
                    found.push((path, record));
                }
            }
        }
    }
    Ok(found)
}

/// Refuses `root` while a folder around it, or inside it, is waiting to be
/// finished. One that can no longer be finished waits for nothing.
pub(super) fn refuse_overlap(root: &Path) -> Result<()> {
    for (_, record) in unfinished()? {
        let other = &record.root;
        if other == root || !(other.starts_with(root) || root.starts_with(other)) {
            continue;
        }
        if record.get.is_some() && abandoned(&record)? {
            continue;
        }
        let output = record.get.as_ref().map(|get| &get.output);
        let files = [Some(other), output];
        let history = [Some(&record.store), Some(&record.temporary)];
        let there = |paths: [Option<&PathBuf>; 2], identity| -> Result<bool> {
            for path in paths.into_iter().flatten() {
                if is_folder(path, identity)? {
                    return Ok(true);
                }
            }
            Ok(false)
        };
        if there(files, record.root_identity)? && there(history, record.store_identity)? {
            return Err(Error::Message(format!(
                "{} in {} has not finished; repeat that command if it was interrupted, then this one",
                match (&record.get, &record.adoption) {
                    (Some(get), _) => format!("ntv sync get from {}", get.place.label()),
                    (None, Some(_)) => "an adoption".into(),
                    (None, None) => "ntv start".into(),
                },
                other.display()
            )));
        }
    }
    Ok(())
}
