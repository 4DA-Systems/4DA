// SPDX-License-Identifier: FSL-1.1-Apache-2.0
'use strict';

const { test } = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');
const {
  REPORTERS,
  SCHEDULE_ONLY,
  MAX_ATTEMPTS,
  neverStarted,
  failedLegs,
  buildReport,
} = require('./main-health-report.cjs');

const TODAY = '2026-12-11';
const RUN_URL = 'https://github.com/4DA-Systems/4DA/actions/runs/48639486946';

const job = (name, conclusion, runner_id = 1000054000, steps = 9) => ({
  name,
  status: 'completed',
  conclusion,
  runner_id,
  steps: Array.from({ length: steps }, (_, i) => ({ number: i + 1 })),
});

// The jobs of scheduled run 48639486946, attempt 1 (2026-12-10), reduced to the
// fields the report reads: GitHub assigned no runner to the macOS leg, and the
// two reporting jobs failed because of it.
const NO_RUNNER_1210 = [
  job('Repo guards', 'success'),
  job('Rust (default)', 'success'),
  job('Rust (windows)', 'success'),
  job('Detect changes', 'skipped', 0, 0),
  job('Rust (macos, nightly)', 'cancelled', 0, 0),
  job('Validate Success', 'failure', 1000054138, 3),
  job('main health report', 'failure', 1000054139, 7),
];

// Scheduled run 47866889748 (2026-12-07): the same missing runner, beside three
// legs that ran and failed on a yanked crate.
const REAL_FAILURES_1207 = [
  job('Repo guards', 'success'),
  job('Rust (macos, nightly)', 'cancelled', 0, 0),
  job('Depengine (pure crate + wasm)', 'failure', 1000052778, 20),
  job('Relay', 'failure', 1000052781, 11),
  job('Rust (default)', 'failure', 1000052783, 18),
  job('Validate Success', 'failure', 1000052791, 3),
  job('main health report', 'failure', 1000052792, 7),
];

const report = (over) =>
  buildReport({
    validateResult: 'failure',
    jobs: NO_RUNNER_1210,
    attempt: 1,
    expired: [],
    dueSoon: [],
    today: TODAY,
    runUrl: RUN_URL,
    ...over,
  });

test('a job with no runner and no step never started', () => {
  assert.strictEqual(neverStarted(job('x', 'cancelled', 0, 0)), true);
  assert.strictEqual(neverStarted({ name: 'x', conclusion: 'cancelled', runner_id: null, steps: [] }), true);
});

test('a job cancelled after a runner picked it up did start', () => {
  assert.strictEqual(neverStarted(job('x', 'cancelled', 1000054000, 4)), false);
  assert.strictEqual(neverStarted(job('x', 'cancelled', 1000054000, 0)), false);
  assert.strictEqual(neverStarted(job('x', 'failure', 0, 0)), false);
});

test('failed legs leave out the reporting jobs, successes and skips', () => {
  assert.deepStrictEqual(failedLegs(NO_RUNNER_1210), [
    { name: 'Rust (macos, nightly)', conclusion: 'cancelled', neverStarted: true },
  ]);
  assert.strictEqual(failedLegs(REAL_FAILURES_1207).length, 4);
  assert.deepStrictEqual(failedLegs(undefined), []);
});

test('a job still running is not a failed leg', () => {
  const running = { name: 'Rust (windows)', status: 'in_progress', conclusion: null, runner_id: 7, steps: [{}] };
  assert.deepStrictEqual(failedLegs([running]), []);
});

test('2026-12-10: only the missing runner, first attempt: wait, open nothing, do not fail', () => {
  const r = report({});
  assert.strictEqual(r.action, 'wait');
  assert.strictEqual(r.fail, false);
  assert.match(r.body, /Rust \(macos, nightly\)/);
  assert.match(r.body, /attempt 1 of 3/);
});

test('still waiting on the attempt before the last', () => {
  assert.strictEqual(report({ attempt: MAX_ATTEMPTS - 1 }).action, 'wait');
});

test('no runner on the last attempt is reported, and does not claim pull requests are blocked', () => {
  const r = report({ attempt: MAX_ATTEMPTS });
  assert.strictEqual(r.action, 'report');
  assert.strictEqual(r.fail, true);
  assert.strictEqual(r.title, `main health: a scheduled-only leg did not pass (${TODAY})`);
  assert.match(r.body, /are not blocked/);
  assert.doesNotMatch(r.body, /Every PR is blocked/);
  assert.match(r.body, /- Rust \(macos, nightly\): GitHub assigned no runner in 3 attempt\(s\)/);
  assert.match(r.body, /gh run rerun 48639486946 --failed/);
  // The link stands on a line of its own.
  assert.strictEqual(r.body.split('\n').filter((line) => line === RUN_URL).length, 1);
});

test('2026-12-07: a leg that ran and failed is red at once, whatever else never started', () => {
  const r = report({ jobs: REAL_FAILURES_1207 });
  assert.strictEqual(r.action, 'report');
  assert.strictEqual(r.fail, true);
  assert.strictEqual(r.title, `main is RED: required Validate fails on main (${TODAY})`);
  assert.match(r.body, /Every PR is blocked until main is fixed/);
  assert.match(r.body, /- Rust \(default\): failure/);
  assert.match(r.body, /- Relay: failure/);
  assert.match(r.body, /- Depengine \(pure crate \+ wasm\): failure/);
  assert.match(r.body, /- Rust \(macos, nightly\): GitHub assigned no runner/);
  assert.doesNotMatch(r.body, /Validate Success|main health report/);
});

test('the scheduled-only leg failing its tests is reported at once, as not blocking merges', () => {
  const jobs = [job('Repo guards', 'success'), job('Rust (macos, nightly)', 'failure', 1000054000, 9), job('Validate Success', 'failure')];
  const r = report({ jobs });
  assert.strictEqual(r.action, 'report');
  assert.strictEqual(r.title, `main health: a scheduled-only leg did not pass (${TODAY})`);
  assert.match(r.body, /- Rust \(macos, nightly\): failure/);
  assert.match(r.body, /are not blocked/);
});

test('a leg the merge queue runs is never called scheduled-only', () => {
  const jobs = [job('Rust (windows)', 'cancelled', 0, 0), job('Validate Success', 'failure')];
  const last = report({ jobs, attempt: MAX_ATTEMPTS });
  assert.strictEqual(last.title, `main is RED: required Validate fails on main (${TODAY})`);
  assert.match(last.body, /Every PR is blocked/);
  // It never started either, so the earlier attempts wait for the rerun.
  assert.strictEqual(report({ jobs }).action, 'wait');
});

test('red with no job list (the API call failed) falls back to the plain red report', () => {
  const r = report({ jobs: [] });
  assert.strictEqual(r.action, 'report');
  assert.strictEqual(r.fail, true);
  assert.strictEqual(r.title, `main is RED: required Validate fails on main (${TODAY})`);
  assert.match(r.body, /Failing legs are in the run:/);
});

test('green with nothing due closes the issue', () => {
  const r = report({ validateResult: 'success', jobs: [] });
  assert.strictEqual(r.action, 'close');
  assert.strictEqual(r.fail, false);
  assert.match(r.body, /^Resolved on 2026-12-11: scheduled Validate is green/);
});

test('green with a REMOVE BY deadline in the runway reports it without failing', () => {
  const dueSoon = [
    { rel: 'src/b.ts', lineNo: 9, date: '2026-12-20' },
    { rel: 'src/a.ts', lineNo: 4, date: '2026-12-15' },
  ];
  const r = report({ validateResult: 'success', jobs: [], dueSoon });
  assert.strictEqual(r.action, 'report');
  assert.strictEqual(r.fail, false);
  assert.strictEqual(r.title, 'main health: 2 REMOVE BY deadline(s) due within 14 days');
  assert.ok(r.body.indexOf('2026-12-15') < r.body.indexOf('2026-12-20'), 'soonest first');
});

test('red lists expired REMOVE BY markers that are not allowlisted', () => {
  const expired = [
    { rel: 'src/x.rs', lineNo: 3, date: '2026-12-01' },
    { rel: 'src/y.rs', lineNo: 8, date: '2026-12-02', allowlisted: true },
  ];
  const r = report({ jobs: REAL_FAILURES_1207, expired });
  assert.match(r.body, /`src\/x\.rs:3` due 2026-12-01/);
  assert.doesNotMatch(r.body, /src\/y\.rs/);
});

// ── The script inside validate.yml, run against a stand-in for the GitHub API ──
// buildReport decides; the workflow's script fetches and applies. A decision that
// is right here and applied wrongly there (a wrong field, a missing await, an
// issue opened in the "wait" case) would otherwise first show on a scheduled run.

const WORKFLOWS = path.join(__dirname, '..', '.github', 'workflows');
const AsyncFunction = Object.getPrototypeOf(async () => {}).constructor;

/** The `script:` of the main-health job, exactly as validate.yml has it. */
function inlineScript() {
  const validate = fs.readFileSync(path.join(WORKFLOWS, 'validate.yml'), 'utf8').replace(/\r\n/g, '\n');
  const job = validate.slice(validate.indexOf('\n  main-health:\n'));
  const m = job.match(/\n          script: \|\n((?:            .*\n|\n)+)/);
  assert.ok(m, 'main-health job has no script block');
  return m[1].split('\n').map((l) => l.replace(/^ {12}/, '')).join('\n');
}

/**
 * Run the workflow's script. `scan` stands in for the REMOVE BY scan (the real
 * one reads the tree and changes with the date); everything else is the real code.
 */
async function runInline({ validateResult, attempt = 1, jobs = [], openIssues = [], jobsFail = false, scan = {} }) {
  const calls = [];
  const rec = (name) => async (args) => {
    calls.push([name, args]);
    return name === 'create' ? { data: { number: 4242 } } : { data: openIssues };
  };
  const github = {
    paginate: async (route, args) => {
      calls.push(['paginate', route, args]);
      if (jobsFail) throw new Error('HTTP 403');
      return jobs;
    },
    rest: { issues: { listForRepo: rec('listForRepo'), createComment: rec('createComment'), update: rec('update'), create: rec('create') } },
  };
  const core = {};
  for (const k of ['info', 'notice', 'warning', 'setFailed']) core[k] = (msg) => calls.push([k, msg]);
  const context = { repo: { owner: '4DA-Systems', repo: '4DA' }, runId: 48639486946 };
  const fakeRequire = (id) =>
    /check-remove-by\.cjs$/.test(id)
      ? { scanRepo: () => ({ today: TODAY, expired: [], dueSoon: [], ...scan }) }
      : require(id);
  const env = {
    VALIDATE_RESULT: validateResult,
    GITHUB_RUN_ATTEMPT: String(attempt),
    GITHUB_WORKSPACE: path.join(__dirname, '..'),
    GITHUB_SERVER_URL: 'https://github.com',
    GITHUB_REPOSITORY: '4DA-Systems/4DA',
    GITHUB_RUN_ID: '48639486946',
  };
  const saved = Object.fromEntries(Object.keys(env).map((k) => [k, process.env[k]]));
  Object.assign(process.env, env);
  try {
    await new AsyncFunction('github', 'context', 'core', 'require', inlineScript())(github, context, core, fakeRequire);
  } finally {
    for (const [k, v] of Object.entries(saved)) {
      if (v === undefined) delete process.env[k];
      else process.env[k] = v;
    }
  }
  return { calls, names: calls.map((c) => c[0]) };
}

test('workflow script: no runner on attempt 1 touches no issue and does not fail the job', async () => {
  const { calls, names } = await runInline({ validateResult: 'failure', jobs: NO_RUNNER_1210, openIssues: [] });
  assert.deepStrictEqual(names, ['paginate', 'notice']);
  assert.match(calls[1][1], /assigned no runner to: Rust \(macos, nightly\)/);
  // It asks for THIS attempt's jobs of THIS run.
  assert.strictEqual(calls[0][1], 'GET /repos/{owner}/{repo}/actions/runs/{run_id}/attempts/{attempt_number}/jobs');
  assert.deepStrictEqual(calls[0][2], { owner: '4DA-Systems', repo: '4DA', run_id: 48639486946, attempt_number: 1, per_page: 100 });
});

test('workflow script: no runner on the last attempt opens the issue with the truthful title and fails the job', async () => {
  const { calls, names } = await runInline({ validateResult: 'failure', attempt: 3, jobs: NO_RUNNER_1210 });
  assert.deepStrictEqual(names, ['paginate', 'listForRepo', 'create', 'info', 'setFailed']);
  const created = calls[2][1];
  assert.strictEqual(created.title, `main health: a scheduled-only leg did not pass (${TODAY})`);
  assert.deepStrictEqual(created.labels, ['main-health']);
  assert.match(created.body, /are not blocked/);
  assert.match(created.body, /actions\/runs\/48639486946/);
});

test('workflow script: a real failure with an issue already open comments on it and retitles it', async () => {
  const open = [{ number: 1230, title: 'main health: 1 REMOVE BY deadline(s) due within 14 days' }];
  const { calls, names } = await runInline({ validateResult: 'failure', jobs: REAL_FAILURES_1207, openIssues: open });
  assert.deepStrictEqual(names, ['paginate', 'listForRepo', 'createComment', 'update', 'info', 'setFailed']);
  assert.strictEqual(calls[2][1].issue_number, 1230);
  assert.match(calls[2][1].body, /^Scheduled check 2026-12-11:\n\n## RED: Validate fails on main \(failure\)/);
  assert.match(calls[2][1].body, /- Rust \(default\): failure/);
  assert.strictEqual(calls[3][1].title, `main is RED: required Validate fails on main (${TODAY})`);
});

test('workflow script: green closes the open issue and lists no jobs', async () => {
  const open = [{ number: 1230, title: `main is RED: required Validate fails on main (${TODAY})` }];
  const { calls, names } = await runInline({ validateResult: 'success', openIssues: open });
  assert.deepStrictEqual(names, ['listForRepo', 'createComment', 'update', 'info']);
  assert.match(calls[1][1].body, /^Resolved on 2026-12-11/);
  assert.strictEqual(calls[2][1].state, 'closed');
});

test('workflow script: green with no open issue does nothing', async () => {
  const { names } = await runInline({ validateResult: 'success' });
  assert.deepStrictEqual(names, ['listForRepo']);
});

test('workflow script: when the job list cannot be read, the red report still goes out', async () => {
  const { calls, names } = await runInline({ validateResult: 'failure', jobsFail: true });
  assert.deepStrictEqual(names, ['paginate', 'warning', 'listForRepo', 'create', 'info', 'setFailed']);
  assert.strictEqual(calls[3][1].title, `main is RED: required Validate fails on main (${TODAY})`);
});

test('workflow script: green with a deadline in the runway reports it and does not fail', async () => {
  const scan = { dueSoon: [{ rel: 'src/a.ts', lineNo: 4, date: '2026-12-15' }] };
  const { calls, names } = await runInline({ validateResult: 'success', scan });
  assert.deepStrictEqual(names, ['listForRepo', 'create', 'info']);
  assert.strictEqual(calls[1][1].title, 'main health: 1 REMOVE BY deadline(s) due within 14 days');
});

// The names above are compared with the job names GitHub reports, so a rename in
// a workflow must fail here instead of silently turning every report into the
// plain "RED" one, or the rerun into a no-op.
test('the job names this module and rerun-unstarted.yml rely on exist in validate.yml', () => {
  const workflows = path.join(__dirname, '..', '.github', 'workflows');
  const validate = fs.readFileSync(path.join(workflows, 'validate.yml'), 'utf8');
  for (const name of [...REPORTERS, ...SCHEDULE_ONLY]) {
    assert.ok(validate.includes(`    name: ${name}\n`) || validate.includes(`    name: ${name}\r\n`), `validate.yml has no job named "${name}"`);
  }
  const rerun = fs.readFileSync(path.join(workflows, 'rerun-unstarted.yml'), 'utf8');
  for (const name of REPORTERS) {
    assert.ok(rerun.includes(name), `rerun-unstarted.yml does not set aside "${name}"`);
  }
  assert.ok(rerun.includes(`run_attempt < ${MAX_ATTEMPTS}`), 'rerun-unstarted.yml and MAX_ATTEMPTS disagree');
  assert.ok(validate.includes("scripts', 'main-health-report.cjs'"), 'validate.yml does not load this module');
});
