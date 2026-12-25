//! Both computers have new saves: `ntv sync` combines them, and asks only
//! about files that both changed in the same place.
mod common;
#[path = "common/two_computers.rs"]
mod two_computers;
use ntv_core::{Error, SyncOptions, SyncOverlap};
use serial_test::serial;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use two_computers::*;

const LINES: &str = "1\n2\n3\n4\n5\n6\n7\n8\n9\n";

fn mine(path: &str) -> SyncOptions {
    SyncOptions {
        mine: vec![path.into()],
        ..SyncOptions::default()
    }
}

fn theirs(path: &str) -> SyncOptions {
    SyncOptions {
        theirs: vec![path.into()],
        ..SyncOptions::default()
    }
}

/// The files that need a decision; nothing here or there has changed.
fn undecided(w: &World, c: &Computer) -> Vec<SyncOverlap> {
    let before = (c.files(), c.records(), c.line(), w.numbers());
    let files = match c.sync() {
        Err(Error::SyncBoth(_, _, _, files)) => files,
        other => panic!("{other:?}"),
    };
    assert_eq!((c.files(), c.records(), c.line(), w.numbers()), before);
    c.on(|| c.context().verify().unwrap());
    files
}

#[test]
#[serial]
fn saves_made_on_both_are_combined_and_both_end_up_the_same() {
    let w = World::both();
    w.a.edit("only-a", "from a\n");
    w.a.edit("src/deep/er/file", "changed on a\n");
    w.a.sync().unwrap();
    w.b.edit("only-b", "from b\n");
    fs::remove_file(w.b.root.join("readme")).unwrap();
    w.b.save("no readme");
    let report = w.b.sync().unwrap();
    assert_eq!(
        intents(&report.received),
        ["only-a: from a", "src/deep/er/file: changed on a"]
    );
    let name = "only-b: from b; no readme (combined)";
    assert_eq!(intents(&report.combined), [name]);
    assert_eq!(intents(&report.sent), [name]);
    assert_eq!(report.combined[0].changed, 2);
    assert!(report.merged.is_empty() && report.set_aside.is_empty());
    // What was combined is part of the project: nothing was left out.
    assert!(report.left_out.is_empty());
    let status = w.b.sync_status();
    assert_eq!((status.unsent, status.left_out), (Some(0), vec![]));
    // The other computer gets one save with B's changes.
    let report = w.a.sync().unwrap();
    assert_eq!(intents(&report.received), [name]);
    w.same();
    assert_eq!(w.a.read("only-b"), "from b\n");
    assert!(!w.b.root.join("readme").exists());
    assert_eq!(w.b.read("src/deep/er/file"), "changed on a\n");
    assert!(w.b.sync().unwrap().sent.is_empty());
    // B's own saves are still there by number, and undo and redo work.
    let own = w.b.on(|| {
        let history = w.b.context().history().unwrap();
        let own = history.iter().find(|e| e.intent == "only-b: from b");
        own.unwrap().sequence
    });
    let copy = w.temp.path().join("copy");
    w.b.on(|| w.b.context().restore(&format!("#{own}"), &copy).unwrap());
    assert_eq!(fs::read_to_string(copy.join("readme")).unwrap(), "two\n");
    let files = w.b.files();
    w.b.on(|| w.b.context().undo().unwrap());
    assert!(!w.b.root.join("only-b").exists() && w.b.root.join("only-a").exists());
    w.b.on(|| w.b.context().redo().unwrap());
    assert_eq!(w.b.files(), files);
    w.b.sync().unwrap();
    w.a.sync().unwrap();
    w.same();
    // A third computer, and a backup of B, have it all.
    let c = w.computer("c");
    c.on(|| ntv_core::sync_get(&w.place(), &c.root)).unwrap();
    assert_eq!(c.files(), files);
    c.sound();
    let bundle = w.temp.path().join("b.ntvb");
    w.b.on(|| w.b.context().backup(&bundle).unwrap());
    let d = w.computer("d");
    d.on(|| {
        let id = ntv_core::restore_backup(&bundle, &d.data.join("stores/restored")).unwrap();
        ntv_core::recover_project(id, &d.root).unwrap();
    });
    assert!(d.sync_with(w.to()).unwrap().left_out.is_empty());
    d.sound();
}

#[test]
#[serial]
fn text_and_permissions_changed_in_different_places_are_merged() {
    let w = World::fresh();
    w.a.edit("text", LINES);
    w.a.sync_with(w.to()).unwrap();
    w.get().unwrap();
    w.a.write("text", &LINES.replace("1\n", "one\n"));
    let run = |c: &Computer, mode| {
        fs::set_permissions(c.root.join("run.sh"), fs::Permissions::from_mode(mode)).unwrap()
    };
    run(&w.a, 0o700);
    w.a.save("first line, private script");
    w.a.sync().unwrap();
    w.b.write("text", &LINES.replace("9\n", "nine\n"));
    w.b.write("run.sh", "#!/bin/sh\necho b\n");
    run(&w.b, 0o755);
    w.b.save("last line, longer script");
    let report = w.b.sync().unwrap();
    assert_eq!(report.merged, ["text"]);
    let text = LINES.replace("1\n", "one\n").replace("9\n", "nine\n");
    assert_eq!(w.b.read("text"), text);
    assert_eq!(
        w.b.files()["run.sh"],
        (b"#!/bin/sh\necho b\n".to_vec(), 0o700)
    );
    w.a.sync().unwrap();
    w.same();
    // The same change made on both needs no decision.
    w.a.edit("text", "same\n");
    w.a.sync().unwrap();
    w.b.edit("text", "same\n");
    let report = w.b.sync().unwrap();
    assert_eq!((report.combined.len(), report.merged.len()), (1, 0));
    w.a.sync().unwrap();
    w.same();
}

#[test]
#[serial]
fn a_picture_changed_on_both_waits_for_a_decision() {
    for keep_mine in [true, false] {
        let w = World::both();
        w.a.write("other", "from a\n");
        w.a.picture("three on a");
        w.a.sync().unwrap();
        w.b.picture("three on b");
        w.b.edit("only-b", "from b\n");
        let files = undecided(&w, &w.b);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path, "picture");
        // A choice for something else decides nothing.
        let records = w.b.records();
        let unused = w.b.sync_with(mine("only-b")).unwrap_err().to_string();
        assert!(unused.contains("only-b needs no decision"), "{unused}");
        let both = SyncOptions {
            mine: vec!["picture".into()],
            theirs: vec![String::new()],
            ..SyncOptions::default()
        };
        assert!(w.b.sync_with(both).is_err());
        assert_eq!(w.b.records(), records);
        let choice = if keep_mine {
            mine("picture")
        } else {
            theirs("")
        };
        let report = w.b.sync_with(choice.clone()).unwrap();
        assert_eq!(report.combined.len(), 1);
        let expected = if keep_mine {
            "\0three on b"
        } else {
            "\0three on a"
        };
        assert_eq!(w.b.read("picture"), expected);
        assert_eq!(w.b.read("only-b"), "from b\n");
        assert_eq!(w.b.read("other"), "from a\n");
        assert!(report.left_out.is_empty());
        // Repeated after it is done, the same command does nothing more.
        assert!(w.b.sync_with(choice).unwrap().sent.is_empty());
        // The version not chosen is still in B's history.
        let history = w.b.on(|| w.b.context().history().unwrap());
        for (intent, text) in [
            ("picture: three on a", "\0three on a"),
            ("picture: three on b", "\0three on b"),
        ] {
            let save = history.iter().find(|e| e.intent == intent).unwrap();
            let to = w.temp.path().join(format!("copy-{}", save.sequence));
            w.b.on(|| {
                w.b.context()
                    .restore(&format!("#{}", save.sequence), &to)
                    .unwrap()
            });
            assert_eq!(fs::read_to_string(to.join("picture")).unwrap(), text);
        }
        w.a.sync().unwrap();
        w.same();
    }
}

#[test]
#[serial]
fn deleted_replaced_and_binary_files_are_never_decided_for_you() {
    let w = World::both();
    let binary = |c: &Computer, byte: u8| fs::write(c.root.join("binary"), [0, byte]).unwrap();
    binary(&w.a, 0);
    w.a.save("binary");
    w.a.sync().unwrap();
    w.b.sync().unwrap();
    fs::remove_file(w.a.root.join("run.sh")).unwrap();
    w.a.write("readme", "changed on a\n");
    w.a.write("new", "added on a\n");
    w.a.write("place", "a file\n");
    binary(&w.a, 1);
    w.a.save("on a");
    w.a.sync().unwrap();
    w.b.write("run.sh", "changed on b\n");
    fs::remove_file(w.b.root.join("readme")).unwrap();
    w.b.write("new", "added on b\n");
    w.b.write("place/inside", "a folder\n");
    binary(&w.b, 2);
    w.b.save("on b");
    let files = undecided(&w, &w.b);
    let said: Vec<_> = files
        .iter()
        .map(|f| (f.path.as_str(), f.what.as_str()))
        .collect();
    assert_eq!(
        said,
        [
            ("binary", "changed on both, and not text"),
            ("place", "a file on one computer, a folder on the other"),
            ("readme", "deleted here, changed there"),
            ("run.sh", "changed here, deleted there"),
        ]
    );
    // `new` is text, and would have both versions; it can be chosen too.
    let choice = SyncOptions {
        mine: ["binary", "place", "readme"].map(String::from).into(),
        theirs: ["new", "run.sh"].map(String::from).into(),
        ..SyncOptions::default()
    };
    w.b.sync_with(choice).unwrap();
    assert_eq!(fs::read(w.b.root.join("binary")).unwrap(), [0, 2]);
    assert_eq!(w.b.read("new"), "added on a\n");
    assert_eq!(w.b.read("place/inside"), "a folder\n");
    assert!(!w.b.root.join("readme").exists() && !w.b.root.join("run.sh").exists());
    w.a.sync().unwrap();
    w.same();
}

#[test]
#[serial]
fn unsaved_edits_are_kept_or_stop_the_combining() {
    let w = World::both();
    w.a.edit("readme", "from a\n");
    w.a.sync().unwrap();
    w.b.edit("only-b", "from b\n");
    w.b.write("readme", "not saved\n");
    let before = (w.b.files(), w.b.records());
    assert!(matches!(w.b.sync(), Err(Error::SyncUnsaved(p)) if p == ["readme"]));
    assert_eq!((w.b.files(), w.b.records()), before);
    fs::remove_file(w.b.root.join("readme")).unwrap();
    w.b.write("only-b", "not saved either\n");
    let report = w.b.sync().unwrap();
    assert_eq!((report.combined.len(), report.unsaved_kept), (1, 1));
    assert_eq!(w.b.read("only-b"), "not saved either\n");
    assert_eq!(w.b.read("readme"), "from a\n");
    w.b.save("mine");
    w.b.sync().unwrap();
    w.a.sync().unwrap();
    w.same();
}

#[test]
#[serial]
fn ignored_paths_and_combined_saves_agree() {
    let w = World::both();
    w.a.ignore("logs", false);
    w.a.edit("readme", "from a\n");
    w.a.sync().unwrap();
    w.b.ignore("dist", false);
    w.b.edit("logs/kept", "saved on b\n");
    w.b.sync().unwrap();
    // The rule would hide a saved file, so it does not come along.
    assert_eq!(w.b.ignored(), ["dist"]);
    w.a.sync().unwrap();
    assert_eq!(w.a.ignored(), ["dist"]);
    w.same();
}

#[test]
#[serial]
fn a_combined_save_that_was_not_sent_is_combined_again() {
    let w = World::both();
    w.a.edit("one", "a\n");
    w.a.sync().unwrap();
    w.b.edit("two", "b\n");
    // The connection is lost before anything can be added there.
    let lost = w.through("case \"$1\" in *.ntv-incoming-*) echo gone >&2; exit 1 ;; esac");
    match w.b.sync_with(lost) {
        Err(Error::SyncPartly(report, _)) => assert_eq!(report.combined.len(), 1),
        other => panic!("{other:?}"),
    }
    w.b.sound();
    assert_eq!(w.b.read("one"), "a\n");
    assert_eq!(w.b.sync_status().unsent, Some(1));
    w.a.edit("three", "a\n");
    w.a.sync().unwrap();
    w.b.edit("four", "b\n");
    w.through("");
    let report = w.b.sync().unwrap();
    assert_eq!(intents(&report.sent), ["two: b; four: b (combined)"]);
    // Everything combined on the way is part of the project.
    assert!(report.left_out.is_empty(), "{:?}", report.left_out);
    w.a.sync().unwrap();
    w.same();
    assert_eq!(w.a.line().len(), 5);
}

#[test]
#[serial]
#[cfg(debug_assertions)]
fn interrupted_at_any_point_it_is_finished_or_never_happened() {
    for point in [
        "sync_content_installed",
        "sync_noted",
        "journal_prepared",
        "before_file_change",
        "file_exchanged",
        "metadata_updated",
        "state_published",
        "materialization_complete",
        "locator_updated",
        "sync_sent",
    ] {
        let w = World::both();
        w.a.write("only-a", "from a\n");
        w.a.edit("readme", "from a\n");
        w.a.sync().unwrap();
        w.b.edit("only-b", "from b\n");
        assert!(with_fault(point, || w.b.sync()).is_err(), "{point}");
        let _ = w.b.on(|| ntv_core::resume(&w.b.root));
        let report = w.b.sync().unwrap_or_else(|e| panic!("{point}: {e}"));
        assert!(report.left_out.is_empty(), "{point}");
        w.a.sync().unwrap();
        w.same();
        assert_eq!(w.a.read("only-b"), "from b\n", "{point}");
        assert_eq!(w.b.read("only-a"), "from a\n", "{point}");
        assert_eq!(w.a.line().len(), 4, "{point}: {:?}", w.a.line());
    }
}
