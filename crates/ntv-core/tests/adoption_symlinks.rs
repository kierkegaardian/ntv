#[path = "common/bundle.rs"]
mod bundle;
#[path = "common/adoption_execute.rs"]
mod candidate;
mod common;
use candidate::Candidate;
use common::Fixture;
use ntv_core::{Context, adoption_preview, start_check};
use serial_test::serial;
use std::{fs, os::unix::fs::symlink, path::Path};

#[test]
#[serial]
fn excluded_link_is_opaque_and_cannot_be_used_as_an_ancestor() {
    let f = Fixture::new(&[("owner", "saved")]);
    let c = Candidate::new(&f);
    symlink("/missing-fake-target", c.root.join("catalog")).unwrap();
    let before = bundle::fingerprint(f.temp.path());
    let excluded = vec!["runtime".into(), "catalog".into()];
    let (report, guard) = adoption_preview(&f.root, &c.root, &excluded).unwrap();
    assert!(report.capture_ready);
    assert_eq!(report.capture_files, 1);
    let entry = report.entries.iter().find(|e| e.path == "catalog").unwrap();
    assert_eq!(entry.kind, "symlink");
    assert_eq!(entry.disposition, "excluded");
    assert!(entry.bytes.is_none() && entry.blake3.is_none() && entry.executable.is_none());
    guard.revalidate().unwrap();
    drop(guard);
    assert_eq!(before, bundle::fingerprint(f.temp.path()));
    assert!(
        !adoption_preview(&f.root, &c.root, &["runtime".into()])
            .unwrap()
            .0
            .capture_ready
    );
    for value in [
        "catalog/child",
        "catalog/../file",
        ".git",
        ".NTV",
        "/catalog",
    ] {
        assert!(adoption_preview(&f.root, &c.root, &[value.into()]).is_err());
    }
    // Since 0.8.0 start may also leave a link out by name; a link that is
    // not left out, or one used as an ancestor, stays rejected.
    assert!(start_check(&c.root, None, Some(&excluded)).is_ok());
    assert!(start_check(&c.root, None, Some(&["runtime".into()])).is_err());
    assert!(start_check(&c.root, None, Some(&["catalog/child".into()])).is_err());
    f.grant("owner");
    let worker = f.work("limited");
    assert!(adoption_preview(&worker, &c.root, &excluded).is_err());
}

#[test]
#[serial]
fn execution_preserves_excluded_link_and_save_never_reads_its_target() {
    let f = Fixture::new(&[("owner", "saved")]);
    let mut c = Candidate::new(&f);
    let outside = f.temp.path().join("outside");
    fs::write(&outside, "FAKE-EXCLUDED-TARGET").unwrap();
    for root in [&c.root, &c.options.preserved_copy] {
        symlink(&outside, root.join("catalog")).unwrap();
    }
    c.options.exclusions.push("catalog".into());
    c.options.plan = adoption_preview(&f.root, &c.root, &c.options.exclusions)
        .unwrap()
        .0
        .plan;
    let preserved = bundle::fingerprint(&c.options.preserved_copy);
    let result = c.execute(&f.root).unwrap();
    assert_eq!(fs::read_link(c.root.join("catalog")).unwrap(), outside);
    let mut owner = Context::discover(&c.root).unwrap();
    assert!(owner.read(Path::new("catalog")).is_err());
    assert!(owner.status().unwrap().is_empty());
    fs::write(&outside, "changed outside NTV").unwrap();
    assert!(owner.status().unwrap().is_empty());
    fs::write(c.root.join("file"), "real edit").unwrap();
    owner.save("edit with excluded runtime link").unwrap();
    owner.verify().unwrap();
    assert_eq!(result, c.execute(&c.root).unwrap());
    assert_eq!(preserved, bundle::fingerprint(&c.options.preserved_copy));
    assert_eq!(fs::read_to_string(&outside).unwrap(), "changed outside NTV");
}

#[test]
#[serial]
fn preservation_must_match_link_target_even_when_capture_excludes_it() {
    let f = Fixture::new(&[("owner", "saved")]);
    let mut c = Candidate::new(&f);
    symlink("/missing-original", c.root.join("catalog")).unwrap();
    symlink("/different-copy", c.options.preserved_copy.join("catalog")).unwrap();
    c.options.exclusions.push("catalog".into());
    c.options.plan = adoption_preview(&f.root, &c.root, &c.options.exclusions)
        .unwrap()
        .0
        .plan;
    assert!(c.execute(&f.root).is_err());
    assert!(!c.root.join(".ntv").exists());
    assert!(!c.options.store.exists());
}
