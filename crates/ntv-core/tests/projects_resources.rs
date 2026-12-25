mod common;
use common::Fixture;
use serde_json::Value;
use serial_test::serial;
use std::{fs, path::Path};

fn read_characters() -> u64 {
    fs::read_to_string("/proc/self/io")
        .unwrap()
        .lines()
        .find_map(|line| line.strip_prefix("rchar: ").map(|n| n.parse().unwrap()))
        .unwrap()
}

#[test]
#[serial]
fn alias_registry_entries_do_not_revalidate_the_entire_caller_for_each_wrong_key() {
    let f = Fixture::new(&[("source", "fake-alias-budget-trial-2d432f26")]);
    // Large but within-limit JSON whitespace makes repeated metadata reads
    // observable without timing thresholds, fault hooks or content mutations.
    let state = f.store.join("state.json");
    let mut padded = fs::read(&state).unwrap();
    padded.resize(512 * 1024, b' ');
    fs::write(&state, &padded).unwrap();
    let baseline = serde_json::to_value(ntv_core::projects(&f.root, &[]).unwrap().0).unwrap();
    let registry = f.temp.path().join("data/registry.json");
    let mut value: Value = serde_json::from_slice(&fs::read(&registry).unwrap()).unwrap();
    for _ in 0..128 {
        value["projects"][uuid::Uuid::new_v4().to_string()] = serde_json::json!(f.store);
    }
    fs::write(registry, serde_json::to_vec(&value).unwrap()).unwrap();
    let before = read_characters();
    let (report, guard) = ntv_core::projects(&f.root, &[]).unwrap();
    guard.revalidate().unwrap();
    let consumed = read_characters() - before;
    assert!(
        consumed < 16 * 1024 * 1024,
        "duplicate-key read amplification: {consumed}"
    );
    assert_eq!(baseline, serde_json::to_value(report).unwrap());
    // Removing repeated full reads must not weaken the final authority check.
    fs::write(&state, b"{}").unwrap();
    assert!(guard.revalidate().is_err());
    drop(guard);
    assert!(ntv_core::projects(&f.root, &[Path::new("missing").to_owned()]).is_err());
}
