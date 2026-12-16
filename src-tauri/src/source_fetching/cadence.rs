// SPDX-License-Identifier: FSL-1.1-Apache-2.0
//! Whether a background refresh fetches a source this cycle.
//!
//! A refresh runs every few minutes (10 by default) in the app, and again in
//! every scheduled engine process. Two persisted facts decide each source, so
//! the answer is the same in whichever process asks:
//!
//! - `sources.last_fetch`, the last successful fetch, against the source's own
//!   floor ([`Source::min_refetch_secs`]). The floor used to be a flat five
//!   minutes for every source, which let a 10-minute refresh spend the GitHub
//!   Advisory API's hourly budget (`sources/cve.rs`).
//! - `source_health.retry_after_secs`, the wait a server announced with its
//!   last rate-limit answer ([`Database::rate_limit_cooldown_remaining_secs`]).

use chrono::NaiveDateTime;
use tracing::info;

use crate::db::Database;
use crate::sources::Source;

/// The format of `sources.last_fetch` (SQLite `datetime('now')`, UTC).
const LAST_FETCH_FORMAT: &str = "%Y-%m-%d %H:%M:%S";

/// What a cycle does with one source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FetchGate {
    /// Fetch it.
    Due,
    /// Its last successful fetch is younger than its floor.
    FetchedRecently { age_secs: i64, floor_secs: u64 },
    /// Its server answered the last attempt with a rate limit and named a
    /// wait that has not passed.
    CoolingDown { remaining_secs: i64 },
}

impl FetchGate {
    /// Log why `source_type` is skipped. Nothing for a source that is due.
    pub(crate) fn log_skip(self, source_type: &str) {
        match self {
            FetchGate::Due => {}
            FetchGate::FetchedRecently {
                age_secs,
                floor_secs,
            } => {
                info!(target: "4da::cache", source = source_type, age_secs, floor_secs, "Skipping source fetched recently");
            }
            FetchGate::CoolingDown { remaining_secs } => {
                info!(target: "4da::cache", source = source_type, remaining_secs, "Skipping source inside the wait its last rate limit announced");
            }
        }
    }
}

/// The gate for `source` now, from what the database holds about it.
pub(crate) fn fetch_gate(db: &Database, source: &dyn Source) -> FetchGate {
    let source_type = source.source_type();
    decide(
        db.get_source_last_fetch(source_type)
            .ok()
            .flatten()
            .as_deref(),
        source.min_refetch_secs(),
        db.rate_limit_cooldown_remaining_secs(source_type),
        chrono::Utc::now().naive_utc(),
    )
}

/// The gate, from its inputs.
///
/// An announced wait comes first: it applies to a source that has never been
/// fetched too. After that a source is due unless a readable `last_fetch`
/// puts its last success inside the floor. Never fetched, a stamp that does
/// not parse, and a stamp from the future (the clock was set back) all read as
/// due, so a damaged stamp costs one fetch and never silences a source.
pub(crate) fn decide(
    last_fetch: Option<&str>,
    floor_secs: u64,
    cooldown_remaining_secs: Option<i64>,
    now: NaiveDateTime,
) -> FetchGate {
    if let Some(remaining_secs) = cooldown_remaining_secs.filter(|secs| *secs > 0) {
        return FetchGate::CoolingDown { remaining_secs };
    }
    let Some(fetched_at) =
        last_fetch.and_then(|at| NaiveDateTime::parse_from_str(at, LAST_FETCH_FORMAT).ok())
    else {
        return FetchGate::Due;
    };
    let age_secs = (now - fetched_at).num_seconds();
    let floor = i64::try_from(floor_secs).unwrap_or(i64::MAX);
    if (0..floor).contains(&age_secs) {
        FetchGate::FetchedRecently {
            age_secs,
            floor_secs,
        }
    } else {
        FetchGate::Due
    }
}

#[cfg(test)]
#[path = "cadence_tests.rs"]
mod tests;
