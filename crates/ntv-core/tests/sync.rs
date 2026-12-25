//! `ntv sync` between two computers: what travels, what stays, and what
//! stops it.
mod common;
#[path = "common/two_computers.rs"]
mod two_computers;
use ntv_core::Error;
use serial_test::serial;
use std::fs;
use two_computers::*;

#[test]
#[serial]
fn saves_travel_both_ways_and_backups_do_not_get_in_the_way() {
    let w = World::new();
    assert!(matches!(w.a.sync(), Err(Error::SyncNotSet)));
    let sent = w.a.sync_with(w.to()).unwrap();
    assert_eq!(
        intents(&sent.sent),
        ["automatic starting point", "readme: two"]
    );
    assert!(sent.received.is_empty());
    let got = w.get().unwrap();
    assert_eq!((got.saves, got.files), (2, 3));
    w.same();
    assert_eq!(w.b.files()["run.sh"].1, 0o755);

    // Nothing new: nothing is written there or here.
    let again = w.b.sync().unwrap();
    assert!(again.sent.is_empty() && again.received.is_empty() && !again.ignores_changed);
    assert_eq!(w.numbers(), ["00000001.ntvsync"]);

    // A backup is recorded in A's history only, and B's save still arrives.
    w.a.on(|| {
        w.a.context()
            .backup(&w.temp.path().join("backup.ntvb"))
            .unwrap()
    });
    w.b.edit("src/deep/er/file", "from b\n");
    w.b.edit("src/new", "also from b\n");
    assert_eq!(w.b.sync().unwrap().sent.len(), 2);
    let received = w.a.sync().unwrap();
    assert_eq!(
        intents(&received.received),
        ["src/deep/er/file: from b", "src/new: also from b"]
    );
    assert_eq!(received.received[0].changed, 1);
    w.same();
    assert_eq!(w.a.read("src/deep/er/file"), "from b\n");

    // And back again, from the received state.
    fs::remove_dir_all(w.a.root.join("src/deep")).unwrap();
    w.a.save("removed a folder");
    w.a.sync().unwrap();
    w.b.sync().unwrap();
    w.same();
    assert!(!w.b.root.join("src/deep/er/file").exists());
    // Undo on B steps back along the shared line.
    w.b.on(|| w.b.context().undo().unwrap());
    assert_eq!(w.b.read("src/deep/er/file"), "from b\n");
    w.b.sync().unwrap();
    w.a.sync().unwrap();
    w.same();
    // There the undo is one more change, which undo and redo step over.
    w.a.on(|| w.a.context().undo().unwrap());
    assert!(!w.a.root.join("src/deep/er/file").exists());
    w.a.on(|| w.a.context().redo().unwrap());
    assert_eq!(w.a.read("src/deep/er/file"), "from b\n");
    w.a.sync().unwrap();
    w.b.sync().unwrap();
    w.same();
}

#[test]
#[serial]
fn new_saves_on_both_sides_stop_until_one_line_is_chosen() {
    let w = World::both();
    w.a.picture("three on a");
    w.a.sync().unwrap();
    w.b.picture("three on b");
    w.b.edit("only-b", "kept in history\n");
    let before = (w.b.files(), w.b.line());
    match w.b.sync() {
        Err(Error::SyncBoth(_, here, there, files)) => {
            assert_eq!(files.len(), 1);
            assert_eq!(
                (files[0].path.as_str(), files[0].what.as_str()),
                ("picture", "added on both")
            );
            assert_eq!(
                intents(&here),
                ["picture: three on b", "only-b: kept in history"]
            );
            assert_eq!(there, ["picture: three on a"]);
        }
        other => panic!("{other:?}"),
    }
    assert_eq!((w.b.files(), w.b.line()), before);
    assert_eq!(w.numbers().len(), 2);
    w.b.sound();

    let report = w.b.sync_with(take_theirs()).unwrap();
    assert_eq!(
        intents(&report.set_aside),
        ["picture: three on b", "only-b: kept in history"]
    );
    assert_eq!(intents(&report.received), ["picture: three on a"]);
    w.same();
    // What was set aside is still in B's history and can be brought back.
    let number = report.set_aside[1].number;
    let copy = w.temp.path().join("copy");
    w.b.on(|| w.b.context().restore(&format!("#{number}"), &copy).unwrap());
    assert_eq!(
        fs::read_to_string(copy.join("only-b")).unwrap(),
        "kept in history\n"
    );
    assert_eq!(
        fs::read_to_string(copy.join("picture")).unwrap(),
        "\0three on b"
    );

    w.b.edit("only-b", "brought back\n");
    w.b.sync().unwrap();
    w.a.sync().unwrap();
    w.same();
}

#[test]
#[serial]
fn unsaved_changes_are_kept_or_stop_the_sync() {
    let w = World::both();
    w.a.edit("readme", "from a\n");
    w.a.edit("fresh/file", "from a\n");
    w.a.sync().unwrap();

    // In the way: the same file, and a file where a folder is coming.
    w.b.write("readme", "my unsaved text\n");
    w.b.write("fresh", "mine\n");
    let files = w.b.files();
    match w.b.sync() {
        Err(Error::SyncUnsaved(paths)) => assert_eq!(paths, ["fresh", "readme"]),
        other => panic!("{other:?}"),
    }
    assert_eq!(w.b.files(), files);
    w.b.on(|| w.b.context().verify().unwrap());

    // Moved away, the saved versions come back; other edits stay unsaved.
    fs::remove_file(w.b.root.join("readme")).unwrap();
    fs::remove_file(w.b.root.join("fresh")).unwrap();
    w.b.write("src/deep/er/file", "still mine\n");
    w.b.write("src/untracked", "mine too\n");
    let report = w.b.sync().unwrap();
    assert_eq!((report.received.len(), report.unsaved_kept), (2, 2));
    assert_eq!(w.b.read("readme"), "from a\n");
    assert_eq!(w.b.read("fresh/file"), "from a\n");
    assert_eq!(w.b.read("src/deep/er/file"), "still mine\n");
    let unsaved = w.b.on(|| w.b.context().status().unwrap());
    let paths: Vec<_> = unsaved.iter().map(|c| c.path.as_str()).collect();
    assert_eq!(paths, ["src/deep/er/file", "src/untracked"]);
    w.b.save("mine");
    w.b.sync().unwrap();
    // The same edit made on both sides is not in the way.
    w.a.write("src/untracked", "mine too\n");
    w.a.sync().unwrap();
    w.same();
}

#[test]
#[serial]
fn ignored_paths_follow_the_project() {
    let w = World::new();
    w.a.ignore("target", false);
    w.a.ignore("dist", false);
    w.a.write("target/out", "generated\n");
    w.a.sync_with(w.to()).unwrap();
    w.get().unwrap();
    assert_eq!(w.b.ignored(), ["dist", "target"]);
    assert!(!w.b.root.join("target").exists());
    w.b.write("dist/kept", "generated on b\n");

    // One side stops ignoring a path and saves it; the other adds a path.
    w.a.ignore("dist", true);
    w.a.edit("dist/app", "now saved\n");
    w.b.ignore("logs", false);
    let report = w.a.sync().unwrap();
    assert!(report.ignores_changed);
    let report = w.b.sync().unwrap();
    assert!(report.ignores_changed);
    assert_eq!(w.b.ignored(), ["logs", "target"]);
    // B's own file under the no longer ignored path is just unsaved now.
    assert_eq!(report.unsaved_kept, 1);
    assert_eq!(w.b.read("dist/app"), "now saved\n");
    fs::remove_file(w.b.root.join("dist/kept")).unwrap();
    // B's added path went out in the same run; A takes it without a save.
    let numbers = w.numbers().len();
    let report = w.a.sync().unwrap();
    assert!(report.ignores_changed && report.received.is_empty() && report.sent.is_empty());
    assert_eq!(w.a.ignored(), ["logs", "target"]);
    w.b.sync().unwrap();
    assert_eq!(w.numbers().len(), numbers);
    fs::remove_dir_all(w.a.root.join("target")).unwrap();
    w.same();

    // Not even a rule only this side has.
    w.b.ignore("local", false);
    w.b.write("local/x", "mine, never saved\n");
    w.a.edit("local/x", "saved on a\n");
    w.a.sync().unwrap();
    assert!(matches!(w.b.sync(), Err(Error::SyncUnsaved(p)) if p == ["local/x"]));
    assert_eq!(w.b.read("local/x"), "mine, never saved\n");
    fs::remove_file(w.b.root.join("local/x")).unwrap();
    let report = w.b.sync().unwrap();
    assert!(report.ignores_changed && report.received.len() == 1);
    assert_eq!(w.b.ignored(), ["logs", "target"]);
    w.a.sync().unwrap();
    w.same();

    // A rule never hides a file the other side has saved.
    w.a.ignore("notes", false);
    w.a.sync().unwrap();
    w.b.edit("notes", "saved on b\n");
    w.b.sync().unwrap();
    assert_eq!(w.b.ignored(), ["logs", "target"]);
    w.a.sync().unwrap();
    assert_eq!(w.a.ignored(), ["logs", "target"]);
    w.same();
}

#[test]
#[serial]
fn a_lost_or_older_folder_or_settings_are_worked_out_again() {
    let w = World::both();
    w.b.edit("readme", "b\n");
    w.b.sync().unwrap();
    w.a.sync().unwrap();
    // Settings gone on one computer.
    fs::remove_dir_all(w.a.data.join("sync")).unwrap();
    assert!(matches!(w.a.sync(), Err(Error::SyncNotSet)));
    let report = w.a.sync_with(w.to()).unwrap();
    assert!(report.sent.is_empty() && report.received.is_empty());
    // The folder went back to an older copy: what it lacks is sent again.
    fs::remove_file(w.server.join("00000002.ntvsync")).unwrap();
    assert_eq!(intents(&w.a.sync().unwrap().sent), ["readme: b"]);
    // The same number with another content (B remembers its own file).
    let report = w.b.sync().unwrap();
    assert!(report.sent.is_empty() && report.received.is_empty());
    w.a.edit("readme", "a\n");
    w.a.sync().unwrap();
    assert_eq!(w.b.sync().unwrap().received.len(), 1);
    // The folder is gone: everything is sent again.
    fs::remove_dir_all(&w.server).unwrap();
    assert_eq!(w.b.sync().unwrap().sent.len(), 4);
    assert!(w.a.sync().unwrap().received.is_empty());
    w.same();
}
