//! NTV-018: a work view is checked for its command before discovery looks at
//! recovery state, so the same denied command reads the same against a
//! settled, pending or damaged owner store. NTV-015: an owner inspection
//! that waited for a save's lock completes with the save's new view version.
//! Fault hooks and NTV_DATA_DIR are process-wide: one test per scenario,
//! serialized.
mod common;
use common::{Fixture, work_with_operations};
use fs2::FileExt;
use ntv_core::authorization::Capability;
use ntv_core::{Context, Error};
use serial_test::serial;
use std::{fs, path::Path, time::Duration};

fn denied(work: &Path, view: uuid::Uuid) -> Vec<String> {
    let mut seen = vec![
        format!("{:?}", Context::discover_mutation_for(work, "undo").err()),
        format!("{:?}", Context::discover_for(work, "save").err()),
        format!("{:?}", Context::discover_for(work, "work-run-save").err()),
        format!(
            "{:?}",
            Context::discover_pinned_for(work, view, true, None, "undo").err()
        ),
    ];
    seen.push(
        Context::discover_mutation_for(work, "undo")
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default(),
    );
    seen
}

#[test]
#[serial]
fn denied_work_command_does_not_reveal_owner_recovery_state() {
    let f = Fixture::new(&[("edit", "base"), ("other", "kept")]);
    f.grant(".");
    let work = work_with_operations(
        &f.owner(),
        "inspect only",
        "agent",
        "task",
        &[Capability::Inspect],
    )
    .path;
    let view = Context::discover(&work).unwrap().locator.view_id;
    f.write("edit", "changed");
    Fixture::save(&f.root, "change");

    let settled = denied(&work, view);
    assert!(settled[0].contains("OperationDenied"), "{settled:?}");
    assert!(
        settled.iter().take(3).all(|s| s == &settled[0]),
        "{settled:?}"
    );

    // Pending: an owner undo stopped right after its journal was written.
    unsafe { std::env::set_var("NTV_TEST_FAILPOINT", "journal_prepared") };
    assert!(matches!(f.owner().undo(), Err(Error::RecoveryPending)));
    unsafe { std::env::remove_var("NTV_TEST_FAILPOINT") };
    let journal = f.store.join("transaction.json");
    let prepared = fs::read(&journal).unwrap();
    assert_eq!(denied(&work, view), settled);
    // Without the command, discovery still reports the pending state.
    assert!(matches!(
        Context::discover_mutation(&work),
        Err(Error::RecoveryPending)
    ));
    // An authorized command may learn it, as `status` always could.
    assert!(matches!(
        Context::discover_for(&work, "status"),
        Err(Error::RecoveryPending)
    ));

    // Damaged: an unreadable journal.
    fs::write(&journal, b"{not a journal").unwrap();
    assert_eq!(denied(&work, view), settled);
    assert_eq!(fs::read(&journal).unwrap(), b"{not a journal");

    // The owner keeps finishing the interrupted operation on discovery.
    fs::write(&journal, &prepared).unwrap();
    Context::discover_mutation_for(&f.root, "undo").unwrap();
    assert!(!journal.exists());
    assert_eq!(denied(&work, view), settled);
}

#[test]
#[serial]
fn inspection_waiting_for_a_save_completes_with_the_new_version() {
    let f = Fixture::new(&[("a", "one")]);
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(f.store.join("lock"))
        .unwrap();
    lock.lock_exclusive().unwrap();
    let root = f.root.clone();
    let inspection = std::thread::spawn(move || ntv_core::usage(&root).map(|_| ()));
    // Let the inspection read the locator and wait on the lock.
    std::thread::sleep(Duration::from_millis(500));
    assert!(!inspection.is_finished());
    // As a save does under the lock: the view and its locator advance.
    let mut locator: serde_json::Value =
        serde_json::from_slice(&fs::read(f.root.join(".ntv")).unwrap()).unwrap();
    let id = locator["view_id"].as_str().unwrap().to_string();
    let record = f.store.join(format!("views/{id}.json"));
    let mut view: serde_json::Value = serde_json::from_slice(&fs::read(&record).unwrap()).unwrap();
    let next = view["version"].as_u64().unwrap() + 1;
    view["version"] = next.into();
    locator["view_version"] = next.into();
    fs::write(&record, serde_json::to_vec_pretty(&view).unwrap()).unwrap();
    fs::write(
        f.root.join(".ntv"),
        serde_json::to_vec_pretty(&locator).unwrap(),
    )
    .unwrap();
    FileExt::unlock(&lock).unwrap();
    inspection.join().unwrap().unwrap();

    // A locator that names another view after the wait is still refused.
    lock.lock_exclusive().unwrap();
    let root = f.root.clone();
    let inspection = std::thread::spawn(move || ntv_core::usage(&root).map(|_| ()));
    std::thread::sleep(Duration::from_millis(500));
    locator["view_id"] = uuid::Uuid::new_v4().to_string().into();
    fs::write(
        f.root.join(".ntv"),
        serde_json::to_vec_pretty(&locator).unwrap(),
    )
    .unwrap();
    FileExt::unlock(&lock).unwrap();
    assert!(matches!(
        inspection.join().unwrap(),
        Err(Error::InvalidLocator)
    ));
}
