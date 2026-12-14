// SPDX-License-Identifier: FSL-1.1-Apache-2.0
//! Marker policy for the start-up `PRAGMA quick_check` (see `integrity_gate.rs`).

use super::*;
use rusqlite::Connection;
use tempfile::tempdir;

const NOW: u64 = 1_800_000_000;
const OWN_PID: u32 = 4242;

fn fresh(at: u64) -> Result<Option<Marker>, ()> {
    Ok(Some(Marker {
        verified_at: at,
        db_created: 0,
    }))
}

fn healthy_db(dir: &Path) -> PathBuf {
    let path = dir.join("4da.db");
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch("CREATE TABLE t (x INTEGER); INSERT INTO t VALUES (1);")
        .unwrap();
    path
}

fn nobody_alive(_: u32) -> bool {
    false
}

/// The pre-flight as the headless engine (and every non-GUI opener) runs it.
fn engine_preflight(
    db: &Path,
    own_pid: u32,
    now: u64,
    is_alive: &dyn Fn(u32) -> bool,
) -> CorruptionRecovery {
    let outcome = preflight_with(db, own_pid, now, is_alive, Opener::Engine);
    assert!(!outcome.deferred_check_owed, "the engine never defers");
    outcome.recovery
}

// ---- pure policy -----------------------------------------------------------

#[test]
fn no_marker_runs_the_check() {
    assert_eq!(
        decide(Ok(None), NOW, 0, 0),
        CheckDecision::Run(CheckReason::NoMarker)
    );
}

#[test]
fn stale_marker_runs_the_check() {
    let at = NOW - MAX_CHECK_AGE_SECS;
    assert_eq!(
        decide(fresh(at), NOW, 0, 0),
        CheckDecision::Run(CheckReason::MarkerStale {
            age_secs: MAX_CHECK_AGE_SECS
        })
    );
}

#[test]
fn unclean_previous_exit_runs_the_check_even_with_a_fresh_marker() {
    assert_eq!(
        decide(fresh(NOW - 60), NOW, 0, 1),
        CheckDecision::Run(CheckReason::UncleanExit { sessions: 1 })
    );
}

#[test]
fn fresh_marker_and_clean_exits_skip_the_check() {
    assert_eq!(
        decide(fresh(NOW - 3600), NOW, 0, 0),
        CheckDecision::Skip {
            verified_at: NOW - 3600
        }
    );
}

#[test]
fn unreadable_future_or_replaced_markers_are_never_trusted() {
    assert_eq!(
        decide(Err(()), NOW, 0, 0),
        CheckDecision::Run(CheckReason::MarkerUnreadable)
    );
    assert_eq!(
        decide(fresh(NOW + 3600), NOW, 0, 0),
        CheckDecision::Run(CheckReason::MarkerFromFuture)
    );
    let replaced = Ok(Some(Marker {
        verified_at: NOW - 60,
        db_created: 111,
    }));
    assert_eq!(
        decide(replaced, NOW, 222, 0),
        CheckDecision::Run(CheckReason::DbReplaced)
    );
}

#[test]
fn marker_format_round_trips_and_rejects_garbage() {
    assert_eq!(
        parse_marker("v1 123 456\n"),
        Some(Marker {
            verified_at: 123,
            db_created: 456
        })
    );
    assert_eq!(parse_marker("v2 123 456"), None);
    assert_eq!(parse_marker("v1 abc 456"), None);
    assert_eq!(parse_marker(""), None);
}

// ---- who waits for a due check ---------------------------------------------

#[test]
fn only_a_gui_start_with_a_merely_stale_marker_defers() {
    let reasons = [
        CheckReason::NoMarker,
        CheckReason::MarkerUnreadable,
        CheckReason::MarkerStale {
            age_secs: 43 * 3600,
        },
        CheckReason::MarkerFromFuture,
        CheckReason::DbReplaced,
        CheckReason::UncleanExit { sessions: 1 },
    ];
    for reason in &reasons {
        let stale = matches!(reason, CheckReason::MarkerStale { .. });
        assert_eq!(defers(reason, Opener::Gui), stale, "GUI, {reason:?}");
        assert!(!defers(reason, Opener::Engine), "engine, {reason:?}");
    }
}

#[test]
fn a_process_that_never_declared_itself_is_not_the_gui() {
    // Unit tests never call `set_opener`, like every non-GUI binary.
    assert_eq!(opener(), Opener::Engine);
}

#[test]
fn gui_start_with_a_stale_marker_does_not_scan_and_owes_the_check() {
    let dir = tempdir().unwrap();
    let db = dir.path().join("4da.db");
    // A scan of this file would quarantine it: an untouched file proves that
    // no scan and no recovery ran before the window.
    std::fs::write(&db, b"this is not a sqlite database").unwrap();
    let verified = NOW - 43 * 3600;
    write_marker(&db, verified);

    let outcome = preflight_with(&db, OWN_PID, NOW, &nobody_alive, Opener::Gui);

    assert_eq!(
        outcome.recovery,
        CorruptionRecovery::CheckSkipped {
            verified_at_unix: verified
        },
        "to the caller a deferred check is a skipped one"
    );
    assert!(outcome.deferred_check_owed);
    assert_eq!(
        std::fs::read(&db).unwrap(),
        b"this is not a sqlite database"
    );
    assert_eq!(
        read_marker(&db).unwrap().map(|m| m.verified_at),
        Some(verified),
        "deferring neither refreshes nor removes the marker"
    );
}

#[test]
fn engine_start_with_a_stale_marker_still_blocks_on_the_check() {
    let dir = tempdir().unwrap();
    let db = healthy_db(dir.path());
    write_marker(&db, NOW - 43 * 3600);

    let outcome = preflight_with(&db, OWN_PID, NOW, &nobody_alive, Opener::Engine);

    assert_eq!(outcome.recovery, CorruptionRecovery::Healthy);
    assert!(!outcome.deferred_check_owed);
    assert_eq!(read_marker(&db).unwrap().unwrap().verified_at, NOW);
}

#[test]
fn gui_start_still_blocks_for_every_reason_other_than_a_stale_marker() {
    // No marker.
    let dir = tempdir().unwrap();
    let db = healthy_db(dir.path());
    let outcome = preflight_with(&db, OWN_PID, NOW, &nobody_alive, Opener::Gui);
    assert_eq!(outcome.recovery, CorruptionRecovery::Healthy);
    assert!(!outcome.deferred_check_owed);
    assert_eq!(read_marker(&db).unwrap().unwrap().verified_at, NOW);

    // A stale marker AND a dead opener: the unclean exit decides.
    write_marker(&db, NOW - 43 * 3600);
    let crashed = dir.path().join("4da.db.session.77");
    std::fs::write(&crashed, "0").unwrap();
    let later = NOW + 60;
    let outcome = preflight_with(&db, OWN_PID, later, &nobody_alive, Opener::Gui);
    assert_eq!(outcome.recovery, CorruptionRecovery::Healthy);
    assert!(!outcome.deferred_check_owed);
    assert_eq!(read_marker(&db).unwrap().unwrap().verified_at, later);
    assert!(!crashed.exists());

    // An unreadable marker.
    std::fs::write(marker_path(&db), "garbage").unwrap();
    let outcome = preflight_with(&db, OWN_PID, later, &nobody_alive, Opener::Gui);
    assert_eq!(outcome.recovery, CorruptionRecovery::Healthy);
    assert!(!outcome.deferred_check_owed);
}

#[test]
fn a_deferred_gui_start_still_scans_when_the_open_then_fails() {
    let dir = tempdir().unwrap();
    let db = dir.path().join("4da.db");
    std::fs::write(&db, b"corrupt").unwrap();
    write_marker(&db, NOW - 43 * 3600);
    let outcome = preflight_with(&db, OWN_PID, NOW, &nobody_alive, Opener::Gui);
    assert!(matches!(
        outcome.recovery,
        CorruptionRecovery::CheckSkipped { .. }
    ));

    // `state.rs` takes this path when `Database::new` fails after a skip.
    let late = verify_after_open_failure(&db);
    assert!(
        matches!(late, CorruptionRecovery::QuarantinedNoBackup { .. }),
        "got {late:?}"
    );
    assert!(!marker_path(&db).exists());
}

// ---- unclean-exit detection -----------------------------------------------

#[test]
fn dead_and_own_pid_sessions_are_unclean_live_ones_are_not() {
    let dir = tempdir().unwrap();
    let db = healthy_db(dir.path());
    for pid in [10_u32, 20, OWN_PID] {
        std::fs::write(dir.path().join(format!("4da.db.session.{pid}")), "0").unwrap();
    }
    // Not session files: other DB's, malformed, backups.
    std::fs::write(dir.path().join("other.db.session.30"), "0").unwrap();
    std::fs::write(dir.path().join("4da.db.session.x"), "0").unwrap();
    std::fs::write(dir.path().join("4da.db.backup.v3"), "0").unwrap();

    let alive = |pid: u32| pid == 20;
    let mut stale: Vec<String> = detect_unclean_exits(&db, OWN_PID, &alive)
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().to_string())
        .collect();
    stale.sort();
    assert_eq!(
        stale,
        vec![
            "4da.db.session.10".to_string(),
            format!("4da.db.session.{OWN_PID}")
        ]
    );
}

// ---- pre-flight end to end -------------------------------------------------

#[test]
fn first_start_checks_and_writes_marker_then_next_start_skips() {
    let dir = tempdir().unwrap();
    let db = healthy_db(dir.path());

    assert_eq!(
        engine_preflight(&db, OWN_PID, NOW, &nobody_alive),
        CorruptionRecovery::Healthy
    );
    let marker = read_marker(&db)
        .unwrap()
        .expect("ok check writes the marker");
    assert_eq!(marker.verified_at, NOW);

    assert_eq!(
        engine_preflight(&db, OWN_PID, NOW + 600, &nobody_alive),
        CorruptionRecovery::CheckSkipped {
            verified_at_unix: NOW
        }
    );
    // A day later it checks again and refreshes the marker.
    let later = NOW + MAX_CHECK_AGE_SECS + 1;
    assert_eq!(
        engine_preflight(&db, OWN_PID, later, &nobody_alive),
        CorruptionRecovery::Healthy
    );
    assert_eq!(read_marker(&db).unwrap().unwrap().verified_at, later);
}

#[test]
fn unclean_exit_forces_the_check_and_consumes_the_session_file() {
    let dir = tempdir().unwrap();
    let db = healthy_db(dir.path());
    assert_eq!(
        engine_preflight(&db, OWN_PID, NOW, &nobody_alive),
        CorruptionRecovery::Healthy
    );
    let crashed = dir.path().join("4da.db.session.77");
    std::fs::write(&crashed, "0").unwrap();

    assert_eq!(
        engine_preflight(&db, OWN_PID, NOW + 60, &nobody_alive),
        CorruptionRecovery::Healthy,
        "a dead opener's session file must force the scan"
    );
    assert!(!crashed.exists(), "a completed check consumes the evidence");
    assert!(matches!(
        engine_preflight(&db, OWN_PID, NOW + 120, &nobody_alive),
        CorruptionRecovery::CheckSkipped { .. }
    ));
}

#[test]
fn a_live_concurrent_opener_does_not_force_the_check() {
    let dir = tempdir().unwrap();
    let db = healthy_db(dir.path());
    engine_preflight(&db, OWN_PID, NOW, &nobody_alive);
    let gui = dir.path().join("4da.db.session.900");
    std::fs::write(&gui, "0").unwrap();

    let gui_alive = |pid: u32| pid == 900;
    assert!(matches!(
        engine_preflight(&db, OWN_PID, NOW + 60, &gui_alive),
        CorruptionRecovery::CheckSkipped { .. }
    ));
    assert!(
        gui.exists(),
        "a live opener's session file is never removed"
    );
}

#[test]
fn failed_check_never_writes_the_marker() {
    let dir = tempdir().unwrap();
    let db = dir.path().join("4da.db");
    std::fs::write(&db, b"this is not a sqlite database").unwrap();

    let verdict = engine_preflight(&db, OWN_PID, NOW, &nobody_alive);
    assert!(
        matches!(verdict, CorruptionRecovery::QuarantinedNoBackup { .. }),
        "got {verdict:?}"
    );
    assert!(
        !marker_path(&db).exists(),
        "a failed check wrote the marker"
    );
}

#[test]
fn failed_check_removes_a_previously_good_marker() {
    let dir = tempdir().unwrap();
    let db = dir.path().join("4da.db");
    std::fs::write(&db, b"corrupt").unwrap();
    write_marker(&db, NOW - 60);
    // Fresh marker, but a crashed opener forces the scan.
    std::fs::write(dir.path().join("4da.db.session.5"), "0").unwrap();

    let verdict = engine_preflight(&db, OWN_PID, NOW, &nobody_alive);
    assert!(!matches!(
        verdict,
        CorruptionRecovery::Healthy | CorruptionRecovery::CheckSkipped { .. }
    ));
    assert!(!marker_path(&db).exists());
}

#[test]
fn late_verification_of_a_corrupt_file_never_vouches_for_it() {
    let dir = tempdir().unwrap();
    let db = dir.path().join("4da.db");
    std::fs::write(&db, b"corrupt").unwrap();
    write_marker(&db, NOW - 60);

    let verdict = verify_after_open_failure(&db);
    assert!(!matches!(verdict, CorruptionRecovery::Healthy));
    assert!(!marker_path(&db).exists());
}

#[test]
fn missing_database_clears_any_marker() {
    let dir = tempdir().unwrap();
    let db = dir.path().join("4da.db");
    std::fs::write(marker_path(&db), "v1 1 0").unwrap();
    assert_eq!(
        engine_preflight(&db, OWN_PID, NOW, &nobody_alive),
        CorruptionRecovery::NoExistingDb
    );
    assert!(!marker_path(&db).exists());
}

#[test]
fn lock_contention_writes_no_marker_and_keeps_unclean_evidence() {
    let dir = tempdir().unwrap();
    let db = dir.path().join("4da.db");
    let locker = Connection::open(&db).unwrap();
    locker
        .execute_batch(
            "PRAGMA journal_mode = DELETE;
             CREATE TABLE t (x INTEGER);
             INSERT INTO t VALUES (1);
             BEGIN EXCLUSIVE;
             INSERT INTO t VALUES (2);",
        )
        .unwrap();
    let crashed = dir.path().join("4da.db.session.8");
    std::fs::write(&crashed, "0").unwrap();

    let verdict = engine_preflight(&db, OWN_PID, NOW, &nobody_alive);
    assert!(
        matches!(verdict, CorruptionRecovery::RecoveryFailed { .. }),
        "got {verdict:?}"
    );
    assert!(!marker_path(&db).exists());
    assert!(crashed.exists(), "no check ran — the next start must retry");
    let _ = locker.execute_batch("ROLLBACK;");
}
