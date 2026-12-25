//! People on their own computers with one project: names, the conversation,
//! the check they share, and what goes to the others when.
mod common;
#[path = "common/two_computers.rs"]
mod two_computers;
use ntv_core::{Error, SyncOptions, SyncReport, SyncSend, TeamNews, Verdict, sync_get_as};
use serial_test::serial;
use std::fs;
use two_computers::*;

/// Ben has Ann's project. The project is an `answer` and whether it is right.
fn team() -> World {
    let w = World::with(&["shop", "test"]);
    w.a.edit("shop", LINES);
    w.a.sync_with(w.to()).unwrap();
    get(&w, &w.b, "ben");
    w
}

const LINES: &str = "1\n2\n3\n4\n5\n6\n7\n8\n9\n";

fn get(w: &World, c: &Computer, name: &str) {
    c.on(|| sync_get_as(&w.place(), &c.root, Some(name)).unwrap());
}

fn talk(c: &Computer) -> TeamNews {
    c.on(|| c.context().talk().unwrap().unwrap())
}

fn say(c: &Computer, text: &str) {
    c.on(|| c.context().say(text).unwrap());
}

/// `who: text`, or `who with person: text`.
fn heard(c: &Computer) -> Vec<String> {
    let (messages, _) = c.on(|| c.context().conversation().unwrap());
    let line = |m: ntv_core::Message| match m.with {
        Some(person) => format!("{} with {person}: {}", m.by, m.text),
        None => format!("{}: {}", m.by, m.text),
    };
    messages.into_iter().map(line).collect()
}

fn owner(c: &Computer) -> String {
    c.on(|| c.context().view.principal.clone())
}

fn send(c: &Computer, send: SyncSend) -> SyncReport {
    let options = SyncOptions {
        send,
        ..SyncOptions::default()
    };
    c.sync_with(options).unwrap()
}

fn check(c: &Computer, script: &str) {
    let command = ["sh", "-c", script].map(str::to_owned).to_vec();
    c.on(|| c.context().set_check(Some(command)).unwrap());
}

fn caches(w: &World) {
    unsafe { std::env::set_var("XDG_CACHE_HOME", w.temp.path().join("cache")) };
}

#[test]
#[serial]
fn each_has_a_name_and_every_save_and_word_carries_it() {
    let w = team();
    let ann = owner(&w.a);
    assert_eq!(owner(&w.b), "ben");
    say(&w.a, "Welcome.");
    assert_eq!(talk(&w.a).sent, 1);
    assert_eq!(talk(&w.b).received, 1);
    // An agent of Ben's says something too.
    w.b.on(|| {
        let c = w.b.context();
        let read = ntv_core::RuleEffect::Allow;
        let kind = ntv_core::PrincipalKind::Agent;
        c.share(std::path::Path::new("."), "kim", kind, read, true, true)
            .unwrap();
        let work = w.b.context().work("t", "kim", Some("t")).unwrap().path;
        ntv_core::Context::discover(&work)
            .unwrap()
            .say("On it.")
            .unwrap();
    });
    say(&w.b, "Thank you.");
    talk(&w.b);
    talk(&w.a);
    let all = [
        format!("{ann}: Welcome."),
        "kim with ben: On it.".into(),
        "ben: Thank you.".into(),
    ];
    assert_eq!(heard(&w.a), all);
    // On Ben's own computer it is just kim.
    assert_eq!(heard(&w.b)[1], "kim: On it.");
    // The agent hears what Ann says, too.
    w.b.edit("readme", "by ben\n");
    w.b.sync().unwrap();
    let report = w.a.sync().unwrap();
    assert_eq!(report.received[0].by, "ben");
    // Nothing is told twice.
    assert_eq!((talk(&w.a).received, talk(&w.b).received), (0, 0));
    assert_eq!((talk(&w.a).sent, talk(&w.b).sent), (0, 0));
    w.same();
}

#[test]
#[serial]
fn names_that_others_could_misread_are_refused() {
    let w = World::new();
    w.a.sync_with(w.to()).unwrap();
    for name in ["", "a b", "../x", "x\n", &"x".repeat(65)] {
        let got = w.b.on(|| sync_get_as(&w.place(), &w.b.root, Some(name)));
        assert!(got.is_err(), "{name:?}");
        assert!(!w.b.root.exists());
    }
}

#[test]
#[serial]
fn a_long_conversation_reaches_whoever_comes_late() {
    let w = World::new();
    w.a.sync_with(w.to()).unwrap();
    for i in 0..230 {
        say(&w.a, &format!("word {i}"));
        if i % 90 == 0 {
            talk(&w.a);
        }
    }
    talk(&w.a);
    get(&w, &w.b, "ben");
    say(&w.b, "from ben");
    let news = talk(&w.b);
    assert_eq!((news.received, news.sent), (230, 1));
    talk(&w.a);
    let texts = |c: &Computer| {
        let all = heard(c).into_iter();
        let mut all: Vec<_> = all
            .map(|m| m.split_once(": ").unwrap().1.to_owned())
            .collect();
        all.sort();
        all
    };
    assert_eq!(texts(&w.a).len(), 231);
    assert_eq!(texts(&w.a), texts(&w.b));
    w.a.on(|| w.a.context().verify().unwrap());
}

#[test]
#[serial]
fn a_folder_that_was_lost_gets_everything_again() {
    let w = team();
    say(&w.a, "one");
    talk(&w.a);
    talk(&w.b);
    fs::remove_dir_all(w.server.join("team")).unwrap();
    say(&w.b, "two");
    talk(&w.b);
    talk(&w.a);
    talk(&w.b);
    assert_eq!(heard(&w.a).len(), 2);
    assert_eq!(heard(&w.b).len(), 2);
    // A damaged file is not believed.
    let folder = w.server.join("team");
    let last = fs::read_dir(&folder)
        .unwrap()
        .map(|e| e.unwrap().path())
        .max()
        .unwrap();
    let text = fs::read_to_string(&last).unwrap().replace("two", "2wo");
    fs::write(&last, text).unwrap();
    // Those who have read it already do not look inside again.
    let c = w.computer("c");
    get(&w, &c, "cat");
    let error = c.on(|| c.context().talk()).unwrap_err();
    assert!(matches!(error, Error::SyncDamaged(_)), "{error}");
}

#[test]
#[serial]
fn one_check_for_all_run_only_where_somebody_asked_for_it() {
    let w = team();
    caches(&w);
    check(&w.a, "true");
    assert!(w.a.on(|| {
        w.a.context()
            .check_saved(true, true)
            .unwrap()
            .unwrap()
            .works
            .unwrap()
    }));
    talk(&w.a);
    // Ben is told of it. It does not run on Ben's computer before Ben says so.
    assert_eq!(talk(&w.b).check, None);
    let offered = w.b.on(|| w.b.context().check_offered().unwrap().unwrap());
    assert_eq!(
        (offered.by, offered.command[2].as_str()),
        (owner(&w.a), "true")
    );
    assert!(
        w.b.on(|| w.b.context().check_saved(true, true).unwrap())
            .is_none()
    );
    w.b.on(|| w.b.context().take_offered_check().unwrap().unwrap());
    assert!(
        w.b.on(|| w.b.context().check_saved(true, true).unwrap())
            .is_some()
    );
    // From then on a new one is the new one for both.
    check(&w.b, "test -e shop");
    talk(&w.b);
    let news = talk(&w.a).check.unwrap();
    assert_eq!(
        (news.by.as_str(), news.command[2].as_str()),
        ("ben", "test -e shop")
    );
    let command = w.a.on(|| w.a.context().check_command().unwrap().unwrap());
    assert_eq!(command[2], "test -e shop");
    // Off is for one's own computer.
    w.a.on(|| w.a.context().set_check(None).unwrap());
    talk(&w.a);
    assert_eq!(talk(&w.b).check, None);
    assert!(w.b.on(|| w.b.context().check_command().unwrap()).is_some());
}

#[test]
#[serial]
fn what_breaks_the_others_project_stays_here() {
    let w = team();
    caches(&w);
    check(&w.b, "! grep -q broken shop");
    w.a.edit("readme", "by ann\n");
    w.a.sync().unwrap();
    w.b.edit("shop", &LINES.replace('2', "broken"));
    let report = send(&w.b, SyncSend::None);
    assert_eq!(intents(&report.received), ["readme: by ann"]);
    assert_eq!((report.sent.len(), report.unsent), (0, 1));
    let verdict = w.b.on(|| w.b.context().check_to_send(true).unwrap());
    let Verdict::Breaks(told) = verdict else {
        panic!("{verdict:?}");
    };
    assert_eq!(told.works, Some(false));
    // Ben has both sides' changes to fix it with, and Ann has none of it.
    assert_eq!(w.b.read("readme"), "by ann\n");
    assert!(w.a.sync().unwrap().received.is_empty());
    w.b.edit("shop", &LINES.replace('2', "two"));
    send(&w.b, SyncSend::None);
    let verdict = w.b.on(|| w.b.context().check_to_send(true).unwrap());
    let Verdict::Works(save, _) = verdict else {
        panic!("{verdict:?}");
    };
    // A save made while the check ran does not go along untried.
    w.b.edit("readme", "untried\n");
    assert_eq!(send(&w.b, SyncSend::Through(save)).unsent, 3);
    let Verdict::Works(save, _) = w.b.on(|| w.b.context().check_to_send(true).unwrap()) else {
        panic!();
    };
    let report = send(&w.b, SyncSend::Through(save));
    assert_eq!((report.sent.len(), report.unsent), (3, 0));
    w.a.sync().unwrap();
    w.same();
    // If the others' project is broken anyway, waiting helps nobody.
    w.a.edit("shop", "broken\n");
    w.a.sync().unwrap();
    w.b.edit("readme", "more\n");
    send(&w.b, SyncSend::None);
    let verdict = w.b.on(|| w.b.context().check_to_send(true).unwrap());
    assert!(matches!(verdict, Verdict::BrokenBefore(..)), "{verdict:?}");
}

/// Both versions of `shop` are with Ben, who has then made one of them, and
/// everybody has that.
fn settled() -> World {
    let w = team();
    w.a.edit("shop", &LINES.replace('5', "five of ann"));
    w.a.sync().unwrap();
    w.b.edit("shop", &LINES.replace('5', "five of ben"));
    assert_eq!(w.b.sync().unwrap().both_versions, ["shop"]);
    w.b.edit("shop", &LINES.replace('5', "five of both"));
    assert!(!w.b.sync().unwrap().sent.is_empty());
    w.a.sync().unwrap();
    w.same();
    w
}

/// `c` has `paths` with both versions, and the others get nothing of it.
fn waits(c: &Computer, paths: &[&str]) {
    let report = c.sync().unwrap();
    assert_eq!(report.sent.len(), 0);
    assert_eq!(report.both_versions, paths);
    assert_eq!(c.sync_status().both_versions, paths);
}

#[test]
#[serial]
fn both_versions_that_come_back_wait_again() {
    let w = settled();
    let undo = |c: &Computer| c.on(|| c.context().undo().unwrap());
    // By an undo, on either computer.
    for c in [&w.b, &w.a] {
        undo(c);
        assert!(c.read("shop").contains("<<<<<<< ben: shop"));
        waits(c, &["shop"]);
        c.on(|| c.context().redo().unwrap());
        assert!(!c.sync().unwrap().sent.is_empty());
        w.a.sync().unwrap();
        w.b.sync().unwrap();
        w.same();
    }
    // Under another name, with other line endings, and with one end only.
    undo(&w.b);
    let text = w.b.read("shop");
    fs::rename(w.b.root.join("shop"), w.b.root.join("store")).unwrap();
    w.b.save("moved");
    waits(&w.b, &["store"]);
    w.b.edit("store", &text.replace('\n', "\r\n"));
    waits(&w.b, &["store"]);
    w.b.edit("store", &text.replacen("<<<<<<<", "", 1));
    waits(&w.b, &["store"]);
    w.b.edit("store", LINES);
    assert!(w.b.sync().unwrap().both_versions.is_empty());
    w.a.sync().unwrap();
    w.same();
    // A text about such marks is a text.
    let guide = "<<<<<<< HEAD\nmine\n=======\nyours\n>>>>>>> main\n";
    w.a.edit("guide", guide);
    assert_eq!(w.a.sync().unwrap().sent.len(), 1);
}

#[test]
#[serial]
fn others_do_not_begin_with_a_project_that_was_just_broken() {
    let w = World::with(&["shop"]);
    caches(&w);
    let verdict = |c: &Computer| c.on(|| c.context().check_to_send(true).unwrap());
    check(&w.a, "! grep -q broken shop");
    w.a.edit("shop", "broken\n");
    // It never worked here: whoever sets this up wants it there as it is.
    let first = SyncOptions {
        send: SyncSend::None,
        ..w.to()
    };
    assert_eq!(w.a.sync_with(first).unwrap().unsent, 2);
    let Verdict::BrokenBefore(_, told) = verdict(&w.a) else {
        panic!();
    };
    assert!(told.nobody_else);
    w.a.edit("shop", "works\n");
    assert!(matches!(verdict(&w.a), Verdict::Works(..)));
    w.a.edit("shop", "broken again\n");
    let Verdict::Breaks(told) = verdict(&w.a) else {
        panic!();
    };
    assert_eq!(told.worked_at.unwrap().intent, "shop: works");
    // The place is known: the save that repairs it goes there.
    w.a.edit("shop", "repaired\n");
    let Verdict::Works(save, _) = verdict(&w.a) else {
        panic!();
    };
    assert_eq!(send(&w.a, SyncSend::Through(save)).unsent, 0);
}

#[test]
#[serial]
fn the_same_lines_changed_by_two_get_both_versions_and_wait_for_one() {
    let w = team();
    w.a.edit("shop", &LINES.replace('5', "five of ann"));
    w.a.sync().unwrap();
    w.b.edit(
        "shop",
        &LINES.replace('5', "five of ben").replace('9', "nine"),
    );
    let report = w.b.sync().unwrap();
    assert_eq!(report.both_versions, ["shop"]);
    assert_eq!((report.sent.len(), report.merged.len()), (0, 0));
    let ann = owner(&w.a);
    let text = w.b.read("shop");
    let marked = format!("<<<<<<< ben: shop: {}", "1 2 3 4 five of ben 6 7 8 nine");
    assert!(text.contains(&marked), "{text}");
    assert!(
        text.contains("five of ben\n=======\nfive of ann\n>>>>>>> "),
        "{text}"
    );
    assert!(text.contains(&format!(">>>>>>> {ann}: shop: ")), "{text}");
    assert!(
        text.ends_with("6\n7\n8\nnine\n"),
        "the rest is merged: {text}"
    );
    // Nothing goes out as long as it is so, whatever else is saved.
    w.b.edit("readme", "something else\n");
    let report = w.b.sync().unwrap();
    assert_eq!((report.sent.len(), report.both_versions.len()), (0, 1));
    assert_eq!(w.b.sync_status().both_versions, ["shop"]);
    // Ann goes on meanwhile, in the same file. That waits, so that nobody
    // has to sort out a file that changes under their hands.
    w.a.edit(
        "shop",
        &LINES.replace('5', "five of ann").replace('1', "one"),
    );
    w.a.sync().unwrap();
    let report = w.b.sync().unwrap();
    assert_eq!((report.received.len(), report.sent.len()), (0, 0));
    assert_eq!(report.both_versions, ["shop"]);
    // Ben makes one version of it, and everything fits.
    let ben = LINES.replace('5', "five of both").replace('9', "nine");
    w.b.edit("shop", &ben);
    let report = w.b.sync().unwrap();
    assert_eq!((report.received.len(), report.merged.len()), (1, 1));
    assert!(report.both_versions.is_empty() && !report.sent.is_empty());
    w.a.sync().unwrap();
    assert_eq!(w.a.read("shop"), ben.replace('1', "one"));
    w.same();
    // Neither lost a save on the way.
    let line = w.a.line();
    assert!(line.iter().any(|i| i.ends_with("(combined)")), "{line:?}");
}

#[test]
#[serial]
fn three_computers_end_up_with_the_same_project() {
    let w = team();
    let c = w.computer("c");
    get(&w, &c, "cat");
    for (computer, digit, word) in [(&w.a, '1', "ann"), (&w.b, '5', "ben"), (&c, '9', "cat")] {
        computer.edit("shop", &computer.read("shop").replace(digit, word));
    }
    let round = || [&w.a, &w.b, &c].map(|computer| computer.sync().unwrap());
    round();
    round();
    let all = LINES
        .replace('1', "ann")
        .replace('5', "ben")
        .replace('9', "cat");
    for computer in [&w.a, &w.b, &c] {
        assert_eq!(computer.read("shop"), all);
        computer.sound();
        assert_eq!(computer.line(), w.a.line());
    }
    // Everybody's name is on what they did, wherever it is read.
    let by = |c: &Computer| {
        c.on(|| {
            let history = c.context().history().unwrap();
            let mut by: Vec<_> = history.into_iter().map(|e| e.actor).collect();
            by.sort();
            by.dedup();
            by
        })
    };
    let mut names = vec!["ben".to_owned(), "cat".into(), owner(&w.a)];
    names.sort();
    assert_eq!(by(&c), names);
}
