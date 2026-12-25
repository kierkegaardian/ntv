//! 0.6.5: undo/redo previews and human save references.
mod common;
use common::Fixture;
use ntv_core::{Context, Error};
use serial_test::serial;
use std::fs;

#[test]
#[serial]
fn preview_matches_undo_and_a_changed_tree_refuses_the_accepted_preview() {
    let f = Fixture::new(&[("a", "one")]);
    f.write("a", "two");
    Fixture::save(&f.root, "two");
    let c = Context::discover_mutation(&f.root).unwrap();
    let before = fs::read(f.root.join("a")).unwrap();
    let preview = c.navigation_preview(false).unwrap();
    assert_eq!(preview.changes.len(), 1);
    assert_eq!(preview.changes[0].path, "a");
    assert!(preview.keeps_unsaved.is_empty());
    assert_eq!(
        fs::read(f.root.join("a")).unwrap(),
        before,
        "preview changes nothing"
    );
    // A file edited after the user accepted the preview: refuse, change nothing.
    f.write("b", "new while asking");
    let mut c = Context::discover_mutation(&f.root).unwrap();
    assert!(matches!(
        c.navigate_previewed(false, &preview),
        Err(Error::StaleView)
    ));
    assert_eq!(fs::read(f.root.join("a")).unwrap(), b"two");
    assert_eq!(fs::read(f.root.join("b")).unwrap(), b"new while asking");
    fs::remove_file(f.root.join("b")).unwrap();
    // Same path and kind, different bytes: still refused.
    f.write("u", "unsaved one");
    let c = Context::discover_mutation(&f.root).unwrap();
    let preview = c.navigation_preview(false).unwrap();
    f.write("u", "unsaved TWO");
    let mut c = Context::discover_mutation(&f.root).unwrap();
    assert!(matches!(
        c.navigate_previewed(false, &preview),
        Err(Error::StaleView)
    ));
    assert_eq!(fs::read(f.root.join("u")).unwrap(), b"unsaved TWO");
    fs::remove_file(f.root.join("u")).unwrap();
    let mut c = Context::discover_mutation(&f.root).unwrap();
    let preview = c.navigation_preview(false).unwrap();
    c.navigate_previewed(false, &preview).unwrap();
    assert_eq!(fs::read(f.root.join("a")).unwrap(), b"one");
    let c = Context::discover_mutation(&f.root).unwrap();
    let redo = c.navigation_preview(true).unwrap();
    assert_eq!(redo.changes[0].path, "a");
}

#[test]
#[serial]
fn intent_references_prefer_exact_and_ambiguity_lists_candidates() {
    let f = Fixture::new(&[("a", "start")]);
    for (text, intent) in [
        ("L", "login form works"),
        ("P", "fix parser"),
        ("FL", "fix login"),
    ] {
        f.write("a", text);
        Fixture::save(&f.root, intent);
    }
    let c = f.owner();
    let read = |r: &str| c.read_at(std::path::Path::new("a"), r);
    assert_eq!(read("#2").unwrap(), b"L");
    assert_eq!(read("2 saves ago").unwrap(), b"L");
    assert_eq!(read("Login Form").unwrap(), b"L");
    match read("fix") {
        Err(Error::AmbiguousSave(text, candidates)) => {
            assert_eq!(text, "fix");
            let numbers: Vec<u64> = candidates.iter().map(|c| c.number).collect();
            assert_eq!(numbers, vec![4, 3]);
        }
        other => panic!("{other:?}"),
    }
    assert!(matches!(
        read("nothing like it"),
        Err(Error::UnknownState(_))
    ));
    assert!(matches!(read("9 saves ago"), Err(Error::UnknownState(_))));
    f.write("a", "F");
    Fixture::save(&f.root, "fix");
    assert_eq!(
        f.owner().read_at(std::path::Path::new("a"), "fix").unwrap(),
        b"F"
    );
}

#[test]
#[serial]
fn ambiguous_output_restore_touches_no_destination_path() {
    let f = Fixture::new(&[("a", "start")]);
    for (text, intent) in [("P", "fix parser"), ("FL", "fix login")] {
        f.write("a", text);
        Fixture::save(&f.root, intent);
    }
    let parent = f.root.parent().unwrap().join("never");
    let c = Context::discover_mutation(&f.root).unwrap();
    assert!(matches!(
        c.publish_paths("restore", Some("fix"), &parent.join("deeper"), &[]),
        Err(Error::AmbiguousSave(..))
    ));
    assert!(!parent.exists());
}
