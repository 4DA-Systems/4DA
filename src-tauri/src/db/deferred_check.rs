// SPDX-License-Identifier: FSL-1.1-Apache-2.0
//! The whole-file `PRAGMA quick_check` a GUI start put off (`integrity_gate`).
//!
//! It runs once, in the background, [`DEFERRED_CHECK_DELAY`] after the
//! database was opened, on its own read-only connection. It takes no
//! application lock and is not a scheduler job: on a large file and a busy
//! disk the scan legitimately outlasts any job budget (382 s on 2026-12-14).
//!
//! The app is using the database while this runs, so the scan may only ever
//! change the marker, never the database:
//!
//! - `ok`: the marker is written, as after a start-up check.
//! - damage found: the marker is removed, so the NEXT start runs the blocking
//!   check with its restore-or-quarantine recovery, on a file nobody has open.
//!   Renaming or recreating the file from here is how a corpus gets lost
//!   (FAILURE_MODES, "The corrupt-database fallback quarantined on ANY error").
//! - the scan could not run (locked, I/O error, file gone): no verdict, and
//!   the marker stays exactly as it was.
//!
//! A clean exit before the delay is up simply leaves the marker stale: the
//! next GUI start defers again, or the engine's blocking check refreshes it.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use parking_lot::Mutex;
use rusqlite::{Connection, ErrorCode, OpenFlags};
use tracing::{error, info, warn};

use super::integrity_gate::{
    db_created_unix, decide, invalidate, now_unix, read_marker, write_marker, CheckDecision,
    CheckReason,
};

/// How long after the database was opened the put-off check starts: well
/// clear of first light and of the start-up work that follows it.
pub(crate) const DEFERRED_CHECK_DELAY: Duration = Duration::from_mins(10);

/// How long the scan waits on a lock before giving up with no verdict. Only a
/// rollback-journal database mid-write makes a reader wait at all.
const BUSY_TIMEOUT: Duration = Duration::from_secs(1);

/// At most this many `quick_check` findings are kept for the log.
const MAX_REPORTED_FINDINGS: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DeferredOutcome {
    /// `quick_check` returned `ok`; the marker was written.
    Verified,
    /// Another process (the engine) verified the file in the meantime.
    AlreadyVerified { verified_at: u64 },
    /// The marker is no longer merely stale (or the file is gone): whatever
    /// happened, the next start's blocking check is the one to judge it.
    LeftToNextStart { why: String },
    /// Damage found. The marker was removed; the database was not touched.
    Damaged { detail: String },
    /// The scan did not run to a verdict. Nothing was changed.
    NoVerdict { reason: String },
}

/// What one read-only scan established.
enum Scan {
    Ok,
    Damaged(String),
    NoVerdict(String),
}

static SCHEDULED: AtomicBool = AtomicBool::new(false);

/// Set when the background scan found damage, for the health surface.
static DAMAGE_FOUND: Mutex<Option<String>> = Mutex::new(None);

/// Start the one background scan this process owes. Returns at once.
///
/// The thread is detached and holds nothing a shutdown waits for: process
/// exit ends it mid-sleep or mid-scan, and a read-only scan that is cut off
/// leaves nothing behind.
pub(crate) fn schedule(db_path: PathBuf) {
    if SCHEDULED.swap(true, Ordering::SeqCst) {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("4da-deferred-quick-check".to_string())
        .spawn(move || {
            std::thread::sleep(DEFERRED_CHECK_DELAY);
            let outcome = run(&db_path, now_unix());
            report(&db_path, &outcome);
        });
    if let Err(e) = spawned {
        warn!(
            target: "4da::db::recovery",
            error = %e,
            "Could not start the deferred quick_check; the marker stays stale and the next start decides"
        );
    }
}

/// The damage the background scan found this session, if any.
pub(crate) fn damage_found() -> Option<String> {
    DAMAGE_FOUND.lock().clone()
}

/// Re-read the marker, scan if the check is still owed, and make the marker
/// agree with the verdict. Never touches the database file.
pub(crate) fn run(db_path: &Path, now: u64) -> DeferredOutcome {
    if !db_path.exists() {
        return DeferredOutcome::LeftToNextStart {
            why: "the database file is no longer there".to_string(),
        };
    }
    match decide(read_marker(db_path), now, db_created_unix(db_path), 0) {
        CheckDecision::Skip { verified_at } => {
            return DeferredOutcome::AlreadyVerified { verified_at }
        }
        CheckDecision::Run(CheckReason::MarkerStale { .. }) => {}
        CheckDecision::Run(other) => {
            return DeferredOutcome::LeftToNextStart {
                why: format!("the marker is no longer merely stale ({other:?})"),
            }
        }
    }
    match scan_read_only(db_path) {
        Scan::Ok => {
            write_marker(db_path, now);
            DeferredOutcome::Verified
        }
        Scan::Damaged(detail) => {
            invalidate(db_path);
            DeferredOutcome::Damaged { detail }
        }
        Scan::NoVerdict(reason) => DeferredOutcome::NoVerdict { reason },
    }
}

/// `PRAGMA quick_check` on a connection of its own that cannot write.
fn scan_read_only(db_path: &Path) -> Scan {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = match Connection::open_with_flags(db_path, flags) {
        Ok(conn) => conn,
        Err(e) => return classify_error(&e, "open"),
    };
    if let Err(e) = conn.busy_timeout(BUSY_TIMEOUT) {
        return Scan::NoVerdict(format!("could not set the busy timeout: {e}"));
    }
    let findings: rusqlite::Result<Vec<String>> = conn
        .prepare("PRAGMA quick_check")
        .and_then(|mut stmt| stmt.query_map([], |row| row.get(0))?.collect());
    match findings {
        Ok(rows) if rows.len() == 1 && rows[0] == "ok" => Scan::Ok,
        Ok(rows) if rows.is_empty() => Scan::NoVerdict("quick_check returned no rows".to_string()),
        Ok(rows) => Scan::Damaged(format!(
            "{} finding(s): {}",
            rows.len(),
            rows.iter()
                .take(MAX_REPORTED_FINDINGS)
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join("; ")
        )),
        Err(e) => classify_error(&e, "quick_check"),
    }
}

/// Only SQLite saying the file itself is malformed counts as damage. A lock,
/// an I/O error on a starved disk or a file that cannot be opened is no
/// verdict: acting on it would repeat "an error is not evidence".
fn classify_error(e: &rusqlite::Error, stage: &str) -> Scan {
    let malformed = matches!(
        e,
        rusqlite::Error::SqliteFailure(f, _)
            if matches!(f.code, ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase)
    );
    if malformed {
        Scan::Damaged(format!("{stage}: {e}"))
    } else {
        Scan::NoVerdict(format!("{stage}: {e}"))
    }
}

/// Say what happened, and put damage on the health surface.
fn report(db_path: &Path, outcome: &DeferredOutcome) {
    let path = db_path.display();
    match outcome {
        DeferredOutcome::Verified => info!(
            target: "4da::db::recovery",
            %path,
            "Deferred quick_check passed; marker written"
        ),
        DeferredOutcome::AlreadyVerified { verified_at } => info!(
            target: "4da::db::recovery",
            verified_at,
            "Deferred quick_check not needed: another process verified the database in the meantime"
        ),
        DeferredOutcome::LeftToNextStart { why } => info!(
            target: "4da::db::recovery",
            %why,
            "Deferred quick_check not run; the next start's blocking check decides"
        ),
        DeferredOutcome::NoVerdict { reason } => warn!(
            target: "4da::db::recovery",
            %reason,
            "Deferred quick_check reached NO VERDICT; the marker is left as it was and the next start decides"
        ),
        DeferredOutcome::Damaged { detail } => {
            error!(
                target: "4da::db::recovery",
                %path,
                %detail,
                "Deferred quick_check FOUND DAMAGE in the database. The file has NOT been moved or \
                 changed while the app is using it. The marker was removed, so the next start runs \
                 the full check and restores from a backup or quarantines the file"
            );
            *DAMAGE_FOUND.lock() = Some(detail.clone());
        }
    }
}

#[cfg(test)]
#[path = "deferred_check_tests.rs"]
mod tests;
