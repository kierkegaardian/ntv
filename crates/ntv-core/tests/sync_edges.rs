//! `ntv sync` interrupted at any point, and beside agent work.
mod common;
#[path = "common/two_computers.rs"]
mod two_computers;
use common::Fixture;
use ntv_core::{Context, Error};
use serial_test::serial;
use std::fs;
use std::path::Path;
use two_computers::*;

#[test]
#[serial]
fn agent_work_and_reviews_stay_and_attachments_travel() {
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
            .unwrap();
        let work =
            w.a.context()
                .work("agent edit", "agent", Some("edit"))
                .unwrap();
        fs::write(work.path.join("readme"), "by the agent\n").unwrap();
        Fixture::save(&work.path, "agent save");
        assert!(matches!(
            Context::discover(&work.path).unwrap().sync(&w.to()),
            Err(Error::OwnerOnly)
        ));
        w.a.context().combine("edit").unwrap();
    });
    w.a.write("log.txt", "all passed\n");
    let log = w.temp.path().join("evidence.log");
    fs::write(&log, "42 tests passed\n").unwrap();
    w.a.on(|| {
        w.a.context()
            .save_with(
                "with evidence",
                ntv_core::SaveEvidence {
                    paths: Vec::new(),
                    files: vec![log],
                    check: Some(ntv_core::CheckResult::Passed),
                    ..Default::default()
                },
            )
            .unwrap()
    });
    w.a.sync_with(w.to()).unwrap();
    w.get().unwrap();
    w.same();
    assert_eq!(w.b.read("readme"), "by the agent\n");
    w.b.on(|| {
        let c = w.b.context();
        assert!(c.works().unwrap().is_empty());
        // Agents on B see nothing until B's owner says so.
        assert!(c.store.policy().unwrap().rules.is_empty());
        let last = c.history().unwrap().pop().unwrap();
        assert_eq!(last.attachments, ["evidence.log"]);
    });
    // Open work on A goes on across incoming saves.
    w.a.on(|| w.a.context().work("more", "agent", Some("more")).unwrap());
    w.b.edit("src/b", "b\n");
    w.b.sync().unwrap();
    w.a.sync().unwrap();
    w.a.on(|| {
        let work = w.a.context().work("third", "agent", Some("third")).unwrap();
        fs::write(work.path.join("readme"), "again\n").unwrap();
        Fixture::save(&work.path, "again");
        w.a.context().combine("third").unwrap();
    });
    w.a.sync().unwrap();
    w.b.sync().unwrap();
    w.same();
}

#[test]
#[serial]
#[cfg(debug_assertions)]
fn an_interrupted_sync_is_finished_or_repeated() {
    let w = World::both();
    let mut round = 0;
    for point in [
        "sync_content_installed",
        "journal_prepared",
        "before_file_change",
        "materialize_removed",
        "materialize_written",
        "materialization_complete",
        "locator_temp_written",
        "locator_updated",
        "metadata_updated",
        "state_published",
    ] {
        round += 1;
        w.a.write("readme", &format!("round {round}\n"));
        w.a.write(&format!("dir{round}/file"), "new\n");
        fs::remove_dir_all(w.a.root.join(format!("dir{}", round - 1))).ok();
        w.a.save(&format!("round {round}, first"));
        w.a.edit("run.sh", &format!("#!/bin/sh\necho {round}\n"));
        w.a.sync().unwrap();
        w.b.write("mine", &format!("unsaved {round}\n"));
        assert!(with_fault(point, || w.b.sync()).is_err(), "{point}");
        // An ordinary save in between is not disturbed by what was left.
        if point == "sync_content_installed" {
            w.b.on(|| w.b.context().verify().unwrap());
            w.b.on(|| {
                w.b.context()
                    .backup(&w.temp.path().join("between.ntvb"))
                    .unwrap()
            });
        }
        // The change may have been finished by then, by any command: it is
        // told all the same, once.
        let unsent =
            w.b.on(|| w.b.context().sync_status().unwrap().unwrap().unsent);
        let done = point != "sync_content_installed";
        assert_eq!(unsent, Some(0), "{point}");
        let report = w.b.sync().unwrap_or_else(|e| panic!("{point}: {e:?}"));
        assert_eq!(report.earlier.is_some(), done, "{point}");
        assert_eq!(report.received.is_empty(), done, "{point}");
        let told = report.earlier.as_deref().unwrap_or(&report);
        assert_eq!((told.received.len(), told.unsaved_kept), (2, 1), "{point}");
        let again = w.b.sync().unwrap();
        assert!(
            again.received.is_empty() && again.earlier.is_none(),
            "{point}"
        );
        assert_eq!(w.b.read("mine"), format!("unsaved {round}\n"), "{point}");
        fs::remove_file(w.b.root.join("mine")).unwrap();
        w.same();
    }
    // Sent, but not remembered.
    w.a.edit("readme", "sent\n");
    assert!(with_fault("sync_sent", || w.a.sync()).is_err());
    let numbers = w.numbers();
    assert!(w.a.sync().unwrap().sent.is_empty());
    assert_eq!(w.numbers(), numbers);
    w.b.sync().unwrap();
    w.same();
}

#[test]
#[serial]
#[cfg(debug_assertions)]
fn an_interrupted_change_is_told_even_when_the_folder_is_gone() {
    let w = World::both();
    w.a.edit("readme", "on a\n");
    w.a.sync().unwrap();
    w.b.edit("readme", "on b\n");
    let stopped = with_fault("journal_prepared", || w.b.sync_with(take_theirs()));
    assert!(matches!(stopped, Err(Error::RecoveryPending)));
    assert_eq!(w.b.read("readme"), "on b\n");
    let away = w.temp.path().join("away");
    fs::rename(&w.server, &away).unwrap();
    fs::write(&w.server, "not a folder").unwrap();
    match w.b.sync() {
        Err(Error::SyncPartly(report, why)) => {
            assert!(matches!(*why, Error::SyncPlace(..)));
            assert!(report.received.is_empty());
            let report = report.earlier.unwrap();
            assert_eq!(intents(&report.received), ["readme: on a"]);
            assert_eq!(intents(&report.set_aside), ["readme: on b"]);
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(w.b.read("readme"), "on a\n");
    fs::remove_file(&w.server).unwrap();
    fs::rename(&away, &w.server).unwrap();
    let report = w.b.sync().unwrap();
    assert!(report.earlier.is_none() && report.received.is_empty() && report.sent.is_empty());
    // The save set aside is not in the folder, and status goes on saying so.
    let status = w.b.sync_status();
    assert_eq!((status.unsent, status.left_out.len()), (Some(0), 1));
    w.same();
    // One that stopped before anything changed announces nothing.
    w.a.edit("readme", "on a again\n");
    w.a.sync().unwrap();
    assert!(with_fault("sync_content_installed", || w.b.sync()).is_err());
    w.b.write("readme", "mine\n");
    w.b.save("another save takes the number");
    let report = w.b.sync().unwrap();
    assert!(report.earlier.is_none());
    assert_eq!(report.both_versions, ["readme"]);
}

#[test]
#[serial]
fn many_files_from_a_long_absence_need_few_open_files() {
    let w = World::both();
    for n in 0..60 {
        // Two contents in turn: the files of the folder are what adds up.
        w.a.edit("readme", ["even\n", "odd\n"][n % 2]);
        w.a.sync().unwrap();
    }
    let limit = |soft: u64| {
        let mut now = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        assert_eq!(unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut now) }, 0);
        let before = std::mem::replace(&mut now.rlim_cur, soft);
        assert_eq!(unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &now) }, 0);
        before
    };
    let c = w.computer("c");
    let before = limit(48);
    let caught_up = w.b.sync();
    let got = c.on(|| ntv_core::sync_get(&w.place(), &c.root));
    limit(before);
    assert_eq!(caught_up.unwrap().received.len(), 60);
    assert_eq!(got.unwrap().saves, 62);
    w.same();
    c.sound();
}
