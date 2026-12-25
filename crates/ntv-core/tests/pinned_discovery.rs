//! 0.6.8 `Context::discover_pinned` (the `ntv work run --mcp` broker): only
//! the exact directory's own `.ntv`, naming exactly the pinned view, binds;
//! no parent directory is searched and a copied or linked locator fails.
mod common;
use common::Fixture;
use ntv_core::{Context, Error};
use serial_test::serial;
use std::fs;

#[test]
#[serial]
fn pinned_discovery_binds_only_the_pinned_view_in_its_own_directory() {
    let f = Fixture::new(&[("edit", "base"), ("private", "fake-owner-only")]);
    f.grant("edit");
    let work = f.work("task");
    let view = Context::discover(&work).unwrap().locator.view_id;
    let owner_view = f.owner().locator.view_id;

    let pinned = Context::discover_pinned(&work, view, false, None).unwrap();
    assert!(!pinned.is_owner());
    assert_eq!(pinned.root, fs::canonicalize(&work).unwrap());
    assert!(Context::discover_pinned(&work, view, true, None).is_ok());

    // The owner directory, pinned to the work's view, is refused.
    assert!(matches!(
        Context::discover_pinned(&f.root, view, false, None),
        Err(Error::InvalidLocator)
    ));
    // A subdirectory of the owner directory: ordinary discovery climbs to
    // the owner; pinned discovery never searches parents.
    fs::create_dir(f.root.join("sub")).unwrap();
    assert!(Context::discover(&f.root.join("sub")).unwrap().is_owner());
    assert!(matches!(
        Context::discover_pinned(&f.root.join("sub"), owner_view, false, None),
        Err(Error::NotStarted)
    ));

    // The owner's locator copied into the work directory binds nothing.
    let original = fs::read(work.join(".ntv")).unwrap();
    fs::write(work.join(".ntv"), fs::read(f.root.join(".ntv")).unwrap()).unwrap();
    for pin in [view, owner_view] {
        assert!(matches!(
            Context::discover_pinned(&work, pin, true, None),
            Err(Error::InvalidLocator)
        ));
    }
    // A symbolic link to a valid locator, or no locator, is not a binding.
    fs::write(f.temp.path().join("copy"), &original).unwrap();
    fs::remove_file(work.join(".ntv")).unwrap();
    assert!(matches!(
        Context::discover_pinned(&work, view, false, None),
        Err(Error::NotStarted)
    ));
    std::os::unix::fs::symlink(f.temp.path().join("copy"), work.join(".ntv")).unwrap();
    assert!(matches!(
        Context::discover_pinned(&work, view, false, None),
        Err(Error::NotStarted)
    ));
    fs::remove_file(work.join(".ntv")).unwrap();
    fs::write(work.join(".ntv"), &original).unwrap();
    assert!(Context::discover_pinned(&work, view, false, None).is_ok());
    // Bound to exact bytes: the same locator with other bytes is refused.
    assert!(Context::discover_pinned(&work, view, true, Some(&original)).is_ok());
    let mut spaced = original.clone();
    spaced.push(b' ');
    assert!(matches!(
        Context::discover_pinned(&work, view, true, Some(&spaced)),
        Err(Error::InvalidLocator)
    ));
}
