#!/usr/bin/env node
/**
 * sentinel-scan.cjs — Autonomous Bug Detection Engine
 *
 * Runs fast diagnostic checks across the 4DA codebase and outputs
 * structured signals with severity, domain classification, and
 * expert deployment recommendations.
 *
 * Checks (~20-30s total):
 *   1. Rust compilation (cargo check --lib)
 *   2. IPC contract validation (validate-commands.cjs)
 *   3. Knowledge manifest diff (security + IPC regressions)
 *   4. Test count regression (vs ops-state history)
 *   5. Sovereignty score delta
 *   6. File size compliance
 *   7. Git hygiene
 *   8. Merge-gate health (expired/imminent REMOVE BY, main + nightly CI red)
 *   9. Dependabot alerts (real vs vendored-fixture)
 *  10. Tauri crate/npm major.minor alignment on main (next release build)
 *
 * Output: JSON to stdout (structured signals array)
 * Usage:  node scripts/sentinel-scan.cjs [--json] [--quick]
 *
 * --json:  output raw JSON (for hook consumption)
 * --quick: skip slow checks (cargo check) for incremental runs
 */

const fs = require("fs");
const path = require("path");
const { execSync, execFileSync } = require("child_process");
const { failedLegs, SCHEDULE_ONLY } = require("./main-health-report.cjs");

const ROOT = path.resolve(__dirname, "..");
const OPS_STATE = path.join(ROOT, ".claude", "wisdom", "ops-state.json");
const KNOWLEDGE_DIR = path.join(ROOT, ".claude", "knowledge");
const args = process.argv.slice(2);
const JSON_MODE = args.includes("--json");
const QUICK_MODE = args.includes("--quick");

// ---------------------------------------------------------------------------
// Signal structure
// ---------------------------------------------------------------------------

/** @type {{ check: string, severity: 'critical'|'warning'|'info'|'ok', domain: string, expert: string, message: string, detail: string }[]} */
const signals = [];

function addSignal(check, severity, domain, expert, message, detail = "") {
  signals.push({ check, severity, domain, expert, message, detail });
}

// The UserPromptSubmit hook launches this scan DETACHED (.claude/scripts/sentinel-hook.cjs), and
// on Windows a detached process owns no console. Every child it spawns without windowsHide is
// therefore handed a brand-new VISIBLE console: "npm exec tsc --noEmit --incremental", cargo,
// cmd.exe and gh windows flashed over the operator's games on each stale-results prompt
// (Screenshot_3821/3823, 2026-09-25). windowsHide gives each child a hidden console instead,
// which its own children (npx -> node tsc, cargo -> rustc) inherit.
const NO_WINDOW = { windowsHide: true };

function safeExec(cmd, opts = {}) {
  try {
    return {
      ok: true,
      output: execSync(cmd, {
        cwd: ROOT,
        encoding: "utf-8",
        timeout: opts.timeout || 60000,
        stdio: ["pipe", "pipe", "pipe"],
        ...NO_WINDOW,
        ...opts,
      }),
    };
  } catch (err) {
    return {
      ok: false,
      output: (err.stdout || "") + (err.stderr || ""),
      code: err.status,
      // A killed process (timeout → SIGTERM) or a spawn failure (ENOENT) is
      // NOT a compilation failure — callers must be able to tell "the tool
      // reported errors" apart from "the tool never finished". 2026-08-31
      // incident: a cold tsc exceeded the 60s timeout, produced zero
      // "error TS" lines, and the scan reported "TypeScript compilation
      // failed (0 errors)" as critical — a detector matching text, not
      // meaning.
      timedOut: err.signal != null || err.code === "ETIMEDOUT",
      errCode: err.code,
    };
  }
}

/// Classify a tsc run into a signal. Pure — exported for negative tests.
/// The load-bearing rule: "critical" requires at least one actual
/// "error TS" line. A non-zero exit with none (timeout, spawn failure,
/// npx noise) is an INCONCLUSIVE warning that names its real cause,
/// never a compilation failure.
function classifyTscResult(result) {
  if (result.ok) {
    return { severity: "ok", message: "TypeScript compilation clean", detail: "" };
  }
  const output = result.output || "";
  const errorLines = output
    .split("\n")
    .filter((l) => /error TS\d+/.test(l))
    .slice(0, 5);

  if (errorLines.length > 0) {
    return {
      severity: "critical",
      message: `TypeScript compilation failed (${errorLines.length} error${errorLines.length !== 1 ? "s" : ""})`,
      detail: errorLines.join("\n"),
    };
  }
  const cause = result.timedOut
    ? "tsc did not finish within the timeout"
    : `tsc exited ${result.code ?? result.errCode ?? "abnormally"} with no TS errors reported`;
  return {
    severity: "warning",
    message: `TypeScript check inconclusive — ${cause}`,
    detail: output.split("\n").slice(0, 3).join("\n"),
  };
}

// ---------------------------------------------------------------------------
// Self-baselines (shared by CHECK 3 and CHECK 4)
//
// Several checks are delta-based: they compare "now" against what the previous
// scan recorded. Those values live in sentinel-baselines.json. Writers MUST
// merge rather than overwrite -- a blind write drops the other check's keys and
// permanently resets it to "first baseline".
// ---------------------------------------------------------------------------

const BASELINES_PATH = path.join(ROOT, ".claude", "wisdom", "sentinel-baselines.json");

function readBaselines() {
  try {
    return JSON.parse(fs.readFileSync(BASELINES_PATH, "utf-8"));
  } catch {
    return null;
  }
}

function mergeBaselines(patch) {
  try {
    const current = readBaselines() || {};
    fs.mkdirSync(path.dirname(BASELINES_PATH), { recursive: true });
    fs.writeFileSync(
      BASELINES_PATH,
      JSON.stringify(
        { ...current, ...patch, timestamp: new Date().toISOString() },
        null,
        2
      )
    );
  } catch {}
}

/** Recursively collect files under `dir` whose basename passes `matchFile`. */
function walkFiles(dir, matchFile) {
  const SKIP = new Set(["node_modules", "target", ".git", "dist", "build", ".vite"]);
  const found = [];
  const stack = [dir];
  while (stack.length > 0) {
    const current = stack.pop();
    let entries;
    try {
      entries = fs.readdirSync(current, { withFileTypes: true });
    } catch {
      continue;
    }
    for (const entry of entries) {
      const full = path.join(current, entry.name);
      if (entry.isDirectory()) {
        if (!SKIP.has(entry.name)) stack.push(full);
      } else if (matchFile(entry.name)) {
        found.push(full);
      }
    }
  }
  return found;
}

/** Total regex matches across `files`. */
function countPattern(files, pattern) {
  let total = 0;
  for (const file of files) {
    let content;
    try {
      content = fs.readFileSync(file, "utf-8");
    } catch {
      continue;
    }
    const matches = content.match(pattern);
    if (matches) total += matches.length;
  }
  return total;
}

// ---------------------------------------------------------------------------
// CHECK 1: Rust Compilation
// ---------------------------------------------------------------------------

function isCargoRunning() {
  try {
    const result = execSync(
      'tasklist //FI "IMAGENAME eq cargo.exe" 2>NUL',
      { encoding: "utf-8", timeout: 5000, stdio: ["pipe", "pipe", "pipe"], ...NO_WINDOW }
    );
    return /cargo\.exe/i.test(result);
  } catch {
    return false;
  }
}

function classifyErrorDomain(filePath) {
  if (filePath.includes("scoring/") || filePath.includes("ace/"))
    return { domain: "Scoring & ML", expert: "4da-scoring-expert" };
  if (filePath.includes("db/"))
    return { domain: "Data Layer", expert: "4da-data-expert" };
  if (filePath.includes("settings/"))
    return { domain: "Rust Systems", expert: "4da-rust-expert" };
  if (filePath.includes("sources/") || filePath.includes("source_fetching/"))
    return { domain: "Rust Systems", expert: "4da-rust-expert" };
  return { domain: "Rust Systems", expert: "4da-rust-expert" };
}

/// Pull error messages and their source locations out of cargo output, in
/// EITHER message format. Pure — exported for tests.
///
/// The scan runs `cargo check --message-format=short`, which prints each
/// diagnostic on one line: `src/x.rs:12:5: error[E0425]: cannot find ...`.
/// The old parser expected the human format (`error[...]` then `  --> file`),
/// so under `short` it never saw a location. Every real compile error was
/// reduced to cargo's generic "could not compile" summary, with no file and no
/// per-domain routing, and the GAP 3 routing below never fired.
function parseCargoDiagnostics(output) {
  const lines = String(output || "").split("\n").map((l) => l.replace(/\r$/, ""));
  const errors = [];
  const errorFiles = [];
  const SHORT = /^(.+?\.rs):(\d+):(\d+): (error(?:\[E\d+\])?: .*)$/;
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    const short = SHORT.exec(line);
    if (short) {
      errors.push(short[4]);
      // cargo on Windows prints `src\scoring\x.rs`; classifyErrorDomain matches
      // forward-slash segments, so normalise or every error routes to the default.
      errorFiles.push(`${short[1].replace(/\\/g, "/")}:${short[2]}:${short[3]}`);
      continue;
    }
    // Human format: an `error...` header, its location on a following `-->` line.
    if (/^error(\[E\d+\])?: /.test(line) && !/^error: (could not compile|aborting due to)/.test(line)) {
      errors.push(line);
      for (let j = i + 1; j < Math.min(i + 6, lines.length); j++) {
        const loc = /^\s*-->\s*(.+)$/.exec(lines[j]);
        if (loc) {
          errorFiles.push(loc[1].trim().replace(/\\/g, "/"));
          break;
        }
      }
    }
  }
  // Cargo's own summary is kept only when nothing more specific was found, so
  // a failure is never reported as "0 errors".
  if (errors.length === 0) {
    for (const line of lines) if (/^error: (could not compile|aborting due to)/.test(line)) errors.push(line);
  }
  return { errors: errors.slice(0, 5), errorFiles: errorFiles.slice(0, 10) };
}

function checkCompilation() {
  if (QUICK_MODE) return;

  // GAP 5 fix: skip if dev server or cargo is already running
  if (isCargoRunning()) {
    addSignal(
      "compilation",
      "info",
      "Rust Systems",
      "",
      "Rust compilation check skipped — cargo process already running"
    );
    return;
  }

  const result = safeExec("cargo check --lib --message-format=short", {
    timeout: 120000,
    cwd: path.join(ROOT, "src-tauri"),
  });

  if (!result.ok) {
    const { errors, errorFiles } = parseCargoDiagnostics(result.output);

    // GAP 3 fix: route to ALL affected domains, not just the first
    const domainExperts = new Map();
    for (const ef of errorFiles) {
      const { domain, expert } = classifyErrorDomain(ef);
      if (!domainExperts.has(expert)) {
        domainExperts.set(expert, { domain, files: [] });
      }
      domainExperts.get(expert).files.push(ef);
    }

    // Emit a signal per affected domain
    for (const [expert, info] of domainExperts) {
      addSignal(
        "compilation",
        "critical",
        info.domain,
        expert,
        `Rust compilation failed in ${info.domain} (${info.files.length} error location${info.files.length > 1 ? "s" : ""})`,
        errors.slice(0, 3).join("\n") + "\n" + info.files.join("\n")
      );
    }

    // Fallback if no files parsed
    if (domainExperts.size === 0 && errors.length > 0) {
      addSignal(
        "compilation",
        "critical",
        "Rust Systems",
        "4da-rust-expert",
        `Rust compilation failed (${errors.length} error${errors.length !== 1 ? "s" : ""})`,
        errors.join("\n")
      );
    } else if (domainExperts.size === 0 && errors.length === 0) {
      // Non-zero exit but no actual error lines. Three distinct cases —
      // name the real one instead of blaming warnings for all of them
      // (same text-vs-meaning class as the tsc fix above).
      const warningLines = result.output
        .split("\n")
        .filter((l) => /^warning/.test(l))
        .slice(0, 3);
      const message = result.timedOut
        ? "Rust check inconclusive — cargo check did not finish within the timeout"
        : warningLines.length > 0
          ? "Rust compilation exited with warnings (0 errors)"
          : `Rust check inconclusive — cargo exited ${result.code ?? result.errCode ?? "abnormally"} with no errors or warnings reported`;
      addSignal("compilation", "warning", "Rust Systems", "", message, warningLines.join("\n"));
    }
  } else {
    addSignal("compilation", "ok", "Rust Systems", "", "Rust compilation clean");
  }
}

// ---------------------------------------------------------------------------
// CHECK 1b: TypeScript Compilation (GAP 1 fix)
// ---------------------------------------------------------------------------

function checkTypeScript() {
  if (QUICK_MODE) return;

  const result = safeExec("npx tsc --noEmit --incremental 2>&1", {
    timeout: 120000,
  });

  const outcome = classifyTscResult(result);
  addSignal(
    "typescript",
    outcome.severity,
    "React UI",
    outcome.severity === "critical" ? "4da-react-expert" : "",
    outcome.message,
    outcome.detail
  );
}

// ---------------------------------------------------------------------------
// CHECK 2: IPC Contract Validation
// ---------------------------------------------------------------------------

/// Classify a validate-commands run. Pure — exported for negative tests.
/// Same rule as classifyTscResult: a validator that never finished is
/// INCONCLUSIVE, never "failed". 2026-10-11: the validator took 14.3 s on a
/// loaded machine against a 15 s budget, and the scan reported "IPC validation
/// failed (unknown issue)" for a contract that was clean.
function classifyIpcResult(result) {
  const output = result.output || "";
  if (result.ok) {
    const registered = output.match(/generate_handler!\[\] registrations\s*:\s*(\d+)/);
    const mapped = output.match(/CommandMap TS keys\s*:\s*(\d+)/);
    const counts = registered && mapped ? ` (${mapped[1]}/${registered[1]})` : "";
    return [{ severity: "ok", message: `IPC contract clean${counts}`, detail: "" }];
  }
  if (result.timedOut) {
    return [{
      severity: "warning",
      message: "IPC check inconclusive — validate-commands did not finish within the timeout",
      detail: output.slice(0, 300),
    }];
  }
  const ghost = Number((output.match(/Registered in Rust but missing from CommandMap \((\d+)\)/) || [])[1] || 0);
  const dead = Number((output.match(/In CommandMap but not registered .* \((\d+)\)/) || [])[1] || 0);
  const out = [];
  if (ghost > 0) {
    out.push({
      severity: "critical",
      expert: "4da-ipc-expert",
      message: `${ghost} ghost command${ghost > 1 ? "s" : ""} detected — registered in Rust but no TypeScript binding`,
      detail: output.slice(0, 500),
    });
  }
  if (dead > 0) {
    out.push({
      severity: "warning",
      expert: "4da-ipc-expert",
      message: `${dead} dead command${dead > 1 ? "s" : ""} in commands.ts — no registered Rust handler`,
      detail: output.slice(0, 500),
    });
  }
  if (out.length === 0) {
    out.push({
      severity: "warning",
      expert: "4da-ipc-expert",
      message: `IPC validation failed — validate-commands exited ${result.code ?? result.errCode ?? "abnormally"} with no ghost or dead commands reported`,
      detail: output.slice(0, 300),
    });
  }
  return out;
}

function checkIPCContract() {
  // The scan runs detached (sentinel-hook.cjs), so a generous budget costs no prompt time.
  const result = safeExec("node scripts/validate-commands.cjs", { timeout: 60000 });
  for (const f of classifyIpcResult(result)) {
    addSignal("ipc_contract", f.severity, "IPC Bridge", f.expert || "", f.message, f.detail);
  }
}

// ---------------------------------------------------------------------------
// CHECK 3: Knowledge Manifest Diff (Security + IPC Regressions)
// ---------------------------------------------------------------------------

function checkKnowledgeDiff() {
  // Read current security surface manifest
  const secPath = path.join(KNOWLEDGE_DIR, "security-surface.md");
  if (!fs.existsSync(secPath)) {
    addSignal(
      "knowledge_diff",
      "warning",
      "Security",
      "4da-security-expert",
      "Security surface manifest missing — run pnpm run generate:knowledge"
    );
    return;
  }

  const secContent = fs.readFileSync(secPath, "utf-8");

  // Parse invariant compliance table
  const apiKeyMatch = secContent.match(/API key in logs \| (\d+)/);
  const sqlMatch = secContent.match(/SQL string formatting \| (\d+)/);
  const secretsMatch = secContent.match(/Hardcoded secrets \| (\d+)/);
  const unwrapMatch = secContent.match(/\.unwrap\(\) in prod code \| (\d+)/);

  const apiCount = apiKeyMatch ? parseInt(apiKeyMatch[1]) : 0;
  const sqlCount = sqlMatch ? parseInt(sqlMatch[1]) : 0;
  const secretCount = secretsMatch ? parseInt(secretsMatch[1]) : 0;
  const unwrapCount = unwrapMatch ? parseInt(unwrapMatch[1]) : 0;

  // GAP 4 fix: Dynamic baselines from sentinel state history
  // Use previous scan's values as baseline (drift detection, not absolute thresholds)
  let prevApi = 0, prevSql = 0, prevUnwrap = 0;
  const prevState = readBaselines();
  if (prevState) {
    prevApi = prevState.apiCount || 0;
    prevSql = prevState.sqlCount || 0;
    prevUnwrap = prevState.unwrapCount || 0;
  } else {
    // No baseline yet — use current as first baseline
    prevApi = apiCount;
    prevSql = sqlCount;
    prevUnwrap = unwrapCount;
  }

  // Save current as baseline for next run (MERGE — CHECK 4 keys live here too)
  mergeBaselines({ apiCount, sqlCount, unwrapCount, secretCount });

  // Alert on increase from previous baseline (not hardcoded thresholds)
  const apiDelta = apiCount - prevApi;
  const sqlDelta = sqlCount - prevSql;
  const unwrapDelta = unwrapCount - prevUnwrap;

  if (apiDelta > 2) {
    addSignal(
      "security_regression",
      "warning",
      "Security",
      "4da-security-expert",
      `API key log patterns increased by ${apiDelta} (${prevApi} → ${apiCount})`,
      "New code may be logging sensitive data. Security Expert should audit."
    );
  }

  if (sqlDelta > 2) {
    addSignal(
      "security_regression",
      "warning",
      "Security",
      "4da-security-expert",
      `SQL formatting patterns increased by ${sqlDelta} (${prevSql} → ${sqlCount})`,
      "New format!() near SQL detected. Verify parameterized queries."
    );
  }

  if (unwrapDelta > 20) {
    addSignal(
      "security_regression",
      "warning",
      "Rust Systems",
      "4da-rust-expert",
      `Production unwrap() count increased by ${unwrapDelta} (${prevUnwrap} → ${unwrapCount})`,
      "Review new unwrap() calls for graceful error handling."
    );
  }

  // IPC contract manifest check
  const ipcPath = path.join(KNOWLEDGE_DIR, "ipc-contracts.md");
  if (fs.existsSync(ipcPath)) {
    const ipcContent = fs.readFileSync(ipcPath, "utf-8");
    const issueMatch = ipcContent.match(
      /\*\*Contract issues\*\* \| \*\*(\d+)\*\*/
    );
    if (issueMatch && parseInt(issueMatch[1]) > 0) {
      addSignal(
        "ipc_drift",
        "critical",
        "IPC Bridge",
        "4da-ipc-expert",
        `IPC contract has ${issueMatch[1]} issue(s) per knowledge manifest`,
        "Regenerate manifests and investigate: pnpm run generate:knowledge"
      );
    }
  }

  if (
    signals.filter(
      (s) =>
        s.check === "security_regression" || s.check === "ipc_drift"
    ).length === 0
  ) {
    addSignal(
      "knowledge_diff",
      "ok",
      "Security",
      "",
      "Security and IPC baselines within normal range"
    );
  }
}

// ---------------------------------------------------------------------------
// CHECK 4: Test Count Regression
//
// Counts test cases STATICALLY from source, and compares against the previous
// scan's own count in sentinel-baselines.json — the same self-baselining
// pattern CHECK 3 uses.
//
// Why not run the suites (the previous implementation tried to):
//     cargo test --lib -- --list 2>/dev/null | grep -c 'test$'
//     npx vitest run --reporter=json | node -e "..."
// Both are Unix shell pipelines, but execSync spawns cmd.exe on Windows, so the
// first exited 255 in ~29ms and the second always printed 0 (then swallowed by
// its own `currentFE > 0` guard). This check emitted NOTHING, on every scan,
// since it was written. Repairing the shell syntax would not have helped:
// `cargo test --lib -- --list` measured 156.8s against the 30s safeExec cap,
// and `vitest run` executes the whole frontend suite. Static counting reads
// ~600 .rs files + ~110 test files: measured ~0.5s warm, ~7s on a cold file
// cache (fresh worktree). It cannot time out, and is safe in --quick mode.
//
// These counts are NOT comparable to ops-state.json `testCounts`, which record
// "test result: ok. N passed" from real runs via
// .claude/scripts/record-test-counts.cjs. Different metric — never mix them.
// ---------------------------------------------------------------------------

const RUST_TEST_ATTR = /#\[(?:tokio::)?test\b|#\[rstest\b/g;
const FRONTEND_TEST_CASE = /\b(?:it|test)(?:\.each)?\s*\(/g;

function countRustTests() {
  // The app's --lib tests (src-tauri/src) plus every workspace crate under
  // crates/. Counting the app alone read a MOVE as a deletion: C0.3/C0.4 moved
  // tests into crates/fourda-depengine and the scan raised "dropped by 51"
  // (2026-10-30) while app + crate went 7101 -> 7142. src-tauri/tests/ is a
  // separate target and stays out, as before.
  const files = [path.join(ROOT, "src-tauri", "src"), path.join(ROOT, "crates")].flatMap(
    (dir) => walkFiles(dir, (n) => n.endsWith(".rs"))
  );
  return countPattern(files, RUST_TEST_ATTR);
}

function countFrontendTests() {
  const files = walkFiles(path.join(ROOT, "src"), (n) =>
    /\.(test|spec)\.(ts|tsx)$/.test(n)
  );
  return countPattern(files, FRONTEND_TEST_CASE);
}

function reportTestDelta(check, domain, expert, label, current, previous, criticalDrop) {
  const delta = current - previous;

  if (delta < -criticalDrop) {
    addSignal(
      check,
      "critical",
      domain,
      expert,
      `${label} test count dropped by ${Math.abs(delta)} (${previous} → ${current})`,
      "Tests may have been deleted. Investigate immediately."
    );
  } else if (delta < 0) {
    addSignal(
      check,
      "warning",
      domain,
      expert,
      `${label} test count decreased by ${Math.abs(delta)} (${previous} → ${current})`
    );
  } else {
    addSignal(
      check,
      "ok",
      domain,
      "",
      `${label} tests: ${current} (${delta >= 0 ? "+" : ""}${delta} since last scan)`
    );
  }
}

function checkTestRegression() {
  const currentRust = countRustTests();
  const currentFrontend = countFrontendTests();

  const baselines = readBaselines();
  const prevRust =
    baselines && typeof baselines.rustTests === "number" ? baselines.rustTests : null;
  const prevFrontend =
    baselines && typeof baselines.frontendTests === "number"
      ? baselines.frontendTests
      : null;

  // Record before reporting, so a later throw cannot strand the baseline.
  mergeBaselines({ rustTests: currentRust, frontendTests: currentFrontend });

  if (prevRust === null || prevFrontend === null) {
    addSignal(
      "test_regression",
      "info",
      "All",
      "",
      `Test-count baseline established (${currentRust} Rust, ${currentFrontend} frontend)`,
      "Deltas are reported from the next scan onward."
    );
    return;
  }

  reportTestDelta(
    "test_regression", "Rust Systems", "4da-rust-expert",
    "Rust", currentRust, prevRust, 5
  );
  reportTestDelta(
    "test_regression_fe", "React UI", "4da-react-expert",
    "Frontend", currentFrontend, prevFrontend, 10
  );
}

// ---------------------------------------------------------------------------
// CHECK 5: Sovereignty Score Delta
// ---------------------------------------------------------------------------

function checkSovereignty() {
  let opsState;
  try {
    opsState = JSON.parse(fs.readFileSync(OPS_STATE, "utf-8"));
  } catch {
    return;
  }

  const score = opsState?.sovereignty?.score;
  if (typeof score !== "number") return;

  if (score < 60) {
    addSignal(
      "sovereignty",
      "critical",
      "All",
      "",
      `Sovereignty score critically low: ${score}/100`,
      "Multiple system health components are degraded. Consider War Room activation."
    );
  } else if (score < 75) {
    addSignal(
      "sovereignty",
      "warning",
      "All",
      "",
      `Sovereignty score below target: ${score}/100 (target: 75+)`
    );
  } else {
    addSignal(
      "sovereignty",
      "ok",
      "All",
      "",
      `Sovereignty: ${score}/100`
    );
  }

  // Check for pending immune scan
  if (opsState?.immuneScanPending) {
    addSignal(
      "immune_pending",
      "warning",
      "All",
      "",
      "Immune scan pending — bug fix detected in previous session",
      "Deploy immune system agent to create antibody from recent fix."
    );
  }
}

// ---------------------------------------------------------------------------
// CHECK 6: File Size Compliance
// ---------------------------------------------------------------------------

function checkFileSizes() {
  const result = safeExec("node scripts/check-file-sizes.cjs", {
    timeout: 10000,
  });

  if (!result.ok) {
    const output = result.output || "";
    const errorLines = output
      .split("\n")
      .filter((l) => /ERROR|exceeds/.test(l))
      .slice(0, 5);

    if (errorLines.length > 0) {
      // Determine domain from file paths
      const hasRust = errorLines.some((l) => /\.rs/.test(l));
      const hasTsx = errorLines.some((l) => /\.tsx?/.test(l));
      const domain = hasRust ? "Rust Systems" : "React UI";
      const expert = hasRust ? "4da-rust-expert" : "4da-react-expert";

      addSignal(
        "file_sizes",
        "warning",
        domain,
        expert,
        `${errorLines.length} file(s) exceed size limits`,
        errorLines.join("\n")
      );
    }
  } else {
    addSignal("file_sizes", "ok", "All", "", "File sizes within limits");
  }
}

function checkGitHygiene() {
  const result = safeExec("bash .claude/hooks/git-hygiene-check.sh --json", {
    timeout: 5000,
  });

  if (!result.ok || !result.output.trim()) {
    addSignal("git_hygiene", "ok", "All", "", "Git hygiene check skipped");
    return;
  }

  try {
    const data = JSON.parse(result.output.trim());
    const n = data.needs_attention || 0;
    const staleCount = (data.stale_done || []).length + (data.stale_empty || []).length;
    const detail = `Safe excluded: ${data.safe_excluded || 0}, Claimed: ${data.claimed || 0}, Stale entries: ${staleCount}`;

    if (n >= 10) {
      addSignal("git_hygiene", "critical", "All", "",
        `${n} unclaimed files accumulating — commit discipline breakdown`, detail);
    } else if (n >= 5) {
      addSignal("git_hygiene", "warning", "All", "",
        `${n} unclaimed files need attention`, detail);
    } else {
      addSignal("git_hygiene", "ok", "All", "",
        `Git hygiene clean (${n} unclaimed)`, detail);
    }
  } catch {
    addSignal("git_hygiene", "ok", "All", "", "Git hygiene check parse error");
  }
}

// ---------------------------------------------------------------------------
// CHECK 8: Merge-gate health — can main still merge?
// ---------------------------------------------------------------------------
//
// Origin 2026-09-23/24: main's required gate was red on two counts — seven
// expired REMOVE BY markers failing Repo guards on every PR, and
// RUSTSEC-2026-0285 failing cargo audit — while this scanner printed
// "Sentinel: all clear" on every prompt of every terminal. The nightly audit had
// been red for 20 nights into an issue nobody read. The fleet looks HERE, so
// this is where "main cannot merge" has to surface.

/// Pure classifier — exported for negative tests. `null` for a CI conclusion
/// means UNKNOWN (gh missing, offline, no completed run); unknown is never a
/// finding, same rule as classifyTscResult: a detector must not report what it
/// did not observe.
function classifyMergeGateHealth({
  blockingExpired = [],
  dueSoon = [],
  scheduledValidate = null,
  scheduledValidateLegs = null,
  scheduledValidateRunId = null,
  nightlyAudit = null,
  hermeticMain = null,
  stalePrs = null,
}) {
  const out = [];
  // 2026-10-09 → 10-10: the Windows fresh clone failed on 16 consecutive main
  // commits (#897..#913) while this scan said "all clear". The workflow kept its
  // `hermetic-main` issue updated, but no session reads issues; every session
  // reads this hook. Post-merge, so it blocks nothing — which is why it went unseen.
  if (hermeticMain === "failure") {
    out.push({
      severity: "critical",
      message: "main fails on a fresh clone (Hermetic, latest main run) — fix main before merging more on top of it",
      detail: "gh run list --workflow hermetic.yml --branch main -L 3 · open issue: gh issue list --label hermetic-main",
    });
  }
  if (blockingExpired.length > 0) {
    out.push({
      severity: "critical",
      message: `main's required gate is red: ${blockingExpired.length} expired REMOVE BY marker(s) fail Repo guards on EVERY PR`,
      detail: blockingExpired.slice(0, 5).map((e) => `${e.rel}:${e.lineNo} due ${e.date}`).join("\n"),
    });
  }
  if (scheduledValidate === "failure") {
    // Which legs did not pass decides what a red scheduled run means. On
    // 2026-12-10 GitHub assigned no runner to the nightly macOS leg, nothing
    // ran, and this line told every session "every PR is blocked" for 13 hours.
    // Pull requests never run that leg. Legs that could not be read (gh
    // offline) keep the loud reading: unknown detail must not soften a red run.
    const legs = scheduledValidateLegs || [];
    const names = legs.map((l) => l.name).join(", ");
    const list = "gh run list --workflow validate.yml --event schedule -L 1";
    const rerun = `gh run rerun ${scheduledValidateRunId || "<run id>"} --failed`;
    if (legs.length > 0 && legs.every((l) => l.neverStarted)) {
      out.push({
        severity: "warning",
        message: `Scheduled Validate on main: GitHub assigned no runner to ${names}. Nothing ran, so main is not known red; run it again`,
        detail: `${rerun} (rerun-unstarted.yml does this twice by itself) · ${list}`,
      });
    } else if (legs.length > 0 && legs.every((l) => SCHEDULE_ONLY.has(l.name))) {
      out.push({
        severity: "warning",
        message: `A scheduled-only Validate leg fails on main (${names}). PRs do not run it and are not blocked; main is unproven on that platform`,
        detail: list,
      });
    } else {
      out.push({
        severity: "critical",
        message: "Validate fails on main itself (latest scheduled run) — every PR is blocked until main is fixed",
        detail: names ? `${list}\nlegs that did not pass: ${names}` : list,
      });
    }
  }
  if (nightlyAudit === "failure") {
    out.push({
      severity: "warning",
      message: "Nightly supply-chain audit is red — an advisory affects main (see the nightly-audit issue)",
      detail: "gh run list --workflow nightly-audit.yml -L 1",
    });
  }
  // Stranded work: finished-looking PRs nobody decided on. 36 Dependabot PRs
  // (the oldest 73 days) and a 66-day-old feature PR sat open on 2026-09-24,
  // 18 of them green. `null` = could not ask GitHub: unknown, never a finding.
  if (Array.isArray(stalePrs) && stalePrs.length > 0) {
    const oldest = [...stalePrs].sort((a, b) => b.ageDays - a.ageDays)[0];
    out.push({
      severity: "warning",
      message: `${stalePrs.length} open PR(s) older than ${STALE_PR_DAYS} days (oldest #${oldest.number}, ${oldest.ageDays}d) — merge or close each`,
      detail: [...stalePrs]
        .sort((a, b) => b.ageDays - a.ageDays)
        .slice(0, 5)
        .map((p) => `#${p.number} ${p.ageDays}d ${p.title || ""}`.trim())
        .join("\n"),
    });
  }
  if (dueSoon.length > 0) {
    const sorted = [...dueSoon].sort((a, b) => a.date.localeCompare(b.date));
    out.push({
      severity: "warning",
      message: `${dueSoon.length} REMOVE BY deadline(s) within 14 days (earliest ${sorted[0].date}) — each turns every PR red on its date`,
      detail: sorted.slice(0, 5).map((e) => `${e.rel}:${e.lineNo} due ${e.date}`).join("\n"),
    });
  }
  return out;
}

const STALE_PR_DAYS = 14;

/// Non-draft open PRs older than STALE_PR_DAYS, or null when GitHub cannot be asked.
function stalePullRequests(now = Date.now()) {
  const result = safeExec("gh pr list --state open --limit 200 --json number,title,createdAt,isDraft", {
    timeout: 15000,
  });
  if (!result.ok || result.timedOut) return null;
  try {
    return JSON.parse(result.output)
      .filter((p) => !p.isDraft)
      .map((p) => ({
        number: p.number,
        title: String(p.title || "").slice(0, 60),
        ageDays: Math.floor((now - Date.parse(p.createdAt)) / 86400000),
      }))
      .filter((p) => p.ageDays > STALE_PR_DAYS);
  } catch {
    return null;
  }
}

/// Latest COMPLETED conclusion of a workflow, or null when it cannot be known.
function latestConclusion(workflow, extraArgs = "") {
  const result = safeExec(
    `gh run list --workflow ${workflow} ${extraArgs} --status completed -L 1 --json conclusion`,
    { timeout: 15000 }
  );
  if (!result.ok || result.timedOut) return null;
  try {
    const runs = JSON.parse(result.output);
    return runs.length > 0 && runs[0].conclusion ? runs[0].conclusion : null;
  } catch {
    return null;
  }
}

/// The latest COMPLETED scheduled Validate run on main: its conclusion and, when
/// it failed, the legs that did not pass. `legs` is null when they cannot be
/// read; a green run costs one gh call, as before.
function latestScheduledValidate() {
  const unknown = { conclusion: null, runId: null, legs: null };
  const listed = safeExec(
    "gh run list --workflow validate.yml --event schedule --branch main --status completed -L 1 --json conclusion,databaseId",
    { timeout: 15000 }
  );
  if (!listed.ok || listed.timedOut) return unknown;
  let run;
  try {
    run = JSON.parse(listed.output)[0];
  } catch {
    return unknown;
  }
  if (!run || !run.conclusion) return unknown;
  const known = { conclusion: run.conclusion, runId: run.databaseId || null, legs: null };
  if (run.conclusion !== "failure" || !run.databaseId) return known;
  // The jobs of the run's latest attempt (the API's default), with runner and steps.
  const jobs = safeExec(`gh api "repos/{owner}/{repo}/actions/runs/${run.databaseId}/jobs?per_page=100"`, {
    timeout: 15000,
    maxBuffer: 16 * 1024 * 1024,
  });
  if (!jobs.ok || jobs.timedOut) return known;
  try {
    return { ...known, legs: failedLegs(JSON.parse(jobs.output).jobs) };
  } catch {
    return known;
  }
}

function checkMergeGateHealth() {
  let blockingExpired = [];
  let dueSoon = [];
  try {
    const scan = require("./check-remove-by.cjs").scanRepo(ROOT);
    blockingExpired = scan.expired.filter((e) => !e.allowlisted);
    dueSoon = scan.dueSoon;
  } catch {
    // Unreadable tree or a broken gate script: unknown, not healthy and not red.
  }
  const scheduled = latestScheduledValidate();
  const findings = classifyMergeGateHealth({
    blockingExpired,
    dueSoon,
    scheduledValidate: scheduled.conclusion,
    scheduledValidateLegs: scheduled.legs,
    scheduledValidateRunId: scheduled.runId,
    nightlyAudit: latestConclusion("nightly-audit.yml", "--branch main"),
    hermeticMain: latestConclusion("hermetic.yml", "--branch main"),
    stalePrs: stalePullRequests(),
  });
  if (findings.length === 0) {
    addSignal("merge_gate", "ok", "CI", "", "Merge gate healthy (no expired or imminent deadlines, main not known red)");
    return;
  }
  for (const f of findings) addSignal("merge_gate", f.severity, "CI", "", f.message, f.detail);
}

/// Classify open Dependabot alerts. Pure — exported for negative tests.
/// `null` (gh offline, no permission) is unknown, never a finding.
/// 2026-10-11: 3,664 of 3,665 open alerts sat on the vendored conformance
/// fixtures and buried the one real alert; GitHub reported "3665
/// vulnerabilities" on every push. Real alerts and fixture drift are reported
/// separately, each with its next step.
function classifyDependabotAlerts(alerts) {
  if (!Array.isArray(alerts)) return [];
  const { fixture, real } = require("./dismiss-fixture-alerts.cjs").splitAlerts(alerts);
  const out = [];
  if (real.length > 0) {
    const severe = real.filter((a) => a.severity === "critical" || a.severity === "high");
    out.push({
      severity: severe.length > 0 ? "critical" : "warning",
      message: `${real.length} open Dependabot alert(s) on 4DA's own manifests${severe.length ? ` (${severe.length} high/critical)` : ""}`,
      detail: real.slice(0, 5).map((a) => `#${a.number} ${a.pkg} ${a.severity} ${a.manifest}`).join("\n"),
    });
  }
  if (fixture.length > 0) {
    out.push({
      severity: "warning",
      message: `${fixture.length} Dependabot alert(s) on the vendored conformance fixtures — run: node scripts/dismiss-fixture-alerts.cjs --execute`,
      detail: "Fixtures are pinned to vulnerable versions on purpose (src-tauri/tests/conformance).",
    });
  }
  return out;
}

function checkDependabotAlerts() {
  let alerts = null;
  try {
    alerts = require("./dismiss-fixture-alerts.cjs").listOpenAlerts((args) =>
      execFileSync("gh", args, {
        cwd: ROOT,
        encoding: "utf-8",
        timeout: 60000,
        maxBuffer: 256 * 1024 * 1024,
        ...NO_WINDOW,
      }),
    );
  } catch {
    // gh offline or no permission: unknown, not clean and not red.
  }
  const findings = classifyDependabotAlerts(alerts);
  if (findings.length === 0) {
    if (alerts) addSignal("dependabot_alerts", "ok", "Security", "", "No open Dependabot alerts");
    return;
  }
  for (const f of findings) addSignal("dependabot_alerts", f.severity, "Security", "", f.message, f.detail);
}

// ---------------------------------------------------------------------------
// CHECK 10: Tauri crate/npm alignment on main — will the next release build?
// ---------------------------------------------------------------------------
//
// `tauri build` refuses a crate/npm major.minor mismatch, and release.yml
// builds without --ignore-version-mismatches, so drift on main fails the NEXT
// release, not the PR that caused it. It reached main twice: fixed in #966
// (2026-10-16), then a one-sided cargo group bump (#1044, 2026-10-29) put
// tauri-plugin-updater at 2.14 against npm 2.13 until #1062. CI only WARNS on
// a PR (each one-sided Dependabot PR is misaligned by construction, so a gate
// would fail them all), which is why main's drift has to keep surfacing HERE.

/// Pure classifier — exported for negative tests. A null result (inputs
/// unreadable) and an unresolved pair are unknown, never a finding.
function classifyTauriAlignment(result, source = "origin/main") {
  if (!result || result.ok !== false) return [];
  const { summarize, fixFor } = require("./check-tauri-alignment.cjs");
  return [
    {
      severity: "warning",
      message: summarize(result),
      detail: [`read from ${source}`, ...result.mismatches.map(fixFor)].join("\n"),
    },
  ];
}

/// A file reader over a git ref (null when the ref or path does not exist).
function gitShowReader(ref) {
  return (rel) => {
    try {
      return execFileSync("git", ["show", `${ref}:${rel}`], {
        cwd: ROOT,
        encoding: "utf-8",
        timeout: 15000,
        maxBuffer: 64 * 1024 * 1024,
        stdio: ["ignore", "pipe", "ignore"],
        ...NO_WINDOW,
      });
    } catch {
      return null;
    }
  };
}

function checkTauriAlignment() {
  let result = null;
  // origin/main as last fetched is what the next release is cut from, whatever
  // branch this checkout is on. Without that ref (no remote, never fetched) the
  // working tree is the best view available, and the detail says so.
  let source = "origin/main";
  try {
    const { check, fsReader } = require("./check-tauri-alignment.cjs");
    result = check(gitShowReader("origin/main"));
    if (result.missing.length > 0) {
      source = "the working tree (origin/main not readable)";
      result = check(fsReader(ROOT));
    }
  } catch {
    result = null;
  }
  if (!result || result.missing.length > 0) return; // unknown: neither ok nor a finding
  const findings = classifyTauriAlignment(result, source);
  if (findings.length === 0) {
    if (!result.inconclusive) addSignal("tauri_alignment", "ok", "CI", "", `Tauri crate/npm versions aligned (${source})`);
    return;
  }
  for (const f of findings) addSignal("tauri_alignment", f.severity, "CI", "", f.message, f.detail);
}

// ---------------------------------------------------------------------------
// Main
// ---------------------------------------------------------------------------

function main() {
  const startTime = Date.now();

  // Run all checks
  checkCompilation();
  checkTypeScript();
  checkIPCContract();
  checkKnowledgeDiff();
  checkTestRegression();
  checkSovereignty();
  checkFileSizes();
  checkGitHygiene();
  checkMergeGateHealth();
  checkDependabotAlerts();
  checkTauriAlignment();

  const elapsed = ((Date.now() - startTime) / 1000).toFixed(1);

  // Classify results
  const critical = signals.filter((s) => s.severity === "critical");
  const warnings = signals.filter((s) => s.severity === "warning");
  const ok = signals.filter((s) => s.severity === "ok");

  if (JSON_MODE) {
    // Machine-readable output for hooks
    console.log(
      JSON.stringify({
        timestamp: new Date().toISOString(),
        elapsed_s: parseFloat(elapsed),
        counts: {
          critical: critical.length,
          warning: warnings.length,
          ok: ok.length,
        },
        signals,
      })
    );
  } else {
    // Human-readable output
    console.log(`\n[SENTINEL] Scan complete in ${elapsed}s\n`);

    if (critical.length > 0) {
      console.log(`  CRITICAL (${critical.length}):`);
      for (const s of critical) {
        console.log(`    [${s.domain}] ${s.message}`);
        if (s.expert) console.log(`      → Deploy: ${s.expert}`);
        if (s.detail) {
          for (const line of s.detail.split("\n").slice(0, 3)) {
            console.log(`      ${line}`);
          }
        }
      }
      console.log();
    }

    if (warnings.length > 0) {
      console.log(`  WARNINGS (${warnings.length}):`);
      for (const s of warnings) {
        console.log(`    [${s.domain}] ${s.message}`);
      }
      console.log();
    }

    console.log(`  OK: ${ok.length} checks passed`);
    console.log();
  }

  // Write results to a sentinel state file for hook consumption
  const statePath = path.join(ROOT, ".claude", "wisdom", "sentinel-state.json");
  try {
    fs.writeFileSync(
      statePath,
      JSON.stringify(
        {
          lastScan: new Date().toISOString(),
          elapsed_s: parseFloat(elapsed),
          counts: {
            critical: critical.length,
            warning: warnings.length,
            ok: ok.length,
          },
          signals: signals.filter((s) => s.severity !== "ok"),
        },
        null,
        2
      )
    );
  } catch {}

  return critical.length > 0 ? 1 : 0;
}

if (require.main === module) {
  process.exit(main());
} else {
  // Exported for negative tests (scripts/sentinel-scan.test.cjs) — a
  // detector fix without a negative test is how the last five detector
  // bugs shipped (recipe-gate-precision-negative-test).
  module.exports = { classifyTscResult, classifyIpcResult, classifyMergeGateHealth, classifyDependabotAlerts, classifyTauriAlignment, parseCargoDiagnostics, safeExec };
}
