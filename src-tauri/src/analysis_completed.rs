// SPDX-License-Identifier: FSL-1.1-Apache-2.0
//! The time an analysis last completed, as `AnalysisState.last_completed_at` holds it.
//!
//! The writers stored `2026-12-14 22:01:04` (UTC, SQLite's form) while the two readers parsed
//! RFC 3339, so neither reader ever read a time:
//!
//! - the morning brief's freshness gate (`monitoring.rs`) took every analysis for stale, asked for
//!   another one and then waited its full five ticks, so the brief was five minutes late every day
//!   and the log said "Pre-briefing analysis timeout" (all 4 briefs in the logs of 2026-12-10 to 12-14,
//!   each with an analysis that had finished within 20 seconds);
//! - the signal terminal's status showed the raw timestamp where "5m ago" was meant.
//!
//! One format, written and read here, so the two sides cannot drift apart again.

use chrono::{DateTime, Duration, NaiveDateTime, Utc};

/// The stored form: UTC, as SQLite writes `datetime('now')`.
const STORED: &str = "%Y-%m-%d %H:%M:%S";

/// `at` as `last_completed_at` stores it.
pub(crate) fn stamp(at: DateTime<Utc>) -> String {
    at.format(STORED).to_string()
}

/// The time a stored `last_completed_at` names, or `None` when it is not a time. RFC 3339 is read
/// too: a state file or a caller that wrote one is not turned away.
pub(crate) fn parse(stored: &str) -> Option<DateTime<Utc>> {
    let text = stored.trim();
    NaiveDateTime::parse_from_str(text, STORED)
        .ok()
        .map(|naive| naive.and_utc())
        .or_else(|| {
            DateTime::parse_from_rfc3339(text)
                .ok()
                .map(|with_offset| with_offset.with_timezone(&Utc))
        })
}

/// Whether an analysis completed less than `max_age` before `now`. No time, or text that is not
/// one, is not fresh.
pub(crate) fn completed_within(
    stored: Option<&str>,
    now: DateTime<Utc>,
    max_age: Duration,
) -> bool {
    stored
        .and_then(parse)
        .is_some_and(|completed| now.signed_duration_since(completed) < max_age)
}

/// "just now", "5m ago", "3h ago", "2d ago" for a stored time; the text itself when it is not a time.
pub(crate) fn ago(stored: &str, now: DateTime<Utc>) -> String {
    let Some(completed) = parse(stored) else {
        return stored.to_string();
    };
    let elapsed = now.signed_duration_since(completed);
    if elapsed.num_minutes() < 1 {
        "just now".to_string()
    } else if elapsed.num_minutes() < 60 {
        format!("{}m ago", elapsed.num_minutes())
    } else if elapsed.num_hours() < 24 {
        format!("{}h ago", elapsed.num_hours())
    } else {
        format!("{}d ago", elapsed.num_days())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn at(h: u32, m: u32, s: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 14, h, m, s)
            .single()
            .expect("a valid time")
    }

    #[test]
    fn what_is_written_is_read_back() {
        let completed = at(22, 1, 4);
        let stored = stamp(completed);
        assert_eq!(stored, "2026-12-14 22:01:04");
        assert_eq!(parse(&stored), Some(completed));
    }

    #[test]
    fn rfc_3339_is_read_too_and_other_text_is_no_time() {
        assert_eq!(parse("2026-12-14T22:01:04Z"), Some(at(22, 1, 4)));
        assert_eq!(parse("2026-12-15T08:01:04+10:00"), Some(at(22, 1, 4)));
        assert_eq!(parse(" 2026-12-14 22:01:04 "), Some(at(22, 1, 4)));
        assert_eq!(parse(""), None);
        assert_eq!(parse("yesterday"), None);
        assert_eq!(parse("2026-12-14"), None);
    }

    /// The brief's gate: the analysis of 22:01:04 is fresh at 22:01:48 (the next tick), which the
    /// RFC 3339 parse never saw, and stale four hours later.
    #[test]
    fn an_analysis_that_just_finished_is_fresh_for_four_hours() {
        let stored = stamp(at(18, 0, 0));
        let four_hours = Duration::hours(4);
        assert!(completed_within(
            Some("2026-12-14 22:01:04"),
            at(22, 1, 48),
            four_hours
        ));
        assert!(completed_within(Some(&stored), at(21, 59, 59), four_hours));
        assert!(!completed_within(Some(&stored), at(22, 0, 0), four_hours));
        assert!(!completed_within(Some(&stored), at(23, 30, 0), four_hours));
    }

    #[test]
    fn no_time_is_never_fresh() {
        let four_hours = Duration::hours(4);
        assert!(!completed_within(None, at(22, 0, 0), four_hours));
        assert!(!completed_within(Some(""), at(22, 0, 0), four_hours));
        assert!(!completed_within(
            Some("not a time"),
            at(22, 0, 0),
            four_hours
        ));
    }

    #[test]
    fn ago_says_how_long_and_keeps_text_that_is_no_time() {
        let stored = "2026-12-14 12:00:00";
        assert_eq!(ago(stored, at(12, 0, 30)), "just now");
        assert_eq!(ago(stored, at(12, 5, 0)), "5m ago");
        assert_eq!(ago(stored, at(15, 10, 0)), "3h ago");
        assert_eq!(ago(stored, at(12, 0, 0) + Duration::days(2)), "2d ago");
        assert_eq!(ago("not a time", at(12, 0, 0)), "not a time");
    }
}
