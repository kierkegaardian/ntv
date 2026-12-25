//! An owner directory used with another NTV data directory: what works, what
//! is refused before anything is written there, and who is told why.
mod common;
#[path = "common/two_computers.rs"]
mod two_computers;
use ntv_core::{
    Context, Error, IssueOptions, PrincipalKind, RuleEffect, SyncOptions, doctor, projects, usage,
};
use serial_test::serial;
use std::fs;
use std::path::Path;
use two_computers::*;

fn told<T>(result: Result<T, Error>, w: &World) -> bool {
    matches!(result, Err(Error::OtherDataDirectory(p)) if p == w.b.data)
}

fn grant(c: &Context) {
    let (agent, allow) = (PrincipalKind::Agent, RuleEffect::Allow);
    c.share(Path::new("readme"), "bot", agent, allow, true, true)
        .unwrap();
}

/// `a`'s project, used with `b`'s data directory.
#[test]
#[serial]
fn the_wrong_data_directory_is_named_and_nothing_is_kept_in_it() {
    let w = World::new();
    w.a.sync_with(w.to()).unwrap();
    w.a.on(|| grant(&w.a.context()));
    let root = w.a.root.clone();
    let listed = || {
        fs::read_dir(&w.b.data).map_or(Vec::new(), |d| {
            d.map(|e| e.unwrap().file_name()).collect::<Vec<_>>()
        })
    };
    // Missing altogether, there with nothing in it, and with other projects.
    for prepare in 0..3 {
        match prepare {
            0 => {}
            1 => fs::create_dir_all(&w.b.data).unwrap(),
            _ => {
                w.b.write("other", "x\n");
                w.b.on(|| ntv_core::start(&w.b.root, None)).unwrap();
            }
        }
        let before = listed();
        let records = w.a.records();
        w.b.on(|| {
            assert!(told(doctor(&root).map(|_| ()), &w), "{prepare}");
            assert!(told(usage(&root).map(|_| ()), &w), "{prepare}");
            // Its refusal is the same whatever the reason (docs/projects.md).
            assert!(matches!(projects(&root, &[]), Err(Error::Unavailable)));
            let mut c = Context::discover_mutation(&root).unwrap();
            assert!(told(c.require_its_data_directory(), &w));
            assert!(told(c.sync_status(), &w));
            assert!(told(c.sync(&SyncOptions::default()), &w));
            assert!(told(c.sync(&w.to()), &w));
            assert!(told(c.work("task", "bot", Some("task")), &w));
            assert!(told(c.run_target("task"), &w));
        });
        assert_eq!(listed(), before, "{prepare}");
        assert_eq!(w.a.records(), records, "{prepare}");
    }
    // Saving does not depend on it.
    w.b.on(|| {
        fs::write(root.join("readme"), "saved from elsewhere\n").unwrap();
        let mut c = Context::discover_mutation(&root).unwrap();
        c.save("elsewhere").unwrap();
    });
    w.a.on(|| {
        doctor(&root).unwrap();
        usage(&root).unwrap();
        w.a.context().require_its_data_directory().unwrap();
        let work = w.a.context().work("task", "bot", Some("task")).unwrap();
        Context::discover(&work.path).unwrap();
    });
    assert_eq!(w.a.sync().unwrap().sent.len(), 1);
}

/// Only the owner's own directory is told; a link that was edited, copied or
/// moved gets the refusal it always got.
#[test]
#[serial]
fn other_links_are_refused_as_before() {
    let w = World::new();
    w.a.on(|| grant(&w.a.context()));
    let work = w.a.on(|| {
        w.a.context()
            .work("task", "bot", Some("task"))
            .unwrap()
            .path
    });
    let owner_link = fs::read(w.a.root.join(".ntv")).unwrap();
    let refused = |root: &Path| {
        w.b.on(|| {
            assert!(matches!(doctor(root), Err(Error::InvalidLocator)));
            assert!(matches!(
                projects(root, &[]).map(|_| ()),
                Err(Error::Unavailable)
            ));
            !matches!(usage(root), Ok(_) | Err(Error::OtherDataDirectory(_)))
        })
    };
    // The work's own link, then the owner's link copied into the work.
    assert!(refused(&work));
    fs::write(work.join(".ntv"), &owner_link).unwrap();
    assert!(refused(&work));
    // A copy of the project, a link naming no history, and a moved project.
    let copy = w.temp.path().join("copy");
    fs::create_dir(&copy).unwrap();
    fs::write(copy.join(".ntv"), &owner_link).unwrap();
    assert!(refused(&copy));
    // An earlier link of the project itself, after more was saved.
    w.a.edit("readme", "later\n");
    let current = fs::read(w.a.root.join(".ntv")).unwrap();
    assert_ne!(current, owner_link);
    fs::write(w.a.root.join(".ntv"), &owner_link).unwrap();
    assert!(refused(&w.a.root));
    fs::write(w.a.root.join(".ntv"), &current).unwrap();
    let mut forged: serde_json::Value = serde_json::from_slice(&owner_link).unwrap();
    forged["store_path"] = serde_json::json!(w.temp.path().join("nothing"));
    fs::write(copy.join(".ntv"), forged.to_string()).unwrap();
    assert!(refused(&copy));
    let moved = w.temp.path().join("moved");
    fs::rename(&w.a.root, &moved).unwrap();
    assert!(refused(&moved));
}

/// The other computer has the same project, synced with another folder: its
/// place and what is unsent there are not this project's.
#[test]
#[serial]
fn another_copy_of_the_project_there_is_not_taken_for_this_one() {
    let w = World::both();
    let other = SyncOptions {
        to: Some(w.folder("second")),
        take_theirs: false,
        ..SyncOptions::default()
    };
    w.b.sync_with(other).unwrap();
    w.a.edit("readme", "not sent\n");
    let own = w.a.sync_status();
    assert_eq!(own.unsent, Some(1));
    w.b.on(|| {
        let mut c = Context::discover_mutation(&w.a.root).unwrap();
        assert!(told(c.sync_status(), &w));
        assert!(told(c.sync(&SyncOptions::default()), &w));
        assert!(told(doctor(&w.a.root).map(|_| ()), &w));
    });
    assert_eq!(w.a.sync_status(), own);
}

/// NTV writes nothing through a symbolic link. That is said before access is
/// taken away, not after.
#[test]
#[serial]
fn a_linked_data_directory_is_refused_before_anything_changes() {
    let w = World::new();
    w.a.sync_with(w.to()).unwrap();
    w.a.on(|| grant(&w.a.context()));
    w.a.on(|| w.a.context().work("task", "bot", Some("task")))
        .unwrap();
    let alias = Computer {
        data: w.temp.path().canonicalize().unwrap().join("alias"),
        root: w.a.root.clone(),
    };
    std::os::unix::fs::symlink(&w.a.data, &alias.data).unwrap();
    let real = |e: Error| matches!(e, Error::DataDirectoryPath(at, to) if at == alias.data && to == w.a.data);
    let session = || w.a.on(|| w.a.context().works().unwrap()[0].session_id);
    let (before, records) = (session(), w.a.records());
    alias.on(|| {
        let mut c = alias.context();
        let id = before.unwrap();
        assert!(real(c.sync(&SyncOptions::default()).unwrap_err()));
        assert!(real(c.sync_status().unwrap_err()));
        assert!(real(c.work("more", "bot", Some("more")).err().unwrap()));
        assert!(real(
            c.issue_execution("task", Some(id), IssueOptions::default())
                .err()
                .unwrap()
        ));
        assert!(real(doctor(&alias.root).err().unwrap()));
        assert!(real(usage(&alias.root).err().unwrap()));
        alias.write("readme", "not saved\n");
        assert!(real(c.save("through the link").err().unwrap()));
        assert!(real(c.run_target("task").err().unwrap()));
    });
    assert_eq!((session(), w.a.records()), (before, records));
}
