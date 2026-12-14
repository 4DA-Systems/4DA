// SPDX-License-Identifier: FSL-1.1-Apache-2.0
//! The background `quick_check` a GUI start put off: it may change the marker
//! and nothing else (see `deferred_check.rs`).

use super::super::integrity_gate::{marker_path, MAX_CHECK_AGE_SECS};
use super::*;
use tempfile::tempdir;

const NOW: u64 = 1_800_000_000;
const STALE: u64 = NOW - MAX_CHECK_AGE_SECS - 3600;

fn healthy_db(dir: &Path) -> PathBuf {
    let path = dir.join("4da.db");
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch(
        "CREATE TABLE t (x INTEGER, pad TEXT);
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 2000)
         INSERT INTO t SELECT i, hex(randomblob(64)) FROM n;",
    )
    .unwrap();
    path
}

/// Overwrite one whole interior page, the way a torn write or a bad sector
/// leaves a file that still opens.
fn damage_second_page(db: &Path) {
    let mut bytes = std::fs::read(db).unwrap();
    assert!(bytes.len() > 3 * 4096, "fixture spans several pages");
    for b in &mut bytes[4096..8192] {
        *b = 0xA5;
    }
    std::fs::write(db, bytes).unwrap();
}

fn names_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    names.sort();
    names
}

fn marker_at(db: &Path) -> Option<u64> {
    read_marker(db).unwrap().map(|m| m.verified_at)
}

#[test]
fn an_ok_scan_writes_the_marker() {
    let dir = tempdir().unwrap();
    let db = healthy_db(dir.path());
    write_marker(&db, STALE);

    assert_eq!(run(&db, NOW), DeferredOutcome::Verified);
    assert_eq!(marker_at(&db), Some(NOW));
}

#[test]
fn damage_removes_the_marker_and_leaves_the_file_exactly_as_it_was() {
    let dir = tempdir().unwrap();
    let db = healthy_db(dir.path());
    damage_second_page(&db);
    write_marker(&db, STALE);
    let before = std::fs::read(&db).unwrap();

    let outcome = run(&db, NOW);

    assert!(
        matches!(outcome, DeferredOutcome::Damaged { .. }),
        "got {outcome:?}"
    );
    assert!(!marker_path(&db).exists(), "a damaged file keeps no marker");
    assert_eq!(
        std::fs::read(&db).unwrap(),
        before,
        "the database must be byte-for-byte untouched"
    );
    assert_eq!(
        names_in(dir.path()),
        vec!["4da.db".to_string()],
        "nothing quarantined, restored or created beside the database"
    );
}

#[test]
fn a_file_that_is_not_a_database_is_damage_and_is_also_left_in_place() {
    let dir = tempdir().unwrap();
    let db = dir.path().join("4da.db");
    std::fs::write(&db, b"this is not a sqlite database, not even close").unwrap();
    write_marker(&db, STALE);
    let before = std::fs::read(&db).unwrap();

    let outcome = run(&db, NOW);

    assert!(
        matches!(outcome, DeferredOutcome::Damaged { .. }),
        "got {outcome:?}"
    );
    assert!(!marker_path(&db).exists());
    assert_eq!(std::fs::read(&db).unwrap(), before);
    assert_eq!(names_in(dir.path()), vec!["4da.db".to_string()]);
}

#[test]
fn a_marker_that_became_fresh_skips_the_scan() {
    let dir = tempdir().unwrap();
    let db = healthy_db(dir.path());
    // A scan here would report damage. The engine vouched for the file five
    // minutes ago, so no scan may run and the marker must stay as it is.
    damage_second_page(&db);
    write_marker(&db, NOW - 300);

    assert_eq!(
        run(&db, NOW),
        DeferredOutcome::AlreadyVerified {
            verified_at: NOW - 300
        }
    );
    assert_eq!(marker_at(&db), Some(NOW - 300));
}

#[test]
fn a_marker_that_is_gone_is_left_to_the_next_start() {
    let dir = tempdir().unwrap();
    let db = healthy_db(dir.path());

    let outcome = run(&db, NOW);

    assert!(
        matches!(outcome, DeferredOutcome::LeftToNextStart { .. }),
        "got {outcome:?}"
    );
    assert!(
        !marker_path(&db).exists(),
        "the background scan never vouches for a file whose marker something else removed"
    );
}

#[test]
fn a_missing_database_is_left_to_the_next_start() {
    let dir = tempdir().unwrap();
    let db = dir.path().join("4da.db");
    assert!(matches!(
        run(&db, NOW),
        DeferredOutcome::LeftToNextStart { .. }
    ));
    assert!(names_in(dir.path()).is_empty(), "nothing was created");
}

#[test]
fn a_locked_database_is_no_verdict_and_the_marker_stays() {
    let dir = tempdir().unwrap();
    let db = dir.path().join("4da.db");
    let locker = Connection::open(&db).unwrap();
    locker
        .execute_batch(
            "PRAGMA journal_mode = DELETE;
             CREATE TABLE t (x INTEGER);
             INSERT INTO t VALUES (1);",
        )
        .unwrap();
    write_marker(&db, STALE);
    locker
        .execute_batch("BEGIN EXCLUSIVE; INSERT INTO t VALUES (2);")
        .unwrap();

    let outcome = run(&db, NOW);

    assert!(
        matches!(outcome, DeferredOutcome::NoVerdict { .. }),
        "got {outcome:?}"
    );
    assert_eq!(
        marker_at(&db),
        Some(STALE),
        "no verdict leaves the marker exactly as it was"
    );
    let _ = locker.execute_batch("ROLLBACK;");
}

#[test]
fn reported_damage_reaches_the_health_surface_as_an_error() {
    let issue = crate::startup_health::deferred_check_issue("2 finding(s): page 2 is bad");
    assert_eq!(issue.component, "database");
    assert_eq!(issue.severity, crate::startup_health::HealthSeverity::Error);
    assert!(issue.message.contains("page 2 is bad"), "{}", issue.message);
    assert!(
        issue.message.contains("Nothing has been moved"),
        "{}",
        issue.message
    );
}
