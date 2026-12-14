// SPDX-License-Identifier: FSL-1.1-Apache-2.0
//! Headless engine entry point — runs 4DA's fetch+score pipeline without a GUI window.
//!
//! The pipeline (`source_fetching::fill_cache_background` + `analysis::analyze_cached_content_silent`)
//! is already Rust-native and writes everything to `data/4da.db`; it only borrows an `AppHandle` for
//! best-effort UI `emit`s. So "headless" = build a Tauri app with **zero windows** (no WebView2 ever
//! spawns), take its `AppHandle`, and drive the same pipeline. Every cycle writes an `engine_runs`
//! freshness receipt so the MCP server — and an external verifier — can tell fresh data from stale.
//!
//! Two modes:
//! - [`HeadlessMode::Once`]: one fetch+score cycle, write a receipt, exit `0` on success, `1` on a
//!   scoring failure, `2` if the app could not be built. This is the unit a Task Scheduler / cron
//!   invokes, and the `Command`-proof target an external verifier re-runs.
//! - [`HeadlessMode::Daemon`]: a self-contained interval loop (cadence from `monitoring.interval_minutes`)
//!   that runs a cycle, sleeps, repeats, until Ctrl-C. Deliberately does NOT depend on the GUI event
//!   loop or Tauri's emit/listen — the OS-scheduled `--once` path is the recommended deployment and
//!   the daemon is a self-contained convenience.

use std::time::{Duration, Instant};

use tauri::AppHandle;
use tracing::{error, info, warn};

use crate::engine_runs::RunReceipt;

/// Floor on the daemon refresh interval — a misconfigured `interval_minutes = 0` must never spin
/// the loop. Five minutes matches the tightest cadence the GUI scheduler runs.
const MIN_DAEMON_INTERVAL_MINUTES: u64 = 5;
/// Fallback cadence when settings are readable but unset.
const DEFAULT_DAEMON_INTERVAL_MINUTES: u64 = 30;
/// Never-scored backfill: items per chunk in the engine cycle's Step 2b drain.
/// Matches the analysis path's 500-per-run trickle scale.
const ENGINE_BACKFILL_CHUNK: usize = 500;
/// Never-scored backfill: chunk ceiling per cycle. Four chunks (2000 items)
/// recover a full night of downtime in one cycle while bounding runtime; the
/// loop exits as soon as the backlog reports drained.
const ENGINE_BACKFILL_MAX_CHUNKS: usize = 4;

/// How the headless engine should run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeadlessMode {
    /// One fetch+score cycle, then exit.
    Once,
    /// Loop on the monitoring interval until terminated.
    Daemon,
    /// Re-score the entire stale-version backlog to the current PIPELINE_VERSION,
    /// then exit. No fetch — a one-shot bulk drain for after a scoring-logic bump.
    Drain,
}

/// Hide the console window when the OS scheduler (or a double-click) spawned one for this headless
/// run, so a background refresh never shows an unexplained black window. Windows only.
///
/// It distinguishes the two ways a console-subsystem build acquires a console:
/// - **Scheduler / double-click launch** — a *new* console is created for us and we are its sole
///   process (`GetConsoleProcessList` returns 1) → hide it.
/// - **Manual run from a terminal** (`fourda-engine --once`) — we inherit the parent shell's console
///   (process count > 1) → leave it visible so developers and verifiers keep their logs.
///
/// It is a no-op on a windows-subsystem build (release `fourda.exe`): there is no console, so
/// `GetConsoleWindow` returns null and we return early. Hiding the window does not touch the
/// stdout/stderr handles, so an external verifier that redirects the engine's output still captures it.
#[cfg(target_os = "windows")]
#[allow(unsafe_code)] // Intentional: FFI to Win32 console/window APIs to hide the scheduler's console.
fn hide_scheduler_spawned_console() {
    use windows_sys::Win32::System::Console::{GetConsoleProcessList, GetConsoleWindow};

    // `ShowWindow` lives in the `Win32_UI_WindowsAndMessaging` feature, which this crate does not
    // enable. Declare just this one call rather than widen the shared (peer-contended) Cargo.toml;
    // `GetConsoleWindow`/`GetConsoleProcessList` are already in the enabled `Win32_System_Console`.
    #[link(name = "user32")]
    extern "system" {
        #[link_name = "ShowWindow"]
        fn show_window(hwnd: *mut core::ffi::c_void, cmd: i32) -> i32;
    }
    const SW_HIDE: i32 = 0;

    // SAFETY: three plain Win32 calls over a fixed-size stack buffer; no pointers outlive the call.
    unsafe {
        let hwnd = GetConsoleWindow();
        if hwnd.is_null() {
            return; // windows-subsystem build / no attached console — nothing to hide.
        }
        // A 2-slot buffer is enough to tell "exactly one owner" from "more than one"; we never read
        // the pids, only the returned count. A 0 return means the query failed — leave the window.
        let mut owners = [0u32; 2];
        if GetConsoleProcessList(owners.as_mut_ptr(), owners.len() as u32) == 1 {
            show_window(hwnd, SW_HIDE);
        }
    }
}

/// Entry point for the `fourda-engine` binary. Initializes 4DA's global services, builds a
/// windowless Tauri app for its `AppHandle`, and runs the pipeline in the requested mode.
/// Never returns — always terminates the process with an explicit exit code.
///
/// `force` bypasses the freshness gate. Without it, a cycle is skipped when the data is already
/// fresh (last fetch within the refresh interval) — so running alongside a GUI that is actively
/// refreshing does not double-fetch against rate-limited sources.
pub fn run_headless(mode: HeadlessMode, force: bool) -> ! {
    // The one-shot run's time budget counts from here, so a slow start-up
    // (a blocking integrity scan, a busy disk) is inside it.
    let run_started = Instant::now();
    // A scheduled background refresh must never flash a console window at the user. An unexplained
    // black window that pops up every 30 minutes reads as malware — the founder's first instinct on
    // seeing it was to kill it immediately. Release `fourda.exe` is already windowless
    // (`windows_subsystem = "windows"`); this additionally hides the stray console a *debug* build, or
    // the console-subsystem `fourda-engine` binary, is handed when the OS scheduler launches it. Done
    // first so the window is gone before any slower init can let it paint.
    #[cfg(target_os = "windows")]
    hide_scheduler_spawned_console();

    // Globals: runtime paths, logging, relevance threshold, database, context engine, source
    // registry. Identical to the GUI's pre-Tauri init, but WITHOUT the single-instance lock — the
    // headless engine deliberately coexists with a running GUI over the same WAL database.
    crate::app_setup::initialize_pre_tauri(false);
    info!(target: "4da::headless", ?mode, force, "Headless engine starting (no window, no WebView2)");
    // Background work must never compete with the user's foreground apps
    // (measured 2026-11-03: engine cycles beside a VR game made it unplayable).
    crate::contention::lower_own_priority();

    // Build a Tauri app with the configured windows stripped: we need a real AppHandle for the
    // pipeline's best-effort emits, but with no window WebView2 never instantiates.
    let mut context = crate::app_context();
    context.config_mut().app.windows.clear();

    let app = match tauri::Builder::default().build(context) {
        Ok(app) => app,
        Err(e) => {
            error!(target: "4da::headless", error = %e, "Failed to build headless Tauri app");
            crate::startup_watchdog::mark_clean_shutdown();
            std::process::exit(2);
        }
    };
    let handle = app.handle().clone();

    let code = match mode {
        HeadlessMode::Once => {
            if !force && scoring_epoch_is_behind() {
                info!(
                    target: "4da::headless",
                    "Feed is fresh but the scoring epoch is behind — running the cycle to converge it"
                );
            }
            if !force && is_cycle_fresh() {
                info!(
                    target: "4da::headless",
                    "Feed and dependency intelligence already fresh — nothing to do. \
                     Pass --force to refresh anyway."
                );
                0
            } else if !force
                && tauri::async_runtime::block_on(crate::contention::defer_scheduled_cycle(
                    "headless_once",
                ))
                .is_some()
            {
                // A clean "nothing done" run: the OS scheduler retries next tick.
                0
            } else {
                // Contain panics so an OS-scheduled invocation exits with the
                // documented failure code (`1`) instead of an unwind/abort. A
                // Task Scheduler entry reports that as a clean failed run it can
                // retry, and no crash dialog reaches the user.
                tauri::async_runtime::block_on(async {
                    crate::task_guard::contain(
                        "headless-once-cycle",
                        Box::pin(run_one_cycle(
                            &handle,
                            "headless_once",
                            force,
                            RunBudget::engine_once(run_started),
                        )),
                    )
                    .await
                    .unwrap_or(1)
                })
            }
        }
        HeadlessMode::Daemon => {
            tauri::async_runtime::block_on(run_daemon_loop(&handle, force));
            0
        }
        HeadlessMode::Drain => {
            let code = tauri::async_runtime::block_on(run_drain_to_completion());
            // A full-corpus drain is the single biggest write burst the engine makes;
            // leaving its WAL uncheckpointed is what makes the next launch slow.
            run_cycle_maintenance();
            code
        }
    };

    // Hold `app` until all work is done, then exit explicitly — there is no event loop to spin.
    drop(app);
    // A controlled exit releases this process's integrity session, so the
    // next start can skip the whole-file scan. The engine never claims the
    // crash trail (it runs without the single-instance lock), so this leaves
    // the GUI's `.running` marker and crash history alone. Before 2026-11-01
    // the engine wrote `.running` itself, and this call deleted whichever
    // marker was there, a live GUI's included.
    // Every mode, including the "already fresh" early exit that opens the
    // database without running a cycle.
    crate::db_recovery_marker::persist_pending_notice();
    crate::startup_watchdog::mark_clean_shutdown();
    std::process::exit(code);
}

/// Run a single fetch+score+dependency-audit cycle and record a freshness receipt. Returns the
/// process exit code: `0` success, `1` if scoring or dependency refresh failed. A fetch failure is
/// non-fatal (we still score the existing cache) but is reflected in the receipt counts.
/// Drive the stale-version drain to completion: re-score every item stamped below
/// the current `PIPELINE_VERSION` in bounded chunks until none remain. One-shot
/// bulk operation for after a scoring-logic bump — converges the whole corpus in
/// minutes (the scheduled `--engine-once` path only drains 500/run). Exit `0` on a
/// clean drain, `1` if a cycle errored. Bounded total iterations as a runaway guard.
async fn run_drain_to_completion() -> i32 {
    const CHUNK: usize = 2000;
    const MAX_CYCLES: usize = 500; // 1M items ceiling — far above any real corpus
    /// Checkpoint every this many drain cycles so a long drain does not append its whole
    /// output to the WAL before anything moves it into the main database file.
    const MAINTENANCE_EVERY_N_CYCLES: usize = 10;

    // Warm the context-match cache first. `score_item` reads it and never writes
    // it, so a drain against a cold cache costs the full 52 ms/item — which is
    // exactly what the 22-minute 2026-08-27 drain measured, before this existed.
    if let Ok(db) = crate::get_database() {
        let budget = std::time::Duration::from_mins(10);
        let refreshed = crate::scoring::context_cache::refresh_context_cache(db, budget);
        info!(
            target: "4da::headless",
            merged = refreshed.merged,
            recomputed = refreshed.recomputed,
            remaining = refreshed.remaining,
            elapsed_ms = refreshed.elapsed_ms,
            "Context-match cache warmed ahead of the drain"
        );
    }

    let mut total = 0usize;
    for cycle in 0..MAX_CYCLES {
        if cycle > 0 && cycle % MAINTENANCE_EVERY_N_CYCLES == 0 {
            run_cycle_maintenance();
        }
        match crate::analysis_backfill::drain_stale_version_cycle(CHUNK).await {
            Ok(p) => {
                total += p.scored_this_cycle;
                if p.scored_this_cycle > 0 {
                    info!(
                        target: "4da::headless",
                        cycle,
                        rescored_this_cycle = p.scored_this_cycle,
                        rescored_total = total,
                        "Stale-version drain progressing"
                    );
                }
                if p.done {
                    info!(target: "4da::headless", rescored_total = total, "Stale-version drain complete");
                    return 0;
                }
            }
            Err(e) => {
                error!(target: "4da::headless", error = %e, rescored_total = total, "Stale-version drain cycle failed");
                return 1;
            }
        }
    }
    warn!(target: "4da::headless", rescored_total = total, "Stale-version drain hit MAX_CYCLES guard before fully draining");
    0
}

/// Checkpoint the WAL and refresh SQLite's planner statistics after a batch of engine
/// writes. Never fails the cycle: a busy checkpoint means another process holds the file,
/// which the next cycle retries — that is a worse outcome to report as a run failure than
/// to log.
///
/// Records the run in `scheduler_state` on success. Without that the work happened but
/// left no trace: `persist_run(DB_MAINTENANCE, ..)` was reachable only from the GUI
/// monitoring loop (`monitoring.rs`), so on a headless-only machine the row stayed frozen
/// at whenever a GUI last ran — measured 2026-08-17 at 50 hours stale with `run_count`
/// unmoved, while the engine had in fact checkpointed on every cycle in between. That row
/// is the signal the 2026-08-16 audit used to *detect* the missing headless maintenance in
/// the first place, so leaving it unwritten turns the fix into a permanent false negative
/// for the next person who checks.
///
/// Recorded AFTER the work rather than before it (the GUI path stamps first, then runs):
/// a timestamp is a claim that maintenance ran, and it should only be written when it did.
fn run_cycle_maintenance() {
    match crate::get_database() {
        Ok(db) => {
            let started = Instant::now();
            match db.run_scheduled_maintenance() {
                Ok(()) => {
                    // An unreadable clock skips the write rather than defaulting to 0 —
                    // a zero timestamp reads as "never ran", which is the same lie in the
                    // other direction. Losing one stamp is recoverable; a false one is not.
                    if let Ok(d) =
                        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
                    {
                        crate::scheduler_state::persist_run(
                            crate::scheduler_state::jobs::DB_MAINTENANCE,
                            d.as_secs(),
                        );
                    }
                    crate::scheduler_state::record_outcome(
                        crate::scheduler_state::jobs::DB_MAINTENANCE,
                        None,
                        started.elapsed().as_millis() as u64,
                    );
                }
                Err(e) => {
                    warn!(target: "4da::headless", error = %e, "Post-cycle DB maintenance failed");
                    // Outcome is recorded WITHOUT a run stamp — the timestamp claims
                    // the work happened; the outcome records that it was attempted
                    // and how it failed.
                    crate::scheduler_state::record_outcome(
                        crate::scheduler_state::jobs::DB_MAINTENANCE,
                        Some(&e.to_string()),
                        started.elapsed().as_millis() as u64,
                    );
                }
            }
        }
        Err(e) => {
            warn!(target: "4da::headless", error = %e, "Post-cycle DB maintenance could not access database");
        }
    }
}

async fn run_one_cycle(
    handle: &AppHandle,
    trigger: &'static str,
    force_osv: bool,
    mut budget: RunBudget,
) -> i32 {
    let started = Instant::now();
    let mut receipt = RunReceipt::begin(trigger);
    // Attribution token: an external verifier injects FOURDA_ENGINE_NONCE when it invokes the
    // engine for a specific task; the engine stamps it into the receipt so an attribution proof can
    // require the receipt's nonce to match the task's — defeating a free-ride on a concurrent refresh
    // (whose receipt carries no such nonce). Unset for normal/scheduled/daemon runs.
    receipt.nonce = std::env::var("FOURDA_ENGINE_NONCE")
        .ok()
        .filter(|s| !s.is_empty());

    // Step 0 — ensure context exists. On a fresh data dir (FOURDA_DATA_DIR pointing at a new
    // location, or a first headless-only install) `context_chunks` is empty because context
    // indexing normally runs from the GUI's onboarding/auto-discovery flow. Scoring against an
    // empty context marks every item irrelevant, so a headless-first deployment silently produces
    // zero intelligence forever. If directories are configured but nothing is indexed, index now.
    // Never clears or re-indexes existing context — strictly a cold-start self-heal.
    if budget.allows("context indexing") {
        ensure_context_indexed().await;
    }

    // Grounding sanity — say it LOUDLY if this cycle will score ungrounded.
    // On 2026-07-15 a GUI-side rebuild wiped the corpus mid-cycle and this
    // engine scored 701 items with a zero context axis: relevant collapsed
    // 24 -> 3 and the daily briefing reported a false "thin day". The scores
    // self-correct on a later cycle, but the silence was the real failure.
    match crate::get_database() {
        Ok(db) => {
            // The database opens — any standing engine-block marker is over.
            crate::engine_block::clear();
            match db.context_health() {
                Ok(h) if h.collapsed => warn!(
                    target: "4da::headless",
                    total = h.total,
                    "Grounding corpus COLLAPSED (wipe signature) — this cycle's context scoring is degraded; reindex needed"
                ),
                Ok(h) if h.grounding_chunks == 0 => warn!(
                    target: "4da::headless",
                    total = h.total,
                    "Grounding corpus has ZERO code/config chunks — scoring runs UNGROUNDED this cycle"
                ),
                _ => {}
            }
        }
        Err(e) => {
            // A schema-too-new refusal repeats silently forever (the 08-28→30
            // two-day freeze); leave a marker the app and MCP server surface.
            crate::engine_block::note_db_error(&e.to_string());
        }
    }
    // A restore or quarantine that opening the database just performed must
    // outlive this process — this engine has no UI (`db_recovery_marker`).
    crate::db_recovery_marker::persist_pending_notice();

    // ---- Dependency intelligence FIRST (audit R7) ----------------------------------------
    // It used to be step 3 of 3, after news fetching and scoring: on a fresh profile the
    // first advisories appeared minutes in, behind every registry and news fetch. The
    // product is the dependency engine, so its steps run before anything else.

    // Step 1a — refresh the dependency profile if a manifest changed or it has gone stale.
    // Decoupled from the context cold-start gate so a dep added or a version bumped on a LIVE
    // deployment is picked up (the dependency axis + OSV version-matching read these tables
    // every cycle), not frozen until a re-bootstrap.
    info!(target: "4da::headless", "Cycle step 1/3: dependency intelligence...");
    let rescanned = budget.allows("dependency scan") && ensure_dependencies_scanned().await;
    // Step 1b — pins changed? Re-judge the dependency releases they grade. Was GUI-only,
    // so an engine-only deployment never re-examined anything (scoring::reexamination).
    if let (true, Ok(db)) = (
        budget.allows("dependency re-examination"),
        crate::get_database(),
    ) {
        let _ = crate::scoring::reexamination::reexamine_if_pins_changed(db).await;
    }
    // Step 1c — the advisory mirror. It has its own six-hour freshness gate (and an ETag
    // check per archive): source-feed freshness must never suppress a stale security mirror.
    let synced = budget.allows("advisory sync")
        && refresh_dependency_intelligence(&mut receipt, force_osv).await;
    // Step 1d — the persisted Upgrade Plan snapshot, so out-of-process readers (the `4da plan`
    // CLI, the MCP handoff) see a CURRENT plan even when the GUI never runs. Without this the
    // snapshot is written ONLY by the GUI's Signal-tier preemption compute, so a headless-only
    // deployment leaves the DB-as-interface starved. `build_upgrade_plan` is deterministic +
    // DB-only (no LLM, no network); a plan that was built is always written (even an empty
    // one = "evaluated, nothing to do"). Rebuilt when its inputs changed this cycle, or hourly
    // (it was rebuilt every cycle: ~60 s of a 258 s "nothing changed" cycle, debug build).
    let plan_generated_at = if gates::plan_refresh_due(
        rescanned || synced || force_osv,
        gates::plan_snapshot_age_minutes(),
    ) && budget.allows("Upgrade Plan snapshot")
    {
        build_plan_snapshot()
    } else {
        None
    };

    // ---- Registry and interest feeds ---------------------------------------------------
    // With every interest off only the registry feeds remain, and they are polled hourly,
    // not on every 10-minute cycle (`headless_gates`). A due scoring epoch still scores.
    let fetch = force_osv
        || gates::fetch_due(
            gates::interests_enabled(),
            gates::last_fetch_age_minutes(),
            daemon_interval().as_secs() / 60,
        );
    if fetch || scoring_epoch_is_behind() {
        run_feed_steps(handle, &mut receipt, fetch, &mut budget).await;
    } else {
        info!(
            target: "4da::headless",
            "Cycle steps 2-3/3 skipped: no interest is on and the registry feeds were read within the hour"
        );
    }

    // A run the budget cut short says so on its receipt: what it did is
    // recorded as done, and what it skipped is named.
    if let Some(note) = budget.note() {
        append_receipt_error(&mut receipt, note);
    }
    receipt.duration_ms = started.elapsed().as_millis() as u64;
    let exit_code = i32::from(!receipt.ok);
    let run_id = crate::engine_runs::record(receipt);
    // The plan was built before this cycle's receipt existed: attribute it now,
    // unless the app has written a newer plan in the meantime.
    if let (Some(generated_at), Ok(db), Some(id)) =
        (plan_generated_at.as_deref(), crate::get_database(), run_id)
    {
        if !crate::evidence::stamp_plan_engine_run(db, id, generated_at) {
            info!(target: "4da::headless", "The plan snapshot was replaced during the cycle; not attributing it to this run");
        }
    }

    // Step 3b-ii — Tier-2 LLM passes (judge + content analysis + LlmReject
    // demotions). Awaited INLINE, not spawned: a `--once` engine process exits
    // when this function returns, so a detached task would be silently
    // dropped. Bounded work (<=4 LLM calls per pass) and budget/BYOK-gated
    // inside — a no-provider deployment is a silent no-op.
    if let (true, Ok(db)) = (budget.allows("LLM passes"), crate::get_database()) {
        let summary = crate::llm_judgments::run_post_cycle_llm_passes(&db).await;
        info!(
            target: "4da::headless",
            judged = summary.judged,
            demoted = summary.demoted,
            skipped = summary.skipped.unwrap_or("none"),
            "Tier-2 LLM pass complete"
        );
    }
    if let (true, Ok(db)) = (
        budget.allows("pending-verdict drain"),
        crate::get_database(),
    ) {
        // Step 3b-iii — pending-verdict drain (2026-08-31 audit): the aged
        // deferred-flip backlog gets its reserved retry slice each cycle —
        // oldest first, terminal resolution after the retry budget, never a
        // promotion. Same inline-await reasoning as 3b-ii; bounded (<=1 LLM
        // call) and budget/BYOK-gated inside.
        let drain = crate::llm_judge::drain::run_pending_verdict_drain(&db).await;
        info!(
            target: "4da::headless",
            judged = drain.judged,
            demoted = drain.demoted,
            confirmed = drain.confirmed,
            escalated = drain.escalated,
            exhausted = drain.exhausted,
            skipped = drain.skipped.unwrap_or("none"),
            "Pending-verdict drain complete"
        );
    }

    // Step 3c — DB maintenance. Every other caller of `run_scheduled_maintenance` lives in
    // the GUI's monitoring loop, so a headless-only deployment did all of the writing and
    // none of the upkeep: `scheduler_state` froze at 2026-08-12 13:54 while `fourda-engine`
    // kept appending until 08-13 14:05, and the WAL reached 25.9 MB against a ~4 MB
    // autocheckpoint threshold with no checkpoint, no `PRAGMA optimize`, and no VACUUM in
    // that entire 24-hour window. Cheap (a checkpoint + optimize), best-effort, and it runs
    // after the cycle's writes rather than before them so it actually has something to
    // checkpoint.
    if budget.allows("database maintenance") {
        run_cycle_maintenance();
    }

    // Step 3d — daily retention. It ran only in the GUI's monitoring loop, so an
    // engine-only deployment never pruned anything (audit 2026-11-11).
    if budget.allows("daily retention") {
        gates::run_daily_retention();
    }

    // Log the resulting ground-truth freshness so a tail of the run shows the real DB state — this
    // is what an external verifier asserts against (count moved / watermark advanced / fingerprint changed).
    if let Ok(snap) = crate::engine_runs::freshness_snapshot() {
        info!(
            target: "4da::headless",
            source_items = snap.source_items_total,
            watermark = ?snap.max_item_created_at,
            last_fetch = ?snap.last_source_fetch,
            fingerprint = %snap.content_fingerprint,
            "Post-cycle freshness snapshot"
        );
    }
    budget.warn_if_cut_short();
    exit_code
}

/// Steps 1c: sync the advisory mirror when it is due. Returns whether a sync ran (its
/// result changes what the Upgrade Plan reads). Failures are recorded on the receipt.
async fn refresh_dependency_intelligence(receipt: &mut RunReceipt, force_osv: bool) -> bool {
    let db = match crate::get_database() {
        Ok(db) => db,
        Err(e) => {
            error!(target: "4da::headless", error = %e, "Dependency intelligence refresh could not access database");
            receipt.ok = false;
            append_receipt_error(receipt, format!("OSV sync database unavailable: {e}"));
            return false;
        }
    };
    let needs_sync = force_osv
        || crate::osv::sync::needs_sync(&db, crate::osv::sync::osv_sync_max_age_hours())
            .unwrap_or(true);
    if !needs_sync {
        info!(target: "4da::headless", "Dependency intelligence already fresh — skipping OSV sync");
        return false;
    }
    match crate::osv::sync::sync(&db).await {
        Ok(result) => {
            if result.errors.is_empty() {
                info!(
                    target: "4da::headless",
                    ecosystems = ?result.ecosystems_synced,
                    stored = result.advisories_stored,
                    matched = result.advisories_matched,
                    "Dependency intelligence refresh complete"
                );
            } else {
                warn!(
                    target: "4da::headless",
                    errors = ?result.errors,
                    "Dependency intelligence refresh completed with errors"
                );
                append_receipt_error(
                    receipt,
                    format!("OSV sync partial failure: {}", result.errors.join("; ")),
                );
                if result.ecosystems_synced.is_empty() {
                    receipt.ok = false;
                }
            }
        }
        Err(e) => {
            error!(target: "4da::headless", error = %e, "Dependency intelligence refresh failed");
            receipt.ok = false;
            append_receipt_error(receipt, format!("OSV sync failed: {e}"));
        }
    }
    true
}

/// Step 1d: rebuild the Upgrade Plan snapshot; returns the written
/// snapshot's `generated_at`, or `None` when nothing was written.
fn build_plan_snapshot() -> Option<String> {
    let db = crate::get_database().ok()?;
    match refresh_plan_snapshot_at(db, None) {
        Ok((steps, generated_at)) => {
            info!(target: "4da::headless", steps, "Upgrade Plan snapshot refreshed");
            if let Ok(now) = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
                crate::scheduler_state::persist_run(
                    crate::scheduler_state::jobs::PLAN_SNAPSHOT,
                    now.as_secs(),
                );
            }
            generated_at
        }
        Err(e) => {
            error!(
                target: "4da::headless",
                error = %e,
                "Upgrade Plan snapshot NOT refreshed: the plan could not be read, so the \
                 previous snapshot is kept"
            );
            None
        }
    }
}

/// Steps 2-3: fetch (when `fetch`), score, and drain the never-scored backlog.
async fn run_feed_steps(
    handle: &AppHandle,
    receipt: &mut RunReceipt,
    fetch: bool,
    budget: &mut RunBudget,
) {
    // Step 2 — fetch (fills the cache; writes/touches source_items, stamps sources.last_fetch).
    let fetched = if !fetch || !budget.allows("source fetch") {
        None
    } else if crate::e2e_gate::skip_feed_fetch() {
        info!(target: "4da::headless", "Feed fetch skipped (engine end-to-end gate build)");
        None
    } else {
        info!(target: "4da::headless", "Cycle step 2/3: fetching sources...");
        Some(crate::source_fetching::fill_cache_background(handle).await)
    };
    {
        match fetched {
            None => {}
            Some(Ok(summary)) => {
                receipt.sources_succeeded = summary.succeeded;
                receipt.sources_failed = summary.failed;
                receipt.sources_skipped = summary.skipped_disabled;
                receipt.new_items = summary.new_items;
                receipt.cached_touches = summary.cached_touches;
                info!(
                    target: "4da::headless",
                    succeeded = summary.succeeded,
                    failed = summary.failed,
                    new_items = summary.new_items,
                    "Fetch complete"
                );
            }
            Some(Err(e)) => {
                warn!(target: "4da::headless", error = %e, "Fetch failed — scoring existing cache anyway");
            }
        }
    }

    // Step 3 — score (embeds + PASIFA; writes relevance_score). Silent variant: no UI progress events.
    if !budget.allows("scoring and never-scored backfill") {
        return;
    }
    info!(target: "4da::headless", "Cycle step 3/3: scoring cached content...");
    match crate::analysis::analyze_cached_content_silent(handle).await {
        Ok(cycle) => {
            // Honest receipt numbers (audit item 9): on a differential run the
            // cycle scores only new/stale items; `items_scored` records that
            // real work, not the size of a merged display set. This receipt is
            // ALSO the next run's differential watermark (`ok=1 AND
            // items_scored>0` — see engine_runs::last_scoring_watermark).
            receipt.items_scored = cycle.scored_count();
            receipt.relevant_count = cycle.scored_relevant();

            // Scores, pipeline-version stamps, feed verdicts, and the scoring-event
            // row are now persisted once at the shared analysis boundary
            // (analyze_cached_content_silent -> analyze_cached_content_inner ->
            // persist_cycle_results), which this headless cycle already routes
            // through. That also gives the headless daemon the curation VERDICT it
            // previously never wrote — so a headless-only deployment now curates the
            // corpus (feed_relevant), not just scores it. Do NOT re-add a local
            // persist here.

            info!(
                target: "4da::headless",
                scored = receipt.items_scored,
                relevant = receipt.relevant_count,
                "Scoring complete"
            );
        }
        Err(e) => {
            error!(target: "4da::headless", error = %e, "Scoring failed");
            receipt.ok = false;
            append_receipt_error(receipt, e.to_string());
        }
    }

    // Step 3b — drain the never-scored backlog. The Phase-2 backfill worker's
    // only other caller is the GUI monitoring loop (monitoring.rs), so a
    // deployment that runs engine-only — the recommended OS-scheduled setup —
    // accumulated a version-0 backlog forever: measured live 2026-08-23, 463
    // unscored items spanning 35 hours INCLUDING 5 CVE items, across ~30
    // scheduled cycles that never touched them. The analysis path only scores
    // a recent window, so arrivals that outpace it age out silently; security
    // items sitting unscored is a recall hole in the flagship lane. The engine
    // now drains a bounded slice every cycle (security-first order comes from
    // get_unscored_backlog_chunk). Best-effort like the GUI path: a failed
    // chunk logs and the next cycle retries — never fails the run.
    for _ in 0..ENGINE_BACKFILL_MAX_CHUNKS {
        if !budget.allows("never-scored backfill") {
            break;
        }
        match crate::analysis_backfill::backfill_unscored_cycle(ENGINE_BACKFILL_CHUNK).await {
            Ok(p) => {
                if p.scored_this_cycle > 0 {
                    info!(
                        target: "4da::headless",
                        scored = p.scored_this_cycle,
                        relevant = p.relevant_this_cycle,
                        remaining = p.remaining_unscored,
                        "Never-scored backfill chunk complete"
                    );
                }
                if p.done {
                    break;
                }
            }
            Err(e) => {
                warn!(
                    target: "4da::headless",
                    error = %e,
                    "Never-scored backfill failed — next cycle retries"
                );
                break;
            }
        }
    }
}

/// Cold-start self-heal: index configured context directories when nothing is indexed yet.
/// No-op when context already exists (the common case — one cheap COUNT) or when no
/// `context_dirs` are configured (nothing to index; the GUI onboarding owns that setup).
/// Failures are logged and non-fatal: a cycle with empty context still fetches and writes
/// honest receipts — it just scores nothing relevant, which the log now explains.
async fn ensure_context_indexed() {
    let chunk_count = match crate::get_database().and_then(|db| {
        db.context_count()
            .map_err(|e| format!("context_count failed: {e}").into())
    }) {
        Ok(count) => count,
        Err(e) => {
            warn!(target: "4da::headless", error = %e, "Context check failed — skipping context indexing");
            return;
        }
    };
    if chunk_count > 0 {
        return;
    }
    let dirs = crate::get_context_dirs();
    if dirs.is_empty() {
        info!(
            target: "4da::headless",
            "No context indexed and no context_dirs configured — scoring will have no project context"
        );
        return;
    }
    info!(
        target: "4da::headless",
        dirs = dirs.len(),
        "Cycle step 0/3: no context indexed yet — indexing configured context directories..."
    );
    match crate::context_commands::index_context().await {
        Ok(summary) => info!(target: "4da::headless", %summary, "Context indexing complete"),
        Err(e) => {
            warn!(target: "4da::headless", error = %e, "Context indexing failed — cycle continues without context");
        }
    }
}

/// Run the ACE dependency scan when it is DUE (see `dep_rescan::dep_scan_due`, shared with the
/// GUI's scheduled cycle). Unlike context indexing
/// (a one-time cold-start self-heal gated on an empty index), the dependency profile must track
/// manifest changes on a LIVE deployment — a dep added or a version bumped should be picked up
/// without a re-bootstrap, since the dependency axis and OSV version-matching read these tables
/// every cycle. Failures are logged and non-fatal: a cycle with a stale dep profile still
/// fetches and scores.
async fn ensure_dependencies_scanned() -> bool {
    let Some(dir_strings) = crate::dep_rescan::due_scan_paths() else {
        return false;
    };
    match crate::ace_commands::ace_full_scan(dir_strings).await {
        Ok(_) => {
            info!(target: "4da::headless", "ACE dependency scan complete (freshness-gated)");
        }
        Err(e) => {
            warn!(target: "4da::headless", error = %e, "ACE dependency scan failed — cycle continues without dependency profile");
        }
    }
    true
}

/// [`refresh_plan_snapshot_at`], item count only.
#[cfg(test)]
fn refresh_plan_snapshot(
    db: &crate::db::Database,
    run_id: Option<i64>,
) -> crate::error::Result<usize> {
    refresh_plan_snapshot_at(db, run_id).map(|(items, _)| items)
}

/// Build the Upgrade Plan and persist it as the snapshot `4da plan` and the MCP
/// server read; returns how many items it holds and the written snapshot's
/// `generated_at` (`None` when the write failed), which identifies it for
/// [`crate::evidence::stamp_plan_engine_run`]. A plan that could not be READ
/// is an error and nothing is written (audit 2026-11-11): the engine used to
/// persist the empty plan a failed read produced, replacing the last good
/// snapshot with "evaluated, nothing to do".
fn refresh_plan_snapshot_at(
    db: &crate::db::Database,
    run_id: Option<i64>,
) -> crate::error::Result<(usize, Option<String>)> {
    let plan = crate::evidence::build_upgrade_plan(db)?;
    let written =
        crate::evidence::persist_upgrade_plan(db, &plan.items, &plan.steps, plan.drops, run_id);
    Ok((plan.items.len(), written))
}

fn append_receipt_error(receipt: &mut RunReceipt, error: String) {
    receipt.error = Some(match receipt.error.take() {
        Some(existing) => format!("{existing}; {error}"),
        None => error,
    });
}

/// Self-contained daemon loop: run a cycle, sleep for the monitoring interval, repeat until Ctrl-C.
/// Cadence is read fresh each iteration so a settings change takes effect on the next sleep.
async fn run_daemon_loop(handle: &AppHandle, force: bool) {
    info!(target: "4da::headless", "Daemon mode — entering refresh loop (Ctrl-C to stop)");
    loop {
        let due = force || !is_cycle_fresh();
        // A due cycle waits while a game, VR session or presentation is using
        // the machine (`contention`, logged there); the next tick looks again.
        let deferred = due
            && !force
            && crate::contention::defer_scheduled_cycle("headless_daemon")
                .await
                .is_some();
        if due && !deferred {
            // Contain panics. An unwind out of a cycle propagates through this
            // loop and kills the daemon outright — one bad item turns the
            // background engine into a dead process that never refreshes again,
            // the headless twin of the GUI's `is_checking` wedge. A panicking
            // cycle is logged and skipped; the loop sleeps and retries.
            if crate::task_guard::contain(
                "headless-daemon-cycle",
                Box::pin(run_one_cycle(
                    handle,
                    "headless_daemon",
                    force,
                    RunBudget::unlimited(),
                )),
            )
            .await
            .is_none()
            {
                warn!(
                    target: "4da::headless",
                    "Cycle panicked — daemon staying up, retrying on the next tick"
                );
            }
        } else if !due {
            info!(target: "4da::headless", "Feed and dependency intelligence already fresh — skipping this tick");
        }

        let interval = daemon_interval();
        info!(
            target: "4da::headless",
            next_in_secs = interval.as_secs(),
            "Cycle done — sleeping until next refresh"
        );
        tokio::select! {
            () = tokio::time::sleep(interval) => {}
            r = tokio::signal::ctrl_c() => {
                match r {
                    Ok(()) => info!(target: "4da::headless", "Ctrl-C received — stopping daemon"),
                    Err(e) => warn!(target: "4da::headless", error = %e, "Signal listener error — stopping daemon"),
                }
                break;
            }
        }
    }
}

/// The refresh interval from `monitoring.interval_minutes`, clamped to a sane floor so a
/// misconfigured value can't tighten the loop below [`MIN_DAEMON_INTERVAL_MINUTES`].
///
/// `FOURDA_ENGINE_INTERVAL_SECS` overrides this with an explicit seconds cadence (clamped to a 10s
/// floor) — for tests that need to observe several cycles quickly, and for power users who want a
/// tighter loop than the settings UI exposes.
fn daemon_interval() -> Duration {
    if let Ok(raw) = std::env::var("FOURDA_ENGINE_INTERVAL_SECS") {
        if let Ok(secs) = raw.trim().parse::<u64>() {
            return Duration::from_secs(secs.max(10));
        }
    }
    let minutes = {
        let settings = crate::get_settings_manager().lock();
        settings.get_monitoring_config().interval_minutes
    };
    let minutes = if minutes == 0 {
        DEFAULT_DAEMON_INTERVAL_MINUTES
    } else {
        minutes
    }
    .max(MIN_DAEMON_INTERVAL_MINUTES);
    Duration::from_secs(minutes * 60)
}

/// Whether the database is already fresh: the most recent `sources.last_fetch` is within the
/// refresh interval. Returns `false` (i.e. "refresh needed") if nothing has ever fetched or the
/// snapshot/timestamp can't be read — failing toward refreshing rather than silently skipping.
/// `sources.last_fetch` is stamped `datetime('now')` (UTC, `YYYY-MM-DD HH:MM:SS`).
fn is_data_fresh() -> bool {
    let interval_minutes = (daemon_interval().as_secs() / 60).max(1);
    let snap = match crate::engine_runs::freshness_snapshot() {
        Ok(s) => s,
        Err(_) => return false,
    };
    let Some(last) = snap.last_source_fetch else {
        return false; // never fetched → not fresh
    };
    let Ok(naive) = chrono::NaiveDateTime::parse_from_str(&last, "%Y-%m-%d %H:%M:%S") else {
        return false; // unparseable → treat as stale and refresh
    };
    let age_minutes = chrono::Utc::now()
        .signed_duration_since(naive.and_utc())
        .num_minutes();
    age_minutes >= 0 && (age_minutes as u64) < interval_minutes
}

fn is_osv_fresh() -> bool {
    let db = match crate::get_database() {
        Ok(db) => db,
        Err(_) => return false,
    };
    crate::osv::sync::needs_sync(&db, crate::osv::sync::osv_sync_max_age_hours())
        .map(|needs_sync| !needs_sync)
        .unwrap_or(false)
}

/// True when a scoring change has landed and the corpus has not caught up.
///
/// FEED freshness and SCORING-EPOCH freshness are different things, and the
/// short-circuit above only knew about the first. Found by testing the
/// drain-to-completion trigger on 2026-08-27: with 8,000 items stale but the feed
/// recently fetched, `--engine-once` reported "already fresh — nothing to do" and
/// exited in nine seconds without draining anything. A stale epoch means every
/// surface except Blind Spots is ranking items judged by two pipeline versions
/// against each other, which is its own reason to run a cycle regardless of how
/// recently the sources were polled.
///
/// Deliberately reuses the same threshold as the drain policy: below it the
/// budgeted per-cycle drain absorbs the remainder anyway, so waking the engine
/// for a handful of rows would be churn.
fn scoring_epoch_is_behind() -> bool {
    crate::get_database().is_ok_and(|db| {
        db.count_stale_scored_items(crate::scoring::PIPELINE_VERSION)
            .is_ok_and(|n| n > crate::analysis_backfill::DRAIN_TO_COMPLETION_THRESHOLD)
    })
}

fn is_cycle_fresh() -> bool {
    is_data_fresh() && is_osv_fresh() && !scoring_epoch_is_behind()
}

#[path = "headless_gates.rs"]
mod gates;

#[path = "headless_budget.rs"]
mod budget;
use budget::RunBudget;

#[cfg(test)]
#[path = "headless_tests.rs"]
mod tests;
