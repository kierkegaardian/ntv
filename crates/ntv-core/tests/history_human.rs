mod common;
use common::Fixture;
use ntv_core::HistoryQuery;
use serial_test::serial;

#[test]
#[serial]
fn human_history_pages_newest_saves_and_preserves_json_search() {
    let f = Fixture::new(&[("note", "one")]);
    f.write("note", "two");
    Fixture::save(&f.root, "First draft");
    f.write("note", "three");
    Fixture::save(&f.root, "Second draft");
    Fixture::save(&f.root, "unchanged");
    let c = f.owner();
    let all = c.history_query(&HistoryQuery::default()).unwrap();
    let expected: Vec<_> = all
        .entries
        .iter()
        .rev()
        .filter(|e| e.saved)
        .map(|e| e.sequence)
        .collect();
    for (offset, sequence) in expected.iter().enumerate() {
        let page = c
            .history_query_display(
                &HistoryQuery {
                    limit: Some(1),
                    offset,
                    ..Default::default()
                },
                true,
                false,
            )
            .unwrap();
        assert_eq!(page.entries[0].sequence, *sequence);
        assert_eq!(
            page.next_offset,
            if offset + 1 < expected.len() {
                Some(offset + 1)
            } else {
                None
            }
        );
    }
    let q = HistoryQuery {
        text: Some("FIRST".into()),
        ..Default::default()
    };
    assert!(c.history_query(&q).unwrap().entries.is_empty());
    assert_eq!(
        c.history_query_display(&q, true, false)
            .unwrap()
            .entries
            .len(),
        1
    );
    assert_eq!(
        c.history_query_display(&HistoryQuery::default(), true, true)
            .unwrap()
            .entries
            .len(),
        all.entries.len()
    );
}
