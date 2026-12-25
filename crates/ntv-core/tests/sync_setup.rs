//! `ntv sync get` interrupted, repeated, and beside `ntv start`; places
//! that neither it nor the sync folder may be in.
mod common;
#[path = "common/two_computers.rs"]
mod two_computers;
use ntv_core::{Error, SyncOptions, SyncPlace, sync_get};
use serial_test::serial;
use std::fs;
use std::path::Path;
use two_computers::*;

#[test]
#[serial]
#[cfg(debug_assertions)]
fn an_interrupted_get_is_finished_by_repeating_it() {
    for point in [
        "sync_get_recorded",
        "sync_get_published",
        "start_store_published",
        "start_registry_updated",
        "start_locator_temp_written",
        "start_locator_updated",
    ] {
        let w = World::new();
        w.a.sync_with(w.to()).unwrap();
        assert!(with_fault(point, || w.get()).is_err(), "{point}");
        // Edits made once the files are there are left alone.
        let there = point != "sync_get_recorded";
        assert_eq!(w.b.root.join("readme").exists(), there, "{point}");
        if there {
            w.b.write("readme", "edited meanwhile\n");
        }
        let got = w.get().unwrap_or_else(|e| panic!("{point}: {e:?}"));
        assert_eq!((got.saves, got.files), (2, 3));
        assert_eq!(got.newest.unwrap().changed, 1);
        if there {
            assert_eq!(w.b.read("readme"), "edited meanwhile\n");
            w.b.write("readme", "two\n");
        }
        w.same();
        assert!(w.b.sync().unwrap().received.is_empty());
        w.b.edit("readme", "b\n");
        w.b.sync().unwrap();
        w.a.sync().unwrap();
        w.same();
        // Once here, it is not fetched into a second folder.
        let elsewhere = w.temp.path().join("elsewhere");
        assert!(w.b.on(|| sync_get(&w.place(), &elsewhere)).is_err());
        assert!(!elsewhere.exists());
    }
    // Stopped before anything was published: nothing is left, and the same
    // folder works.
    let w = World::new();
    assert!(matches!(w.get(), Err(Error::Message(m)) if m.contains("nothing has been synced")));
    w.a.sync_with(w.to()).unwrap();
    assert!(with_fault("sync_get_built", || w.get()).is_err());
    let left = |at: &Path| fs::read_dir(at).unwrap().count();
    assert_eq!(left(&w.b.root), 0);
    assert_eq!(left(&w.b.data.join("stores")), 0);
    // Stopped with everything ready: a file put there meanwhile is not
    // replaced, and what was ready may be thrown away.
    assert!(with_fault("sync_get_recorded", || w.get()).is_err());
    w.b.write("mine", "mine\n");
    assert!(matches!(w.get(), Err(Error::DestinationNotEmpty(_))));
    assert_eq!(w.b.read("mine"), "mine\n");
    fs::remove_file(w.b.root.join("mine")).unwrap();
    for entry in fs::read_dir(w.b.root.parent().unwrap()).unwrap() {
        let entry = entry.unwrap();
        if entry.file_name().to_string_lossy().starts_with(".ntv-tmp-") {
            fs::remove_dir_all(entry.path()).unwrap();
        }
    }
    w.get().unwrap();
    assert_eq!(left(&w.b.data.join("stores")), 1);
    w.same();
    assert!(fs::read_dir(w.b.root.parent().unwrap()).unwrap().all(|e| {
        !e.unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".ntv-tmp-")
    }));
}

#[test]
#[serial]
#[cfg(debug_assertions)]
fn only_the_same_get_finishes_an_interrupted_one() {
    for point in ["sync_get_recorded", "sync_get_published"] {
        let w = World::new();
        w.a.sync_with(w.to()).unwrap();
        // The same project went on in another folder.
        let second = w.temp.path().join("second");
        let second = SyncPlace::parse(second.to_str().unwrap(), None, Path::new("/")).unwrap();
        w.a.edit("readme", "three\n");
        w.a.sync_with(SyncOptions {
            to: Some(second.clone()),
            take_theirs: false,
            ..SyncOptions::default()
        })
        .unwrap();
        assert!(with_fault(point, || w.get()).is_err());
        let refused = |result: Result<(), Error>| match result {
            Err(Error::Message(m)) => assert!(m.contains(&w.place().label()), "{point}: {m}"),
            other => panic!("{point}: {other:?}"),
        };
        refused(w.b.on(|| sync_get(&second, &w.b.root)).map(|_| ()));
        refused(w.b.on(|| ntv_core::start(&w.b.root, None)).map(|_| ()));
        refused(w.b.on(|| ntv_core::start_recovery_check(&w.b.root, None, None)));
        let id = Some(uuid::Uuid::new_v4());
        refused(
            w.b.on(|| ntv_core::start_requested(&w.b.root, None, id, None))
                .map(|_| ()),
        );
        assert!(!w.b.root.join(".ntv").exists());
        // It has everything it needs, even if the folder is gone by now.
        let away = w.temp.path().join("away");
        fs::rename(&w.server, &away).unwrap();
        let got = w.get().unwrap();
        assert!(got.resumed);
        assert_eq!(got.newest.unwrap().intent, "readme: two");
        fs::rename(&away, &w.server).unwrap();
        assert!(w.b.sync().unwrap().received.is_empty());
        w.b.sound();
    }
}

#[test]
#[serial]
#[cfg(debug_assertions)]
fn a_get_never_takes_the_folder_of_an_interrupted_start() {
    let w = World::new();
    w.a.sync_with(w.to()).unwrap();
    fs::create_dir_all(&w.b.root).unwrap();
    let id = uuid::Uuid::new_v4();
    let start = || {
        w.b.on(|| ntv_core::start_requested(&w.b.root, None, Some(id), None))
    };
    assert!(with_fault("start_registry_updated", start).is_err());
    assert!(matches!(w.get(), Err(Error::Message(m)) if m.contains("ntv start")));
    start().unwrap();
    w.b.sound();
    assert!(w.get().is_err());
}

#[test]
#[serial]
#[cfg(debug_assertions)]
fn a_project_started_around_the_new_folder_stops_the_get() {
    let w = World::new();
    w.a.sync_with(w.to()).unwrap();
    let around = w.temp.path().join("around");
    let new = around.join("new");
    fs::create_dir(&around).unwrap();
    fs::write(around.join("file"), "text\n").unwrap();
    let get = || w.b.on(|| sync_get(&w.place(), &new));
    let start = || w.b.on(|| ntv_core::start(&around, None));
    assert!(with_fault("sync_get_recorded", get).is_err());
    // What is ready there is not saved by another project.
    assert!(matches!(start(), Err(Error::Message(m)) if m.contains("has not finished")));
    let ready = fs::read_dir(&around)
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.to_str().unwrap().contains("/.ntv-tmp-"))
        .unwrap();
    let aside = w.temp.path().join("aside");
    fs::rename(&ready, &aside).unwrap();
    start().unwrap();
    fs::rename(&aside, &ready).unwrap();
    assert!(matches!(get(), Err(Error::Message(m)) if m.contains("inside another NTV project")));
    // Nothing is left in the way of that project, and another folder works.
    assert_eq!(fs::read_dir(&new).unwrap().count(), 0);
    assert!(!ready.exists());
    let changes = w.b.on(|| {
        let context = ntv_core::Context::discover_mutation(&around).unwrap();
        context.status().unwrap()
    });
    assert_eq!(changes, []);
    w.get().unwrap();
    w.same();
}

#[test]
#[serial]
fn a_sync_folder_is_never_inside_a_project_or_history() {
    let w = World::new();
    w.a.on(|| {
        w.a.context()
            .share(
                Path::new("readme"),
                "agent",
                ntv_core::PrincipalKind::Agent,
                ntv_core::RuleEffect::Allow,
                true,
                true,
            )
            .unwrap()
    });
    let work =
        w.a.on(|| w.a.context().work("t", "agent", Some("t")).unwrap().path);
    let root = w.a.root.to_str().unwrap();
    let store = w.a.on(|| w.a.context().store.root.clone());
    for inside in [
        w.a.root.join("x"),
        w.a.data.join("x"),
        store.join("objects/x"),
        work.join("x"),
        format!("{root}/missing/../x").into(),
        format!(
            "{}/missing/../project/x",
            w.a.root.parent().unwrap().display()
        )
        .into(),
        w.a.root.parent().unwrap().to_path_buf(),
    ] {
        let place = SyncPlace::parse(inside.to_str().unwrap(), None, Path::new("/")).unwrap();
        let options = SyncOptions {
            to: Some(place),
            take_theirs: false,
            ..SyncOptions::default()
        };
        assert!(w.a.sync_with(options).is_err(), "{inside:?}");
        assert!(inside == w.a.root.parent().unwrap() || !inside.exists());
    }
    w.a.sync_with(w.to()).unwrap();
    // Not by another name of a folder in a project either, empty or new.
    let other = w.computer("other");
    other.write("file", "of another project\n");
    other.on(|| ntv_core::start(&other.root, None).unwrap());
    fs::create_dir_all(other.root.join("sub/empty")).unwrap();
    let alias = w.temp.path().join("alias");
    std::os::unix::fs::symlink(other.root.join("sub"), &alias).unwrap();
    for inside in ["empty", "new"] {
        assert!(
            w.b.on(|| sync_get(&w.place(), &alias.join(inside)))
                .is_err()
        );
    }
    assert!(w.b.on(|| sync_get(&w.place(), &alias)).is_err());
    assert!(!other.root.join("sub/new").exists());
    other.sound();
    for inside in ["stores/x", "x"] {
        let inside = w.b.data.join(inside);
        assert!(w.b.on(|| sync_get(&w.place(), &inside)).is_err());
        assert!(!inside.exists());
    }
    w.a.sound();
    // `..` after a link leaves the folder it points to, for both commands.
    let detour = w.temp.path().join("detour");
    fs::create_dir_all(detour.join("child")).unwrap();
    std::os::unix::fs::symlink(detour.join("child"), w.temp.path().join("link")).unwrap();
    let typed = w.temp.path().join("link/../place");
    let place = SyncPlace::parse(typed.to_str().unwrap(), None, Path::new("/")).unwrap();
    w.a.sync_with(SyncOptions {
        to: Some(place.clone()),
        take_theirs: false,
        ..SyncOptions::default()
    })
    .unwrap();
    assert!(detour.join("place/00000001.ntvsync").exists());
    assert_eq!(
        place.label(),
        detour
            .join("place")
            .canonicalize()
            .unwrap()
            .to_str()
            .unwrap()
    );
    let c = w.computer("c");
    c.on(|| sync_get(&place, &w.temp.path().join("link/../copy")).unwrap());
    assert!(detour.join("copy/readme").exists());
    // Another name of an ordinary folder is fine.
    let elsewhere = w.temp.path().join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    fs::remove_file(&alias).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &alias).unwrap();
    w.b.on(|| sync_get(&w.place(), &alias.join("project")).unwrap());
    assert!(elsewhere.join("project/readme").exists());
}
