//! Files that stay on one computer. Every value in here is a made-up canary;
//! what matters is where its bytes turn up.
mod common;
#[path = "common/two_computers.rs"]
mod two_computers;
use common::Fixture;
use ntv_core::{Context, Error, SaveEvidence};
use serial_test::serial;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use two_computers::{Computer, World, intents};

/// Files below `at` that contain `canary`.
fn holding(at: &Path, canary: &str) -> Vec<String> {
    let mut found = Vec::new();
    for entry in walkdir::WalkDir::new(at) {
        let entry = entry.unwrap();
        if entry.file_type().is_file()
            && fs::read(entry.path())
                .unwrap()
                .windows(canary.len())
                .any(|w| w == canary.as_bytes())
        {
            let path = entry.path().strip_prefix(at).unwrap();
            found.push(path.to_str().unwrap().to_owned());
        }
    }
    found
}

fn private(c: &Computer) -> Vec<String> {
    let files = c.on(|| c.context().private_files().unwrap());
    files.paths.into_iter().map(|p| p.path).collect()
}

fn keep(c: &Computer, path: &str) -> usize {
    c.on(|| c.context().make_private(Path::new(path)).unwrap())
}

fn talk(c: &Computer) -> Vec<String> {
    let news = c.on(|| c.context().talk().unwrap().unwrap());
    news.private.into_iter().map(|p| p.path).collect()
}

#[test]
#[serial]
fn a_file_that_looks_private_gets_into_no_save() {
    let f = Fixture::new(&[("a", "one"), (".env", "KEY=CANARY-START")]);
    let saved = |c: &Context| c.list(None).unwrap();
    assert_eq!(saved(&f.owner()), ["a"]);
    // Whatever makes a save: a person, undo keeping unsaved edits, combining.
    f.write(
        "keys/server.pem",
        "-----BEGIN PRIVATE KEY-----\nCANARY-LATER\n",
    );
    f.write("a", "two");
    let result = f.owner().save("two").unwrap();
    assert_eq!(result.private, ["keys/server.pem"]);
    assert_eq!(result.changed, 1);
    f.write("a", "three");
    f.write("b.env", "KEY=CANARY-UNDO");
    f.owner().undo().unwrap();
    f.owner().undo().unwrap();
    f.owner().redo().unwrap();
    f.grant(".");
    let work = f.work("task");
    assert!(!work.join(".env").exists() && !work.join("keys").exists());
    Fixture::write_at(&work, "c", "new");
    Fixture::write_at(&work, "mine.env", "KEY=CANARY-AGENT");
    let result = Context::discover(&work).unwrap().save("c").unwrap();
    assert_eq!(result.private, ["mine.env"]);
    f.owner().combine("task").unwrap();
    assert_eq!(saved(&f.owner()), ["a", "c"]);
    assert_eq!(f.owner().status().unwrap(), []);
    f.owner().verify().unwrap();
    assert_eq!(holding(&f.store, "CANARY-"), [""; 0]);
    assert_eq!(
        fs::read_to_string(f.root.join(".env")).unwrap(),
        "KEY=CANARY-START"
    );
    assert_eq!(
        fs::read_to_string(f.root.join("b.env")).unwrap(),
        "KEY=CANARY-UNDO"
    );
    // The backup says nothing of it either.
    let backup = f.temp.path().join("copy.ntvb");
    f.owner().backup(&backup).unwrap();
    assert!(!String::from_utf8_lossy(&fs::read(&backup).unwrap()).contains("CANARY-"));
}

#[test]
#[serial]
fn naming_a_private_file_in_a_save_is_refused_until_its_owner_shares_it() {
    let f = Fixture::new(&[("a", "one"), (".env", "KEY=CANARY-SHARED")]);
    let only = |path: &str| ntv_core::SaveEvidence {
        paths: vec![path.into()],
        ..Default::default()
    };
    let error = f.owner().save_with("env", only(".env")).unwrap_err();
    assert!(
        error.to_string().contains("ntv private .env --remove"),
        "{error}"
    );
    f.owner().make_shared(Path::new(".env")).unwrap();
    f.owner().save_with("env", only(".env")).unwrap();
    assert_eq!(
        f.owner().read(Path::new(".env")).unwrap(),
        b"KEY=CANARY-SHARED"
    );
    let files = f.owner().private_files().unwrap();
    // Decided, so it is not brought up again.
    assert_eq!((files.paths.len(), files.saved.len()), (0, 0));
}

#[test]
#[serial]
fn a_saved_file_made_private_leaves_the_project_and_stays_on_the_disk() {
    let f = Fixture::new(&[("a", "one"), ("local.cfg", "pw=CANARY-SAVED")]);
    f.grant(".");
    f.write("a", "two");
    Fixture::save(&f.root, "two");
    let before = f.work("before");
    assert!(before.join("local.cfg").exists());
    assert_eq!(f.owner().make_private(Path::new("local.cfg")).unwrap(), 1);
    let on_disk = || fs::read_to_string(f.root.join("local.cfg")).unwrap();
    assert_eq!(on_disk(), "pw=CANARY-SAVED");
    assert!(f.owner().read(Path::new("local.cfg")).is_err());
    assert_eq!(f.owner().status().unwrap(), []);
    // Undo takes back the save before it, and does not bring the file back.
    f.owner().undo().unwrap();
    assert_eq!(fs::read_to_string(f.root.join("a")).unwrap(), "one");
    f.owner().redo().unwrap();
    assert!(f.owner().read(Path::new("local.cfg")).is_err());
    assert_eq!(on_disk(), "pw=CANARY-SAVED");
    // The owner has it in history; an agent does not, although it was
    // allowed to read everything when it was saved.
    let old = f.owner().read_at(Path::new("local.cfg"), "1");
    assert_eq!(old.unwrap(), b"pw=CANARY-SAVED");
    let agent = Context::discover(&f.work("after")).unwrap();
    assert!(agent.read_at(Path::new("local.cfg"), "1").is_err());
    assert!(agent.search("CANARY").unwrap().is_empty());
    // Work from before still has it. It does not come back with that work.
    Fixture::write_at(&before, "b", "new");
    Fixture::save(&before, "b");
    f.owner().combine("before").unwrap();
    assert!(f.owner().read(Path::new("local.cfg")).is_err());
    assert_eq!(on_disk(), "pw=CANARY-SAVED");
    f.owner().verify().unwrap();
    // And back into the project, when its owner says so.
    f.owner().make_shared(Path::new("local.cfg")).unwrap();
    Fixture::save(&f.root, "with it");
    assert_eq!(
        f.owner().read(Path::new("local.cfg")).unwrap(),
        b"pw=CANARY-SAVED"
    );
    f.owner().verify().unwrap();
}

#[test]
#[serial]
fn only_the_owner_decides_and_only_about_what_is_there() {
    let f = Fixture::new(&[("a", "one"), ("dir/local.cfg", "x")]);
    f.grant(".");
    let agent = f.work("task");
    let c = || Context::discover(&agent).unwrap();
    assert!(matches!(c().private_files(), Err(Error::OwnerOnly)));
    assert!(matches!(
        c().make_private(Path::new("a")),
        Err(Error::OwnerOnly)
    ));
    assert!(matches!(
        c().make_shared(Path::new(".env")),
        Err(Error::OwnerOnly)
    ));
    let no = |r: ntv_core::Result<()>| r.unwrap_err().to_string();
    assert!(no(f.owner().make_private(Path::new("tpyo")).map(|_| ())).contains("there is no tpyo"));
    assert!(no(f.owner().make_shared(Path::new("a"))).contains("a is not private"));
    f.owner().make_private(Path::new("dir")).unwrap();
    let why = no(f.owner().make_shared(Path::new("dir/local.cfg")));
    assert!(why.contains("ntv private dir --remove"), "{why}");
    // A file for later, or one that only an agent has.
    f.owner().make_shared(Path::new("test/fake.env")).unwrap();
    f.write("test/fake.env", "KEY=not-a-secret");
    assert_eq!(f.owner().save("fake").unwrap().private, [""; 0]);
}

#[test]
#[serial]
fn everybody_has_their_own() {
    let w = World::both();
    w.a.write(".env", "KEY=CANARY-ANN");
    w.a.edit("readme", "three\n");
    assert_eq!(talk(&w.a), [""; 0]);
    w.a.sync().unwrap();
    assert_eq!(talk(&w.b), [".env"]);
    assert_eq!(talk(&w.b), [""; 0], "told once");
    w.b.sync().unwrap();
    let files = w.b.on(|| w.b.context().private_files().unwrap());
    assert!(!files.paths[0].here);
    // Nothing of A's file is anywhere but where A put it.
    let world = w.temp.path();
    assert_eq!(holding(world, "CANARY-ANN"), ["a/project/.env"]);
    w.b.write(".env", "KEY=CANARY-BEN");
    w.b.edit("readme", "four\n");
    w.b.sync().unwrap();
    w.a.sync().unwrap();
    assert_eq!(holding(world, "CANARY-BEN"), ["b/project/.env"]);
    assert_eq!(w.a.read(".env"), "KEY=CANARY-ANN");
    assert_eq!(w.a.line(), w.b.line());
}

#[test]
#[serial]
fn a_saved_file_made_private_stays_on_the_other_computer_too() {
    let w = World::with(&["local.cfg"]);
    w.a.sync_with(w.to()).unwrap();
    w.get().unwrap();
    assert_eq!(keep(&w.a, "local.cfg"), 1);
    talk(&w.a);
    w.a.sync().unwrap();
    // Still saved there, so it is private with the save that ends that.
    assert_eq!(talk(&w.b), [""; 0]);
    assert_eq!(private(&w.b), [""; 0]);
    let report = w.b.sync().unwrap();
    assert_eq!(report.now_private, ["local.cfg"]);
    assert_eq!(private(&w.b), ["local.cfg"]);
    assert_eq!(w.b.read("local.cfg"), "text\n");
    w.b.write("local.cfg", "mine\n");
    w.same_project();
    // B's undo does not bring it back either.
    w.b.edit("readme", "two\n");
    w.b.on(|| w.b.context().undo().unwrap());
    assert!(w.b.on(|| w.b.context().undo()).is_err());
    assert_eq!(w.b.read("local.cfg"), "mine\n");
}

#[test]
#[serial]
fn changed_there_while_it_became_private_here() {
    let w = World::with(&["local.cfg"]);
    w.a.sync_with(w.to()).unwrap();
    w.get().unwrap();
    w.b.edit("local.cfg", "changed by B\n");
    keep(&w.a, "local.cfg");
    talk(&w.a);
    w.a.sync().unwrap();
    talk(&w.b);
    // No question asked: it is not in the project, and B has what B wrote.
    let report = w.b.sync().unwrap();
    assert_eq!(report.now_private, ["local.cfg"]);
    assert_eq!(w.b.read("local.cfg"), "changed by B\n");
    w.a.sync().unwrap();
    assert_eq!(w.a.read("local.cfg"), "text\n");
    w.same_project();
}

#[test]
#[serial]
fn one_person_cannot_make_anothers_file_public() {
    let w = World::both();
    w.a.write("notes.txt", "CANARY-ANN");
    w.b.write("notes.txt", "CANARY-BEN");
    keep(&w.a, "notes.txt");
    talk(&w.a);
    assert_eq!(talk(&w.b), ["notes.txt"]);
    // A shares A's own. B's stays private, and is in the way until B says
    // what to do with it.
    w.a.on(|| w.a.context().make_shared(Path::new("notes.txt")).unwrap());
    talk(&w.a);
    w.a.save("notes");
    w.a.sync().unwrap();
    talk(&w.b);
    assert_eq!(private(&w.b), ["notes.txt"]);
    let error = w.b.sync().unwrap_err();
    assert!(
        matches!(&error, Error::SyncUnsaved(p) if p == &["notes.txt"]),
        "{error}"
    );
    assert_eq!(
        holding(w.temp.path(), "CANARY-BEN"),
        ["b/project/notes.txt"]
    );
    fs::rename(w.b.root.join("notes.txt"), w.b.root.join("mine.env")).unwrap();
    w.b.sync().unwrap();
    assert_eq!(w.b.read("notes.txt"), "CANARY-ANN");
    w.b.edit("readme", "three\n");
    w.b.sync().unwrap();
    assert_eq!(holding(w.temp.path(), "CANARY-BEN"), ["b/project/mine.env"]);
}

/// Fails when `canary` is anywhere in the history of `f`.
fn never_saved(f: &Fixture, canary: &str) {
    for at in [&f.store, &f.temp.path().join("data")] {
        assert_eq!(holding(at, canary), [""; 0]);
    }
}

#[test]
#[serial]
fn a_private_file_is_no_evidence() {
    let f = Fixture::new(&[("a", "one"), (".env", "KEY=CANARY-1234")]);
    f.write("notes", "CANARY-1234");
    keep_here(&f, "notes");
    f.write("a", "two");
    let outside = f.temp.path().join("id_rsa");
    fs::write(&outside, "CANARY-1234").unwrap();
    fs::hard_link(f.root.join("notes"), f.temp.path().join("linked")).unwrap();
    let attach = |file: &Path| {
        let evidence = SaveEvidence {
            files: vec![file.to_path_buf()],
            ..SaveEvidence::default()
        };
        f.owner().save_with("with a file", evidence)
    };
    for file in [
        Path::new(".env"),
        Path::new("notes"),
        &outside,
        &f.temp.path().join("linked"),
    ] {
        let why = attach(file).unwrap_err().to_string();
        assert!(
            why.contains("is private, so it cannot be attached"),
            "{why}"
        );
    }
    never_saved(&f, "CANARY-1234");
    // An agent's own is refused too, and the owner's is not talked about.
    f.grant(".");
    let work = f.work("w");
    fs::write(work.join("kim.env"), "KEY=CANARY-KIM").unwrap();
    for (file, private) in [("kim.env", true), ("notes", false)] {
        let evidence = SaveEvidence {
            files: vec![file.into()],
            ..SaveEvidence::default()
        };
        let mut c = Context::discover_mutation(&work).unwrap();
        let why = c.save_with("mine", evidence).unwrap_err().to_string();
        assert_eq!(why.contains("private"), private, "{why}");
    }
    assert_eq!(holding(&f.store, "CANARY-KIM"), [""; 0]);
    // The owner decides otherwise.
    f.owner().make_shared(Path::new("notes")).unwrap();
    attach(Path::new("notes")).unwrap();
}

fn keep_here(f: &Fixture, path: &str) {
    f.owner().make_private(Path::new(path)).unwrap();
}

#[test]
#[serial]
fn a_private_file_stays_private_under_another_name() {
    let f = Fixture::new(&[("a", "one"), (".env", "KEY=CANARY-1")]);
    f.write("notes", "CANARY-1");
    f.write("secret stuff/x", "CANARY-1");
    f.write("secret stuff/deep/y", "CANARY-1");
    keep_here(&f, "notes");
    keep_here(&f, "secret stuff");
    let mv = |from: &str, to: &str| fs::rename(f.root.join(from), f.root.join(to)).unwrap();
    let save = |intent: &str| f.owner().save(intent).unwrap().private;
    // `.env` was there when the project began.
    mv(".env", "settings.txt");
    assert_eq!(save("one renamed"), ["settings.txt"]);
    mv("notes", "public notes");
    mv("secret stuff", "public stuff");
    assert_eq!(f.owner().status().unwrap(), []);
    assert_eq!(
        save("renamed"),
        ["public notes", "public stuff/deep/y", "public stuff/x"]
    );
    // Once more, and by a second name for the same file.
    mv("public notes", "notes again");
    fs::hard_link(f.root.join("settings.txt"), f.root.join("linked")).unwrap();
    assert_eq!(save("again"), ["linked", "notes again"]);
    // Both new at the same time.
    f.write("new.env", "KEY=CANARY-1");
    fs::hard_link(f.root.join("new.env"), f.root.join("new.txt")).unwrap();
    assert_eq!(save("both new"), ["new.env", "new.txt"]);
    never_saved(&f, "CANARY-1");
    f.owner().verify().unwrap();
    // Not a rename: another file at the old name, or one with that content.
    f.write("ordinary", "one");
    assert_eq!(save("ordinary"), [""; 0]);
    // Who shares it shares it, whatever it is called later.
    f.owner().make_shared(Path::new("notes again")).unwrap();
    assert_eq!(save("shared"), [""; 0]);
    mv("notes again", "readme");
    assert_eq!(save("shared, renamed"), [""; 0]);
    assert_eq!(f.owner().list(None).unwrap(), ["a", "ordinary", "readme"]);
}

#[test]
#[serial]
fn a_folder_called_env_is_private_as_a_whole() {
    let f = Fixture::new(&[("a", "one"), (".env/token", "CANARY-1"), (".env/x/y", "1")]);
    let paths = f.owner().private_files().unwrap().paths;
    assert_eq!(paths.len(), 1);
    assert_eq!((paths[0].path.as_str(), paths[0].here), (".env", true));
    f.write(".env/new", "CANARY-1");
    f.write("a", "two");
    assert_eq!(f.owner().save("more").unwrap().private, [""; 0]);
    never_saved(&f, "CANARY-1");
}

#[test]
#[serial]
fn a_check_that_was_killed_leaves_nothing_for_long() {
    let f = Fixture::new(&[("a", "one"), (".env", "KEY=CANARY-1234")]);
    let cache = f.temp.path().join("cache");
    unsafe { std::env::set_var("XDG_CACHE_HOME", &cache) };
    let shell = |script: &str| Some(vec!["sh".to_owned(), "-c".into(), script.into()]);
    f.owner().set_check(shell("true")).unwrap();
    f.owner().check_saved(true, true).unwrap();
    // What a run that is killed leaves: the copy, and the note of it.
    let folder = fs::read_dir(cache.join("ntv")).unwrap().flatten();
    let folder = folder.map(|e| e.path()).find(|p| p.is_dir()).unwrap();
    fs::write(folder.join(".env"), "KEY=CANARY-1234").unwrap();
    let notes = folder.with_extension("json");
    let text = fs::read_to_string(&notes).unwrap();
    assert!(text.contains(r#""lent":[]"#), "{text}");
    let text = text.replace(r#""lent":[]"#, r#""lent":[".env"]"#);
    fs::write(&notes, text).unwrap();
    f.owner().clear_stopped_runs();
    assert_eq!(holding(&cache, "CANARY-"), [""; 0]);
    assert!(folder.join("a").exists());
    unsafe { std::env::remove_var("XDG_CACHE_HOME") };
}

#[test]
#[serial]
fn a_check_has_this_computers_private_files_while_it_runs() {
    let f = Fixture::new(&[("a", "one"), (".env", "KEY=CANARY-1234")]);
    fs::set_permissions(f.root.join(".env"), fs::Permissions::from_mode(0o644)).unwrap();
    let cache = f.temp.path().join("cache");
    unsafe { std::env::set_var("XDG_CACHE_HOME", &cache) };
    let shell = |script: &str| Some(vec!["sh".to_owned(), "-c".into(), script.into()]);
    f.owner()
        .set_check(shell("stat -c %a .env; cat .env; test -e other.env"))
        .unwrap();
    let check = f.owner().check_saved(true, true).unwrap().unwrap();
    // What it printed is told without the password.
    assert_eq!(check.output, "600\nKEY=***");
    assert_eq!(check.works, Some(false));
    assert_eq!(holding(&cache, "CANARY-"), [""; 0]);
    assert_eq!(holding(&f.temp.path().join("data"), "CANARY-"), [""; 0]);
    f.write("other.env", "x");
    let check = f.owner().check_saved(false, true).unwrap().unwrap();
    assert_eq!(check.works, Some(true));
    // One that the command changed is this run's own.
    f.owner().set_check(shell("echo changed > .env")).unwrap();
    f.owner().check_saved(true, true).unwrap();
    assert_eq!(
        fs::read_to_string(f.root.join(".env")).unwrap(),
        "KEY=CANARY-1234"
    );
    unsafe { std::env::remove_var("XDG_CACHE_HOME") };
}

#[test]
#[serial]
fn ignoring_what_was_saved_ends_it_for_everybody_and_deletes_nothing() {
    let w = World::with(&["build/out", "build/log"]);
    w.a.sync_with(w.to()).unwrap();
    w.get().unwrap();
    let count =
        w.a.on(|| w.a.context().ignore(Path::new("build"), false).unwrap());
    assert_eq!(count, 2);
    assert_eq!(w.a.read("build/out"), "text\n");
    w.a.sync().unwrap();
    let report = w.b.sync().unwrap();
    assert_eq!(intents(&report.received), ["stop saving build"]);
    assert_eq!(report.now_ignored, ["build/log", "build/out"]);
    assert_eq!(w.b.read("build/out"), "text\n");
    w.same();
    // Not a step of undo: there is nothing it could take back.
    w.a.edit("readme", "three\n");
    w.a.on(|| w.a.context().undo().unwrap());
    assert!(w.a.on(|| w.a.context().undo()).is_err());
    // Ended only until somebody wants it again.
    w.a.ignore("build", true);
    assert_eq!(w.a.on(|| w.a.context().status().unwrap()).len(), 2);
    w.a.save("build after all");
    w.a.sync().unwrap();
    w.b.sync().unwrap();
    w.same();
}

#[test]
#[serial]
fn ignoring_waits_for_work_that_added_files_there() {
    let f = Fixture::new(&[("a", "one"), ("build/out", "x")]);
    f.grant(".");
    let work = f.work("task");
    Fixture::write_at(&work, "build/by-hand", "kept");
    Fixture::save(&work, "by hand");
    let ignore = || f.owner().ignore(Path::new("build"), false);
    assert!(matches!(ignore(), Err(Error::IgnoreCoversSaved)));
    assert_eq!(f.owner().list(None).unwrap().len(), 2);
    f.owner().combine("task").unwrap();
    assert_eq!(ignore().unwrap(), 2);
    assert_eq!(f.owner().status().unwrap(), []);
    f.owner().verify().unwrap();
}
