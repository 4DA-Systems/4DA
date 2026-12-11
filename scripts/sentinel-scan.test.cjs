// Negative tests for sentinel-scan's compile-outcome classification.
//
// Origin (2026-08-31): a cold `tsc` exceeded the scan's 60s timeout, produced
// zero "error TS" lines, and the sentinel reported "TypeScript compilation
// failed (0 errors)" as CRITICAL — deploying an expert against a compiler
// that had in fact never finished. The detector matched text ("!ok"), not
// meaning ("the compiler reported errors"). Per the gate-precision doctrine,
// every detector fix ships with the negative case that previously slipped.
const { test } = require("node:test");
const assert = require("node:assert");
const { classifyTscResult } = require("./sentinel-scan.cjs");

test("clean run is ok", () => {
  const o = classifyTscResult({ ok: true, output: "" });
  assert.strictEqual(o.severity, "ok");
});

test("real TS errors are critical and counted", () => {
  const o = classifyTscResult({
    ok: false,
    code: 2,
    output: "src/a.tsx(10,5): error TS2322: Type 'x' is not assignable.\nsrc/b.ts(3,1): error TS2551: nope.",
  });
  assert.strictEqual(o.severity, "critical");
  assert.match(o.message, /failed \(2 errors\)/);
});

test("REGRESSION: timeout with zero TS errors is inconclusive, never critical", () => {
  // The exact live shape: killed by timeout, no error lines.
  const o = classifyTscResult({ ok: false, code: null, timedOut: true, output: "" });
  assert.strictEqual(o.severity, "warning");
  assert.match(o.message, /inconclusive/);
  assert.doesNotMatch(o.message, /compilation failed/);
});

test("REGRESSION: non-zero exit with zero TS errors is inconclusive, never '0 errors' critical", () => {
  // npx/tooling noise: exit 1, output that contains no `error TS` line.
  const o = classifyTscResult({ ok: false, code: 1, output: "npm warn deprecated something\n" });
  assert.strictEqual(o.severity, "warning");
  assert.match(o.message, /inconclusive/);
  assert.doesNotMatch(o.message, /\(0 errors\)/);
});

test("spawn failure (ENOENT) is inconclusive and names the cause", () => {
  const o = classifyTscResult({ ok: false, code: undefined, errCode: "ENOENT", output: "" });
  assert.strictEqual(o.severity, "warning");
  assert.match(o.message, /inconclusive/);
});

// ── Merge-gate health (2026-09-24: "all clear" while main could not merge) ──
const { classifyMergeGateHealth } = require("./sentinel-scan.cjs");
const marker = (rel, date) => ({ rel, lineNo: 1, date });

test("merge gate: nothing known and nothing due is healthy (no findings)", () => {
  assert.deepStrictEqual(classifyMergeGateHealth({}), []);
});

test("merge gate: UNKNOWN CI state is never reported (gh offline must not page)", () => {
  const out = classifyMergeGateHealth({ scheduledValidate: null, nightlyAudit: null });
  assert.deepStrictEqual(out, []);
});

test("merge gate: green CI is not a finding", () => {
  const out = classifyMergeGateHealth({ scheduledValidate: "success", nightlyAudit: "success" });
  assert.deepStrictEqual(out, []);
});

test("merge gate: an expired unallowlisted marker is CRITICAL (it blocks every PR)", () => {
  const out = classifyMergeGateHealth({ blockingExpired: [marker("src-tauri/src/lib.rs", "2026-09-15")] });
  assert.strictEqual(out.length, 1);
  assert.strictEqual(out[0].severity, "critical");
  assert.match(out[0].detail, /lib\.rs:1 due 2026-09-15/);
});

test("merge gate: red scheduled Validate on main is CRITICAL; red nightly is a WARNING", () => {
  const out = classifyMergeGateHealth({ scheduledValidate: "failure", nightlyAudit: "failure" });
  assert.deepStrictEqual(out.map((f) => f.severity), ["critical", "warning"]);
});

test("merge gate: a cancelled scheduled run is not 'main is red'", () => {
  assert.deepStrictEqual(classifyMergeGateHealth({ scheduledValidate: "cancelled" }), []);
});

// ── Hermetic fresh clone on main (2026-10-10: 16 red main commits, scan said "all clear") ──
test("merge gate: a red Hermetic run on main is CRITICAL and names the issue label", () => {
  const out = classifyMergeGateHealth({ hermeticMain: "failure" });
  assert.strictEqual(out.length, 1);
  assert.strictEqual(out[0].severity, "critical");
  assert.match(out[0].message, /fresh clone/);
  assert.match(out[0].detail, /hermetic-main/);
});

test("merge gate: green, cancelled or unknown Hermetic is not a finding", () => {
  for (const hermeticMain of ["success", "cancelled", null]) {
    assert.deepStrictEqual(classifyMergeGateHealth({ hermeticMain }), [], String(hermeticMain));
  }
});

test("merge gate: due-soon deadlines warn and name the EARLIEST date", () => {
  const out = classifyMergeGateHealth({
    dueSoon: [marker("b.rs", "2026-10-05"), marker("a.rs", "2026-10-01")],
  });
  assert.strictEqual(out.length, 1);
  assert.strictEqual(out[0].severity, "warning");
  assert.match(out[0].message, /2 REMOVE BY deadline\(s\).*earliest 2026-10-01/);
});

// ── Stale PRs (2026-09-24: 36 Dependabot PRs up to 73 days old, 18 green) ──
test("merge gate: unknown PR state (gh unavailable) is never a finding", () => {
  assert.deepStrictEqual(classifyMergeGateHealth({ stalePrs: null }), []);
});

test("merge gate: no stale PRs is not a finding", () => {
  assert.deepStrictEqual(classifyMergeGateHealth({ stalePrs: [] }), []);
});

test("merge gate: stale PRs warn, naming the count and the OLDEST", () => {
  const out = classifyMergeGateHealth({
    stalePrs: [
      { number: 517, ageDays: 31, title: "jest-axe" },
      { number: 361, ageDays: 66, title: "lease client" },
    ],
  });
  assert.strictEqual(out.length, 1);
  assert.strictEqual(out[0].severity, "warning");
  assert.match(out[0].message, /2 open PR\(s\) older than 14 days \(oldest #361, 66d\)/);
  assert.match(out[0].detail.split("\n")[0], /^#361 66d/);
});

// ── cargo diagnostics parsing (the scan runs --message-format=short) ──
const { parseCargoDiagnostics } = require("./sentinel-scan.cjs");

test("cargo short format: errors AND locations are extracted (the old parser found no locations)", () => {
  const out = parseCargoDiagnostics(
    [
      "src/scoring/mod.rs:12:5: error[E0425]: cannot find value `x` in this scope",
      "src/db/mod.rs:40:9: error: mismatched types",
      "src/lib.rs:3:1: warning: unused import",
      "error: could not compile `fourda` (lib) due to 2 previous errors",
    ].join("\n")
  );
  assert.deepStrictEqual(out.errorFiles, ["src/scoring/mod.rs:12:5", "src/db/mod.rs:40:9"]);
  assert.deepStrictEqual(out.errors, [
    "error[E0425]: cannot find value `x` in this scope",
    "error: mismatched types",
  ]);
});

test("cargo short format on Windows: backslash paths are normalised so domain routing matches", () => {
  const out = parseCargoDiagnostics("src\\scoring\\gate.rs:7:1: error: boom\r\n");
  assert.deepStrictEqual(out.errorFiles, ["src/scoring/gate.rs:7:1"]);
});

test("cargo human format: the location comes from the following --> line", () => {
  const out = parseCargoDiagnostics(
    ["error[E0308]: mismatched types", "  --> src/db/mod.rs:40:9", "   |", "error: aborting due to 1 previous error"].join("\n")
  );
  assert.deepStrictEqual(out.errorFiles, ["src/db/mod.rs:40:9"]);
  assert.deepStrictEqual(out.errors, ["error[E0308]: mismatched types"]);
});

test("cargo summary is kept only when nothing specific parsed (never '0 errors' on a failure)", () => {
  const out = parseCargoDiagnostics("error: could not compile `fourda` (lib)\n");
  assert.deepStrictEqual(out.errorFiles, []);
  assert.deepStrictEqual(out.errors, ["error: could not compile `fourda` (lib)"]);
});

// ── IPC contract (2026-10-11: a 14.3 s run against a 15 s budget read as "failed") ──
const { classifyIpcResult } = require("./sentinel-scan.cjs");

test("ipc: a clean run is ok and reports the real counts, not a stale constant", () => {
  const out = classifyIpcResult({
    ok: true,
    output: ["  generate_handler![] registrations  : 392", "  CommandMap TS keys                 : 392"].join("\n"),
  });
  assert.deepStrictEqual(out.map((f) => [f.severity, f.message]), [["ok", "IPC contract clean (392/392)"]]);
});

test("ipc: a timeout is INCONCLUSIVE, never 'failed'", () => {
  const [f] = classifyIpcResult({ ok: false, timedOut: true, output: "=== 4DA IPC Command Validator ===" });
  assert.strictEqual(f.severity, "warning");
  assert.match(f.message, /inconclusive/);
  assert.doesNotMatch(f.message, /failed/);
});

test("ipc: ghost commands are CRITICAL, dead ones a warning", () => {
  const out = classifyIpcResult({
    ok: false,
    code: 1,
    output: [
      "--- Registered in Rust but missing from CommandMap (2) ---",
      "--- In CommandMap but not registered in generate_handler![] (1) ---",
    ].join("\n"),
  });
  assert.deepStrictEqual(out.map((f) => f.severity), ["critical", "warning"]);
});

test("ipc: a non-zero exit with nothing parsed names the exit code", () => {
  const [f] = classifyIpcResult({ ok: false, code: 3, output: "" });
  assert.strictEqual(f.severity, "warning");
  assert.match(f.message, /exited 3/);
});

// ── Dependabot alerts (2026-10-11: 3,664 fixture alerts buried the one real alert) ──
const { classifyDependabotAlerts } = require("./sentinel-scan.cjs");
const fx = (n) => ({ number: n, manifest: `src-tauri/tests/conformance/cases/c${n}/package-lock.json`, severity: "high", pkg: "p" });

test("dependabot: unknown (gh unavailable) and none open are not findings", () => {
  assert.deepStrictEqual(classifyDependabotAlerts(null), []);
  assert.deepStrictEqual(classifyDependabotAlerts([]), []);
});

test("dependabot: fixture-only alerts are one warning that names the fix command, never critical", () => {
  const out = classifyDependabotAlerts([fx(1), fx(2), fx(3)]);
  assert.strictEqual(out.length, 1);
  assert.strictEqual(out[0].severity, "warning");
  assert.match(out[0].message, /^3 Dependabot alert\(s\) on the vendored conformance fixtures/);
  assert.match(out[0].message, /dismiss-fixture-alerts\.cjs --execute/);
});

test("dependabot: a real high alert is CRITICAL and is reported apart from fixture noise", () => {
  const out = classifyDependabotAlerts([fx(1), { number: 9, manifest: "src-tauri/Cargo.lock", severity: "high", pkg: "rustls" }]);
  assert.deepStrictEqual(out.map((f) => f.severity), ["critical", "warning"]);
  assert.match(out[0].message, /1 open Dependabot alert\(s\) on 4DA's own manifests \(1 high\/critical\)/);
  assert.match(out[0].detail, /#9 rustls high src-tauri\/Cargo\.lock/);
});

test("dependabot: a real medium alert is a warning", () => {
  const [f] = classifyDependabotAlerts([{ number: 4, manifest: "site/pnpm-lock.yaml", severity: "medium", pkg: "x" }]);
  assert.strictEqual(f.severity, "warning");
});

// ── Tauri crate/npm alignment on main (2026-10-29..31: updater 2.14 vs 2.13 sat on main) ──
const { classifyTauriAlignment } = require("./sentinel-scan.cjs");
const { evaluate: evaluateTauri } = require("./check-tauri-alignment.cjs");
const TAURI_DECLARED = ["@tauri-apps/api", "@tauri-apps/plugin-updater"];

test("tauri alignment: an aligned main is not a finding", () => {
  const r = evaluateTauri(
    { tauri: ["2.12.5"], "tauri-plugin-updater": ["2.14.1"] },
    { "@tauri-apps/api": "2.12.4", "@tauri-apps/plugin-updater": "2.14.1" },
    TAURI_DECLARED
  );
  assert.deepStrictEqual(classifyTauriAlignment(r), []);
});

test("tauri alignment: unknown inputs (null) and an unresolved pair are never findings", () => {
  assert.deepStrictEqual(classifyTauriAlignment(null), []);
  const unresolved = evaluateTauri({ "tauri-plugin-updater": ["2.14.0"] }, {}, TAURI_DECLARED);
  assert.strictEqual(unresolved.inconclusive, true);
  assert.deepStrictEqual(classifyTauriAlignment(unresolved), []);
});

test("tauri alignment: the #1044 drift on main is a WARNING (never critical) naming both sides and the consequence", () => {
  const r = evaluateTauri(
    { tauri: ["2.12.2"], "tauri-plugin-updater": ["2.14.0"] },
    { "@tauri-apps/api": "2.12.3", "@tauri-apps/plugin-updater": "2.13.3" },
    TAURI_DECLARED
  );
  const out = classifyTauriAlignment(r, "origin/main");
  assert.strictEqual(out.length, 1);
  assert.strictEqual(out[0].severity, "warning");
  assert.strictEqual(
    out[0].message,
    "Tauri crate/npm major.minor mismatch (tauri-plugin-updater 2.14 vs @tauri-apps/plugin-updater 2.13): the next release build will fail"
  );
  assert.match(out[0].detail, /^read from origin\/main\n/);
  assert.match(out[0].detail, /SAME PR/);
});

// ── 2026-12-10: a leg GitHub never gave a runner read as "every PR is blocked" ──
const neverRan = (name) => ({ name, conclusion: "cancelled", neverStarted: true });
const ranAndFailed = (name) => ({ name, conclusion: "failure", neverStarted: false });

test("merge gate: a scheduled leg with no runner is a WARNING that says nothing ran, with the rerun command", () => {
  const out = classifyMergeGateHealth({
    scheduledValidate: "failure",
    scheduledValidateLegs: [neverRan("Rust (macos, nightly)")],
    scheduledValidateRunId: 48639486946,
  });
  assert.strictEqual(out.length, 1);
  assert.strictEqual(out[0].severity, "warning");
  assert.match(out[0].message, /assigned no runner to Rust \(macos, nightly\)/);
  assert.match(out[0].message, /not known red/);
  assert.doesNotMatch(out[0].message, /every PR is blocked/);
  assert.match(out[0].detail, /gh run rerun 48639486946 --failed/);
});

test("merge gate: a scheduled-only leg that ran and failed is a WARNING that PRs are not blocked", () => {
  const out = classifyMergeGateHealth({
    scheduledValidate: "failure",
    scheduledValidateLegs: [ranAndFailed("Rust (macos, nightly)")],
  });
  assert.strictEqual(out.length, 1);
  assert.strictEqual(out[0].severity, "warning");
  assert.match(out[0].message, /are not blocked/);
  assert.match(out[0].message, /Rust \(macos, nightly\)/);
});

test("merge gate: a leg pull requests run stays CRITICAL and is named, whatever else never started", () => {
  const out = classifyMergeGateHealth({
    scheduledValidate: "failure",
    scheduledValidateLegs: [neverRan("Rust (macos, nightly)"), ranAndFailed("Rust (default)"), ranAndFailed("Relay")],
  });
  assert.strictEqual(out.length, 1);
  assert.strictEqual(out[0].severity, "critical");
  assert.match(out[0].message, /every PR is blocked/);
  assert.match(out[0].detail, /legs that did not pass: Rust \(macos, nightly\), Rust \(default\), Relay/);
});

test("merge gate: a red scheduled run whose legs could not be read keeps the CRITICAL reading", () => {
  for (const legs of [null, []]) {
    const out = classifyMergeGateHealth({ scheduledValidate: "failure", scheduledValidateLegs: legs });
    assert.strictEqual(out.length, 1);
    assert.strictEqual(out[0].severity, "critical");
  }
});

test("merge gate: legs are ignored unless the scheduled run failed", () => {
  const out = classifyMergeGateHealth({ scheduledValidate: "success", scheduledValidateLegs: [ranAndFailed("Rust (default)")] });
  assert.deepStrictEqual(out, []);
});
