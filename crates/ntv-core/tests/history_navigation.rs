mod common;
use common::Fixture;
use ntv_core::{Context, Error, HistoryQuery, PrincipalKind, RuleEffect};
use serial_test::serial;
use std::{fs, path::Path};

#[test]
#[serial]
fn filters_and_pages_keep_original_selectors_and_literal_subtrees() {
    let f = Fixture::new(&[("docs/a", "old"), ("docs-other/a", "other")]);
    f.write("docs/a", "new");
    Fixture::save(&f.root, "fix docs");
    f.write("docs-other/a", "changed");
    Fixture::save(&f.root, "fix sibling");
    let c = f.owner();
    let q = HistoryQuery {
        text: Some("fix".into()),
        path: Some("docs".into()),
        ..Default::default()
    };
    let page = c.history_query(&q).unwrap();
    assert_eq!(page.entries.len(), 1);
    assert_eq!(
        c.read_at(Path::new("docs/a"), &page.entries[0].sequence.to_string())
            .unwrap(),
        b"new"
    );
    let all = c.history_query(&HistoryQuery::default()).unwrap();
    let page = c
        .history_query(&HistoryQuery {
            limit: Some(1),
            offset: 1,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(page.entries[0].sequence, all.entries[1].sequence);
    assert_eq!(page.next_offset, Some(2));
    let day = &all.entries[0].time[..10];
    assert_eq!(
        c.history_query(&HistoryQuery {
            since: Some(day.into()),
            until: Some(day.into()),
            ..Default::default()
        })
        .unwrap()
        .entries
        .len(),
        all.entries.len()
    );
    for bad in ["2026-2-1", "2026-02-30", "yesterday"] {
        assert!(
            c.history_query(&HistoryQuery {
                since: Some(bad.into()),
                ..Default::default()
            })
            .is_err()
        );
    }
    assert!(
        c.history_query(&HistoryQuery {
            since: Some("2026-09-20".into()),
            until: Some("2026-09-18".into()),
            ..Default::default()
        })
        .is_err()
    );
    for limit in [0, 1001] {
        assert!(
            c.history_query(&HistoryQuery {
                limit: Some(limit),
                ..Default::default()
            })
            .is_err()
        );
    }
}

#[test]
#[serial]
fn worker_filter_uses_redacted_intents_and_stable_view_numbers() {
    let f = Fixture::new(&[("shared/a", "old"), ("private", "fake-canary-history-7e0f")]);
    f.grant("shared");
    f.write("shared/a", "owner saved");
    Fixture::save(&f.root, "FAKE-OWNER-CONFIDENTIAL-INTENT-816f");
    let work = f.work("first");
    Fixture::write_at(&work, "shared/a", "worker one");
    Fixture::save(&work, "worker first change");
    Fixture::write_at(&work, "shared/a", "worker two");
    Fixture::save(&work, "worker second change");
    let c = Context::discover(&work).unwrap();
    assert!(
        c.history_query(&HistoryQuery {
            text: Some("FAKE-OWNER-CONFIDENTIAL-INTENT-816f".into()),
            ..Default::default()
        })
        .unwrap()
        .entries
        .is_empty()
    );
    let page = c
        .history_query(&HistoryQuery {
            text: Some("second change".into()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(page.entries.len(), 1);
    assert!(page.entries[0].sequence > 1);
    assert_eq!(
        c.read_at(Path::new("shared/a"), &page.entries[0].sequence.to_string())
            .unwrap(),
        b"worker two"
    );
    let sibling = f.work("sibling");
    Fixture::write_at(&sibling, "shared/a", "sibling");
    Fixture::save(&sibling, "private sibling intent");
    let c = Context::discover(&work).unwrap();
    assert!(
        c.history_query(&HistoryQuery {
            text: Some("private sibling intent".into()),
            ..Default::default()
        })
        .unwrap()
        .entries
        .is_empty()
    );
    for selector in ["current", "previous", "999999", "invalid"] {
        assert!(matches!(
            c.read_at(Path::new("private"), selector),
            Err(Error::Unavailable)
        ));
        assert!(matches!(
            c.diff_at(selector, "current", Some(Path::new("private"))),
            Err(Error::Unavailable)
        ));
    }
    assert!(matches!(
        c.history_query(&HistoryQuery {
            path: Some("private".into()),
            ..Default::default()
        }),
        Err(Error::Unavailable)
    ));
    f.owner()
        .share(
            Path::new("shared"),
            "agent",
            PrincipalKind::Agent,
            RuleEffect::Deny,
            true,
            true,
        )
        .unwrap();
    assert!(c.read_at(Path::new("shared/a"), "current").is_err());
}

#[test]
#[serial]
fn historical_comparison_handles_modes_binary_add_delete_and_unsaved() {
    use std::os::unix::fs::PermissionsExt;
    let f = Fixture::new(&[
        ("a", "old\n"),
        ("delete", "gone"),
        ("mode", "same"),
        ("binary", "text"),
        ("same", "same"),
    ]);
    f.write("a", "new\n");
    f.write("add", "");
    fs::remove_file(f.root.join("delete")).unwrap();
    fs::write(f.root.join("binary"), [0, 1, 2]).unwrap();
    fs::set_permissions(f.root.join("mode"), fs::Permissions::from_mode(0o700)).unwrap();
    Fixture::save(&f.root, "updates");
    f.write("a", "unsaved experiment");
    let c = f.owner();
    let count = c.history().unwrap().len();
    let changes = c.diff_at("previous", "current", None).unwrap();
    assert_eq!(changes.len(), 5);
    assert!(
        changes
            .iter()
            .find(|x| x.path == "a")
            .unwrap()
            .patch
            .as_ref()
            .unwrap()
            .contains("+new")
    );
    assert!(
        changes
            .iter()
            .find(|x| x.path == "binary")
            .unwrap()
            .patch
            .is_none()
    );
    assert_eq!(
        changes
            .iter()
            .find(|x| x.path == "mode")
            .unwrap()
            .after_executable,
        Some(true)
    );
    assert_eq!(c.read_at(Path::new("a"), "previous").unwrap(), b"old\n");
    assert_eq!(
        c.diff_at("current", "previous", Some(Path::new("add")))
            .unwrap()[0]
            .kind,
        "removed"
    );
    assert!(c.diff_at("current", "current", None).unwrap().is_empty());
    assert_eq!(c.history().unwrap().len(), count);
    assert_eq!(
        fs::read_to_string(f.root.join("a")).unwrap(),
        "unsaved experiment"
    );
    for path in ["../a", "/a", ".NTV", "a/../a"] {
        assert!(c.read_at(Path::new(path), "current").is_err());
    }
}

#[test]
#[serial]
fn archived_pinned_bytes_are_unavailable_on_either_compare_side() {
    use ntv_core::retention::ArchiveSelection;
    let f = Fixture::new(&[("selected", "shared"), ("unselected", "shared")]);
    f.write("selected", "new");
    Fixture::save(&f.root, "cutoff");
    let c = f.owner();
    let args = ArchiveSelection {
        keep_from: "current".into(),
        paths: vec!["selected".into()],
        all: false,
        output: f.temp.path().join("pack"),
    };
    let plan = c.archive_preview(args.clone()).unwrap();
    assert!(plan.reclaim.is_empty());
    c.archive(args, &plan.id).unwrap();
    assert!(matches!(
        c.read_at(Path::new("selected"), "1"),
        Err(Error::HistoryArchived)
    ));
    for (a, b) in [("1", "current"), ("current", "1"), ("1", "1")] {
        assert!(matches!(
            c.diff_at(a, b, Some(Path::new("selected"))),
            Err(Error::HistoryArchived)
        ));
    }
    assert_eq!(c.read_at(Path::new("unselected"), "1").unwrap(), b"shared");
}
