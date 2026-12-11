#!/usr/bin/env node
// SPDX-License-Identifier: FSL-1.1-Apache-2.0
'use strict';

// What the scheduled Validate run says about main, as data. The `main health
// report` job in .github/workflows/validate.yml fetches the inputs, calls
// buildReport and applies the answer to the one `main-health` issue. The
// decision lives here, apart from the API calls, so it can be tested.
//
// Why this exists. The report used to know one thing: whether `Validate
// Success` passed. On 2026-12-10 GitHub assigned no runner to the macOS leg
// ("The job was not acquired by Runner of type hosted even after multiple
// attempts"), nothing in the repository had failed, and the report opened
// "main is RED ... Every PR is blocked until main is fixed". Both halves were
// false: no test had run, and pull requests never run that leg. Now it reads
// the run's jobs and says which legs did not pass and whether one ever started.

/** Jobs that only report on the others; they fail because another job did. */
const REPORTERS = new Set(['Validate Success', 'main health report']);

/**
 * Legs that run on the schedule (or by hand) and never on a pull request or in
 * the merge queue. A failure here blocks no merge. The names are the `name:` of
 * the jobs in validate.yml; main-health-report.test.cjs fails if they drift.
 */
const SCHEDULE_ONLY = new Set(['Rust (macos, nightly)']);

/**
 * .github/workflows/rerun-unstarted.yml runs a run again while its attempt
 * number is below this, so a job that never started is reported only once the
 * last attempt has ended the same way.
 */
const MAX_ATTEMPTS = 3;

/** True for a job GitHub cancelled before any runner picked it up. */
function neverStarted(job) {
  return job.conclusion === 'cancelled' && !job.runner_id && (job.steps || []).length === 0;
}

/** The legs of a run that did not pass, without the two reporting jobs. */
function failedLegs(jobs) {
  return (jobs || [])
    .filter((j) => j.status === 'completed' && j.conclusion !== 'success' && j.conclusion !== 'skipped')
    .filter((j) => !REPORTERS.has(j.name))
    .map((j) => ({ name: j.name, conclusion: j.conclusion, neverStarted: neverStarted(j) }));
}

/**
 * Decide what the main-health issue should say.
 *
 * @param {object} input
 * @param {string} input.validateResult result of the `Validate Success` job
 * @param {object[]} input.jobs this attempt's jobs, as the REST API returns them
 *   (empty when they could not be listed: the report then names no leg)
 * @param {number} input.attempt this run's attempt number, starting at 1
 * @param {object[]} input.expired REMOVE BY markers past their date
 * @param {object[]} input.dueSoon REMOVE BY markers inside the runway
 * @param {string} input.today YYYY-MM-DD
 * @param {string} input.runUrl link to this run
 * @returns {{action: 'wait'|'close'|'report', title?: string, body: string, fail: boolean}}
 *   wait: leave the issue alone, the run is about to be run again;
 *   close: close an open issue with `body` as the last comment;
 *   report: open the issue, or add `body` to it and retitle it.
 */
function buildReport({ validateResult, jobs, attempt, expired, dueSoon, today, runUrl }) {
  const red = validateResult !== 'success';
  const legs = red ? failedLegs(jobs) : [];
  const due = dueSoon || [];

  // Nothing ran, so there is nothing to report yet: rerun-unstarted.yml runs
  // these jobs again and this job with them.
  if (red && legs.length > 0 && legs.every((l) => l.neverStarted) && attempt < MAX_ATTEMPTS) {
    return {
      action: 'wait',
      fail: false,
      body:
        `GitHub assigned no runner to: ${legs.map((l) => l.name).join(', ')} (attempt ${attempt} of ${MAX_ATTEMPTS}). ` +
        'Nothing ran, so nothing is reported; rerun-unstarted.yml runs these jobs again.',
    };
  }

  if (!red && due.length === 0) {
    return {
      action: 'close',
      fail: false,
      body: `Resolved on ${today}: scheduled Validate is green on main and no REMOVE BY deadline is within the runway. ${runUrl}`,
    };
  }

  const scheduleOnly = legs.length > 0 && legs.every((l) => SCHEDULE_ONLY.has(l.name));
  const lines = [];
  if (red) {
    if (scheduleOnly) {
      lines.push(
        `## A scheduled-only leg did not pass (${validateResult})`,
        'Pull requests and the merge queue do not run this leg, so they are not blocked. main is not proven on that platform until it passes.',
      );
    } else {
      lines.push(
        `## RED: Validate fails on main (${validateResult})`,
        'Every PR is blocked until main is fixed, whatever it touches.',
      );
    }
    if (legs.length > 0) {
      const runId = String(runUrl).split('/').pop();
      lines.push('', 'Legs that did not pass:');
      for (const l of legs) {
        const why = l.neverStarted
          ? `GitHub assigned no runner in ${attempt} attempt(s); nothing ran. Run it again: \`gh run rerun ${runId} --failed\``
          : l.conclusion;
        lines.push(`- ${l.name}: ${why}`);
      }
      lines.push('', runUrl, '');
    } else {
      lines.push('Failing legs are in the run:', runUrl, '');
    }
    const blocking = (expired || []).filter((e) => !e.allowlisted);
    if (blocking.length > 0) {
      lines.push('Expired REMOVE BY markers (Repo guards):');
      for (const e of blocking) lines.push(`- \`${e.rel}:${e.lineNo}\` due ${e.date}`);
      lines.push('');
    }
  }
  if (due.length > 0) {
    lines.push(
      '## Due soon: REMOVE BY deadlines inside the 14-day runway',
      'Each one turns Repo guards red for EVERY PR on its date. Delete the code, or move the date with a written reason.',
      '',
    );
    for (const e of [...due].sort((a, b) => a.date.localeCompare(b.date))) {
      lines.push(`- \`${e.rel}:${e.lineNo}\` due **${e.date}**`);
    }
  }

  let title;
  if (!red) title = `main health: ${due.length} REMOVE BY deadline(s) due within 14 days`;
  else if (scheduleOnly) title = `main health: a scheduled-only leg did not pass (${today})`;
  else title = `main is RED: required Validate fails on main (${today})`;

  return { action: 'report', title, body: lines.join('\n'), fail: red };
}

module.exports = { REPORTERS, SCHEDULE_ONLY, MAX_ATTEMPTS, neverStarted, failedLegs, buildReport };
