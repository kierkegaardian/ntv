use super::projects_guard::Watch;
use serde_json::Value;
use std::fs;

#[test]
fn failed_reads_consume_the_reserved_budget_before_any_retry() {
    let temporary = tempfile::tempdir().unwrap();
    let mut watch = Watch::open(temporary.path()).unwrap();
    fs::write(temporary.path().join("large.json"), [b' '; 16]).unwrap();
    let mut budget = 10;
    assert!(watch.read::<Value>("large.json", 5, &mut budget).is_err());
    assert_eq!(budget, 4); // Includes the growth probe even on read failure.
    assert!(watch.read::<Value>("large.json", 5, &mut budget).is_err());
    assert_eq!(budget, 0);
    assert!(watch.read::<Value>("large.json", 5, &mut budget).is_err());
    assert_eq!(budget, 0);
    fs::write(temporary.path().join("small.json"), b"{}").unwrap();
    budget = 10;
    watch.read::<Value>("small.json", 5, &mut budget).unwrap();
    assert_eq!(budget, 8); // Successful reads refund unused reserved bytes.
}
