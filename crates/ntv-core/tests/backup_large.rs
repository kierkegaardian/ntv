//! Native backups beyond the former limits (128 MiB a file, 512 MiB in all)
//! and what an interrupted or refused one leaves behind.
mod common;
use common::Fixture;
use ntv_core::{Error, backup_coverage, check_backup, restore_backup};
use serial_test::serial;
use std::{fs, io::Write, path::Path};

/// `size` bytes that differ from block to block, written without holding them.
fn fill(path: &Path, size: u64, seed: u64) {
    let mut file = std::io::BufWriter::new(fs::File::create(path).unwrap());
    for n in 0..size / 8 {
        file.write_all(&(n ^ seed).to_le_bytes()).unwrap();
    }
    file.flush().unwrap();
}

fn digest(path: &Path) -> blake3::Hash {
    let mut hasher = blake3::Hasher::new();
    std::io::copy(&mut fs::File::open(path).unwrap(), &mut hasher).unwrap();
    hasher.finalize()
}

fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
#[serial]
fn a_file_over_the_former_limit_is_backed_up_and_restored() {
    let f = Fixture::new(&[("note", "one")]);
    let big = f.root.join("big.bin");
    fill(&big, 130 << 20, 7);
    Fixture::save(&f.root, "a big file");
    f.write("note", "two");
    Fixture::save(&f.root, "a small change");
    let backup = f.temp.path().join("backup.ntvb");
    f.owner().backup(&backup).unwrap();
    let (report, guard) = check_backup(&f.root, &backup).unwrap();
    assert!(report.decoded_bytes > 130 << 20 && report.saved_states == 3);
    drop(guard);
    let (coverage, guard) = backup_coverage(&f.root, &backup, false).unwrap();
    assert!(coverage.current_saved_covered);
    drop(guard);
    let store = f.temp.path().join("restored");
    restore_backup(&backup, &store).unwrap();
    let name = digest(&big).to_hex().to_string();
    let object = store.join("objects").join(&name[..2]).join(&name[2..]);
    assert_eq!(digest(&object).to_hex().as_str(), name);
}

#[test]
#[serial]
fn an_unfinished_backup_or_restore_leaves_no_file_at_its_destination() {
    let f = Fixture::new(&[("note", "one")]);
    let folder = f.temp.path().join("backups");
    fs::create_dir(&folder).unwrap();
    let backup = folder.join("backup.ntvb");
    for (variable, point) in [
        ("NTV_TEST_FAILPOINT", "backup_entry_written"),
        ("NTV_TEST_DISK_FULL_AT", "backup_entry_written"),
        ("NTV_TEST_FAILPOINT", "backup_output_ready"),
    ] {
        unsafe { std::env::set_var(variable, point) };
        let result = f.owner().backup(&backup);
        unsafe { std::env::remove_var(variable) };
        assert!(result.is_err(), "{variable} {point}");
        assert_eq!(names(&folder), [""; 0], "{variable} {point}");
    }
    f.owner().backup(&backup).unwrap();
    assert_eq!(names(&folder), ["backup.ntvb"]);
    // One that exists is never replaced.
    let before = fs::read(&backup).unwrap();
    assert!(matches!(
        f.owner().backup(&backup),
        Err(Error::DestinationNotEmpty(_))
    ));
    assert_eq!(fs::read(&backup).unwrap(), before);
    let store = folder.join("restored");
    for (variable, point) in [
        ("NTV_TEST_DISK_FULL_AT", "temp_written"),
        ("NTV_TEST_FAILPOINT", "restore_extracted"),
    ] {
        unsafe { std::env::set_var(variable, point) };
        let result = restore_backup(&backup, &store);
        unsafe { std::env::remove_var(variable) };
        assert!(result.is_err(), "{variable} {point}");
        assert_eq!(names(&folder), ["backup.ntvb"], "{variable} {point}");
    }
    restore_backup(&backup, &store).unwrap();
}

/// Damage in the history is found while it is copied, not only before.
#[test]
#[serial]
fn a_damaged_store_is_not_backed_up() {
    let f = Fixture::new(&[("note", "one")]);
    let name = blake3::hash(b"one").to_hex().to_string();
    let object = f.store.join("objects").join(&name[..2]).join(&name[2..]);
    fs::write(&object, b"two").unwrap();
    let backup = f.temp.path().join("backup.ntvb");
    assert!(matches!(
        f.owner().backup(&backup),
        Err(Error::Integrity(_))
    ));
    assert!(!backup.exists());
}
