//! `ntv check`: whether the project works, and what goes in only if it does.
mod common;
use common::Fixture;
use ntv_core::{Context, Error, Fit, ProjectCheck, Verdict};
use serial_test::serial;
use std::fs;
use std::path::{Path, PathBuf};

/// The check of these projects: `word` holds a word that `list` has.
const CHECK: &str = "echo tried >> ../runs; grep -qx \"$(cat word)\" list || { echo no $(cat word) in the list; exit 3; }";

fn project() -> Fixture {
    let f = Fixture::new(&[("word", "one\n"), ("list", "one\ntwo\n"), ("own/x", "x\n")]);
    unsafe { std::env::set_var("XDG_CACHE_HOME", f.temp.path().join("cache")) };
    set(&f, CHECK);
    f
}

fn set(f: &Fixture, script: &str) {
    let command = ["sh", "-c", script].map(str::to_owned).to_vec();
    f.owner().set_check(Some(command)).unwrap();
}

/// How often the command ran.
fn runs(f: &Fixture) -> usize {
    let log = f.temp.path().join("cache/ntv/runs");
    fs::read_to_string(log).map_or(0, |log| log.lines().count())
}

fn checked(f: &Fixture) -> ProjectCheck {
    f.owner().check_saved(false, true).unwrap().unwrap()
}

fn edit(f: &Fixture, path: &str, text: &str) {
    f.write(path, text);
    Fixture::save(&f.root, &format!("{path}: {}", text.trim()));
}

fn tried(f: &Fixture, name: &str) -> Verdict<Fit> {
    let together = f.owner().work_to_try(name).unwrap().unwrap();
    f.owner().check_with_work(&together, true).unwrap()
}

fn broken(verdict: Verdict<Fit>) -> ProjectCheck {
    match verdict {
        Verdict::Breaks(check) => check,
        other => panic!("{other:?}"),
    }
}

fn status(work: &Path) -> Option<String> {
    let notice = Context::discover(work).unwrap().review_notice().unwrap();
    notice.map(|n| n.note)
}

/// Kim's work renames the word in the list; Lee's, begun at the same time,
/// uses the old one. Each works, and they touch different files.
fn two_agents() -> (Fixture, PathBuf, PathBuf) {
    let f = project();
    f.grant(".");
    let (kim, lee) = (f.work("kim"), f.work("lee"));
    Fixture::write_at(&kim, "list", "one\nzwei\n");
    Fixture::save(&kim, "zwei, not two");
    Fixture::write_at(&lee, "word", "two\n");
    Fixture::save(&lee, "say two");
    (f, kim, lee)
}

#[test]
#[serial]
fn it_says_which_save_broke_the_project() {
    let f = project();
    let known = f.owner().check_known().unwrap().unwrap();
    assert_eq!((known.works, runs(&f)), (None, 0), "status runs nothing");
    assert_eq!(checked(&f).works, Some(true));
    edit(&f, "word", "two\n");
    edit(&f, "word", "three\n");
    edit(&f, "own/x", "y\n");
    let check = checked(&f);
    assert_eq!(check.works, Some(false));
    assert_eq!(check.ending, "exit 3");
    assert_eq!(check.output, "no three in the list");
    // "two" was never tried, so it is one of these three.
    assert_eq!(check.worked_at.unwrap().number, 1);
    let since: Vec<_> = check.since.iter().map(|s| s.intent.as_str()).collect();
    assert_eq!(since, ["word: two", "word: three", "own/x: y"]);
    assert_eq!(check.since_count, 3);
    // A success is known from then on, also when the files come back.
    edit(&f, "word", "one\n");
    edit(&f, "own/x", "x\n");
    let before = runs(&f);
    assert_eq!(checked(&f).works, Some(true));
    assert_eq!(runs(&f), before);
    f.owner().check_saved(true, true).unwrap();
    assert_eq!(runs(&f), before + 1, "asked for by a person, it is run");
    assert_eq!(f.owner().status().unwrap(), []);
    // Unsaved edits are not tried.
    f.write("word", "four\n");
    assert_eq!(checked(&f).works, Some(true));
}

#[test]
#[serial]
fn a_success_counts_only_where_nothing_else_changed() {
    let f = project();
    const MODE: &str = "NTV_TEST_BUILD_MODE";
    unsafe { std::env::set_var(MODE, "full") };
    set(
        &f,
        "echo tried >> ../runs; [ $NTV_TEST_BUILD_MODE = full ] && grep -q open .env",
    );
    f.write(".env", "door=open\n");
    assert_eq!(checked(&f).works, Some(true));
    assert_eq!((checked(&f).works, runs(&f)), (Some(true), 1));
    unsafe { std::env::set_var(MODE, "small") };
    assert_eq!((checked(&f).works, runs(&f)), (Some(false), 2));
    unsafe { std::env::set_var(MODE, "full") };
    assert_eq!((checked(&f).works, runs(&f)), (Some(true), 3));
    unsafe { std::env::remove_var("OLDPWD") };
    assert_eq!((checked(&f).works, runs(&f)), (Some(true), 3));
    // This person's own file counts as well.
    f.write(".env", "door=shut\n");
    assert_eq!((checked(&f).works, runs(&f)), (Some(false), 4));
    unsafe { std::env::remove_var(MODE) };
}

#[test]
#[serial]
fn a_command_that_cannot_run_says_nothing_about_the_files() {
    let f = project();
    for script in ["exit 127", "kill -INT $$"] {
        set(&f, script);
        let error = f.owner().check_saved(true, true).unwrap_err();
        assert!(error.to_string().contains("could not be tried"), "{error}");
        assert_eq!(f.owner().check_known().unwrap().unwrap().works, None);
    }
    f.owner().set_check(Some(vec!["./missing".into()])).unwrap();
    let error = f.owner().check_saved(true, true).unwrap_err();
    assert!(
        error.to_string().contains("cannot run ./missing"),
        "{error}"
    );
    // Off: no command, no folder.
    f.owner().set_check(None).unwrap();
    assert!(f.owner().check_saved(true, true).unwrap().is_none());
    assert!(f.owner().check_known().unwrap().is_none());
    let left = fs::read_dir(f.temp.path().join("cache/ntv")).unwrap();
    let left: Vec<_> = left.map(|e| e.unwrap().file_name()).collect();
    assert!(
        left.iter()
            .all(|n| !n.to_str().unwrap().starts_with("check-")),
        "{left:?}"
    );
}

#[test]
#[serial]
fn the_folder_keeps_what_a_build_made_and_nothing_of_other_saves() {
    let f = project();
    set(&f, "test ! -e built || echo again; ls; touch built; exit 1");
    let list = |check: ProjectCheck| check.output.replace('\n', " ");
    assert_eq!(list(checked(&f)), "list own word");
    f.write("more", "x");
    fs::remove_file(f.root.join("own/x")).unwrap();
    Fixture::save(&f.root, "more, less");
    let second = list(checked(&f));
    assert!(
        second.starts_with("again built list more") && second.ends_with("word"),
        "{second}"
    );
    // A file that the command changed is as saved the next time.
    set(&f, "cat word; echo changed > word; exit 1");
    f.owner().check_saved(true, true).unwrap();
    assert_eq!(
        f.owner().check_saved(true, true).unwrap().unwrap().output,
        "one"
    );
}

#[test]
#[serial]
fn one_check_at_a_time() {
    let f = project();
    set(&f, "sleep 2");
    let root = f.root.clone();
    let first = std::thread::spawn(move || {
        Context::discover(&root)
            .unwrap()
            .check_saved(true, true)
            .unwrap()
            .unwrap()
    });
    std::thread::sleep(std::time::Duration::from_millis(700));
    assert!(matches!(
        f.owner().check_saved(true, false),
        Err(Error::Busy)
    ));
    // The history is free meanwhile.
    edit(&f, "word", "two\n");
    let second = f.owner().check_saved(true, true).unwrap().unwrap();
    let first = first.join().unwrap();
    assert_eq!((first.save.number, second.save.number), (1, 2));
}

#[test]
#[serial]
fn work_that_breaks_the_project_goes_back_with_what_it_does_not_fit() {
    let (f, _, lee) = two_agents();
    let Verdict::Works(fit, _) = tried(&f, "kim") else {
        panic!("kim's work alone works");
    };
    let mut owner = f.owner();
    owner.combine_only(fit);
    owner.combine("kim").unwrap();
    let before = f.owner().list(None).unwrap();
    let check = broken(tried(&f, "lee"));
    assert_eq!(check.output, "no two in the list");
    let since: Vec<_> = check.since.iter().map(|s| s.intent.as_str()).collect();
    assert_eq!(since, ["combine kim: kim"]);
    let kept = f.owner().keep_out("lee", &check).unwrap();
    assert!(kept.conflicts.is_empty() && kept.output_shown);
    // The project is as it was; Lee has both changes, and knows why.
    assert_eq!(f.owner().list(None).unwrap(), before);
    assert_eq!(fs::read_to_string(f.root.join("word")).unwrap(), "one\n");
    let read = |path: &str| fs::read_to_string(lee.join(path)).unwrap();
    assert_eq!(
        (read("word"), read("list")),
        ("two\n".into(), "one\nzwei\n".into())
    );
    let note = status(&lee).unwrap();
    for part in [
        "combine kim: kim",
        "no two in the list",
        "ntv say",
        "exit 3",
    ] {
        assert!(note.contains(part), "{part}: {note}");
    }
    // Fixed without undoing what Kim did.
    Fixture::write_at(&lee, "word", "zwei\n");
    Fixture::save(&lee, "say zwei");
    assert_eq!(status(&lee), None);
    let Verdict::Works(fit, _) = tried(&f, "lee") else {
        panic!("it fits now");
    };
    let mut owner = f.owner();
    owner.combine_only(fit);
    owner.combine("lee").unwrap();
    assert_eq!(checked(&f).works, Some(true));
    f.owner().verify().unwrap();
}

#[test]
#[serial]
fn only_what_was_tried_goes_in() {
    let (f, kim, _) = two_agents();
    let Verdict::Works(fit, _) = tried(&f, "kim") else {
        panic!();
    };
    // Kim saves once more before it went in.
    Fixture::write_at(&kim, "list", "nothing\n");
    Fixture::save(&kim, "changed since");
    let mut owner = f.owner();
    owner.combine_only(fit);
    assert!(matches!(owner.combine("kim"), Err(Error::StaleView)));
    assert_eq!(
        fs::read_to_string(f.root.join("list")).unwrap(),
        "one\ntwo\n"
    );
    // The same when the project went on.
    let Verdict::Works(fit, _) = tried(&f, "lee") else {
        panic!();
    };
    edit(&f, "list", "one\n");
    let mut owner = f.owner();
    owner.combine_only(fit);
    assert!(matches!(owner.combine("lee"), Err(Error::StaleView)));
}

#[test]
#[serial]
fn nobody_is_blamed_for_a_project_that_was_broken_before() {
    let (f, _, _) = two_agents();
    edit(&f, "own/x", "y\n");
    edit(&f, "word", "three\n");
    assert!(matches!(tried(&f, "kim"), Verdict::BrokenBefore(..)));
}

#[test]
#[serial]
fn an_agent_learns_nothing_about_files_it_may_not_see() {
    let f = project();
    // Lee may see the word, and not the list.
    f.grant("word");
    let lee = f.work("lee");
    Fixture::write_at(&lee, "word", "two\n");
    Fixture::save(&lee, "say two");
    edit(&f, "list", "one\nCANARY-LIST\n");
    set(&f, "cat list; exec grep -qx \"$(cat word)\" list");
    let check = broken(tried(&f, "lee"));
    assert!(check.output.contains("CANARY-LIST"), "the owner sees it");
    let kept = f.owner().keep_out("lee", &check).unwrap();
    assert!(!kept.output_shown);
    let note = status(&lee).unwrap();
    for hidden in ["CANARY", "list", "grep", "exit"] {
        assert!(!note.contains(hidden), "{hidden}: {note}");
    }
    assert!(note.contains("ntv say"), "{note}");
    // Nor that there is a check at all.
    let c = Context::discover(&lee).unwrap();
    assert!(c.check_command().unwrap().is_none() && c.check_known().unwrap().is_none());
    assert!(matches!(c.check_saved(true, true), Err(Error::OwnerOnly)));
    assert!(matches!(c.set_check(None), Err(Error::OwnerOnly)));
}

#[test]
#[serial]
fn unsaved_edits_that_overlap_become_the_agents_decision() {
    let (f, _, lee) = two_agents();
    f.owner().combine("kim").unwrap();
    let check = broken(tried(&f, "lee"));
    Fixture::write_at(&lee, "list", "one\nunsaved\n");
    let kept = f.owner().keep_out("lee", &check).unwrap();
    assert_eq!(kept.conflicts, ["list"]);
    assert_eq!(
        fs::read_to_string(f.root.join("list")).unwrap(),
        "one\nzwei\n"
    );
    f.owner().verify().unwrap();
}

#[test]
#[serial]
fn a_cache_inside_the_project_is_refused() {
    let f = project();
    unsafe { std::env::set_var("XDG_CACHE_HOME", f.root.join("cache")) };
    let error = f.owner().check_saved(true, true).unwrap_err();
    assert!(
        error.to_string().contains("is inside this project"),
        "{error}"
    );
}
