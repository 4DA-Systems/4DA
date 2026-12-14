// SPDX-License-Identifier: FSL-1.1-Apache-2.0
//! The time budget of one `--engine-once` run.
//!
//! The scheduled task never starts a second instance, so a run that does not
//! end blocks every refresh after it. On 2026-12-14 one run, suspended by
//! another program and then starved of disk, stayed alive for about six hours
//! and every 10-minute start in between was refused.
//!
//! The budget is cooperative: the cycle asks before each step, and once the
//! run is over budget every remaining step is skipped, the run says which,
//! and the process leaves through its normal clean-shutdown path. No thread
//! ever ends the process from outside a step: that could cut a write in half
//! and would read as an unclean exit on the next start. A step that is itself
//! stuck is what the task's own limit is for
//! (`engine_scheduler::TASK_TIME_LIMIT_MINUTES`).
//!
//! Elapsed time is read from `Instant`, which is monotonic and keeps counting
//! while the process is suspended, so a run that was frozen for hours finds
//! itself over budget at the first step boundary after it resumes.

use std::time::{Duration, Instant};

use tracing::warn;

/// How long one `--engine-once` run may take before it stops starting steps.
/// A healthy cycle takes a few minutes; this leaves the task's hard limit
/// ten minutes for the step in progress to finish.
pub(super) const ENGINE_ONCE_BUDGET: Duration = Duration::from_mins(20);

// The task's hard limit must leave the soft deadline room to act first.
const _: () =
    assert!(ENGINE_ONCE_BUDGET.as_secs() < crate::engine_scheduler::TASK_TIME_LIMIT_MINUTES * 60);

/// Asked before each cycle step; remembers every step it turned away.
pub(super) struct RunBudget {
    started: Instant,
    limit: Option<Duration>,
    skipped: Vec<&'static str>,
}

impl RunBudget {
    /// The budget of a scheduled one-shot run, counted from process start.
    pub(super) fn engine_once(started: Instant) -> Self {
        Self {
            started,
            limit: Some(ENGINE_ONCE_BUDGET),
            skipped: Vec::new(),
        }
    }

    /// The daemon loop paces itself and holds no scheduled task: no budget.
    pub(super) fn unlimited() -> Self {
        Self {
            started: Instant::now(),
            limit: None,
            skipped: Vec::new(),
        }
    }

    /// May `step` start now? A refusal is remembered for the report.
    pub(super) fn allows(&mut self, step: &'static str) -> bool {
        self.allows_at(step, self.started.elapsed())
    }

    fn allows_at(&mut self, step: &'static str, elapsed: Duration) -> bool {
        match self.limit {
            Some(limit) if elapsed >= limit => {
                if !self.skipped.contains(&step) {
                    self.skipped.push(step);
                }
                false
            }
            _ => true,
        }
    }

    /// One line for the run receipt; `None` while nothing was skipped.
    pub(super) fn note(&self) -> Option<String> {
        if self.skipped.is_empty() {
            return None;
        }
        Some(format!(
            "run budget of {} min exceeded; skipped: {}",
            self.limit.unwrap_or_default().as_secs() / 60,
            self.skipped.join(", ")
        ))
    }

    /// Say which steps the budget cut, once, at the end of the cycle.
    pub(super) fn warn_if_cut_short(&self) {
        if self.skipped.is_empty() {
            return;
        }
        warn!(
            target: "4da::headless",
            elapsed_secs = self.started.elapsed().as_secs(),
            budget_secs = self.limit.unwrap_or_default().as_secs(),
            skipped = %self.skipped.join(", "),
            "Engine run went over its time budget — remaining steps skipped; exiting cleanly so the next scheduled run can start"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINUTE: Duration = Duration::from_mins(1);

    #[test]
    fn steps_run_until_the_budget_is_spent_and_never_after() {
        let mut budget = RunBudget::engine_once(Instant::now());
        assert!(budget.allows_at("dependency scan", Duration::ZERO));
        assert!(budget.allows_at("advisory sync", 19 * MINUTE + Duration::from_secs(59)));
        assert_eq!(budget.note(), None);

        assert!(!budget.allows_at("source fetch", 20 * MINUTE));
        assert!(!budget.allows_at("scoring", 21 * MINUTE));
        assert_eq!(
            budget.note().as_deref(),
            Some("run budget of 20 min exceeded; skipped: source fetch, scoring")
        );
    }

    #[test]
    fn a_run_resumed_after_hours_of_suspension_is_over_budget_at_its_next_step() {
        // The clock kept counting while the process was frozen: the first
        // question after the thaw sees all six hours.
        let mut budget = RunBudget::engine_once(Instant::now());
        assert!(budget.allows_at("dependency scan", 2 * MINUTE));
        assert!(!budget.allows_at("advisory sync", 6 * 60 * MINUTE));
        assert!(!budget.allows_at("database maintenance", 6 * 60 * MINUTE));
    }

    #[test]
    fn a_step_asked_about_twice_is_named_once() {
        let mut budget = RunBudget::engine_once(Instant::now());
        for _ in 0..4 {
            assert!(!budget.allows_at("never-scored backfill", 25 * MINUTE));
        }
        assert_eq!(
            budget.note().as_deref(),
            Some("run budget of 20 min exceeded; skipped: never-scored backfill")
        );
    }

    #[test]
    fn the_real_clock_allows_a_run_that_has_just_started() {
        let mut budget = RunBudget::engine_once(Instant::now());
        assert!(budget.allows("dependency scan"));
        assert_eq!(budget.note(), None);
    }

    #[test]
    fn the_daemon_has_no_budget() {
        let mut budget = RunBudget::unlimited();
        assert!(budget.allows_at("scoring", 48 * 60 * MINUTE));
        assert_eq!(budget.note(), None);
    }

    #[test]
    fn the_soft_deadline_is_twenty_minutes_and_below_the_task_limit() {
        assert_eq!(ENGINE_ONCE_BUDGET, 20 * MINUTE);
        assert!(
            ENGINE_ONCE_BUDGET
                < Duration::from_mins(crate::engine_scheduler::TASK_TIME_LIMIT_MINUTES)
        );
    }
}
