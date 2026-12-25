use super::*;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

static READS: Mutex<Option<HashMap<PathBuf, usize>>> = Mutex::new(None);

pub(super) fn count_read(root: &Path) {
    let mut reads = READS.lock().unwrap();
    *reads
        .get_or_insert_with(HashMap::new)
        .entry(root.into())
        .or_default() += 1;
}

fn reads(root: &Path) -> usize {
    READS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|r| r.get(root).copied())
        .unwrap_or(0)
}

fn file(root: &Path, name: &str) -> Item {
    let listed = std::fs::symlink_metadata(root.join(name)).unwrap();
    Item::File {
        normalized: name.into(),
        relative: name.into(),
        cached: crate::hash_cache::peek(root, &listed),
        listed,
    }
}

const SETTLE: Duration = Duration::from_millis(2200);

#[test]
#[serial_test::serial(hash_cache)]
fn settlement_is_decided_when_the_file_is_validated() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("f"), b"fresh").unwrap();
    let validated = read(root, Path::new("f"), false, &mut None).unwrap();
    assert!(!validated.settled);
    // The result is folded only after the stamp has aged past the window: a
    // same-stamp rewrite in between would be invisible, so nothing is trusted.
    std::thread::sleep(SETTLE);
    let listed = validated.before.clone();
    assert!(crate::hash_cache::settled(&listed));
    let mut batch = Batch::new(root, false, true).unwrap();
    let item = Item::File {
        normalized: "f".into(),
        relative: "f".into(),
        listed: listed.clone(),
        cached: false,
    };
    assert!(
        batch
            .fold(item, false, &mut vec![validated].into_iter())
            .unwrap()
    );
    assert!(crate::hash_cache::get(root, &listed).is_none());
    let entries = batch.entries.clone();
    assert!(
        batch
            .known
            .reuse(&entries, Path::new("f"), &listed)
            .is_none()
    );
}

/// A hard link whose stamp an earlier path in the batch just cached is not
/// opened again, as sequentially; an uncacheable (fresh) one is read in turn.
#[test]
#[serial_test::serial(hash_cache)]
fn hard_links_are_read_as_sequentially() {
    for settle in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(root.join("a"), b"linked").unwrap();
        std::fs::hard_link(root.join("a"), root.join("b")).unwrap();
        std::fs::write(root.join("c"), b"other").unwrap();
        if settle {
            std::thread::sleep(SETTLE);
        }
        let mut batch = Batch::new(root, false, true).unwrap();
        batch.threads = 16;
        for name in ["a", "b", "c"] {
            batch.push(file(root, name)).unwrap();
        }
        let batch = batch.finish(Ok(())).unwrap();
        assert_eq!(reads(root), if settle { 2 } else { 3 }, "settled: {settle}");
        let digests: Vec<_> = batch.entries.iter().map(|e| e.blob.as_str()).collect();
        assert_eq!(digests[0], digests[1]);
        assert_ne!(digests[0], digests[2]);
        assert_eq!(batch.blobs.len(), 2);
    }
}
