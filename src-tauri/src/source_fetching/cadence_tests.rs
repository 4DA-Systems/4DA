// SPDX-License-Identifier: FSL-1.1-Apache-2.0
//! The per-source re-fetch floor and the rate-limit wait.

use async_trait::async_trait;
use chrono::{Duration, NaiveDate, NaiveDateTime};
use rusqlite::params;

use super::*;
use crate::sources::cve::CveSource;
use crate::sources::{SourceConfig, SourceItem, SourceResult, DEFAULT_MIN_REFETCH_SECS};
use crate::test_utils::test_db;

const HOUR: u64 = 3_600;

/// A source that sets no floor of its own.
struct PlainSource(SourceConfig);

#[async_trait]
impl Source for PlainSource {
    fn source_type(&self) -> &'static str {
        "plain"
    }
    fn name(&self) -> &'static str {
        "Plain"
    }
    fn config(&self) -> &SourceConfig {
        &self.0
    }
    fn set_config(&mut self, config: SourceConfig) {
        self.0 = config;
    }
    async fn fetch_items(&self) -> SourceResult<Vec<SourceItem>> {
        Ok(Vec::new())
    }
}

fn plain() -> PlainSource {
    PlainSource(SourceConfig::default())
}

fn now() -> NaiveDateTime {
    NaiveDate::from_ymd_opt(2026, 12, 17)
        .and_then(|day| day.and_hms_opt(10, 0, 0))
        .expect("a valid date")
}

/// `now()` less `secs`, as `sources.last_fetch` stores it.
fn stamp(secs_ago: i64) -> String {
    (now() - Duration::seconds(secs_ago))
        .format(LAST_FETCH_FORMAT)
        .to_string()
}

/// Register `source_type` and put its last successful fetch `modifier` from
/// now (a SQLite datetime modifier such as `-20 minutes`).
fn fetched(db: &Database, source_type: &str, modifier: &str) {
    db.register_source(source_type, source_type)
        .expect("register");
    db.conn
        .lock()
        .execute(
            "UPDATE sources SET last_fetch = datetime('now', ?2) WHERE source_type = ?1",
            params![source_type, modifier],
        )
        .expect("stamp last_fetch");
}

/// Move the source's last health check `minutes` into the past.
fn age_health_row(db: &Database, source_type: &str, minutes: i64) {
    db.conn
        .lock()
        .execute(
            "UPDATE source_health SET checked_at = datetime('now', ?2) WHERE source_type = ?1",
            params![source_type, format!("-{minutes} minutes")],
        )
        .expect("age source_health");
}

// ---- The decision, from its inputs --------------------------------------

#[test]
fn a_source_never_fetched_is_due_whatever_its_floor() {
    assert_eq!(decide(None, 300, None, now()), FetchGate::Due);
    assert_eq!(decide(None, HOUR, None, now()), FetchGate::Due);
}

#[test]
fn a_fetch_inside_the_floor_is_skipped() {
    assert_eq!(
        decide(Some(&stamp(299)), 300, None, now()),
        FetchGate::FetchedRecently {
            age_secs: 299,
            floor_secs: 300
        }
    );
    assert_eq!(
        decide(Some(&stamp(0)), 300, None, now()),
        FetchGate::FetchedRecently {
            age_secs: 0,
            floor_secs: 300
        }
    );
}

#[test]
fn a_fetch_at_or_past_the_floor_is_due() {
    assert_eq!(decide(Some(&stamp(300)), 300, None, now()), FetchGate::Due);
    assert_eq!(
        decide(Some(&stamp(86_400)), 300, None, now()),
        FetchGate::Due
    );
}

#[test]
fn a_stamp_that_does_not_parse_is_due() {
    for unreadable in ["", "yesterday", "2026-12-17T09:59:00Z", "1797500000"] {
        assert_eq!(
            decide(Some(unreadable), HOUR, None, now()),
            FetchGate::Due,
            "{unreadable:?} must not silence the source"
        );
    }
}

#[test]
fn a_stamp_from_the_future_is_due() {
    assert_eq!(
        decide(Some(&stamp(-7_200)), HOUR, None, now()),
        FetchGate::Due,
        "a clock set back must not hold a source until it catches up"
    );
}

#[test]
fn the_floor_is_the_sources_own() {
    let twenty_minutes_ago = stamp(20 * 60);
    assert_eq!(
        decide(Some(&twenty_minutes_ago), 300, None, now()),
        FetchGate::Due
    );
    assert_eq!(
        decide(Some(&twenty_minutes_ago), HOUR, None, now()),
        FetchGate::FetchedRecently {
            age_secs: 1_200,
            floor_secs: HOUR
        }
    );
    assert_eq!(
        decide(Some(&stamp(61 * 60)), HOUR, None, now()),
        FetchGate::Due
    );
}

#[test]
fn an_announced_wait_holds_a_source_even_one_never_fetched() {
    assert_eq!(
        decide(None, 300, Some(900), now()),
        FetchGate::CoolingDown {
            remaining_secs: 900
        }
    );
    assert_eq!(
        decide(Some(&stamp(86_400)), 300, Some(1), now()),
        FetchGate::CoolingDown { remaining_secs: 1 }
    );
}

#[test]
fn a_wait_that_has_passed_holds_nothing() {
    assert_eq!(decide(None, 300, Some(0), now()), FetchGate::Due);
    assert_eq!(decide(None, 300, Some(-30), now()), FetchGate::Due);
}

// ---- The gate, from the database ------------------------------------------

#[test]
fn a_source_without_its_own_floor_keeps_the_five_minutes() {
    assert_eq!(plain().min_refetch_secs(), DEFAULT_MIN_REFETCH_SECS);
    assert_eq!(DEFAULT_MIN_REFETCH_SECS, 300);

    let db = test_db();
    assert_eq!(
        fetch_gate(&db, &plain()),
        FetchGate::Due,
        "no row, never fetched"
    );

    db.register_source("plain", "Plain").expect("register");
    assert_eq!(
        fetch_gate(&db, &plain()),
        FetchGate::Due,
        "registered, never fetched"
    );

    db.update_source_fetch_time("plain").expect("stamp");
    assert!(matches!(
        fetch_gate(&db, &plain()),
        FetchGate::FetchedRecently {
            floor_secs: 300,
            ..
        }
    ));

    fetched(&db, "plain", "-6 minutes");
    assert_eq!(fetch_gate(&db, &plain()), FetchGate::Due);
}

/// The defect: a refresh every 10 minutes fetched the GitHub Advisory source
/// every time, because 10 minutes is past the five-minute floor.
#[test]
fn github_advisories_are_not_fetched_again_inside_the_hour() {
    let db = test_db();
    let advisories = CveSource::new();
    assert_eq!(
        fetch_gate(&db, &advisories),
        FetchGate::Due,
        "the first fetch"
    );

    for modifier in ["-10 minutes", "-20 minutes", "-59 minutes"] {
        fetched(&db, "cve", modifier);
        assert!(
            matches!(
                fetch_gate(&db, &advisories),
                FetchGate::FetchedRecently {
                    floor_secs: HOUR,
                    ..
                }
            ),
            "fetched {modifier}: still inside the hour"
        );
        // The same age is past the floor of a source that is not metered.
        fetched(&db, "plain", modifier);
        assert_eq!(fetch_gate(&db, &plain()), FetchGate::Due);
    }

    fetched(&db, "cve", "-61 minutes");
    assert_eq!(fetch_gate(&db, &advisories), FetchGate::Due);
}

#[test]
fn a_stored_stamp_that_does_not_parse_does_not_silence_the_source() {
    let db = test_db();
    db.register_source("cve", "Security Advisories")
        .expect("register");
    db.conn
        .lock()
        .execute(
            "UPDATE sources SET last_fetch = 'not a time' WHERE source_type = 'cve'",
            [],
        )
        .expect("write a bad stamp");
    assert_eq!(fetch_gate(&db, &CveSource::new()), FetchGate::Due);
}

/// One rate-limited failure is enough: the wait the server named is kept
/// without waiting for the five failures that open the circuit breaker.
#[test]
fn an_announced_wait_is_honoured_after_a_single_rate_limit() {
    let db = test_db();
    db.record_source_health("cve", false, 0, 0, Some("rate limited"), Some(1_200))
        .expect("record the failure");
    assert!(
        !db.is_circuit_open("cve"),
        "one failure does not open the breaker"
    );

    let remaining = db
        .rate_limit_cooldown_remaining_secs("cve")
        .expect("a wait is running");
    assert!((1_190..=1_200).contains(&remaining), "{remaining}");
    assert!(matches!(
        fetch_gate(&db, &CveSource::new()),
        FetchGate::CoolingDown { .. }
    ));

    // Ten minutes later, the next refresh: 20 minutes were announced.
    age_health_row(&db, "cve", 10);
    assert!(matches!(
        fetch_gate(&db, &CveSource::new()),
        FetchGate::CoolingDown { .. }
    ));

    age_health_row(&db, "cve", 21);
    assert_eq!(db.rate_limit_cooldown_remaining_secs("cve"), None);
    assert_eq!(fetch_gate(&db, &CveSource::new()), FetchGate::Due);
}

#[test]
fn a_success_or_a_failure_without_an_announcement_ends_the_wait() {
    let db = test_db();
    db.record_source_health("cve", false, 0, 0, Some("rate limited"), Some(1_200))
        .expect("record the rate limit");
    db.record_source_health("cve", true, 5, 0, None, None)
        .expect("record a success");
    assert_eq!(db.rate_limit_cooldown_remaining_secs("cve"), None);

    db.record_source_health("cve", false, 0, 0, Some("rate limited"), Some(1_200))
        .expect("record the rate limit");
    db.record_source_health("cve", false, 0, 0, Some("timed out"), None)
        .expect("record a timeout");
    assert_eq!(
        db.rate_limit_cooldown_remaining_secs("cve"),
        None,
        "the last answer named no wait"
    );

    assert_eq!(db.rate_limit_cooldown_remaining_secs("never_seen"), None);
}
