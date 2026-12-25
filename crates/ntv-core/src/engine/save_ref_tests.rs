use super::{SaveRef, parse};
use chrono::{Local, TimeZone, Utc};

fn now() -> chrono::DateTime<Local> {
    Local.with_ymd_and_hms(2026, 10, 18, 12, 30, 0).unwrap()
}

fn before(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> SaveRef {
    SaveRef::Before(
        Local
            .with_ymd_and_hms(y, mo, d, h, mi, 0)
            .unwrap()
            .with_timezone(&Utc),
    )
}

#[test]
fn numbers_and_counts() {
    assert_eq!(parse("#12", now()).unwrap(), Some(SaveRef::Number(12)));
    assert_eq!(parse(" #3 ", now()).unwrap(), Some(SaveRef::Number(3)));
    assert!(parse("#", now()).is_err());
    assert!(parse("#1x", now()).is_err());
    assert!(parse("#+1", now()).is_err());
    assert_eq!(parse("2 saves ago", now()).unwrap(), Some(SaveRef::Ago(2)));
    assert_eq!(parse("1 save ago", now()).unwrap(), Some(SaveRef::Ago(1)));
    assert_eq!(
        parse("2  Saves  AGO", now()).unwrap(),
        Some(SaveRef::Ago(2))
    );
    // Plain numbers stay history numbers (handled by the caller).
    assert_eq!(parse("12", now()).unwrap(), None);
}

#[test]
fn times_are_local_and_inclusive_to_the_minute() {
    assert_eq!(
        parse("yesterday 15:00", now()).unwrap(),
        Some(before(2026, 10, 17, 15, 1))
    );
    assert_eq!(
        parse("today 9:05", now()).unwrap(),
        Some(before(2026, 10, 18, 9, 6))
    );
    assert_eq!(
        parse("08:00", now()).unwrap(),
        Some(before(2026, 10, 18, 8, 1))
    );
    assert_eq!(
        parse("yesterday", now()).unwrap(),
        Some(before(2026, 10, 18, 0, 0))
    );
    assert_eq!(
        parse("2026-10-01", now()).unwrap(),
        Some(before(2026, 10, 2, 0, 0))
    );
    assert_eq!(
        parse("2026-10-01 23:59", now()).unwrap(),
        Some(before(2026, 10, 2, 0, 0))
    );
}

#[test]
fn everything_else_is_intent_text() {
    for text in [
        "login form works",
        "yesterday's fix",
        "today is good",
        "2026-13-01",
        "25:00",
        "2026-10-01 noon",
        "saves ago",
        "x saves ago",
    ] {
        assert_eq!(parse(text, now()).unwrap(), None, "{text}");
    }
}
