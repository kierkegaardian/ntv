//! `ntv save --path`: only the chosen changes are saved; the others stay on
//! disk as unsaved changes.
mod common;
use common::Fixture;
use ntv_core::{Context, Error, SaveEvidence};
use serial_test::serial;
use std::fs;
use std::path::Path;

fn save(root: &Path, paths: &[&str]) -> Result<ntv_core::SaveResult, Error> {
    let evidence = SaveEvidence {
        paths: paths.iter().map(|p| p.to_string()).collect(),
        ..SaveEvidence::default()
    };
    Context::discover_mutation(root)?
        .save_with("part", evidence)
        .map(|(saved, _)| saved)
}

fn unsaved(root: &Path) -> Vec<String> {
    let changes = Context::discover(root).unwrap().status().unwrap();
    changes.into_iter().map(|c| c.path).collect()
}

fn saved(root: &Path, path: &str) -> Option<String> {
    let bytes = Context::discover(root)
        .unwrap()
        .read(Path::new(path))
        .ok()?;
    Some(String::from_utf8(bytes).unwrap())
}

#[test]
#[serial]
fn only_the_chosen_changes_are_saved() {
    let f = Fixture::new(&[
        ("src/a", "a\n"),
        ("src/b", "b\n"),
        ("gone", "gone\n"),
        ("notes", "n\n"),
    ]);
    f.write("src/a", "a2\n");
    f.write("src/new", "new\n");
    f.write("notes", "n2\n");
    fs::remove_file(f.root.join("gone")).unwrap();

    let result = save(&f.root, &["src", "gone"]).unwrap();
    assert_eq!((result.changed, result.left_unsaved), (3, Some(1)));
    assert_eq!(unsaved(&f.root), ["notes"]);
    assert_eq!(saved(&f.root, "src/a").as_deref(), Some("a2\n"));
    assert_eq!(saved(&f.root, "notes").as_deref(), Some("n\n"));
    assert!(saved(&f.root, "gone").is_none());
    assert_eq!(fs::read_to_string(f.root.join("notes")).unwrap(), "n2\n");

    // Nothing there, a path outside, or one that needs another: no save.
    let records = |root: &Path| Context::discover(root).unwrap().history().unwrap().len();
    let before = records(&f.root);
    for (paths, why) in [
        (&["src"][..], "nothing has changed in src"),
        (&["notes", "nowhere"], "nothing has changed in nowhere"),
        (&["../notes"], "unsafe"),
    ] {
        let error = save(&f.root, paths).unwrap_err().to_string();
        assert!(error.contains(why), "{error}");
    }
    fs::remove_file(f.root.join("notes")).unwrap();
    f.write("notes/inside", "a folder now\n");
    let error = save(&f.root, &["notes/inside"]).unwrap_err().to_string();
    assert!(error.contains("the file or folder it replaces"), "{error}");
    assert_eq!(records(&f.root), before);
    assert_eq!(save(&f.root, &["notes"]).unwrap().left_unsaved, Some(0));
    assert!(unsaved(&f.root).is_empty());
    Context::discover(&f.root).unwrap().verify().unwrap();
}

#[test]
#[serial]
fn undo_keeps_what_was_left_unsaved() {
    let f = Fixture::new(&[("a", "1\n"), ("b", "1\n")]);
    f.write("a", "2\n");
    f.write("b", "2\n");
    save(&f.root, &["a"]).unwrap();
    let mut c = Context::discover_mutation(&f.root).unwrap();
    // First the unsaved edit, then the save; redo brings both back.
    c.undo().unwrap();
    let read = |p: &str| fs::read_to_string(f.root.join(p)).unwrap();
    assert_eq!((read("a"), read("b")), ("2\n".into(), "1\n".into()));
    c.undo().unwrap();
    assert_eq!((read("a"), read("b")), ("1\n".into(), "1\n".into()));
    c.redo().unwrap();
    c.redo().unwrap();
    assert_eq!((read("a"), read("b")), ("2\n".into(), "2\n".into()));
    c.verify().unwrap();
}

#[test]
#[serial]
fn an_agent_saves_part_of_its_work() {
    let f = Fixture::new(&[
        ("src/a", "1\n"),
        ("src/b", "1\n"),
        ("private", "FAKE-PRIVATE\n"),
    ]);
    f.grant("src");
    let work = f.work("t");
    fs::write(work.join("src/a"), "2\n").unwrap();
    fs::write(work.join("src/b"), "2\n").unwrap();
    let result = save(&work, &["src/a"]).unwrap();
    assert_eq!((result.changed, result.left_unsaved), (1, Some(1)));
    assert_eq!(unsaved(&work), ["src/b"]);
    // Naming a hidden file says nothing about it.
    let error = save(&work, &["private"]).unwrap_err().to_string();
    let absent = save(&work, &["nowhere"]).unwrap_err().to_string();
    assert_eq!(
        error.replace("private", "X"),
        absent.replace("nowhere", "X")
    );
}
