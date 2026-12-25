//! `ntv sync` with older history formats, archived history and two computers
//! sending at once.
mod common;
#[path = "common/two_computers.rs"]
mod two_computers;
use ntv_core::{Error, SyncOptions, SyncPlace, sync_get};
use serial_test::serial;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use two_computers::*;

/// Rewrites a project with only its starting point as NTV 0.6 left it.
fn as_format_4(computer: &Computer) {
    computer.on(|| {
        let store = computer.context().store;
        let head = store.state().unwrap().head;
        let mut list = store.snapshot_manifest(head).unwrap();
        let edit = |path: &str, f: &dyn Fn(&mut serde_json::Value)| {
            let path = store.root.join(path);
            let mut value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            f(&mut value);
            fs::write(&path, serde_json::to_vec_pretty(&value).unwrap()).unwrap();
        };
        edit("project.json", &|v| v["format"] = 4.into());
        for folder in ["manifests", "trees"] {
            fs::remove_dir_all(store.root.join(folder)).unwrap();
        }
        fs::create_dir(store.root.join("manifests")).unwrap();
        fs::set_permissions(
            store.root.join("manifests"),
            fs::Permissions::from_mode(0o700),
        )
        .unwrap();
        list.entries.iter_mut().for_each(|e| e.mode = None);
        let (digest, _) = computer.context().store.install_manifest(&list).unwrap();
        edit(&format!("snapshots/{head}.json"), &|v| {
            v["manifest"] = digest.clone().into()
        });
    });
}

#[test]
#[serial]
fn an_older_history_format_syncs_and_an_upgrade_is_asked_for_when_needed() {
    let w = World::fresh();
    as_format_4(&w.a);
    w.a.edit("readme", "in format 4\n");
    w.a.sync_with(w.to()).unwrap();
    w.get().unwrap();
    w.same_but_modes();
    let format = |c: &Computer| c.on(|| c.context().project.format);
    assert_eq!((format(&w.a), format(&w.b)), (4, 4));
    w.b.edit("src/b", "b in format 4\n");
    w.b.sync().unwrap();
    w.a.sync().unwrap();
    w.same_but_modes();

    // Both have new saves; the same line of one text, too.
    let only_mine = fs::Permissions::from_mode(0o600);
    fs::set_permissions(w.a.root.join("readme"), only_mine).unwrap();
    w.a.edit("only-a", "a\n");
    w.a.edit("readme", "a in format 4\n");
    w.a.sync().unwrap();
    w.b.edit("only-b", "b\n");
    w.b.edit("readme", "b in format 4\n");
    assert_eq!(w.b.sync().unwrap().both_versions, ["readme"]);
    w.b.edit("readme", "both in format 4\n");
    w.b.sync().unwrap();
    w.a.sync().unwrap();
    w.same_but_modes();
    // So does a file that one of them wants to keep.
    let private = |c: &Computer| c.on(|| c.context().make_private(Path::new("only-a")).unwrap());
    assert_eq!(private(&w.a), 1);
    w.a.on(|| w.a.context().talk().unwrap());
    w.a.sync().unwrap();
    w.b.on(|| w.b.context().talk().unwrap());
    assert_eq!(w.b.sync().unwrap().now_private, ["only-a"]);
    assert_eq!(w.b.read("only-a"), "a\n");
    w.same_but_modes();

    // One side upgrades: the other is told, and changes nothing until then.
    w.a.on(|| w.a.context().upgrade().unwrap());
    w.a.edit("readme", "in format 5\n");
    w.a.sync().unwrap();
    let before = (w.b.files(), w.b.line());
    assert!(matches!(
        w.b.sync(),
        Err(Error::Message(m)) if m.contains("ntv admin upgrade")
    ));
    assert_eq!((w.b.files(), w.b.line()), before);
    w.b.on(|| w.b.context().upgrade().unwrap());
    // B made `src/b` and `only-b` with its usual permissions, A got them as
    // format 4 gave them out: B's stay until it saves them.
    let report = w.b.sync().unwrap();
    assert_eq!((report.received.len(), report.unsaved_kept), (1, 2));
    w.b.save("permissions");
    w.b.sync().unwrap();
    w.a.sync().unwrap();
    // Each has its own `only-a` by now.
    w.same_project();
    fs::remove_file(w.a.root.join("only-a")).unwrap();
    fs::remove_file(w.b.root.join("only-a")).unwrap();
    w.same();
    // A new computer reads both formats from one folder.
    let c = w.computer("c");
    c.on(|| sync_get(&w.place(), &c.root)).unwrap();
    c.sound();
    assert_eq!((c.files(), c.line()), (w.a.files(), w.a.line()));
}

#[test]
#[serial]
fn permissions_chosen_here_outlive_the_first_save_that_records_any() {
    let w = World::with(&["secret", "tool", "plain"]);
    as_format_4(&w.a);
    w.a.sync_with(w.to()).unwrap();
    w.get().unwrap();
    let mode = |c: &Computer, path: &str, mode: u32| {
        fs::set_permissions(c.root.join(path), fs::Permissions::from_mode(mode)).unwrap()
    };
    for computer in [&w.a, &w.b] {
        computer.on(|| computer.context().upgrade().unwrap());
    }
    for path in ["secret", "tool", "plain", "readme"] {
        mode(&w.a, path, 0o644);
    }
    mode(&w.a, "tool", 0o755);
    w.a.edit("readme", "in format 5\n");
    w.a.sync().unwrap();
    // Chosen on B since: only its owner may read these.
    mode(&w.b, "secret", 0o400);
    mode(&w.b, "tool", 0o400);
    let report = w.b.sync().unwrap();
    assert_eq!(report.unsaved_kept, 2);
    let modes = |c: &Computer| {
        let files = c.files();
        ["secret", "tool", "plain", "readme"].map(|p| files[p].1)
    };
    // `tool` may run now, for the same people as before.
    assert_eq!(modes(&w.b), [0o400, 0o500, 0o644, 0o644]);
    let unsaved = w.b.on(|| w.b.context().status().unwrap());
    let paths: Vec<_> = unsaved.iter().map(|c| c.path.as_str()).collect();
    assert_eq!(paths, ["secret", "tool"]);
    w.b.save("permissions of b");
    w.b.sync().unwrap();
    w.a.sync().unwrap();
    w.same();
    assert_eq!(modes(&w.a), [0o400, 0o500, 0o644, 0o644]);
}

#[test]
#[serial]
fn permissions_stay_when_the_other_side_records_none_or_changes_none() {
    // (here, on the other computer, which has upgraded, new contents)
    for (here, there, upgraded, contents) in [
        (0o740, 0o700, true, false),
        (0o744, 0o755, true, true),
        (0o400, 0o600, false, true),
        (0o500, 0o700, false, true),
        (0o640, 0o600, false, false),
    ] {
        let w = World::with(&["file"]);
        let path = if there & 0o100 != 0 { "run.sh" } else { "file" };
        as_format_4(&w.a);
        w.a.sync_with(w.to()).unwrap();
        w.get().unwrap();
        let set = |c: &Computer, mode: u32| {
            fs::set_permissions(c.root.join(path), fs::Permissions::from_mode(mode)).unwrap()
        };
        if upgraded {
            w.a.on(|| w.a.context().upgrade().unwrap());
        }
        w.b.on(|| w.b.context().upgrade().unwrap());
        set(&w.a, there);
        w.a.edit("readme", "next\n");
        if contents {
            w.a.edit(path, "new contents\n");
        }
        w.a.sync().unwrap();
        set(&w.b, here);
        w.b.sync().unwrap();
        let (bytes, mode) = w.b.files()[path].clone();
        assert_eq!(mode, here, "{here:o} {there:o} {upgraded} {contents}");
        assert_eq!(bytes == b"new contents\n", contents);
        w.b.on(|| w.b.context().verify().unwrap());
    }
}

#[test]
#[serial]
fn format_4_never_resets_permissions_chosen_here() {
    // What B gave the file, and whether format 4 can leave it that way.
    for (here, kept) in [
        (0o400, false),
        (0o644, false),
        (0o740, false),
        (0o600, true),
        (0o700, true),
    ] {
        let w = World::with(&["file", "other"]);
        let path = if here & 0o100 != 0 { "run.sh" } else { "file" };
        as_format_4(&w.a);
        w.a.sync_with(w.to()).unwrap();
        w.get().unwrap();
        let mode = |path: &str, mode: u32| {
            fs::set_permissions(w.b.root.join(path), fs::Permissions::from_mode(mode)).unwrap()
        };
        mode(path, here);
        // Not among the files that change.
        mode("other", 0o640);
        w.a.edit(path, "new contents\n");
        w.a.sync().unwrap();
        let before = (w.b.files(), w.b.records());
        let first = w.b.sync();
        if !kept {
            match first {
                Err(Error::Message(m)) => {
                    assert!(m.contains("ntv admin upgrade") && m.contains(path), "{m}")
                }
                other => panic!("{here:o}: {other:?}"),
            }
            assert_eq!((w.b.files(), w.b.records()), before);
            w.b.on(|| w.b.context().upgrade().unwrap());
            w.b.sync().unwrap();
        }
        let files = w.b.files();
        assert_eq!(files[path], (b"new contents\n".to_vec(), here));
        assert_eq!(files["other"].1, 0o640);
        w.b.on(|| w.b.context().verify().unwrap());
    }
}

#[test]
#[serial]
fn archived_content_is_asked_for_and_archiving_later_is_fine() {
    let w = World::new();
    w.a.edit("readme", "three\n");
    let selection = |name: &str| ntv_core::retention::ArchiveSelection {
        keep_from: "current".into(),
        paths: vec![],
        all: true,
        output: w.temp.path().join(name),
    };
    let archive = |name: &str| {
        w.a.on(|| {
            let plan = w.a.context().archive_preview(selection(name)).unwrap();
            w.a.context().archive(selection(name), &plan.id).unwrap();
        })
    };
    archive("first");
    assert!(matches!(w.a.sync_with(w.to()), Err(Error::HistoryArchived)));
    assert!(!w.server.exists());
    w.a.on(|| {
        w.a.context()
            .unarchive(&w.temp.path().join("first"))
            .unwrap()
    });
    w.a.sync_with(w.to()).unwrap();
    w.get().unwrap();
    w.same();
    // What the folder already has may be archived here.
    w.a.edit("readme", "four\n");
    w.a.sync().unwrap();
    archive("second");
    w.b.sync().unwrap();
    w.b.edit("readme", "three\n");
    w.b.sync().unwrap();
    w.a.sync().unwrap();
    w.a.edit("readme", "five\n");
    w.a.sync().unwrap();
    w.b.sync().unwrap();
    w.same();
}

#[test]
#[serial]
fn a_number_taken_by_another_computer_is_read_first() {
    let w = World::new();
    let program = w.temp.path().join("fake-ssh");
    // Just before a file is added, another one takes the number if waiting.
    let script = format!(
        "#!/bin/sh\ncd '{}' || exit 1\ncase \"$1\" in *.ntv-incoming-*) [ -e race ] && mv race server/00000002.ntvsync ;; esac\nexec sh -c \"$1\"\n",
        w.temp.path().display()
    );
    fs::write(&program, script).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    let place = SyncPlace::parse("s:server", program.to_str(), Path::new("/")).unwrap();
    let to = SyncOptions {
        to: Some(place.clone()),
        take_theirs: false,
        ..SyncOptions::default()
    };
    w.a.sync_with(to).unwrap();
    w.b.on(|| sync_get(&place, &w.b.root)).unwrap();
    let race = || {
        let taken = w.temp.path().join("server/00000002.ntvsync");
        fs::rename(taken, w.temp.path().join("race")).unwrap();
    };
    // Only the ignore list changed there: both end up with everything.
    w.b.on(|| w.b.context().ignore(Path::new("logs"), false).unwrap());
    w.b.sync().unwrap();
    race();
    w.a.edit("readme", "from a\n");
    let report = w.a.sync().unwrap();
    assert_eq!((report.sent.len(), report.ignores_changed), (1, true));
    assert_eq!(w.b.sync().unwrap().received.len(), 1);
    w.same();
}
