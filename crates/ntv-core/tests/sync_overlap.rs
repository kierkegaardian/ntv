//! Folders set up at the same time, one inside the other, and runs of
//! `ntv sync get` that something else overtook.
#![cfg(debug_assertions)]
mod common;
#[path = "common/two_computers.rs"]
mod two_computers;
use ntv_core::{Context, Error, sync_get};
use serial_test::serial;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;
use two_computers::*;

/// A project synced by A, and a folder on B with a file and a new folder.
fn around() -> (World, PathBuf, PathBuf) {
    let w = World::new();
    w.a.sync_with(w.to()).unwrap();
    let host = w.temp.path().canonicalize().unwrap().join("host");
    let inside = host.join("inside");
    fs::create_dir(&host).unwrap();
    fs::write(host.join("file"), "text\n").unwrap();
    (w, host, inside)
}

fn says<T: std::fmt::Debug>(result: Result<T, Error>, parts: &[&str]) {
    match result {
        Err(Error::Message(m)) => {
            for part in parts {
                assert!(m.contains(part), "{part}: {m}");
            }
        }
        other => panic!("{other:?}"),
    }
}

#[test]
#[serial]
fn a_get_waits_for_a_start_around_it_and_is_then_refused() {
    let (w, host, inside) = around();
    let (ready, resume) = (w.temp.path().join("ready"), w.temp.path().join("resume"));
    let names = [
        ("NTV_TEST_PAUSE_AT", Path::new("start_registry_updated")),
        ("NTV_TEST_READY_FILE", &ready),
        ("NTV_TEST_RESUME_FILE", &resume),
    ];
    for (name, value) in names {
        unsafe { std::env::set_var(name, value) };
    }
    // The start stops before anybody can see its project; one get gives up
    // waiting, another one still waits when the start goes on.
    let (started, got) = w.b.on(|| {
        std::thread::scope(|scope| {
            let start = scope.spawn(|| ntv_core::start(&host, None));
            while !ready.exists() {
                assert!(!start.is_finished());
                std::thread::sleep(Duration::from_millis(10));
            }
            assert!(matches!(sync_get(&w.place(), &inside), Err(Error::Busy)));
            assert_eq!(fs::read_dir(&host).unwrap().count(), 2);
            let get = scope.spawn(|| sync_get(&w.place(), &inside));
            std::thread::sleep(Duration::from_millis(700));
            assert!(!get.is_finished());
            fs::write(&resume, "").unwrap();
            (start.join().unwrap(), get.join().unwrap())
        })
    });
    for (name, _) in names {
        unsafe { std::env::remove_var(name) };
    }
    started.unwrap();
    says(got, &["inside another NTV project"]);
    w.b.on(|| {
        let context = Context::discover_mutation(&host).unwrap();
        assert_eq!(context.status().unwrap(), []);
        context.verify().unwrap();
    });
    // Nothing is left there, and the project fits somewhere else.
    assert_eq!(fs::read_dir(&inside).unwrap().count(), 0);
    assert_eq!(fs::read_dir(&host).unwrap().count(), 3);
    w.get().unwrap();
    w.same();
}

#[test]
#[serial]
fn a_project_around_an_unfinished_get_waits_for_it() {
    for point in [
        "sync_get_recorded",
        "sync_get_published",
        "start_store_published",
        "start_registry_updated",
        "start_locator_temp_written",
    ] {
        let (w, host, inside) = around();
        let get = || w.b.on(|| sync_get(&w.place(), &inside));
        let start = || w.b.on(|| ntv_core::start(&host, None).map(|_| ()));
        assert!(with_fault(point, get).is_err(), "{point}");
        let label = w.place().label();
        says(start(), &[&label, "host/inside", "repeat that command"]);
        assert!(!host.join(".ntv").exists());
        // As it says: that one, then this one.
        assert_eq!(get().unwrap().saves, 2, "{point}");
        start().unwrap();
        w.b.on(|| {
            for project in [&host, &inside] {
                let context = Context::discover_mutation(project).unwrap();
                context.verify().unwrap();
                assert_eq!(context.status().unwrap(), []);
            }
        });
    }
}

#[test]
#[serial]
fn an_unfinished_get_whose_folder_was_removed_holds_nothing_up() {
    let (w, host, inside) = around();
    let get = || w.b.on(|| sync_get(&w.place(), &inside));
    assert!(with_fault("start_registry_updated", get).is_err());
    fs::remove_dir_all(&inside).unwrap();
    w.b.on(|| ntv_core::start(&host, None).unwrap());
    // Its history is here already, and the refusal says how to use it.
    let id = w.a.on(|| w.a.context().project.id);
    for _ in 0..2 {
        let c = w.temp.path().join("c");
        let again = w.b.on(|| sync_get(&w.place(), &c));
        says(
            again,
            &["already has that project", &format!("recover {id}")],
        );
        says(get(), &[""]);
    }
    w.b.on(|| ntv_core::recover_project(id, &w.b.root).unwrap());
    assert!(w.b.sync().unwrap().received.is_empty());
    w.same();

    // Before its history was in use, everything starts again from nothing.
    let (w, _, inside) = around();
    let get = || w.b.on(|| sync_get(&w.place(), &inside));
    assert!(with_fault("start_store_published", get).is_err());
    fs::remove_dir_all(&inside).unwrap();
    let got = get().unwrap();
    assert_eq!((got.saves, got.resumed), (2, false));
    assert_eq!(fs::read_dir(w.b.data.join("stores")).unwrap().count(), 1);
}

#[test]
#[serial]
fn starts_and_gets_inside_an_unfinished_start_are_refused() {
    let (w, host, inside) = around();
    fs::create_dir(&inside).unwrap();
    let start = |at: &Path| w.b.on(|| ntv_core::start(at, None).map(|_| ()));
    assert!(with_fault("start_registry_updated", || start(&host)).is_err());
    let parts = ["ntv start in ", "host", "has not finished"];
    says(w.b.on(|| sync_get(&w.place(), &inside)), &parts);
    says(start(&inside), &parts);
    assert_eq!(fs::read_dir(&inside).unwrap().count(), 0);
    start(&host).unwrap();
    // A folder beside it was never concerned.
    w.get().unwrap();
    w.same();
}

#[test]
#[serial]
fn a_get_overtaken_by_another_one_leaves_nothing_behind() {
    let w = World::new();
    w.a.sync_with(w.to()).unwrap();
    let first = w.temp.path().join("first");
    let get = || w.b.on(|| sync_get(&w.place(), &first));
    assert!(with_fault("sync_get_recorded", get).is_err());
    w.get().unwrap();
    // The first one's files and history are gone, and only those.
    let names = |at: &Path| -> Vec<String> {
        let entries = fs::read_dir(at).unwrap();
        entries
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect()
    };
    assert!(names(w.temp.path()).iter().all(|n| !n.starts_with(".ntv")));
    assert_eq!(names(&w.b.data.join("stores")).len(), 1);
    says(get(), &["already has that project"]);
    fs::write(first.join("file"), "text\n").unwrap();
    w.b.on(|| ntv_core::start_recovery_check(&first, None, None).unwrap());
    w.b.on(|| ntv_core::start(&first, None).unwrap());
    w.b.sync().unwrap();
    w.same();
}

#[test]
#[serial]
fn a_folder_already_in_place_is_an_ordinary_one_once_overtaken() {
    // By another get, or by the history from a backup.
    for backup in [false, true] {
        let (w, host, inside) = around();
        let get = || w.b.on(|| sync_get(&w.place(), &inside));
        let start = |at: &Path| w.b.on(|| ntv_core::start(at, None).map(|_| ()));
        assert!(with_fault("sync_get_published", get).is_err());
        fs::write(inside.join("mine"), "mine\n").unwrap();
        says(start(&host), &["has not finished"]);
        if backup {
            let bundle = w.temp.path().join("bundle");
            let store = w.temp.path().join("restored");
            w.a.on(|| w.a.context().backup(&bundle).unwrap());
            let id =
                w.b.on(|| ntv_core::restore_backup(&bundle, &store).unwrap());
            w.b.on(|| ntv_core::recover_project(id, &w.b.root).unwrap());
        } else {
            w.get().unwrap();
            assert_eq!(fs::read_dir(w.b.data.join("stores")).unwrap().count(), 1);
        }
        w.same();
        // Its files and the new one stay, and it can be a project again.
        assert!(get().is_err());
        assert_eq!(fs::read_to_string(inside.join("mine")).unwrap(), "mine\n");
        assert_eq!(fs::read_to_string(inside.join("readme")).unwrap(), "two\n");
        start(if backup { &inside } else { &host }).unwrap();
        w.same();
    }
}

#[test]
#[serial]
fn a_get_elsewhere_names_the_one_to_finish_first() {
    let (w, _, inside) = around();
    let get = || w.b.on(|| sync_get(&w.place(), &inside));
    assert!(with_fault("start_store_published", get).is_err());
    says(w.get(), &["inside was interrupted", "repeat that command"]);
    assert!(get().unwrap().resumed);
    // With that folder gone, so is what it left.
    let (w, _, inside) = around();
    let get = || w.b.on(|| sync_get(&w.place(), &inside));
    assert!(with_fault("start_store_published", get).is_err());
    fs::remove_dir_all(&inside).unwrap();
    w.get().unwrap();
    w.same();
    assert_eq!(fs::read_dir(w.b.data.join("stores")).unwrap().count(), 1);
}

#[test]
#[serial]
fn a_late_retry_leaves_a_project_in_use_alone() {
    let w = World::new();
    w.a.sync_with(w.to()).unwrap();
    assert!(with_fault("start_locator_updated", || w.get()).is_err());
    let second = w.folder("second");
    w.b.edit("readme", "newer\n");
    w.b.sync_with(to(&second)).unwrap();
    let got = w.get().unwrap();
    assert!(got.resumed);
    assert_eq!((got.saves, got.place), (2, w.place().label()));
    assert_eq!(got.newest.unwrap().intent, "readme: two");
    let status = w.b.sync_status();
    assert_eq!((status.place, status.unsent), (second.label(), Some(0)));
    assert!(w.b.sync().unwrap().sent.is_empty());
    assert_eq!(w.numbers().len(), 1);
}

#[test]
#[serial]
fn the_folder_you_are_in_is_not_replaced() {
    let w = World::new();
    w.a.sync_with(w.to()).unwrap();
    fs::create_dir_all(&w.b.root).unwrap();
    let before = std::env::current_dir().unwrap();
    std::env::set_current_dir(&w.b.root).unwrap();
    let results = [Path::new("."), &w.b.root].map(|at| w.b.on(|| sync_get(&w.place(), at)));
    std::env::set_current_dir(before).unwrap();
    for result in results {
        says(result, &["you are in that folder"]);
    }
    assert_eq!(fs::read_dir(&w.b.root).unwrap().count(), 0);
    w.get().unwrap();
    w.same();
}
