//! Undo keeps working on large trees and long histories (review finding #4):
//! navigation records pin only content that differs inside a step, and the
//! step list is a window that drops the oldest steps instead of failing.
mod common;
use common::Fixture;
use ntv_core::Error;
use serial_test::serial;
use std::fs;

fn head_record(f: &Fixture) -> serde_json::Value {
    let state: serde_json::Value =
        serde_json::from_slice(&fs::read(f.store.join("state.json")).unwrap()).unwrap();
    let head = state["head"].as_str().unwrap();
    serde_json::from_slice(
        &fs::read(
            f.store
                .join(format!("recovery/navigation-state-{head}.json")),
        )
        .unwrap(),
    )
    .unwrap()
}

#[test]
#[serial]
fn navigation_pins_only_changed_content() {
    let files: Vec<(String, String)> = (0..200)
        .map(|i| (format!("dir/f{i:03}"), format!("unchanged {i}\n")))
        .collect();
    let refs: Vec<(&str, &str)> = files
        .iter()
        .map(|(p, v)| (p.as_str(), v.as_str()))
        .collect();
    let f = Fixture::new(&refs);
    f.write("dir/f007", "edited\n");
    Fixture::save(&f.root, "edit one file");
    f.owner().undo().unwrap();
    assert_eq!(
        fs::read_to_string(f.root.join("dir/f007")).unwrap(),
        "unchanged 7\n"
    );
    // Before 0.6.3 every distinct file version was pinned (201 here), which
    // exceeded the 8 MiB record on ~130k-file trees and made undo fail.
    let record = head_record(&f);
    assert_eq!(record["content_pins"].as_array().unwrap().len(), 2);
    f.owner().redo().unwrap();
    assert_eq!(
        fs::read_to_string(f.root.join("dir/f007")).unwrap(),
        "edited\n"
    );
    assert_eq!(head_record(&f)["content_pins"].as_array().unwrap().len(), 2);
    f.owner().verify().unwrap();
    assert!(f.owner().status().unwrap().is_empty());
}

#[test]
#[serial]
fn undo_keeps_working_after_more_saves_than_the_window() {
    // Before 0.6.3 the 4097th effective save made every later undo fail with
    // HISTORY_LIMIT. Now the oldest steps leave the window.
    let f = Fixture::new(&[("note", "0")]);
    let saves = 4100;
    for i in 1..=saves {
        f.write("note", &i.to_string());
        Fixture::save(&f.root, &format!("save {i}"));
    }
    for expected in [saves - 1, saves - 2] {
        f.owner().undo().unwrap();
        assert_eq!(
            fs::read_to_string(f.root.join("note")).unwrap(),
            expected.to_string()
        );
    }
    let record = head_record(&f);
    assert_eq!(record["past"].as_array().unwrap().len(), 4096 - 2);
    assert_eq!(record["future"].as_array().unwrap().len(), 2);
    f.owner().redo().unwrap();
    assert_eq!(
        fs::read_to_string(f.root.join("note")).unwrap(),
        (saves - 1).to_string()
    );

    // A new save after undo extends a full window and still records.
    f.write("note", "branch");
    Fixture::save(&f.root, "branch");
    f.owner().undo().unwrap();
    assert_eq!(
        fs::read_to_string(f.root.join("note")).unwrap(),
        (saves - 1).to_string()
    );
    assert!(head_record(&f)["past"].as_array().unwrap().len() <= 4096);
    assert!(matches!(f.owner().redo().map(|_| ()), Ok(())));
    assert!(!matches!(f.owner().redo(), Err(Error::HistoryLimit)));
    f.owner().verify().unwrap();
}

#[test]
#[serial]
fn cached_digests_never_hide_same_size_edits() {
    // Settled files are hashed once per process and then recognised by their
    // metadata stamp; any write moves the stamp, so edits are still seen.
    let f = Fixture::new(&[("a", "aaaa\n"), ("b", "bbbb\n")]);
    std::thread::sleep(std::time::Duration::from_millis(2300));
    assert!(f.owner().status().unwrap().is_empty());
    f.write("a", "AAAA\n");
    assert_eq!(f.owner().status().unwrap().len(), 1);
    Fixture::save(&f.root, "edit");
    std::thread::sleep(std::time::Duration::from_millis(2300));
    assert!(f.owner().status().unwrap().is_empty());
    f.owner().undo().unwrap();
    assert_eq!(fs::read_to_string(f.root.join("a")).unwrap(), "aaaa\n");
    f.write("b", "BBBB\n");
    assert_eq!(f.owner().status().unwrap().len(), 1);
    assert!(matches!(f.owner().redo(), Err(Error::UnsavedChanges)));
    f.write("b", "bbbb\n");
    f.owner().redo().unwrap();
    assert_eq!(fs::read_to_string(f.root.join("a")).unwrap(), "AAAA\n");
    f.owner().verify().unwrap();
}
