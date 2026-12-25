//! `ntv sync` when something changes, fails or contradicts itself part way:
//! what it did is told, and what it did not do is left as it was.
mod common;
#[path = "common/two_computers.rs"]
mod two_computers;
use ntv_core::{Error, SyncOptions};
use serial_test::serial;
use std::fs;
use two_computers::*;

#[test]
#[serial]
fn undo_never_brings_a_file_back_under_a_rule_that_hides_it() {
    let w = World::new();
    w.a.edit("notes/today", "text\n");
    w.a.on(|| w.a.context().undo().unwrap());
    w.a.ignore("notes", false);
    // Redo here, and undo of the undo on another computer.
    let refused = |c: &Computer, back: &dyn Fn(&mut ntv_core::Context) -> Result<(), Error>| {
        let (files, records) = (c.files(), c.records());
        match c.on(|| back(&mut c.context())) {
            Err(Error::IgnoredReturns(path, rule)) => {
                assert_eq!((path.as_str(), rule.as_str()), ("notes/today", "notes"))
            }
            other => panic!("{other:?}"),
        }
        assert_eq!((c.files(), c.records()), (files, records));
        c.sound();
    };
    refused(&w.a, &|c| c.redo().map(|_| ()));
    w.a.sync_with(w.to()).unwrap();
    w.get().unwrap();
    refused(&w.b, &|c| c.undo().map(|_| ()));
    w.b.ignore("notes", true);
    w.b.on(|| w.b.context().undo().unwrap());
    assert_eq!(w.b.read("notes/today"), "text\n");
    w.b.sync().unwrap();
    w.a.sync().unwrap();
    assert!(w.a.ignored().is_empty());
    w.same();
}

#[test]
#[serial]
fn a_rule_that_already_hides_a_saved_file_does_not_travel() {
    let w = World::new();
    // As an interrupted undo of an earlier NTV could leave it.
    let hide = |c: &Computer| {
        let policy = c.on(|| c.context().store.root.join("policies/current.json"));
        let mut value: serde_json::Value =
            serde_json::from_slice(&fs::read(&policy).unwrap()).unwrap();
        value["ignores"] = serde_json::json!(["logs", "readme"]);
        fs::write(&policy, serde_json::to_vec_pretty(&value).unwrap()).unwrap();
    };
    hide(&w.a);
    assert!(w.a.sync_with(w.to()).unwrap().ignores_changed);
    assert_eq!(w.a.ignored(), ["logs"]);
    // Nor does one that is in the folder already.
    let first = w.server.join("00000001.ntvsync");
    forge(&first, |header, _| {
        assert_eq!(header["ignores"], serde_json::json!(["logs"]));
        header["ignores"] = serde_json::json!(["logs", "readme"]);
    });
    w.get().unwrap();
    assert_eq!(w.b.ignored(), ["logs"]);
    w.same();
    w.b.sync().unwrap();
    w.a.sync().unwrap();
    assert_eq!(
        (w.a.ignored(), w.b.ignored()),
        (vec!["logs".into()], vec!["logs".into()])
    );
    w.same();
}

#[test]
#[serial]
fn a_lost_race_leaves_the_ignore_list_alone() {
    let w = World::new();
    // Just before a file is added, another one takes the number if waiting.
    let to = w.through(
        "case \"$1\" in *.ntv-incoming-*) [ -e race ] && mv race project/00000003.ntvsync ;; esac",
    );
    w.a.sync_with(to).unwrap();
    w.get().unwrap();
    w.a.ignore("logs", false);
    w.a.sync().unwrap();
    w.a.picture("three on a");
    w.a.sync().unwrap();
    fs::rename(
        w.server.join("00000003.ntvsync"),
        w.server.parent().unwrap().join("race"),
    )
    .unwrap();
    let again = w.through(
        "case \"$1\" in *.ntv-incoming-*) [ -e race ] && mv race project/00000003.ntvsync ;; esac",
    );
    w.b.picture("three on b");
    let before = (w.b.files(), w.b.records());
    assert!(matches!(w.b.sync_with(again), Err(Error::SyncBoth(..))));
    assert!(w.b.ignored().is_empty());
    assert_eq!((w.b.files(), w.b.records()), before);
    // The folder that was refused is not remembered: B still has the first.
    let status = w.b.on(|| w.b.context().sync_status().unwrap().unwrap());
    assert_eq!(status.place, w.place().label());
    let report = w.b.sync_with(take_theirs()).unwrap();
    assert!(report.ignores_changed);
    assert_eq!(w.b.ignored(), ["logs"]);
    w.same();
}

#[test]
#[serial]
fn a_refused_folder_does_not_replace_the_remembered_one() {
    let w = World::both();
    let other = SyncOptions {
        to: Some(
            ntv_core::SyncPlace::parse(
                w.temp.path().join("second").to_str().unwrap(),
                None,
                std::path::Path::new("/"),
            )
            .unwrap(),
        ),
        take_theirs: false,
        ..SyncOptions::default()
    };
    w.a.picture("three on a");
    w.a.sync_with(SyncOptions {
        to: other.to.clone(),
        take_theirs: false,
        ..SyncOptions::default()
    })
    .unwrap();
    w.b.picture("three on b");
    w.b.sync().unwrap();
    assert!(matches!(
        w.b.sync_with(SyncOptions {
            to: other.to.clone(),
            take_theirs: false,
            ..SyncOptions::default()
        }),
        Err(Error::SyncBoth(place, ..)) if place.ends_with("second")
    ));
    // The same command again with `take_theirs` is about that folder.
    let report =
        w.b.sync_with(SyncOptions {
            to: other.to.clone(),
            take_theirs: true,
            ..SyncOptions::default()
        })
        .unwrap();
    assert_eq!(intents(&report.received), ["picture: three on a"]);
    assert_eq!(intents(&report.set_aside), ["picture: three on b"]);
    w.same();
}

#[test]
#[serial]
fn what_was_done_before_a_failure_is_told() {
    let w = World::both();
    w.a.edit("readme", "three\n");
    w.a.sync().unwrap();
    w.b.ignore("logs", false);
    // The connection is lost once the new save has been read.
    let to = w.through(
        "case \"$1\" in *'cat \"$d/'*) touch read ;; *) [ -e read ] && { echo gone >&2; exit 1; } ;; esac",
    );
    match w.b.sync_with(to) {
        Err(Error::SyncPartly(report, why)) => {
            assert_eq!(intents(&report.received), ["readme: three"]);
            assert!(matches!(*why, Error::SyncPlace(_, why) if why == "gone"));
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(w.b.read("readme"), "three\n");
    fs::remove_file(w.server.parent().unwrap().join("read")).unwrap();
    w.through("");
    let report = w.b.sync().unwrap();
    assert!(report.received.is_empty() && report.ignores_changed);
    w.a.sync().unwrap();
    assert_eq!(w.a.ignored(), ["logs"]);
    w.same();
}

#[test]
#[serial]
#[cfg(debug_assertions)]
fn a_save_made_while_sending_is_not_called_sent() {
    let w = World::both();
    w.a.edit("readme", "three\n");
    let ready = w.temp.path().join("ready");
    let resume = w.temp.path().join("resume");
    let set = |name: &str, value: Option<&std::ffi::OsStr>| match value {
        Some(value) => unsafe { std::env::set_var(name, value) },
        None => unsafe { std::env::remove_var(name) },
    };
    set("NTV_TEST_PAUSE_AT", Some("sync_sent".as_ref()));
    set("NTV_TEST_READY_FILE", Some(ready.as_os_str()));
    set("NTV_TEST_RESUME_FILE", Some(resume.as_os_str()));
    let root = w.a.root.clone();
    let report = std::thread::scope(|scope| {
        scope.spawn(|| {
            while !ready.exists() {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            fs::write(root.join("readme"), "four\n").unwrap();
            let mut context = ntv_core::Context::discover_mutation(&root).unwrap();
            context.save("meanwhile").unwrap();
            context.ignore(std::path::Path::new("logs"), false).unwrap();
            fs::write(&resume, "").unwrap();
        });
        w.a.sync()
    })
    .unwrap();
    for name in [
        "NTV_TEST_PAUSE_AT",
        "NTV_TEST_READY_FILE",
        "NTV_TEST_RESUME_FILE",
    ] {
        set(name, None);
    }
    assert_eq!(intents(&report.sent), ["readme: three"]);
    assert_eq!(report.unsent, 1);
    assert_eq!(w.a.ignored(), ["logs"]);
    let report = w.a.sync().unwrap();
    assert_eq!((report.sent.len(), report.unsent), (1, 0));
    w.b.sync().unwrap();
    assert_eq!(w.b.ignored(), ["logs"]);
    w.same();
}

#[test]
#[serial]
fn a_save_is_told_against_the_one_it_was_made_from() {
    let w = World::both();
    // The same change on both sides, in saves of their own.
    w.a.edit("readme", "same\n");
    w.a.sync().unwrap();
    w.b.write("only-b", "mine\n");
    w.b.edit("readme", "same\n");
    let report = w.b.sync_with(take_theirs()).unwrap();
    assert_eq!(report.received[0].changed, 1);
    w.b.on(|| {
        let last = w.b.context().history().unwrap().pop().unwrap();
        assert_eq!(last.paths, ["readme"]);
    });
    w.same();
}

#[test]
#[serial]
fn unsaved_files_that_become_ignored_are_named() {
    let w = World::both();
    w.b.write("notes", "not saved\n");
    w.b.write("draft", "not saved either\n");
    w.a.ignore("notes", false);
    w.a.edit("readme", "three\n");
    w.a.sync().unwrap();
    let report = w.b.sync().unwrap();
    assert_eq!(
        (report.now_ignored.as_slice(), report.unsaved_kept),
        (&["notes".to_owned()][..], 1)
    );
    // The rule alone, without a save.
    w.a.ignore("draft", false);
    w.a.sync().unwrap();
    let report = w.b.sync().unwrap();
    assert!(report.ignores_changed);
    assert_eq!(report.now_ignored, ["draft"]);
    assert!(w.b.sync().unwrap().now_ignored.is_empty());
    assert_eq!(w.b.read("notes"), "not saved\n");
}
