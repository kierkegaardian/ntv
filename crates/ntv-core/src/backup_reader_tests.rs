use super::*;
use crate::backup_envelope::Writer;

fn written(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut backup = Writer::begin(Vec::new(), Uuid::nil()).unwrap();
    for (path, bytes) in entries {
        backup
            .entry(path, bytes.len() as u64, &mut &bytes[..])
            .unwrap();
    }
    backup.finish().unwrap()
}

fn read(bytes: &[u8]) -> Result<Contents> {
    scan(bytes, bytes.len() as u64)
}

fn long(name: &str) -> String {
    format!("recovery/{name}-{}.json", "7".repeat(130))
}

#[test]
fn every_entry_is_found_where_it_is_and_every_byte_counts() {
    let long = long("record");
    let entries: [(&str, &[u8]); 4] = [
        ("objects/aa/empty", b""),
        ("objects/aa/whole-block", &[7; 512]),
        ("project.json", b"{}"),
        (&long, b"long name"),
    ];
    let bytes = written(&entries);
    let found = read(&bytes).unwrap();
    assert_eq!(found.files.len(), 4);
    assert_eq!(found.bytes, 512 + 2 + 9);
    for (f, (path, content)) in found.files.iter().zip(entries) {
        let at = f.offset as usize;
        assert_eq!((f.path.as_str(), f.size), (path, content.len() as u64));
        assert_eq!(&bytes[at..at + content.len()], content);
        assert_eq!(f.digest, blake3::hash(content));
    }
    // Nothing in the file can change without being noticed.
    for at in 0..bytes.len() {
        for flip in [1, 0x80] {
            let mut changed = bytes.clone();
            changed[at] ^= flip;
            assert!(read(&changed).is_err(), "byte {at}");
        }
    }
    for end in 0..bytes.len() {
        assert!(read(&bytes[..end]).is_err(), "cut at {end}");
    }
    let mut more = bytes.clone();
    more.extend([0; 512]);
    assert!(read(&more).is_err(), "longer than it says");
}

#[test]
fn unsafe_repeated_and_unordered_names_are_refused() {
    for names in [
        ["objects/a", "objects/a"],
        ["objects/A", "objects/a"],
        ["objects/b", "objects/a"],
        ["objects/a", "objects/a/b"],
        ["../a", "objects/a"],
        ["/a", "objects/a"],
        ["elsewhere/a", "objects/a"],
        ["objects/.ntv/a", "objects/a"],
        ["ntv-backup.json", "objects/a"],
    ] {
        assert!(
            read(&written(&[(names[0], b"1"), (names[1], b"2")])).is_err(),
            "{names:?}"
        );
    }
    assert!(
        Writer::begin(Vec::new(), Uuid::nil())
            .unwrap()
            .entry("recovery/two\nlines", 0, &mut &b""[..])
            .is_err()
    );
}

/// Sizes a plain tar header cannot hold go beside it, and come back.
#[test]
fn names_and_sizes_beyond_a_plain_header_have_one_form() {
    let long = long("record");
    for path in ["objects/aa/x", long.as_str()] {
        for size in [0, 1, (1 << 33) - 1, 1 << 33, 1 << 45] {
            let bytes = header(path, size);
            let plain = path.len() <= 100 && size < 1 << 33;
            assert_eq!(bytes.len(), if plain { 512 } else { 1536 });
            let mut reader = Reader {
                input: &bytes[..],
                length: bytes.len() as u64,
                at: 0,
            };
            let (p, s, same) = reader.header().unwrap();
            assert_eq!((p.as_str(), s), (path, size));
            assert_eq!(same, bytes);
        }
    }
}

/// A size is believed only as far as the file goes.
#[test]
fn a_declared_size_beyond_the_file_is_refused_before_reading() {
    let bytes = written(&[("objects/aa/x", b"content")]);
    let at = read(&bytes).unwrap().files[0].offset as usize - 512;
    for size in [1 << 20, 1 << 33, u64::MAX] {
        let mut changed = bytes[..at].to_vec();
        changed.extend(header("objects/aa/x", size));
        changed.extend(&bytes[at + 512..]);
        assert!(read(&changed).is_err(), "{size}");
    }
}

#[test]
fn history_records_are_bounded_and_saved_files_are_not() {
    let limit = crate::backup_envelope::MAX_RECORD;
    assert!(check_size("snapshots/a.json", limit).is_ok());
    assert!(matches!(
        check_size("snapshots/a.json", limit + 1),
        Err(Error::BackupFileTooLarge(n)) if n == limit + 1
    ));
    assert!(check_size("objects/aa/x", u64::MAX).is_ok());
}
