//! `ntv read FILE --saves` and the saves `ntv find-break` tries.
mod common;
use common::Fixture;
use ntv_core::{Context, Error, Tryout};
use serial_test::serial;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

/// `line text -> description of its save`, for every line.
fn origins(c: &Context, path: &str, at: Option<&str>) -> Vec<(String, String)> {
    let found = c.line_origins(Path::new(path), at).unwrap();
    let name = |n: Option<u64>| match n {
        None => "archived".to_owned(),
        Some(n) => {
            let save = found.saves.iter().find(|s| s.number == n);
            save.unwrap().intent.clone()
        }
    };
    let lines = found.lines.iter().map(|l| (l.text.clone(), name(l.save)));
    lines.collect()
}

fn pairs(want: &[(&str, &str)]) -> Vec<(String, String)> {
    let own = |s: &str| s.to_owned();
    want.iter().map(|(a, b)| (own(a), own(b))).collect()
}

#[test]
#[serial]
fn every_line_names_the_save_it_came_from() {
    let f = Fixture::new(&[("code", "one\ntwo\nthree\n"), ("other", "x\n")]);
    let save = |text: &str, intent: &str| {
        f.write("code", text);
        Fixture::save(&f.root, intent);
    };
    save("one\n2\nthree\n", "a digit");
    f.write("other", "y\n");
    Fixture::save(&f.root, "elsewhere");
    save("zero\none\n2\nthree\nfour", "both ends");
    let first = "automatic starting point";
    let now = [
        ("zero", "both ends"),
        ("one", first),
        ("2", "a digit"),
        ("three", first),
        ("four", "both ends"),
    ];
    assert_eq!(origins(&f.owner(), "code", None), pairs(&now));
    // Unsaved edits are not looked at.
    f.write("code", "unsaved\n");
    assert_eq!(origins(&f.owner(), "code", None), pairs(&now));
    f.write("code", "zero\none\n2\nthree\nfour");
    let then = [("one", first), ("2", "a digit"), ("three", first)];
    assert_eq!(origins(&f.owner(), "code", Some("elsewhere")), pairs(&then));

    // What comes back, by undo or by hand, keeps the save it had.
    f.owner().undo().unwrap();
    assert_eq!(origins(&f.owner(), "code", None), pairs(&then));
    f.owner().redo().unwrap();
    assert_eq!(origins(&f.owner(), "code", None), pairs(&now));
    save("", "emptied");
    assert!(origins(&f.owner(), "code", None).is_empty());
    save("zero\none\n2\nthree\nfour", "put back");
    assert_eq!(origins(&f.owner(), "code", None), pairs(&now));
}

#[test]
#[serial]
fn a_file_that_only_moved_is_followed_and_a_new_one_is_not_mistaken_for_it() {
    let f = Fixture::new(&[("old/name", "one\ntwo\n"), ("same", "one\ntwo\n")]);
    let first = "automatic starting point";
    fs::create_dir(f.root.join("new")).unwrap();
    fs::rename(f.root.join("old/name"), f.root.join("new/name")).unwrap();
    Fixture::save(&f.root, "moved");
    f.write("new/name", "one\ntwo\nthree\n");
    Fixture::save(&f.root, "added");
    let want = [("one", first), ("two", first), ("three", "added")];
    assert_eq!(origins(&f.owner(), "new/name", None), pairs(&want));
    // A copy of a file that stays is new.
    f.write("copy", "one\ntwo\n");
    Fixture::save(&f.root, "copied");
    let want = [("one", "copied"), ("two", "copied")];
    assert_eq!(origins(&f.owner(), "copy", None), pairs(&want));
}

#[test]
#[serial]
fn what_cannot_be_told_is_said() {
    let f = Fixture::new(&[("text", "a\n"), ("src/open", "b\n")]);
    fs::write(f.root.join("picture"), [0u8, 159, 146, 150]).unwrap();
    f.write("later", "b\n");
    Fixture::save(&f.root, "more");
    let read = |path: &str, at| f.owner().line_origins(Path::new(path), at);
    assert!(matches!(read("picture", None), Err(Error::Message(_))));
    assert!(matches!(read("missing", None), Err(Error::Unavailable)));
    assert!(matches!(read("later", Some("#1")), Err(Error::Unavailable)));
    assert!(read("../text", None).is_err());
    // A line that was not text before belongs to the save that made it text.
    f.write("picture", "words\n");
    Fixture::save(&f.root, "words");
    let want = [("words", "words")];
    assert_eq!(origins(&f.owner(), "picture", None), pairs(&want));

    // An agent's own view of history hides saves; this command does not
    // open them to it, whether the file is there or not.
    f.grant("src");
    let work = Context::discover(&f.work("job")).unwrap();
    for path in ["src/open", "text", "missing"] {
        let refused = work.line_origins(Path::new(path), None);
        assert!(matches!(
            refused,
            Err(Error::OwnerOnly | Error::Unavailable)
        ));
    }
    assert!(work.saves_to_try(None).is_err());
}

#[test]
#[serial]
fn a_private_folder_holds_exactly_the_files_of_the_save_tried() {
    let f = Fixture::new(&[("run", "#!/bin/sh\n"), ("a/b", "1\n"), ("gone", "g\n")]);
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    fs::remove_file(f.root.join("gone")).unwrap();
    fs::remove_dir_all(f.root.join("a")).unwrap();
    f.write("a", "now a file\n");
    fs::set_permissions(f.root.join("run"), fs::Permissions::from_mode(0o755)).unwrap();
    Fixture::save(&f.root, "second");
    f.write("a", "third\n");
    Fixture::save(&f.root, "third");
    f.owner().undo().unwrap();

    let cache = f.temp.path().join("cache");
    let previous = std::env::var_os("XDG_CACHE_HOME");
    unsafe { std::env::set_var("XDG_CACHE_HOME", &cache) };
    // Left by a run that was killed; one of a running program stays.
    fs::create_dir_all(cache.join("ntv/find-break-4194999-x/deep")).unwrap();
    let running = cache.join(format!("ntv/find-break-{}-x", std::process::id()));
    fs::create_dir(&running).unwrap();
    let c = f.owner();
    let mut place = Tryout::new(&c).unwrap();
    assert!(!cache.join("ntv/find-break-4194999-x").exists() && running.exists());
    assert_eq!(mode(&place.directory), 0o700);

    // An undo is a save as well. One an agent made is not on the line until
    // its work is combined.
    let (line, worked) = c.saves_to_try(Some("#1")).unwrap();
    let names: Vec<_> = line.iter().map(|s| s.number).collect();
    assert_eq!((names, worked), (vec![4, 3, 2, 1], Some(3)));
    assert!(line[0].same_files(&line[2]));
    f.grant("a");
    let work = f.work("job");
    fs::write(work.join("a"), "by the agent\n").unwrap();
    Fixture::save(&work, "of the agent");
    assert!(c.saves_to_try(Some("of the agent")).is_err());
    let records = c.history().unwrap().len();

    let at = |name: &str| place.directory.join(name);
    let (run, a, gone, own) = (at("run"), at("a"), at("gone"), at("built/out"));
    place.put(&c, &line[0]).unwrap();
    assert_eq!(fs::read_to_string(&a).unwrap(), "now a file\n");
    assert!(!gone.exists() && mode(&run) == 0o755);
    // The command leaves a mess: saved files come back, its own stay.
    fs::write(&run, "broken\n").unwrap();
    fs::remove_file(&a).unwrap();
    fs::create_dir_all(a.join("sub")).unwrap();
    fs::create_dir(own.parent().unwrap()).unwrap();
    fs::write(&own, "made\n").unwrap();
    std::os::unix::fs::symlink(&f.root, &gone).unwrap();
    place.put(&c, &line[3]).unwrap();
    assert_eq!(fs::read_to_string(&run).unwrap(), "#!/bin/sh\n");
    assert_eq!(fs::read_to_string(a.join("b")).unwrap(), "1\n");
    assert_eq!(fs::read_to_string(&gone).unwrap(), "g\n");
    assert!(own.exists() && !a.join("sub").exists());
    place.put(&c, &line[0]).unwrap();
    assert_eq!(fs::read_to_string(&a).unwrap(), "now a file\n");
    assert!(!gone.exists());

    let directory = place.directory.clone();
    place.finish().unwrap();
    assert!(!directory.exists() && f.root.join("run").exists());
    assert_eq!(c.history().unwrap().len(), records);
    match previous {
        Some(value) => unsafe { std::env::set_var("XDG_CACHE_HOME", value) },
        None => unsafe { std::env::remove_var("XDG_CACHE_HOME") },
    }
}
