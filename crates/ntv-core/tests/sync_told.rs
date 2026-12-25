//! What `ntv sync` and `ntv status` say: only what is true of the folder
//! that was asked, and everything a person needs to know, once.
mod common;
#[path = "common/two_computers.rs"]
mod two_computers;
use ntv_core::{Error, SyncOptions, sync_get};
use serial_test::serial;
use std::fs;
use two_computers::*;

#[test]
#[serial]
fn saves_the_project_went_on_without_are_named_by_every_sync() {
    let w = World::both();
    w.a.edit("readme", "three on a\n");
    w.a.sync().unwrap();
    w.b.edit("readme", "three on b\n");
    let number = w.b.records();
    let report = w.b.sync_with(take_theirs()).unwrap();
    assert_eq!(report.left_out, [number]);
    // Later, with nothing new or something to send.
    assert_eq!(w.b.sync().unwrap().left_out, [number]);
    w.b.edit("readme", "four\n");
    assert_eq!(w.b.sync().unwrap().left_out, [number]);
    assert_eq!(w.b.sync_status().left_out, [number]);
    // The folder itself lacks that save, so another computer does too.
    let c = w.computer("c");
    let got = c.on(|| sync_get(&w.place(), &c.root)).unwrap();
    assert_eq!(got.saves, 4);
    // From a backup on a computer with no settings of its own.
    let bundle = w.temp.path().join("b.ntvb");
    w.b.on(|| w.b.context().backup(&bundle).unwrap());
    let d = w.computer("d");
    d.on(|| {
        let id = ntv_core::restore_backup(&bundle, &d.data.join("stores/restored")).unwrap();
        ntv_core::recover_project(id, &d.root).unwrap();
        assert_eq!(d.context().sync_status().unwrap(), None);
    });
    let report = d.sync_with(w.to()).unwrap();
    assert!(report.sent.is_empty() && report.received.is_empty());
    assert_eq!(report.left_out, [number]);
    assert_eq!(d.sync_status().left_out, [number]);
}

#[test]
#[serial]
fn a_safety_save_before_undo_is_named_but_agents_saves_are_not() {
    let w = World::both();
    assert!(w.b.sync().unwrap().left_out.is_empty());
    w.b.write("readme", "never saved\n");
    w.b.on(|| w.b.context().undo().unwrap());
    let report = w.b.sync().unwrap();
    let safety = w.b.on(|| {
        let history = w.b.context().history().unwrap();
        let safety = history.iter().find(|e| e.intent.contains("safety save"));
        safety.unwrap().sequence
    });
    assert_eq!(report.left_out, [safety]);
    w.a.sync().unwrap();
    w.same();
    w.a.on(|| {
        w.a.context()
            .share(
                std::path::Path::new("readme"),
                "agent",
                ntv_core::PrincipalKind::Agent,
                ntv_core::RuleEffect::Allow,
                true,
                true,
            )
            .unwrap();
        let work = w.a.context().work("t", "agent", Some("t")).unwrap();
        fs::write(work.path.join("readme"), "by the agent\n").unwrap();
        common::Fixture::save(&work.path, "agent save");
    });
    assert!(w.a.sync().unwrap().left_out.is_empty());
}

#[test]
#[serial]
fn status_does_not_repeat_what_a_sync_found_untrue() {
    // Another line of saves, another project, a broken file or nothing at
    // all where this one was synced.
    for found in ["line", "project", "damage"] {
        let w = World::both();
        let second = w.folder("second");
        w.a.picture("only at the first");
        w.a.sync().unwrap();
        assert_eq!(w.a.sync_status().unsent, Some(0));
        if found == "project" {
            let other = w.computer("other");
            other.write("file", "of another project\n");
            other.on(|| ntv_core::start(&other.root, None).unwrap());
            other.sync_with(to(&second)).unwrap();
        } else {
            w.b.picture("only at the second");
            w.b.sync_with(to(&second)).unwrap();
        }
        fs::rename(&w.server, w.temp.path().join("away")).unwrap();
        fs::rename(second.label(), &w.server).unwrap();
        if found == "damage" {
            fs::write(w.server.join("00000009.ntvsync"), "x".repeat(200)).unwrap();
        }
        match (found, w.a.sync()) {
            ("line", Err(Error::SyncBoth(..))) => {}
            ("project", Err(Error::Message(m))) if m.contains("different project") => {}
            ("damage", Err(Error::SyncDamaged(_))) => {}
            other => panic!("{other:?}"),
        }
        let status = w.a.sync_status();
        assert_eq!((status.place, status.unsent), (w.place().label(), None));
        // Put back, all is well again.
        fs::remove_dir_all(&w.server).unwrap();
        fs::rename(w.temp.path().join("away"), &w.server).unwrap();
        assert!(w.a.sync().unwrap().sent.is_empty());
        assert_eq!(w.a.sync_status().unsent, Some(0));
    }
}

#[test]
#[serial]
fn another_folder_that_is_refused_leaves_the_remembered_one_as_it_was() {
    let w = World::both();
    let second = w.folder("second");
    w.a.picture("at the first");
    w.a.sync().unwrap();
    w.b.picture("at the second");
    w.b.sync_with(to(&second)).unwrap();
    assert!(matches!(
        w.a.sync_with(to(&second)),
        Err(Error::SyncBoth(..))
    ));
    let status = w.a.sync_status();
    assert_eq!((status.place, status.unsent), (w.place().label(), Some(0)));
}

#[test]
#[serial]
fn saves_that_were_set_aside_are_not_offered_again() {
    let w = World::both();
    let second = w.folder("second");
    w.b.edit("readme", "from b\n");
    let number = w.b.records();
    w.b.sync_with(to(&second)).unwrap();
    w.a.edit("readme", "from a\n");
    w.a.sync().unwrap();
    let first = SyncOptions {
        take_theirs: true,
        ..w.to()
    };
    w.b.sync_with(first).unwrap();
    let before = (w.b.files(), w.b.records());
    for take_theirs in [false, true] {
        let back = SyncOptions {
            take_theirs,
            ..to(&second)
        };
        match w.b.sync_with(back) {
            Err(Error::SyncReturns(place, numbers)) => {
                assert_eq!((place, numbers), (second.label(), vec![number]))
            }
            other => panic!("{other:?}"),
        }
    }
    assert_eq!((w.b.files(), w.b.records()), before);
    // The way on it names: a new folder.
    w.b.sync_with(to(&w.folder("third"))).unwrap();
    w.b.sync_with(w.to()).unwrap();
    w.same();
}

#[test]
#[serial]
#[cfg(debug_assertions)]
fn an_interrupted_sync_is_told_with_the_folder_it_used() {
    let w = World::both();
    let second = w.folder("second");
    w.a.edit("readme", "from the first\n");
    w.a.sync().unwrap();
    assert!(with_fault("journal_prepared", || w.b.sync()).is_err());
    // Nothing can be told by the other folder yet.
    fs::write(second.label(), "not a folder").unwrap();
    match w.b.sync_with(to(&second)) {
        Err(Error::SyncPartly(report, _)) => {
            assert_eq!(report.place, second.label());
            assert!(report.received.is_empty());
            let earlier = report.earlier.unwrap();
            assert_eq!(earlier.place, w.place().label());
            assert_eq!(intents(&earlier.received), ["readme: from the first"]);
        }
        other => panic!("{other:?}"),
    }
    let status = w.b.sync_status();
    assert_eq!((status.place, status.unsent), (w.place().label(), Some(0)));
    // The same with a sync there that works.
    w.a.edit("readme", "again from the first\n");
    w.a.sync().unwrap();
    assert!(with_fault("journal_prepared", || w.b.sync()).is_err());
    fs::remove_file(second.label()).unwrap();
    let report = w.b.sync_with(to(&second)).unwrap();
    assert_eq!((report.place, report.sent.len()), (second.label(), 4));
    let earlier = report.earlier.unwrap();
    assert_eq!(earlier.place, w.place().label());
    assert_eq!(intents(&earlier.received), ["readme: again from the first"]);
    assert!(w.b.sync().unwrap().earlier.is_none());
}

#[test]
#[serial]
#[cfg(debug_assertions)]
fn an_interrupted_change_of_the_ignore_list_names_the_files_it_hides() {
    for resumed_by in ["sync", "status", "ignore"] {
        let w = World::both();
        w.b.write("notes", "not saved\n");
        w.a.ignore("notes", false);
        w.a.sync().unwrap();
        assert!(with_fault("journal_prepared", || w.b.sync()).is_err());
        match resumed_by {
            "status" => w.b.sound(),
            // Another change of the list follows the one that is finished.
            "ignore" => w.b.ignore("logs", false),
            _ => {}
        }
        let report = w.b.sync().unwrap();
        let earlier = report.earlier.unwrap();
        assert!(earlier.ignores_changed, "{resumed_by}");
        assert_eq!(earlier.now_ignored, ["notes"], "{resumed_by}");
        assert_eq!(report.ignores_changed, resumed_by == "ignore");
        assert!(w.b.sync().unwrap().earlier.is_none());
        assert_eq!(w.b.read("notes"), "not saved\n");
    }
    // Stopped before anything changed: a change made here then, at the same
    // number, is not taken for it.
    let w = World::both();
    w.b.write("notes", "not saved\n");
    w.a.ignore("notes", false);
    w.a.sync().unwrap();
    assert!(with_fault("sync_noted", || w.b.sync()).is_err());
    w.b.ignore("logs", false);
    let report = w.b.sync().unwrap();
    assert!(report.earlier.is_none());
    assert_eq!(report.now_ignored, ["notes"]);
}
