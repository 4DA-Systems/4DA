// SPDX-License-Identifier: FSL-1.1-Apache-2.0
// Copyright (c) 2025-2026 4DA Systems Pty Ltd (ACN 696 078 841). All rights reserved.
// Licensed under the Functional Source License 1.1 (FSL-1.1-Apache-2.0). See LICENSE file.

//! Application setup and startup initialization.
//!
//! Contains the Tauri `setup()` callback body and ACE startup logic,
//! extracted from lib.rs for maintainability.

use tauri::{Emitter, Listener, Manager};
use tracing::{debug, error, info, warn};

use crate::state::{
    get_context_dirs, get_database, get_monitoring_state, get_settings_manager,
    set_relevance_threshold,
};
use crate::{
    ace_commands, analysis, channel_render, events, monitoring, ollama, open_db_connection,
    signal_terminal, source_fetching::fill_cache_background, standing_queries, void_engine,
};

#[cfg(test)]
#[path = "app_setup_tests.rs"]
mod app_setup_tests;

/// Process-lifetime holder for the single-instance lock. Set once in
/// `initialize_pre_tauri`. Rust never drops statics, so the lock's Drop (which
/// removes `.process.lock`) runs only when [`release_instance_lock`] takes it
/// out on a clean exit.
static INSTANCE_LOCK: once_cell::sync::OnceCell<
    parking_lot::Mutex<Option<crate::single_instance::InstanceLock>>,
> = once_cell::sync::OnceCell::new();

/// Drop the single-instance lock, removing `.process.lock`. Called last on a
/// clean exit, after the WAL checkpoint, so a new launch cannot open the
/// database while this process still writes to it. Until 2026-11-01 nothing
/// called it: every clean quit left the file behind, and the next launch then
/// had to judge it by PID, which Windows reuses. `try_lock` because the
/// console-control handler calls this from a system thread and must not block.
pub(crate) fn release_instance_lock() {
    if let Some(cell) = INSTANCE_LOCK.get() {
        if let Some(mut held) = cell.try_lock() {
            drop(held.take());
        }
    }
}

/// Crash-loop status captured during pre-Tauri init. Read by `setup_app`
/// after the `AppHandle` exists so we can emit frontend events.
static STARTUP_CRASH_STATUS: once_cell::sync::OnceCell<crate::startup_watchdog::CrashLoopStatus> =
    once_cell::sync::OnceCell::new();

/// Pre-Tauri correctness gate: acquire the single-instance lock and detect
/// crash loops. Split out of `initialize_pre_tauri` to keep that function
/// under file-size budget.
///
/// Single-instance: belt-and-braces with `tauri_plugin_single_instance` —
/// the plugin's callback handles "focus existing window" UX but runs only
/// after the Tauri builder is set up. This file lock rejects duplicate
/// launches BEFORE any DB open, preventing SQLite WAL corruption from two
/// processes racing on the same data directory. IO errors are non-fatal;
/// AlreadyRunning exits the process with a friendly message.
///
/// Crash-loop: claims the crash trail once the lock is held (the `.running`
/// marker, `claim_crash_trail`) and reads a persisted crash history.
/// If the recent crash rate breaches the Critical threshold, sets the
/// safe-mode flag and arms the `startup-crash-loop-critical` event for
/// later emission from `setup_app` once the AppHandle exists.
fn acquire_instance_and_detect_crash_loop() {
    use crate::state::get_db_path;

    let Some(dir) = get_db_path().parent().map(std::path::Path::to_path_buf) else {
        warn!(target: "4da::startup", "Could not resolve data dir for pre-Tauri correctness gates");
        return;
    };

    // Single-instance lock.
    match crate::single_instance::acquire_instance_lock(&dir) {
        Ok(lock) => {
            let cell = INSTANCE_LOCK.get_or_init(|| parking_lot::Mutex::new(None));
            *cell.lock() = Some(lock);
            info!(target: "4da::startup", "Single-instance lock acquired");
        }
        Err(crate::single_instance::InstanceError::AlreadyRunning(pid)) => {
            // Deep-link launches land HERE when the app is already running:
            // Windows starts a second process with the fourda:// URL in argv,
            // and this lock rejects it before tauri_plugin_single_instance
            // (whose argv forwarding runs much later) ever initializes. Hand
            // the URL to the primary via the relay file so the click still
            // works — the primary polls for it (see setup_app) and VALIDATES
            // on receipt.
            //
            // Deliberately a cheap prefix check, NOT validate_deep_link_url:
            // the validator's rejection path writes a security event via
            // get_database(), and running it here made the REJECTED second
            // instance initialize the shared database (observed live
            // 2026-08-19, complete with a bogus "rejected deep-link" security
            // event for argv[0], the exe path) — the exact WAL hazard this
            // lock exists to prevent. skip(1) keeps argv[0] out entirely.
            if let Some(url) = std::env::args()
                .skip(1)
                .find(|a| a.starts_with("fourda://"))
            {
                match crate::single_instance::write_deeplink_relay(&dir, &url) {
                    Ok(()) => {
                        info!(target: "4da::deeplink", running_pid = pid,
                            "Deep-link relayed to running instance; exiting");
                    }
                    Err(e) => {
                        error!(target: "4da::deeplink", error = %e,
                            "Failed to relay deep-link to running instance");
                    }
                }
                std::process::exit(0);
            }
            error!(target: "4da::startup", running_pid = pid,
                "Another 4DA instance is already running — this process will exit");
            eprintln!(
                "\n4DA is already running (pid {pid}).\n\
                 Check your system tray for the existing window, or wait a few seconds\n\
                 if you just closed it (lock cleanup takes a moment)."
            );
            std::process::exit(0);
        }
        Err(e) => {
            warn!(target: "4da::startup", error = %e,
                "Single-instance lock I/O error — continuing anyway (non-fatal)");
        }
    }

    // The crash trail is the lock holder's: claimed only now, so a launch the
    // lock turned away (it exited above) never reads or rewrites a live GUI's
    // markers.
    crate::startup_watchdog::claim_crash_trail();

    // Crash-loop detection.
    let prev_crashed = crate::startup_watchdog::previous_session_crashed();
    let status = crate::startup_watchdog::check_crash_loop(&dir, prev_crashed);
    let _ = STARTUP_CRASH_STATUS.set(status);
}

/// Process-lifetime holder for the non-blocking file-log worker. Dropping it
/// flushes pending records and stops the worker thread. We stash it in a
/// `OnceCell` so `initialize_pre_tauri` can return without the guard going
/// out of scope (which would silently disable file logging).
static LOG_FILE_GUARD: once_cell::sync::OnceCell<tracing_appender::non_blocking::WorkerGuard> =
    once_cell::sync::OnceCell::new();

/// Install a Windows console control handler so Ctrl+C and console-close
/// events trigger `mark_clean_shutdown()` before the process exits. Without
/// this, `TerminateProcess` leaves the `.running` marker behind and the next
/// launch falsely detects a crash.
#[cfg(windows)]
fn install_console_ctrl_handler() {
    #[allow(unsafe_code)]
    unsafe extern "system" fn handler(ctrl_type: u32) -> i32 {
        const CTRL_C_EVENT: u32 = 0;
        const CTRL_CLOSE_EVENT: u32 = 2;
        // Exit attribution (#501): this handler is the ONLY in-process code
        // that runs when the attached console delivers Ctrl+C or closes —
        // e.g. when the hidden cmd / bash job that launched a detached dev
        // run is torn down. Log the event BEFORE the default handler
        // terminates the process, then give the non-blocking log worker a
        // beat to flush; without this line such deaths are indistinguishable
        // from crashes (observed live 2026-08-24 12:19:20Z — only the
        // mark_clean_shutdown fingerprint made it to disk).
        warn!(
            target: "4da::shutdown",
            ctrl_type,
            "Console control event received — external termination imminent (#501)"
        );
        if ctrl_type == CTRL_C_EVENT || ctrl_type == CTRL_CLOSE_EVENT {
            crate::startup_watchdog::mark_clean_shutdown();
            release_instance_lock();
        }
        // Bounded drain window for the tracing-appender worker thread. The
        // system allows console handlers seconds before force-killing; 200ms
        // costs nothing on a path that ends in process death either way.
        std::thread::sleep(std::time::Duration::from_millis(200));
        0 // FALSE — let the default handler terminate the process
    }
    #[allow(unsafe_code)]
    unsafe {
        windows_sys::Win32::System::Console::SetConsoleCtrlHandler(Some(handler), 1);
    }
}

#[cfg(not(windows))]
fn install_console_ctrl_handler() {
    // Unix: termination signals are handled once the app exists
    // (`spawn_termination_listener`).
}

/// SIGTERM / SIGHUP / SIGINT (logout, `kill`, a service manager) killed the
/// process with no `Drop` and no `RunEvent::Exit`: the `.process.lock` and the
/// crash-trail markers stayed behind, so the next launch read a crash and
/// could find a live, reused PID in the lock (audit O3). Route them through
/// the normal clean exit instead.
#[cfg(unix)]
fn spawn_termination_listener(app: tauri::AppHandle) {
    use tokio::signal::unix::{signal, SignalKind};
    tauri::async_runtime::spawn(async move {
        let (Ok(mut term), Ok(mut hup), Ok(mut int)) = (
            signal(SignalKind::terminate()),
            signal(SignalKind::hangup()),
            signal(SignalKind::interrupt()),
        ) else {
            warn!(target: "4da::shutdown", "Could not listen for termination signals");
            return;
        };
        let name = tokio::select! {
            _ = term.recv() => "SIGTERM",
            _ = hup.recv() => "SIGHUP",
            _ = int.recv() => "SIGINT",
        };
        warn!(target: "4da::shutdown", signal = name, "Termination signal received — exiting cleanly");
        app.exit(0);
    });
}

/// The WebView2 service-worker cache of the app with this `identifier`:
/// `<local data>/<identifier>/EBWebView/Default/Service Worker` — Tauri's
/// `app_local_data_dir()` plus the WebView2 profile. `None` for an identifier
/// that could escape that folder (empty, a path separator, or `..`).
pub(crate) fn webview_service_worker_dir(
    local_data_dir: &std::path::Path,
    identifier: &str,
) -> Option<std::path::PathBuf> {
    let unsafe_id = identifier.trim().is_empty()
        || identifier.contains(['/', '\\'])
        || identifier
            .split('.')
            .any(|seg| seg.is_empty() || seg == "..");
    if unsafe_id {
        return None;
    }
    Some(
        local_data_dir
            .join(identifier)
            .join("EBWebView")
            .join("Default")
            .join("Service Worker"),
    )
}

/// Debug builds clear the WebView2 service-worker cache of THIS app (the
/// identifier compiled into its Tauri context) before the webview opens. It
/// used to hard-code `com.4da.app`, so a test profile running under another
/// identifier — or the headless engine — wiped the operator's real app cache.
/// Call only from the GUI entry point, after the single-instance lock.
#[cfg(debug_assertions)]
pub(crate) fn purge_dev_webview_service_worker_cache(identifier: &str) {
    let Some(local_data_dir) = dirs::data_local_dir() else {
        return;
    };
    let Some(service_worker_dir) = webview_service_worker_dir(&local_data_dir, identifier) else {
        warn!(target: "4da::startup", identifier, "Refusing WebView2 cache purge for an unsafe identifier");
        return;
    };

    if !service_worker_dir.exists() {
        return;
    }

    match std::fs::remove_dir_all(&service_worker_dir) {
        Ok(()) => info!(
            target: "4da::startup",
            path = %service_worker_dir.display(),
            "Purged dev WebView2 service-worker cache"
        ),
        Err(e) => warn!(
            target: "4da::startup",
            path = %service_worker_dir.display(),
            error = %e,
            "Failed to purge dev WebView2 service-worker cache"
        ),
    }
}

#[cfg(not(debug_assertions))]
pub(crate) fn purge_dev_webview_service_worker_cache(_identifier: &str) {}

/// Pre-Tauri initialization: logging, database, context engine, source registry.
///
/// Must be called before `tauri::Builder` is constructed.
///
/// `acquire_single_instance` controls the GUI-only single-instance lock + crash-loop gate. The GUI
/// passes `true` (only one window-owning process may run). The headless engine
/// ([`crate::headless::run_headless`]) passes `false`: it is a legitimate concurrent process that
/// shares the WAL database with a running GUI, and the crash-loop/safe-mode machinery is a
/// frontend concern it has no window to surface.
pub(crate) fn initialize_pre_tauri(acquire_single_instance: bool) {
    use crate::state::{
        get_context_dir, get_context_engine, get_relevance_threshold, get_source_registry,
    };
    use tracing_subscriber::layer::SubscriberExt;
    use tracing_subscriber::util::SubscriberInitExt;
    use tracing_subscriber::{fmt, EnvFilter};

    // Initialize runtime paths BEFORE tracing so the file appender can use
    // data_dir. RuntimePaths::init emits one `info!` that predates subscriber
    // install — that one line is lost, but the paths are restamped in the
    // banner below.
    crate::runtime_paths::RuntimePaths::init();

    // Pre-set ORT_DYLIB_PATH while still single-threaded (safe for env::set_var).
    // Bundled resources first, then cache, and only a library built for this
    // CPU: ensure_ort_runtime trusts a set variable without checking it again.
    // If none qualifies, that lazy init picks, explains or downloads one later.
    #[cfg(feature = "fastembed-local")]
    {
        let paths = crate::runtime_paths::RuntimePaths::get();
        let ort_lib = if cfg!(target_os = "windows") {
            "onnxruntime.dll"
        } else if cfg!(target_os = "macos") {
            "libonnxruntime.dylib"
        } else {
            "libonnxruntime.so"
        };
        let candidates = [
            paths.bundled_models_dir().join("ort").join(ort_lib),
            paths.model_cache_dir().join("ort").join(ort_lib),
        ];
        use crate::embeddings::{lib_runs_here, startup_library};
        if let Some(path) = startup_library(&candidates, lib_runs_here) {
            std::env::set_var("ORT_DYLIB_PATH", path);
        }
    }

    // Daily-rotated file appender under data_dir/logs. The WorkerGuard is
    // stashed in LOG_FILE_GUARD so records from background tasks flush during
    // shutdown.
    let log_dir = crate::log_retention::log_dir();
    let file_appender =
        tracing_appender::rolling::daily(&log_dir, crate::log_retention::LOG_FILE_STEM);
    let (file_writer, file_guard) = tracing_appender::non_blocking(file_appender);
    // OnceCell::set only errors if already set (cannot happen: runs exactly once).
    let _ = LOG_FILE_GUARD.set(file_guard);

    let env_filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("info"));

    // stderr layer: keeps developer-visible output (coloured in TTY).
    let stderr_layer = fmt::layer().with_writer(std::io::stderr);
    // file layer: ANSI off so log files stay grep-friendly.
    let file_layer = fmt::layer().with_ansi(false).with_writer(file_writer);

    // try_init returns Err if a subscriber is already installed (tests, repeat
    // runs via hot-reload). Ignore silently — file logging will be missing in
    // that edge case but the app still starts.
    let _ = tracing_subscriber::registry()
        .with(env_filter)
        .with(stderr_layer)
        .with(file_layer)
        .try_init();

    // Prune log files older than the retention window (best-effort).
    crate::log_retention::cleanup_old_logs();

    // Install crash guard BEFORE any secrets are loaded — zeroizes sensitive
    // memory in the panic hook so crash dumps don't leak API keys.
    crate::crash_guard::install();

    // Sovereign Cold Boot — start the startup watchdog timer immediately.
    // This records the startup clock used by phase budget enforcement and
    // inspects crash-trail markers from the previous session.
    crate::startup_watchdog::begin_startup_watch();

    // Register a console handler so Ctrl+C (and console close) triggers
    // clean shutdown markers. Without this, `TerminateProcess` or CTRL_C_EVENT
    // on Windows kills the process before Tauri's `RunEvent::Exit` fires,
    // leaving `.running` behind and poisoning the crash-loop detector.
    install_console_ctrl_handler();

    // Pre-Tauri correctness gates: single-instance lock + crash-loop detection.
    // Both are infallible-from-caller's-perspective (AlreadyRunning exits the
    // process immediately; everything else either succeeds or degrades
    // gracefully). See `acquire_instance_and_detect_crash_loop` for detail.
    // Skipped for the headless engine, which must coexist with a running GUI over the same DB.
    if acquire_single_instance {
        acquire_instance_and_detect_crash_loop();
    }

    // Verify binary integrity (code signature, size sanity, permissions).
    // Runs after crash guard so any panics are handled. Logs only — never blocks.
    crate::integrity::verify_integrity();

    info!(target: "4da::startup", "========================================");
    info!(target: "4da::startup", "4DA — Personalized Intelligence");
    info!(target: "4da::startup", "All signal. No feed.");
    info!(target: "4da::startup", "========================================");

    // Clean up temp files from any crashed previous session
    if let Some(data_dir) = dirs::data_local_dir() {
        let temp_dir = data_dir.join("4da").join("temp");
        if temp_dir.exists() {
            let _ = std::fs::remove_dir_all(&temp_dir);
            info!(target: "4da::startup", "Cleaned stale temp directory");
        }
    }

    // Verify data directory is writable before attempting database operations
    {
        use crate::state::get_db_path;
        let db_path = get_db_path();
        if let Some(data_dir) = db_path.parent() {
            // Ensure directory exists
            if let Err(e) = std::fs::create_dir_all(data_dir) {
                error!(target: "4da::startup", path = ?data_dir, error = %e,
                    "FATAL: Cannot create data directory. Check file permissions.");
                // Show a native dialog on platforms that support it
                #[cfg(not(target_os = "linux"))]
                {
                    let msg = format!(
                        "4DA cannot create its data directory:\n{}\n\nError: {}\n\nPlease check file permissions and try again.",
                        data_dir.display(), e
                    );
                    // Use rfd (if available) or just eprintln for now
                    eprintln!("FATAL: {msg}");
                }
                #[cfg(target_os = "linux")]
                {
                    eprintln!(
                        "FATAL: 4DA cannot create data directory: {}\nError: {}\nPlease check permissions.",
                        data_dir.display(), e
                    );
                }
                std::process::exit(1);
            }
            // Test writability by creating and removing a temp file
            let test_file = data_dir.join(".4da_write_test");
            match std::fs::write(&test_file, b"test") {
                Ok(()) => {
                    let _ = std::fs::remove_file(&test_file);
                }
                Err(e) => {
                    error!(target: "4da::startup", path = ?data_dir, error = %e,
                        "FATAL: Data directory exists but is not writable.");
                    eprintln!(
                        "FATAL: 4DA data directory is not writable: {}\nError: {}\n\
                        Please check permissions or set FOURDA_DB_PATH to a writable location.",
                        data_dir.display(),
                        e
                    );
                    std::process::exit(1);
                }
            }
            info!(target: "4da::startup", path = ?data_dir, "Data directory verified writable");
        }
    }

    info!(target: "4da::startup", context_dir = ?get_context_dir(), "Context directory");
    // Report the model actually configured, never a literal. This line used to
    // hardcode "snowflake-arctic-embed-m" regardless of the real provider, so a
    // box running Ollama/nomic-embed-text still logged snowflake — which is
    // precisely why an embedding-layer discrepancy stayed invisible for months
    // (audit 2026-07-26). A diagnostic that cannot be wrong is not a diagnostic.
    info!(
        target: "4da::startup",
        model = %crate::reembed::effective_embedding_identity(),
        dimensions = crate::EMBEDDING_DIMS,
        "Embedding model"
    );

    // Sovereign Cold Boot — verify sqlite-vec ONCE per process here, before any
    // other code opens a connection. This eliminates ~200 redundant verification
    // log lines that previously appeared on every cold boot (one per call to
    // open_db_connection across 83 files / 224 callsites).
    crate::verify_sqlite_vec_once();

    // Keep ACE off the pre-Tauri critical path. Loading the stored threshold
    // initializes ACE, and on large local DBs its migration/integrity pass can
    // take long enough that Victauri/Tauri never register until the user has
    // already waited. Start with the atomic default; ACE hydrates the stored
    // value from its background first-light-safe warmup.
    set_relevance_threshold(0.40);
    info!(
        target: "4da::startup",
        threshold = get_relevance_threshold(),
        "Relevance threshold defaulted; ACE storage will hydrate after first-light"
    );

    // Initialize database early (open + migrations, usage seed, feed-health purge)
    let db_step = crate::startup_watchdog::time_step("database_init");
    match get_database() {
        Ok(db) => {
            let ctx_count = db.context_count().unwrap_or(0);
            let item_count = db.total_item_count().unwrap_or(0);
            info!(target: "4da::startup", context_chunks = ctx_count, source_items = item_count, "Database ready");

            // Seed the daily LLM budget counters from today's persisted usage.
            // The counters are process-local atomics: without this, every
            // restart (GUI or headless engine) granted a fresh daily budget.
            crate::llm::seed_daily_usage_from_db();

            match db.purge_adapter_level_feed_health() {
                Ok(0) => {}
                Ok(n) => {
                    info!(target: "4da::startup", purged = n, "Purged adapter-level phantom entries from feed_health")
                }
                Err(e) => {
                    warn!(target: "4da::startup", error = %e, "Failed to purge phantom feed_health entries")
                }
            }
        }
        Err(e) => {
            error!(target: "4da::startup", error = %e, "Database initialization failed");
        }
    }
    drop(db_step);

    // Initialize context engine
    let context_step = crate::startup_watchdog::time_step("context_engine_init");
    match get_context_engine() {
        Ok(engine) => {
            let interest_count = engine.interest_count().unwrap_or(0);
            let exclusion_count = engine.exclusion_count().unwrap_or(0);
            if let Ok(identity) = engine.get_static_identity() {
                let role_str = identity.role.as_deref().unwrap_or("Not set");
                info!(target: "4da::startup",
                    interests = interest_count,
                    exclusions = exclusion_count,
                    role = role_str,
                    "Context Engine ready"
                );
                if !identity.tech_stack.is_empty() {
                    debug!(target: "4da::startup", tech_stack = %identity.tech_stack.join(", "), "Tech Stack");
                }
                if !identity.domains.is_empty() {
                    debug!(target: "4da::startup", domains = %identity.domains.join(", "), "Domains");
                }
            }
        }
        Err(e) => {
            error!(target: "4da::startup", error = %e, "Context Engine initialization failed");
        }
    }
    drop(context_step);

    // Initialize source registry
    let registry = get_source_registry();
    let (source_count, source_names) = {
        let reg = registry.lock();
        let count = reg.count();
        let names: Vec<String> = reg.sources().iter().map(|s| s.name().to_string()).collect();
        (count, names)
    };
    info!(target: "4da::startup", count = source_count, sources = %source_names.join(", "), "Sources registered");

    // Ensure plugins directory exists for Source Plugin API
    crate::plugins::loader::ensure_plugins_dir();

    // Run and cache startup health once before the frontend can ask for it.
    let _startup_issues = crate::startup_health::initialize_startup_health_cache();
}

/// Persist a one-time-migration flag through the mutex-serialized writer
/// connection, retrying on transient failure and REFUSING to fail silently.
///
/// The previous pattern — `let _ = ad_hoc_connection.execute(...)` — lost the
/// write four boots in a row on 2026-07-14 (SQLITE_BUSY under startup
/// contention, error discarded), so the "one-time" context hygiene rebuild
/// re-ran every boot: each run cleared the grounding corpus and spent ~10
/// minutes re-embedding 49k chunks. A migration flag that silently fails to
/// persist turns a one-time migration into a permanent boot tax.
async fn persist_one_time_flag(db: &crate::db::Database, key: &str, version: &str) {
    const ATTEMPTS: u32 = 3;
    for attempt in 1..=ATTEMPTS {
        match db.set_kv(key, version) {
            Ok(()) => {
                if attempt > 1 {
                    info!(target: "4da::startup", key, attempt, "one-time flag persisted after retry");
                }
                return;
            }
            Err(e) if attempt < ATTEMPTS => {
                warn!(target: "4da::startup", key, attempt, error = %e, "one-time flag write failed — retrying");
                tokio::time::sleep(std::time::Duration::from_millis(200 * u64::from(attempt)))
                    .await;
            }
            Err(e) => {
                warn!(
                    target: "4da::startup",
                    key,
                    error = %e,
                    "one-time flag write FAILED after retries — this migration WILL re-run next launch"
                );
            }
        }
    }
}

/// Launch's advisory sync: sync when due and refresh the offline ZIP caches,
/// both inside the shared gate (the cache refresh rewrites the archives in
/// place, so it must not overlap another sync), then warm Preemption after
/// first light either way: the recompute is CPU-heavy and must not starve
/// boot.
async fn startup_advisory_sync() {
    use crate::osv::readiness::refresh::Outcome;
    let Ok(db) = crate::get_database() else {
        return;
    };
    match crate::osv::readiness::refresh::sync_with_caches_if_due(&db).await {
        Outcome::NotDue => {
            info!(target: "4da::osv", "OSV mirror current (or no dependencies) - skipping startup sync");
        }
        Outcome::Busy => {
            info!(target: "4da::osv", "An advisory sync is already running - startup sync skipped");
        }
        Outcome::Ran((sync, caches)) => {
            match sync {
                Ok(r) => info!(
                    target: "4da::osv",
                    stored = r.advisories_stored,
                    errors = r.errors.len(),
                    duration_ms = r.duration_ms,
                    "Background OSV sync complete"
                ),
                Err(e) => {
                    warn!(target: "4da::osv", error = %e, "Background OSV sync failed (retried after a back-off)");
                }
            }
            // Stale checks are cheap (HTTP HEAD), downloads only when ETags differ.
            match caches {
                Ok(r) if !r.ecosystems_updated.is_empty() => info!(
                    target: "4da::osv::cache",
                    updated = ?r.ecosystems_updated,
                    advisories = r.total_advisories,
                    "Background cache update complete"
                ),
                Ok(_) => {}
                Err(e) => {
                    warn!(target: "4da::osv::cache", error = %e, "Background cache update failed");
                }
            }
        }
    }
    warm_preemption_cache_after_first_light("osv-startup").await;
}

async fn warm_preemption_cache_after_first_light(reason: &'static str) {
    const WAIT_FOR_FRONTEND: std::time::Duration = std::time::Duration::from_secs(90);
    // The data this warm is for (the OSV mirror, synced or current) is in
    // place now. A refresh that started after this moment — the rebuild a
    // restored snapshot kicked when the tab opened during the grace — already
    // covers it, and the warm joins it instead of computing twice.
    let data_ready_at = std::time::Instant::now();

    if crate::startup_frontend::victauri_e2e_active() {
        info!(
            target: "4da::preemption",
            reason,
            "Victauri E2E active - skipping startup Preemption cache warm"
        );
        return;
    }

    info!(
        target: "4da::preemption",
        reason,
        "Queued startup Preemption cache warm until after first-light"
    );

    if !crate::startup_frontend::wait_until_frontend_ready(WAIT_FOR_FRONTEND).await {
        warn!(
            target: "4da::preemption",
            reason,
            "Frontend readiness did not arrive before Preemption warm gate; delaying anyway"
        );
    }

    tokio::time::sleep(crate::startup_frontend::heavy_startup_work_grace_after_first_light()).await;
    crate::preemption::warm_preemption_cache_since(data_ready_at).await;
    // Sequenced after the Preemption warm so the two builds never overlap.
    crate::blind_spots::warm_blind_spot_cache_after_startup().await;
}

/// How long the startup catch-up briefing waits for the startup lockfile
/// rescan. The scan waits for first light plus a grace period and then walks
/// every project (about 8 minutes on the operator's 19-lockfile machine,
/// 2026-10-18). One minute past the gate's own hard deadline, so the gate
/// decides; past it the scheduler tick takes over.
const STARTUP_BRIEFING_INVENTORY_WAIT: std::time::Duration =
    crate::inventory_freshness::STARTUP_SCAN_DEADLINE
        .saturating_add(std::time::Duration::from_mins(1));

/// Tauri `setup()` callback body.
///
/// Handles tray, monitoring, event listeners, background tasks, and ACE initialization.
///
/// # Sovereign Cold Boot — phased startup
///
/// Even though `setup_app` is structurally one function, we instrument it
/// with explicit phase markers so the watchdog can enforce time budgets and
/// regressions show up as warnings in the cold-boot logs:
///
/// - **Phase 0** (first-light, target <500ms): tray, monitoring config,
///   sqlite-vec verify, scheduler hydration, briefing snapshot fetch
/// - **Phase 1** (essential services, target <2s): scheduler start,
///   immediate briefing trigger, ACE initialization
/// - **Phase 2** (background warmup, no budget): model registry,
///   re-embedding, CVE refresh — all fire-and-forget
///
/// Each phase logs `phase=N elapsed_ms=X` so you can grep for them in cold-boot
/// traces. If a phase exceeds its budget, the watchdog writes a `.stalled`
/// marker so the next launch can surface the regression.
pub(crate) fn setup_app(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let setup_began = std::time::Instant::now();
    crate::startup_watchdog::mark_setup_began();
    let app_handle = app.handle().clone();
    crate::startup_frontend::start_frontend_readiness_gate(app_handle.clone());
    info!(target: "4da::startup", "setup_app: phase 0 (essential services) begin");

    // Record app start time for diagnostics uptime tracking
    crate::diagnostics::record_start_time();

    // Surface crash-loop status to the frontend. The actual detection ran
    // in `initialize_pre_tauri`; here we only emit the event now that we
    // have an AppHandle. The frontend listens for:
    //   - startup-crash-loop-warning: show a dismissible banner
    //   - startup-crash-loop-critical: show full recovery UI; safe mode
    //     is already engaged on the backend (see startup_watchdog::is_safe_mode).
    if let Some(status) = STARTUP_CRASH_STATUS.get() {
        match *status {
            crate::startup_watchdog::CrashLoopStatus::Warning(count) => {
                let _ = app.emit(
                    "startup-crash-loop-warning",
                    serde_json::json!({
                        "recent_crashes": count,
                        "window_minutes": 5,
                    }),
                );
                info!(target: "4da::startup", count, "Emitted startup-crash-loop-warning");
            }
            crate::startup_watchdog::CrashLoopStatus::Critical(count) => {
                let _ = app.emit(
                    "startup-crash-loop-critical",
                    serde_json::json!({
                        "recent_crashes": count,
                        "window_seconds": 60,
                        "safe_mode": true,
                    }),
                );
                warn!(target: "4da::startup", count,
                    "Emitted startup-crash-loop-critical — running in safe mode");
            }
            crate::startup_watchdog::CrashLoopStatus::Normal => {}
        }
    }

    // Start Signal Terminal HTTP server (requires Tokio runtime from Tauri)
    signal_terminal::start_signal_terminal();

    // Set up system tray (non-fatal: app works without tray)
    let tray = match monitoring::setup_tray(app.handle()) {
        Ok(tray) => {
            crate::capabilities::report_restored(crate::capabilities::Capability::SystemTray);
            Some(tray)
        }
        Err(e) => {
            warn!("System tray setup failed, continuing without tray: {e}");
            crate::capabilities::report_unavailable(
                crate::capabilities::Capability::SystemTray,
                "System tray not supported on this desktop environment",
                "The app works normally without a tray icon. Use the main window instead.",
            );
            // Notify frontend so it can hide tray-related UI elements
            let _ = app.emit(
                "tray-unavailable",
                serde_json::json!({
                    "reason": "System tray not supported on this desktop environment",
                    "desktop": std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default(),
                }),
            );
            None
        }
    };

    // A sign-in launch stays in the tray only when there is one to reopen it from.
    crate::startup_frontend::tray_setup_finished(app.handle(), tray.is_some());

    // Store tray handle for later updates
    app.manage(parking_lot::Mutex::new(tray));

    // Interruption gate. The E2E harness drives briefings headlessly, where a
    // locked/absent desktop would otherwise read as "user is busy" and hold
    // every surface the tests are waiting on.
    if crate::startup_frontend::victauri_e2e_active() {
        crate::presence::disable_gate_for_testing();
        info!(target: "4da::presence", "Victauri E2E active — interruption gate disabled");
    } else {
        crate::presence::watcher::start(app.handle());
    }

    // Load monitoring settings from persistence
    let monitoring_state = get_monitoring_state().clone();
    {
        let settings = get_settings_manager().lock();
        let config = settings.get_monitoring_config();
        monitoring_state.set_enabled(config.enabled);
        monitoring_state.set_interval(config.interval_minutes * 60);
        info!(target: "4da::monitor", enabled = config.enabled, interval_mins = config.interval_minutes, "Loaded monitoring settings");
    }

    // First run: persist launch_at_startup as false (opt-in, not opt-out).
    // Users can enable in Settings > Monitoring. We don't auto-enroll in autostart
    // without explicit consent — that's a user-hostile pattern.
    {
        let should_persist = {
            let settings = get_settings_manager().lock();
            settings.get().monitoring.launch_at_startup.is_none()
        };
        if should_persist {
            let mut settings = get_settings_manager().lock();
            let m = settings.get().monitoring.clone();
            if let Err(e) = settings.set_monitoring_config(crate::settings::MonitoringConfig {
                launch_at_startup: Some(false),
                ..m
            }) {
                warn!(target: "4da::startup", error = %e, "Failed to persist default monitoring config");
            }
            info!(target: "4da::startup", "First run: launch_at_startup defaulted to false (opt-in)");
        }
    }

    // Validate license integrity (reset tier if no key present)
    crate::settings::validate_license_on_startup();
    // Silent renewal for Signal subscriptions: key-only, near expiry only
    // (settings/license/renewal.rs, NETWORK.md §2k).
    crate::settings::spawn_license_renewal_task();

    // Initialize embedding calibration — adapts sigmoid parameters to the
    // current model's similarity distribution. Must run BEFORE first analysis.
    // Check if embedding model has changed — trigger background re-embed if needed.
    if let Ok(db) = get_database() {
        let model_name = {
            let settings_model = crate::reembed::get_embedding_model();
            let provider = crate::get_settings_manager()
                .lock()
                .get()
                .llm
                .provider
                .clone();
            if provider == "none" || provider.is_empty() {
                crate::reembed::FASTEMBED_MODEL_NAME.to_string()
            } else {
                settings_model
            }
        };
        crate::embedding_calibration::initialize_calibration(&model_name);
        let needs_reembed = {
            let conn = db.conn.lock();
            crate::reembed::check_embedding_model_changed(&conn)
        };
        if needs_reembed {
            info!(target: "4da::startup", "Embedding model changed — launching background re-embed");
            tauri::async_runtime::spawn(async {
                crate::reembed::reembed_all_items().await;
            });
        }

        // INV-004 one-shot: users who were silently on cloud embeddings under the
        // old content-agnostic router are now local-by-default. Reconcile their
        // corpus into the local vector space exactly once. Skip if the model-change
        // path above already scheduled a re-embed (its in-progress guard also makes
        // a double call harmless, but this keeps startup logs honest).
        if !needs_reembed {
            let gate_reembed = {
                let conn = db.conn.lock();
                crate::reembed::check_embedding_privacy_gate_migration(&conn)
            };
            if gate_reembed {
                info!(target: "4da::startup", "INV-004 privacy gate — launching one-time re-embed to the local vector space");
                tauri::async_runtime::spawn(async {
                    crate::reembed::reembed_all_items().await;
                });
            } else {
                // INV-022 backstop: measure (not assume) that the stored vectors
                // are in the space the current route produces. One app_meta read
                // once verified; a sample re-embed otherwise.
                tauri::async_runtime::spawn(async {
                    crate::reembed_space::ensure_embedding_space().await;
                });
            }
        }
    }

    // Sovereign Cold Boot — hydrate persisted scheduler timestamps BEFORE the
    // scheduler starts ticking. This is the fix for the cold-boot stampede:
    // jobs whose interval has not actually elapsed since last run will be
    // skipped on the first tick instead of all firing simultaneously.
    crate::scheduler_state::hydrate_from_db(&monitoring_state);

    // Sovereign Cold Boot — detect WHY this process was launched and adapt
    // the cold-boot grace period accordingly:
    //   - cold power-on / autostart: 90s grace (shared CPU with desktop boot)
    //   - user clicked icon:         30s grace (responsiveness expected)
    //   - process restart:           0s grace (persisted state already prevents stampede)
    {
        use tauri_plugin_autostart::ManagerExt;
        let autostart_enabled = app.handle().autolaunch().is_enabled().unwrap_or(false);
        if autostart_enabled {
            crate::monitoring_commands::refresh_launch_at_startup_entry(app.handle());
        }
        crate::boot_context::detect_and_cache(
            autostart_enabled,
            crate::launch_mode::launched_at_sign_in(),
        );
    }

    // Start background scheduler
    monitoring::start_scheduler(app_handle.clone(), monitoring_state.clone());

    // Sovereign Cold Boot — Phase 0 (essential services) complete.
    // From here on, all spawned tasks are background warmup that the user
    // doesn't need to wait for. The window can show, the briefing snapshot
    // can render, and Phase 1 work catches up silently.
    let phase0_ms = setup_began.elapsed().as_millis();
    info!(
        target: "4da::startup",
        phase = 0,
        elapsed_ms = phase0_ms,
        "setup_app: phase 0 (essential services) complete"
    );
    crate::startup_watchdog::mark_phase1_complete();

    // Start team sync scheduler (if configured)
    #[cfg(feature = "team-sync")]
    {
        let team_state = std::sync::Arc::new(crate::team_sync_scheduler::TeamSyncState::default());
        let settings = get_settings_manager().lock();
        if let Some(ref relay_cfg) = settings.get().team_relay {
            team_state.configure(relay_cfg);
            // Load team key — keychain first, DB fallback, lazy migration on
            // plaintext-DB-only rows. See team_sync_crypto::read_team_symmetric_key.
            if let Ok(conn) = crate::state::open_db_connection() {
                if let Some(ref tid) = relay_cfg.team_id {
                    if let Ok(Some(key)) =
                        crate::team_sync_crypto::read_team_symmetric_key(&conn, tid)
                    {
                        *team_state.team_key.lock() = Some(key);
                    }
                }
            }
            info!(target: "4da::team_sync", enabled = relay_cfg.enabled, "Team sync config loaded");
        }
        drop(settings);
        crate::team_sync_scheduler::start_sync_scheduler(app_handle.clone(), team_state);
    }

    // Start enterprise retention enforcement scheduler (daily, fire-and-forget)
    #[cfg(feature = "enterprise")]
    crate::organization::start_retention_scheduler();

    // Listen for tray events
    let app_handle_analyze = app_handle.clone();
    app.listen("tray-analyze", move |_| {
        info!(target: "4da::tray", "Manual analysis triggered from tray");
        let _ = app_handle_analyze.emit("start-analysis-from-tray", ());
    });

    // Deliver a validated deep-link URL to the frontend, surviving a DESTROYED
    // main window. Observed live 2026-08-19: the main window can die without
    // any CloseRequested (no hide-to-tray log, no app-side destroy caller —
    // suspected WebView2-level death; see the Destroyed forensic log in
    // handle_run_event). An emit into a windowless app goes nowhere and the
    // click "does nothing". So: window present → front it and emit; window
    // absent → PARK the URL (the cold-start mechanism) and recreate the main
    // window from its config — the fresh frontend collects the parked URL on
    // mount via take_pending_deep_link.
    fn deliver_deep_link(handle: &tauri::AppHandle, url: String) {
        if let Some(window) = handle.get_webview_window("main") {
            let _ = window.show();
            let _ = window.set_focus();
            let _ = handle.emit("deep-link-activate", url);
        } else {
            info!(target: "4da::deeplink", "Main window missing — parking deep-link and recreating window");
            crate::settings_commands::set_pending_deep_link(url);
            if ensure_main_window(handle).is_none() {
                error!(target: "4da::deeplink", "Could not recreate main window for deep-link delivery");
            }
        }
    }

    // Re-register the fourda:// protocol handler on every launch (Windows/Linux
    // write it to the user registry / .desktop entries at runtime; macOS is
    // Info.plist-only and register_all is a no-op there). Without this, only an
    // INSTALLED build ever registered the scheme — dev builds silently relied on
    // whatever exe the installer last wrote, and the 4da→fourda rename would
    // leave stale registrations pointing at the old scheme forever. Re-pointing
    // at the current exe on launch is the Slack/Discord pattern: idempotent and
    // self-healing.
    {
        use tauri_plugin_deep_link::DeepLinkExt;
        if let Err(e) = app.deep_link().register_all() {
            warn!(target: "4da::deeplink", error = %e, "Failed to register deep-link schemes");
        }

        // A deep link that LAUNCHED the app rides in argv and exists before any
        // listener attaches, so the event below never fires for it. Park it for
        // the frontend to collect via take_pending_deep_link once mounted.
        match app.deep_link().get_current() {
            Ok(Some(urls)) => {
                for url in urls {
                    let url = url.to_string();
                    if crate::utils::validate_deep_link_url(&url) {
                        info!(target: "4da::deeplink", url = %crate::utils::redact_deep_link(&url), "Launch deep-link parked for frontend");
                        crate::settings_commands::set_pending_deep_link(url);
                        break;
                    } else {
                        warn!(target: "4da::security", url = %crate::utils::redact_deep_link(&url), "Rejected invalid launch deep-link");
                        if let Ok(db) = crate::get_database() {
                            db.log_security_event(
                                "deeplink_blocked",
                                &crate::utils::redact_deep_link(&url),
                                "warning",
                            );
                        }
                    }
                }
            }
            Ok(None) => {}
            Err(e) => warn!(target: "4da::deeplink", error = %e, "Could not read launch deep-link"),
        }
    }

    // Handle deep-link URLs (fourda://activate?key=...)
    let deep_link_handle = app_handle.clone();
    app.listen("deep-link://new-url", move |event| {
        if let Some(urls) = event
            .payload()
            .strip_prefix('[')
            .and_then(|s| s.strip_suffix(']'))
        {
            // Payload is a JSON array of URL strings
            if let Ok(url_list) = serde_json::from_str::<Vec<String>>(&format!("[{urls}]")) {
                for url in url_list {
                    if crate::utils::validate_deep_link_url(&url) {
                        info!(target: "4da::deeplink", url = %crate::utils::redact_deep_link(&url), "Deep-link received");
                        deliver_deep_link(&deep_link_handle, url);
                    } else {
                        warn!(target: "4da::security", url = %crate::utils::redact_deep_link(&url), "Rejected invalid deep-link URL");
                        if let Ok(db) = crate::get_database() {
                            db.log_security_event(
                                "deeplink_blocked",
                                &crate::utils::redact_deep_link(&url),
                                "warning",
                            );
                        }
                    }
                }
            }
        }
    });

    // Deep-link relay poll: a fourda:// launch while THIS instance runs spawns
    // a second process that our pre-Tauri file lock rejects long before
    // tauri_plugin_single_instance could forward its argv — so the rejected
    // process parks the URL in the data dir instead (single_instance.rs) and
    // this poll delivers it. One file-stat per second against a path that
    // almost never exists; latency well under the click-to-app expectation.
    {
        let relay_handle = app_handle.clone();
        let relay_dir = crate::state::get_db_path()
            .parent()
            .map(std::path::Path::to_path_buf);
        if let Some(relay_dir) = relay_dir {
            tauri::async_runtime::spawn(async move {
                let mut tick = tokio::time::interval(std::time::Duration::from_secs(1));
                loop {
                    tick.tick().await;
                    if let Some(url) = crate::single_instance::take_deeplink_relay(&relay_dir) {
                        if crate::utils::validate_deep_link_url(&url) {
                            info!(target: "4da::deeplink", url = %crate::utils::redact_deep_link(&url), "Deep-link received via relay");
                            // The user clicked a button expecting the app to
                            // answer — front the window (recreating it if it
                            // was destroyed) and deliver.
                            deliver_deep_link(&relay_handle, url);
                        } else {
                            warn!(target: "4da::security", url = %crate::utils::redact_deep_link(&url), "Rejected invalid relayed deep-link");
                            if let Ok(db) = crate::get_database() {
                                db.log_security_event(
                                    "deeplink_blocked",
                                    &crate::utils::redact_deep_link(&url),
                                    "warning",
                                );
                            }
                        }
                    }
                }
            });
        }
    }

    let _app_handle_toggle = app_handle.clone();
    app.listen("tray-toggle-monitoring", move |_| {
        let state = get_monitoring_state();
        let new_enabled = !state.is_enabled();
        state.set_enabled(new_enabled);
        info!(target: "4da::monitor", enabled = new_enabled, "Monitoring toggled");
        // monitoring-toggled event available for future UI wiring
    });

    // Listen for scheduled analysis events
    // Uses cache-first approach: fetch to fill cache, then analyze cached items
    let app_handle_scheduled = app_handle.clone();
    app.listen("scheduled-analysis", move |_| {
        // Do not start a scheduled (background) analysis while a foreground
        // analysis already owns the pipeline. `run_scheduled_analysis` calls
        // `analyze_cached_content_impl` directly, bypassing the
        // `run_cached_analysis` guard — without this check a scheduler tick that
        // fires ~90s into the first run resets first-run progress to 8% and races
        // the shared analysis state, looping the first-run transition forever.
        if crate::get_analysis_state().lock().running {
            info!(target: "4da::monitor", "Scheduled analysis skipped — a foreground analysis is already running");
            // Clear the scheduler's in-flight flag so the next tick can retry
            // once the foreground run completes.
            crate::get_monitoring_state()
                .is_checking
                .store(false, std::sync::atomic::Ordering::SeqCst);
            return;
        }
        info!(target: "4da::monitor", "Scheduled analysis starting (cache-first)");
        let handle = app_handle_scheduled.clone();
        tauri::async_runtime::spawn(async move {
            // A game, VR session or presentation owns the machine: this
            // background tick waits (measured 2026-11-03, `contention`). Release
            // the scheduler's in-flight gate so the next tick retries.
            if crate::contention::defer_scheduled_cycle("scheduled")
                .await
                .is_some()
            {
                get_monitoring_state()
                    .is_checking
                    .store(false, std::sync::atomic::Ordering::SeqCst);
                return;
            }
            // Boxed: the analysis future is ~24 KB, too large to move by value.
            Box::pin(run_scheduled_cycle_contained(
                get_monitoring_state(),
                run_scheduled_analysis(handle),
            ))
            .await;
        });
    });

    // Intelligence Reconciliation Phase 13 — Auto-seed on first launch.
    // Runs the git decision miner against configured context_dirs to populate
    // the decision corpus with personal priors. Non-blocking, best-effort.
    // The curated corpus (Phase 8) is already compiled into the binary and
    // available via load_corpus() without a startup step.
    if crate::startup_frontend::victauri_e2e_active() {
        info!(target: "4da::startup", "Victauri E2E active - skipping startup intelligence auto-seed");
    } else {
        tauri::async_runtime::spawn(async {
            let repos = crate::get_context_dirs();
            if repos.is_empty() {
                info!(target: "4da::startup", "Git decision miner: no context dirs configured — skipping auto-seed");
                return;
            }
            let (_decisions, summary) = crate::git_decision_miner::mine_many(&repos, 5, 200);
            if summary.decisions_found > 0 {
                info!(
                    target: "4da::startup",
                    repos = summary.repos_scanned,
                    decisions = summary.decisions_found,
                    confirmed = summary.confirmed,
                    "Git decision miner: auto-seed complete"
                );
                // v19: the %TEMP%\4da_git_seeded.jsonl write that lived here
                // was a dead end — nothing anywhere read it back, and it
                // leaked mined commit/decision data into the system temp dir
                // on every startup. Wiring the miner's output into the
                // intelligence pipeline (Cold Start Layer 1) remains an open
                // design task; until then the summary log is the output.
            } else {
                info!(target: "4da::startup", "Git decision miner: no decisions found in {} repos", summary.repos_scanned);
            }
        });

        tauri::async_runtime::spawn(async {
            if let Ok(conn) = crate::open_db_connection() {
                // Purge interest facets that predate the display-worthy gate.
                let purged = crate::stability_detector::purge_non_display_worthy_interests(&conn);
                if purged > 0 {
                    info!(target: "4da::startup", purged, "Purged non-display-worthy interest facets");
                }
                let seeded = crate::stability_detector::seed_from_ace(&conn);
                if seeded > 0 {
                    info!(target: "4da::startup", seeded, "Stability detector cold-start seeded from ACE");
                }
            }
        });
    }

    // One-time startup data cleanup: purge bloated tables that accumulate dead rows.
    // Non-blocking, non-fatal — runs in background to avoid slowing startup.
    if crate::startup_frontend::victauri_e2e_active() {
        info!(target: "4da::startup", "Victauri E2E active - skipping startup data cleanup");
    } else {
        // Blocking pool: the body is synchronous SQL with no await point.
        tauri::async_runtime::spawn_blocking(|| {
            if let Ok(conn) = crate::open_db_connection() {
                let mut total_deleted: usize = 0;

                // Purge ALL .claude/ paths from project_dependencies.
                // The .claude/ tree is Claude Code agent infrastructure — agent
                // worktrees (.claude/worktrees/agent-*, ephemeral repo copies) AND
                // scratch fixtures (.claude/plans/ledger-fixtures/*, throwaway
                // multi-ecosystem test projects). Neither is a real user project.
                // Before the scanner was taught to exclude the whole .claude/ tree it
                // ingested these as real projects, surfacing foreign stacks (flutter,
                // laravel, spring, csharp) as the user's and corrupting the "Affects
                // You" grounding pool. Paths are stored lowercased with forward
                // slashes (see migration 67), so '%/.claude/%' matches every install;
                // the backslash variant is belt-and-suspenders for any un-normalized row.
                match conn.execute(
                    "DELETE FROM project_dependencies \
                 WHERE project_path LIKE '%/.claude/%' OR project_path LIKE '%\\.claude\\%'",
                    [],
                ) {
                    Ok(n) => {
                        total_deleted += n;
                        if n > 0 {
                            info!(target: "4da::startup", deleted = n, "Startup cleanup: .claude/ agent-infra project dependencies (worktrees + fixtures)");
                        }
                    }
                    Err(e) => {
                        warn!(target: "4da::startup", error = %e, "Startup cleanup: .claude deps failed");
                    }
                }

                // Purge superseded intelligence older than 7 days (98.7% are useless dead rows)
                match conn.execute(
                "DELETE FROM digested_intelligence WHERE superseded_by IS NOT NULL AND created_at < datetime('now', '-7 days')",
                [],
            ) {
                Ok(n) => { total_deleted += n; if n > 0 { info!(target: "4da::startup", deleted = n, "Startup cleanup: superseded intelligence"); } }
                Err(e) => { warn!(target: "4da::startup", error = %e, "Startup cleanup: digested_intelligence failed"); }
            }

                // Purge temporal_events older than 30 days
                match conn.execute(
                    "DELETE FROM temporal_events WHERE created_at < datetime('now', '-30 days')",
                    [],
                ) {
                    Ok(n) => {
                        total_deleted += n;
                        if n > 0 {
                            info!(target: "4da::startup", deleted = n, "Startup cleanup: old temporal_events");
                        }
                    }
                    Err(e) => {
                        warn!(target: "4da::startup", error = %e, "Startup cleanup: temporal_events failed");
                    }
                }

                // Purge file_signals older than 7 days
                match crate::ace::db::purge_old_file_signals(&conn) {
                    Ok(n) => {
                        total_deleted += n;
                        if n > 0 {
                            info!(target: "4da::startup", deleted = n, "Startup cleanup: old file_signals");
                        }
                    }
                    Err(e) => {
                        warn!(target: "4da::startup", error = %e, "Startup cleanup: file_signals failed");
                    }
                }

                // Keep only the most recent 500 sun_runs
                match conn.execute(
                "DELETE FROM sun_runs WHERE id NOT IN (SELECT id FROM sun_runs ORDER BY created_at DESC LIMIT 500)",
                [],
            ) {
                Ok(n) => { total_deleted += n; if n > 0 { info!(target: "4da::startup", deleted = n, "Startup cleanup: excess sun_runs"); } }
                Err(e) => { warn!(target: "4da::startup", error = %e, "Startup cleanup: sun_runs failed"); }
            }

                // Self-heal user_dependencies + dependency_snapshots: purge ALL
                // .claude/ + .codex/ agent-infrastructure rows (worktrees AND
                // scratch fixtures like .claude/plans/ledger-fixtures/*, which
                // put phantom Ruby/PHP CVEs on the Preemption Radar), collapse
                // slash-style/case duplicate identities left behind when
                // write-time path canonicalization landed without a backfill,
                // and rewrite survivors onto the canonical key. Same precedent
                // as the project_dependencies purge above; details in
                // db::dependencies::purge_agent_infra_dependencies.
                match crate::db::purge_agent_infra_dependencies(&conn) {
                    Ok(counts) => {
                        total_deleted += counts.total();
                        if counts.total() > 0 || counts.canonicalized > 0 {
                            info!(
                                target: "4da::startup",
                                user_deps = counts.user_dependencies,
                                snapshots = counts.dependency_snapshots,
                                duplicates = counts.duplicates,
                                canonicalized = counts.canonicalized,
                                "Startup cleanup: agent-infra dependency purge + dedup"
                            );
                        }
                    }
                    Err(e) => {
                        warn!(target: "4da::startup", error = %e, "Startup cleanup: agent-infra dependency purge failed");
                    }
                }

                // v30: rows under projects the user EXCLUDED from their stack.
                // The lockfile and manifest walks skip excluded paths, so only
                // startup can retire their rows (live 2026-09-05: 1,846 rows of an
                // excluded foreign clone and 109 derived rkyv alerts survived the
                // exclusion by a day). Details in db::purge_excluded_project_rows.
                let user_excluded = crate::project_inclusion::user_excluded_paths();
                match crate::db::purge_excluded_project_rows(&conn, &user_excluded) {
                    Ok(counts) => {
                        total_deleted += counts.total();
                        if counts.total() > 0 {
                            info!(
                                target: "4da::startup",
                                user_deps = counts.user_dependencies,
                                project_deps = counts.project_dependencies,
                                alerts = counts.alerts,
                                inventory = counts.inventory,
                                excluded_paths = user_excluded.len(),
                                "Startup cleanup: excluded-project dependency rows purged"
                            );
                        }
                    }
                    Err(e) => {
                        warn!(target: "4da::startup", error = %e, "Startup cleanup: excluded-project purge failed");
                    }
                }

                // Self-heal the FULL project-inclusion policy (canonical predicate
                // in project_inclusion): tier-1 agent-infra AND tier-2 non-project
                // scaffolding (fixture trees, -placeholder dirs) across EVERY
                // path-keyed intelligence table — including detected_projects,
                // which the June 2026 pollution fix missed (five stale
                // .claude/plans/ledger-fixtures/* rows kept surfacing in the
                // "Your Stack" list) — plus detected_tech evidence hygiene.
                // Strict-manifest (ledger) mode waives tier 2, so ledger data
                // dirs keep their fixture stacks.
                match crate::db::purge_non_project_intelligence(&conn) {
                    Ok(c) => {
                        total_deleted += c.total();
                        if c.total() > 0 || c.detected_tech_rewritten > 0 {
                            info!(
                                target: "4da::startup",
                                detected_projects = c.detected_projects,
                                project_deps = c.project_dependencies,
                                user_deps = c.user_dependencies,
                                snapshots = c.dependency_snapshots,
                                tech_deleted = c.detected_tech_deleted,
                                tech_rewritten = c.detected_tech_rewritten,
                                "Startup cleanup: non-project intelligence purge"
                            );
                        }
                    }
                    Err(e) => {
                        warn!(target: "4da::startup", error = %e, "Startup cleanup: non-project intelligence purge failed");
                    }
                }

                // Self-heal import-scraped BUILTIN modules (Node fs/path/http/...,
                // Python os/json/...) persisted as version-less direct deps before
                // the scanner learned to skip them. One of these ("http") minted a
                // phantom "Security: http" decision window. Versioned rows (npm
                // polyfills like buffer@5.7.1), lockfile transitives, and every
                // non-js/py ecosystem (the Rust http/url CRATES) are untouched;
                // stale builtin decision windows with no surviving versioned dep
                // are closed. Same precedent as the Wave-5/6 purges above.
                match crate::db::purge_builtin_import_dependencies(&conn) {
                    Ok(c) => {
                        total_deleted += c.total();
                        if c.total() > 0 || c.windows_closed > 0 {
                            info!(
                                target: "4da::startup",
                                user_deps = c.user_dependencies,
                                project_deps = c.project_dependencies,
                                snapshots = c.dependency_snapshots,
                                windows_closed = c.windows_closed,
                                "Startup cleanup: import-scraped builtin-module purge"
                            );
                        }
                    }
                    Err(e) => {
                        warn!(target: "4da::startup", error = %e, "Startup cleanup: builtin-module purge failed");
                    }
                }

                // Purge user_dependencies of projects inside the OS temp
                // directory (temporary copies). The directory itself, not any
                // path with a "tmp" segment (E6): string comparison only, no
                // filesystem walk on the async runtime.
                match crate::db::temp_paths::purge_temp_dependency_rows(
                    &conn,
                    crate::db::temp_paths::os_temp_roots(),
                ) {
                    Ok(n) => {
                        total_deleted += n;
                        if n > 0 {
                            info!(target: "4da::startup", deleted = n, "Startup cleanup: ephemeral temp-path user dependencies");
                        }
                    }
                    Err(e) => {
                        warn!(target: "4da::startup", error = %e, "Startup cleanup: temp-path user_deps failed");
                    }
                }

                // Self-heal active_topics: delete generic tokens (canonical predicate
                // scoring::is_generic_topic_token — "http", "rest", "api", class-name
                // fragments <=3 chars) plus legacy 'commit-*' rows. These rows fed the
                // grounding-sensitive axes phantom corroboration before v12's strict
                // topic_grounds; post-v12 they can't ground, but pruning them heals
                // existing installs (live DB carried 3,600+ polluted rows) and keeps
                // display surfaces honest. Same precedent as the Wave-5 purges above.
                match crate::ace::db::purge_generic_active_topics(&conn) {
                    Ok(n) => {
                        total_deleted += n;
                        if n > 0 {
                            info!(target: "4da::startup", deleted = n, "Startup cleanup: generic + legacy commit-* active_topics");
                        }
                    }
                    Err(e) => {
                        warn!(target: "4da::startup", error = %e, "Startup cleanup: active_topics generic prune failed");
                    }
                }

                // Self-heal active_topics (2026-09-04 audit): file-content
                // topics that name nothing the user depends on — own-crate
                // modules (`briefing_prompt`), keywords from fixtures/prose
                // (`kubernetes`, `azure`), Node builtins (`node:fs`). Same
                // rule the mint gate now applies; each deletion is ledgered.
                match crate::ace::topic_hygiene::purge_non_dependency_topics(&conn) {
                    Ok(n) => {
                        total_deleted += n;
                        if n > 0 {
                            info!(target: "4da::startup", deleted = n, "Startup cleanup: non-dependency active_topics minted from files");
                        }
                    }
                    Err(e) => {
                        warn!(target: "4da::startup", error = %e, "Startup cleanup: non-dependency topic purge failed");
                    }
                }

                // ── Append-only telemetry / audit / learning tables ──────────────
                // These accumulate one row per scoring cycle / AI artifact / trust
                // event and previously had NO retention (unbounded growth). Windows
                // are deliberately generous and consumer-verified so compound-learning
                // data is never pruned before it is consumed. All non-fatal.

                // scoring_events: per-cycle scoring telemetry. 90 days of trend history.
                match conn.execute(
                    "DELETE FROM scoring_events WHERE cycle_ts < datetime('now', '-90 days')",
                    [],
                ) {
                    Ok(n) => {
                        total_deleted += n;
                        if n > 0 {
                            info!(target: "4da::startup", deleted = n, "Startup cleanup: old scoring_events");
                        }
                    }
                    Err(e) => {
                        warn!(target: "4da::startup", error = %e, "Startup cleanup: scoring_events failed");
                    }
                }

                // glyph_audit: GEP debug/audit envelopes — debug-only, 14 days.
                match conn.execute(
                    "DELETE FROM glyph_audit WHERE created_at < datetime('now', '-14 days')",
                    [],
                ) {
                    Ok(n) => {
                        total_deleted += n;
                        if n > 0 {
                            info!(target: "4da::startup", deleted = n, "Startup cleanup: old glyph_audit");
                        }
                    }
                    Err(e) => {
                        warn!(target: "4da::startup", error = %e, "Startup cleanup: glyph_audit failed");
                    }
                }

                // provenance: AI-artifact traceability. 90 days — exceeds the longest
                // realistic unprocessed-calibration age, so the fitter's LEFT JOIN to
                // provenance for provider/model labels is never starved.
                match conn.execute(
                    "DELETE FROM provenance WHERE created_at < datetime('now', '-90 days')",
                    [],
                ) {
                    Ok(n) => {
                        total_deleted += n;
                        if n > 0 {
                            info!(target: "4da::startup", deleted = n, "Startup cleanup: old provenance");
                        }
                    }
                    Err(e) => {
                        warn!(target: "4da::startup", error = %e, "Startup cleanup: provenance failed");
                    }
                }

                // calibration_samples: ML calibration training data. ONLY prune rows
                // already folded into a curve (processed_at IS NOT NULL). The fitter
                // reads exclusively `processed_at IS NULL`, so pruning by time alone
                // would silently delete samples still awaiting labels and break
                // calibration. 90-day window on processed rows keeps curve audits intact.
                match conn.execute(
                "DELETE FROM calibration_samples WHERE processed_at IS NOT NULL AND created_at < datetime('now', '-90 days')",
                [],
            ) {
                Ok(n) => { total_deleted += n; if n > 0 { info!(target: "4da::startup", deleted = n, "Startup cleanup: processed calibration_samples"); } }
                Err(e) => { warn!(target: "4da::startup", error = %e, "Startup cleanup: calibration_samples failed"); }
            }

                // trust_events: trust ledger. Every consumer reads <=30-day windows and
                // weekly precision is pre-aggregated into precision_stats, so raw events
                // older than 180 days feed nothing downstream.
                match conn.execute(
                    "DELETE FROM trust_events WHERE created_at < datetime('now', '-180 days')",
                    [],
                ) {
                    Ok(n) => {
                        total_deleted += n;
                        if n > 0 {
                            info!(target: "4da::startup", deleted = n, "Startup cleanup: old trust_events");
                        }
                    }
                    Err(e) => {
                        warn!(target: "4da::startup", error = %e, "Startup cleanup: trust_events failed");
                    }
                }

                // accuracy_history: one row per period (UNIQUE), so growth is already
                // slow — cap at a year of period rows for tidiness.
                match conn.execute(
                    "DELETE FROM accuracy_history WHERE created_at < datetime('now', '-365 days')",
                    [],
                ) {
                    Ok(n) => {
                        total_deleted += n;
                        if n > 0 {
                            info!(target: "4da::startup", deleted = n, "Startup cleanup: old accuracy_history");
                        }
                    }
                    Err(e) => {
                        warn!(target: "4da::startup", error = %e, "Startup cleanup: accuracy_history failed");
                    }
                }

                if total_deleted > 0 {
                    info!(target: "4da::startup", total_deleted, "Startup data cleanup complete");
                    // PASSIVE only. A TRUNCATE checkpoint waits for every reader
                    // to leave the WAL while it holds the write lock, and at
                    // startup the first analysis pass is reading: every other
                    // writer then sat in its 5 s busy handler, many of them on
                    // runtime workers (isolated run, 2026-10-24: a 65 s
                    // whole-app stall that ended as this checkpoint returned).
                    // The hourly maintenance truncates a WAL that is actually
                    // large (`Database::run_scheduled_maintenance`).
                    let _ = conn.execute_batch("PRAGMA wal_checkpoint(PASSIVE);");
                }
            }
        });
    }

    // Backfill/reconcile source_item_dependencies, prune stale links created
    // by older matchers, then repair missing evidence/source URLs.
    if crate::startup_frontend::victauri_e2e_active() {
        info!(target: "4da::startup", "Victauri E2E active - skipping startup dep-linker repair");
    } else {
        // Blocking pool, not an async task: the backfill is a CPU-bound scan of
        // the whole corpus with no await point, so as a plain `spawn` it pinned
        // a runtime worker for its full duration.
        tauri::async_runtime::spawn_blocking(|| {
            if let Ok(db) = crate::get_database() {
                match crate::dep_linker::backfill_if_empty(&db) {
                    Ok(n) if n > 0 => {
                        info!(target: "4da::startup", linked = n, "Backfilled source_item_dependencies");
                    }
                    Err(e) => {
                        warn!(target: "4da::startup", error = %e, "dep_linker backfill failed");
                    }
                    _ => {}
                }
                match crate::dep_linker::prune_invalid_links(&db) {
                    Ok(n) if n > 0 => {
                        info!(target: "4da::startup", pruned = n, "Pruned stale dep links");
                    }
                    Err(e) => {
                        warn!(target: "4da::startup", error = %e, "dep_linker prune_invalid_links failed");
                    }
                    _ => {}
                }
                match crate::dep_linker::repair_evidence(&db) {
                    Ok(n) if n > 0 => {
                        info!(target: "4da::startup", repaired = n, "Repaired dep link evidence");
                    }
                    Err(e) => {
                        warn!(target: "4da::startup", error = %e, "dep_linker repair_evidence failed");
                    }
                    _ => {}
                }
            }
        });
    }

    // Context-corpus maintenance runs as ONE sequential task (reconcile ->
    // hygiene rebuild -> health check) — see the block after the dep-linker
    // repair below. The two maintenance passes used to be independent spawns;
    // on 2026-07-15 the hygiene rebuild's corpus clear queued behind the
    // reconcile's long transaction and landed mid-boot, precisely between the
    // reconcile's "24,113 chunks" and the health check's "total=0".
    // Deterministic ordering makes that interleaving impossible.

    // Context-corpus maintenance — ONE sequential task, deterministic order:
    //
    //   1. Provenance reconcile (one-time heal of the installed base): a live
    //      user's grounding corpus was once 46% a Spanish/Portuguese business
    //      course indexed as "your code" (module-e1-execution-playbook.md
    //      alone = 3,455 chunks). Reclassifies every chunk by source
    //      provenance and prunes what admission would not admit today,
    //      WITHOUT re-embedding.
    //   2. Hygiene rebuild (one-time): pre-2026-07-14 indexes contain
    //      boilerplate chunks (shebangs, license headers) whose embeddings
    //      match everything. index_context re-chunks through the new filter
    //      and atomically swaps the corpus (rebuild_contexts) — the old
    //      corpus stays live until the replacement commits.
    //   3. Corpus-health immune system (every boot): pollution shape is
    //      auto-quarantined; a COLLAPSE (corpus shrank >90% from the last
    //      sound baseline — the 2026-07-15 wipe signature) and an ungrounded
    //      corpus (zero code/config chunks) are alarmed loudly. The baseline
    //      is only advanced while the corpus is sound, so a collapse keeps
    //      re-alarming until the corpus actually recovers.
    //
    // Both one-time passes version-flag through persist_one_time_flag — the
    // old `let _ = conn.execute(...)` pattern silently lost the flag write
    // four boots in a row, turning "one-time" into an every-boot corpus wipe.
    if crate::startup_frontend::victauri_e2e_active() {
        info!(target: "4da::startup", "Victauri E2E active - skipping startup context corpus maintenance");
    } else {
        tauri::async_runtime::spawn(async {
            const RECONCILE_KEY: &str = "context_provenance_reconcile_version";
            const RECONCILE_VERSION: &str = "1";
            const HYGIENE_KEY: &str = "context_index_hygiene_version";
            const HYGIENE_VERSION: &str = "2";
            let db = match crate::get_database() {
                Ok(db) => db,
                Err(_) => return,
            };

            // 1. Provenance reconcile (one-time).
            let already = db.get_kv(RECONCILE_KEY).ok().flatten();
            if already.as_deref() != Some(RECONCILE_VERSION) {
                match db.reconcile_context_provenance() {
                    Ok(stats) => {
                        info!(
                            target: "4da::startup",
                            scanned = stats.scanned,
                            reclassified = stats.reclassified,
                            pruned_reject = stats.pruned_reject,
                            pruned_over_cap = stats.pruned_over_cap,
                            "Context provenance reconcile complete"
                        );
                        persist_one_time_flag(db.as_ref(), RECONCILE_KEY, RECONCILE_VERSION).await;
                    }
                    Err(e) => {
                        // Leave the flag unset so the reconcile retries next launch.
                        warn!(target: "4da::startup", error = %e, "Context provenance reconcile failed (will retry next launch)");
                    }
                }
            }

            // 2. Hygiene rebuild (one-time).
            let already = db.get_kv(HYGIENE_KEY).ok().flatten();
            if already.as_deref() != Some(HYGIENE_VERSION) {
                let has_chunks = db.context_count().unwrap_or(0) > 0;
                let mut rebuild_ok = true;
                if has_chunks {
                    match crate::context_commands::index_context().await {
                        Ok(msg) => {
                            info!(target: "4da::startup", %msg, "Context index hygiene rebuild complete");
                        }
                        Err(e) => {
                            // Leave the flag unset so the rebuild retries next launch.
                            rebuild_ok = false;
                            warn!(target: "4da::startup", error = %e, "Context index hygiene rebuild failed");
                        }
                    }
                }
                if rebuild_ok {
                    persist_one_time_flag(db.as_ref(), HYGIENE_KEY, HYGIENE_VERSION).await;
                }
            }

            // 3. Immune system — assessed every boot, after any maintenance above.
            match db.context_health() {
                Ok(health) if health.healthy => {
                    if health.grounding_chunks == 0 {
                        // Composition is fine but there is nothing to ground on —
                        // every scoring run is ungrounded until a reindex. Normal
                        // for a first boot before onboarding; loud on purpose.
                        warn!(
                            target: "4da::startup",
                            total = health.total,
                            "Grounding corpus has ZERO code/config chunks — context scoring is dead until a reindex"
                        );
                    } else {
                        info!(
                            target: "4da::startup",
                            total = health.total,
                            grounding = health.grounding_chunks,
                            doc_pct = format!("{:.1}", health.doc_fraction * 100.0),
                            "Context grounding corpus healthy"
                        );
                        // Advance the collapse-detection baseline only from a
                        // sound state (healthy AND grounded).
                        if let Err(e) = db.record_corpus_baseline(&health) {
                            warn!(target: "4da::startup", error = %e, "Failed to record corpus baseline");
                        }
                    }
                }
                Ok(health) if health.collapsed => {
                    // Quarantine cannot fix a collapse — there is nothing to
                    // prune. This needs a reindex (Settings, or the engine's
                    // cold-start self-heal on its next cycle).
                    warn!(
                        target: "4da::startup",
                        total = health.total,
                        issues = ?health.issues,
                        "Context grounding corpus COLLAPSED — a wipe or failed rebuild; reindex needed"
                    );
                }
                Ok(health) => {
                    warn!(
                        target: "4da::startup",
                        total = health.total,
                        issues = ?health.issues,
                        "Context grounding corpus UNHEALTHY — auto-quarantining pathological sources"
                    );
                    match db.reconcile_context_provenance() {
                        Ok(stats) => warn!(
                            target: "4da::startup",
                            pruned = stats.total_pruned(),
                            "Auto-quarantine pruned pathological context sources"
                        ),
                        Err(e) => {
                            warn!(target: "4da::startup", error = %e, "Auto-quarantine failed")
                        }
                    }
                }
                Err(e) => {
                    warn!(target: "4da::startup", error = %e, "Context health check failed");
                }
            }
        });
    }

    // Background OSV advisory sync: keeps the local mirror fresh. Launch is one
    // of three desktop triggers sharing one gate (`osv::readiness::refresh`):
    // a scan that changes the inventory and the scheduler's freshness check
    // are the others, so a fresh install syncs without a restart and a
    // long-running app re-syncs on every platform (audit E1).
    if crate::startup_frontend::victauri_e2e_active() {
        info!(target: "4da::osv", "Victauri E2E active - skipping startup OSV sync and Preemption cache warm");
    } else {
        crate::osv::readiness::refresh::enable_gui_triggers();
        tauri::async_runtime::spawn(startup_advisory_sync());
    }
    // The ready listeners are registered BEFORE either window is created.
    // Creating a WebView2 pumps window messages, so the toast page could load
    // and emit `notification-ready` while the brief window was being created,
    // before anyone listened: measured 2026-10-18, 8 of 16 cold starts lost it,
    // and the first toast then destroyed and recreated the window. A ready
    // event that is still lost is re-requested at the first show
    // (`notification_window::show_notification_now`, `page_ready`).
    app.listen("notification-ready", move |_| {
        crate::notification_window::mark_ready();
        info!(target: "4da::notify", "Notification window JS listener registered");
    });
    app.listen("briefing-ready", move |_| {
        crate::briefing_window::mark_ready();
        info!(target: "4da::briefing", "Briefing window JS listener registered");
    });

    // Pre-warm the custom notification window (hidden, ready for instant show)
    if let Err(e) = crate::notification_window::init_notification_window(app.handle()) {
        warn!(target: "4da::notify", error = %e, "Notification window pre-warm failed (will retry on first notification)");
    }

    // Pre-warm the briefing window (hidden, center-screen, ready for morning briefing)
    if let Err(e) = crate::briefing_window::init_briefing_window(app.handle()) {
        warn!(target: "4da::briefing", error = %e, "Briefing window pre-warm failed (will retry on first briefing)");
    }

    // Listen for notification-hidden from the notification frontend
    let app_handle_notif = app_handle.clone();
    app.listen("notification-hidden", move |_| {
        crate::notification_window::hide_notification(&app_handle_notif);
    });

    // Listen for notification-clicked from the notification frontend
    let app_handle_click = app_handle.clone();
    app.listen("notification-clicked", move |event| {
        let handle = app_handle_click.clone();
        // Extract optional item_id from the event payload
        let item_id = serde_json::from_str::<serde_json::Value>(event.payload())
            .ok()
            .and_then(|v| v.get("item_id")?.as_i64());
        tauri::async_runtime::spawn(async move {
            crate::notification_window::notification_clicked(handle, item_id).await;
        });
    });

    // Listen for briefing-hidden from the briefing frontend
    let app_handle_briefing_hide = app_handle.clone();
    app.listen("briefing-hidden", move |_| {
        crate::briefing_window::hide_briefing(&app_handle_briefing_hide);
    });

    // Listen for briefing-item-clicked from the briefing frontend
    let app_handle_briefing_click = app_handle.clone();
    app.listen("briefing-item-clicked", move |event| {
        let handle = app_handle_briefing_click.clone();
        let item_id = serde_json::from_str::<serde_json::Value>(event.payload())
            .ok()
            .and_then(|v| v.get("item_id")?.as_i64());
        tauri::async_runtime::spawn(async move {
            crate::briefing_window::briefing_item_clicked(handle, item_id).await;
        });
    });

    info!(target: "4da::tray", "System tray and monitoring initialized");

    // Ensure Ollama models are available and warm on startup
    if crate::startup_frontend::victauri_e2e_active() {
        info!(target: "4da::ollama", "Victauri E2E active - skipping startup Ollama warmup");
    } else {
        let settings = get_settings_manager().lock();
        let llm = &settings.get().llm;
        if llm.provider == "ollama" && !llm.model.is_empty() {
            let model = llm.model.clone();
            let base_url = llm
                .base_url
                .clone()
                .unwrap_or_else(|| "http://localhost:11434".to_string());
            let warm_handle = app_handle.clone();
            tauri::async_runtime::spawn(async move {
                ollama::ensure_models_available(&model, &base_url, &warm_handle).await;
            });
        }
    }

    // A background-refresh task this executable registered before the task had
    // a run-time limit gets one (`engine_scheduler::reconcile_time_limit`).
    // After first light: it starts `schtasks`, and nothing waits on it.
    if !crate::startup_frontend::victauri_e2e_active() {
        tauri::async_runtime::spawn(async {
            let _ = crate::startup_frontend::wait_until_frontend_ready(
                std::time::Duration::from_secs(90),
            )
            .await;
            tokio::time::sleep(
                crate::startup_frontend::heavy_startup_work_grace_after_first_light(),
            )
            .await;
            let _ =
                tauri::async_runtime::spawn_blocking(crate::engine_scheduler::reconcile_time_limit)
                    .await;
        });
    }

    // Pre-warm the search path once after first-light: the first search then
    // finds the query embedder loaded and the ACE weighting inputs built.
    if !crate::startup_frontend::victauri_e2e_active() {
        tauri::async_runtime::spawn(async {
            let _ = crate::startup_frontend::wait_until_frontend_ready(
                std::time::Duration::from_secs(90),
            )
            .await;
            tokio::time::sleep(
                crate::startup_frontend::heavy_startup_work_grace_after_first_light(),
            )
            .await;
            crate::natural_language_search::prewarm_search("startup").await;
        });
    }

    // Validate license key against Keygen API (fire-and-forget, non-blocking)
    if crate::startup_frontend::victauri_e2e_active() {
        info!(target: "4da::license", "Victauri E2E active - skipping startup online license revalidation");
    } else {
        let license_key = {
            let settings = get_settings_manager().lock();
            settings.get().license.license_key.clone()
        };
        if !license_key.is_empty() && !license_key.starts_with("4DA-") {
            // Only validate Keygen API keys at startup.
            // Self-signed 4DA- keys are verified locally on-demand (get_license_tier / validate_license).
            let current_tier = {
                let settings = get_settings_manager().lock();
                settings.get().license.tier.clone()
            };
            tauri::async_runtime::spawn(async move {
                info!(target: "4da::license", "Startup license validation (Keygen)");
                let result =
                    crate::settings::validate_license_key_keygen(&license_key, &current_tier).await;

                // Re-read FRESH tier from settings after async completes.
                // The user may have changed their license during the network call.
                let manager = get_settings_manager();
                let mut guard = manager.lock();
                let fresh_tier = guard.get().license.tier.clone();

                if result.tier == fresh_tier {
                    info!(target: "4da::license",
                        tier = %result.tier,
                        cached = result.cached,
                        detail = %result.detail,
                        "Startup license validation complete — tier matches"
                    );
                } else if result.tier != "free" && fresh_tier == "free" {
                    // Keygen says paid but local says free — upgrade (key was validated)
                    info!(target: "4da::license",
                        old_tier = %fresh_tier,
                        new_tier = %result.tier,
                        detail = %result.detail,
                        "Tier upgraded after startup Keygen validation"
                    );
                    guard.get_mut().license.tier = result.tier;
                    if let Err(e) = guard.save() {
                        warn!("Failed to save settings: {e}");
                    }
                } else {
                    // Keygen says free or different paid tier — log but DON'T downgrade.
                    // The save-time invariant will correct if needed; don't race with user actions.
                    info!(target: "4da::license",
                        fresh_tier = %fresh_tier,
                        keygen_tier = %result.tier,
                        detail = %result.detail,
                        "Startup Keygen result differs from current tier — not overwriting"
                    );
                }
            });
        }
    }

    // Refresh model registry (fire-and-forget, <=1x/24h)
    if crate::startup_frontend::victauri_e2e_active() {
        info!(target: "4da::registry", "Victauri E2E active - skipping startup model registry refresh");
    } else {
        tauri::async_runtime::spawn(async {
            if let Err(e) = crate::model_registry::refresh_registry().await {
                debug!(target: "4da::registry", error = %e, "Model registry refresh failed (using cached/bundled)");
            }
        });
    }

    // Emit initial void signal (shows current state to heartbeat)
    if let Ok(db) = get_database() {
        let mon = get_monitoring_state();
        let signal = void_engine::compute_signal(db, mon);
        void_engine::emit_if_changed(&app_handle, signal);
    }

    // Staleness timer: update void signal once per minute
    // This is the ONLY timer in the void engine - everything else is change-driven
    if crate::startup_frontend::victauri_e2e_active() {
        info!(target: "4da::void", "Victauri E2E active - skipping staleness heartbeat timer");
    } else {
        let app_handle_staleness = app_handle.clone();
        tauri::async_runtime::spawn(async move {
            let mut interval = tokio::time::interval(std::time::Duration::from_mins(1));
            loop {
                interval.tick().await;
                if let Ok(db) = get_database() {
                    let mon = get_monitoring_state();
                    let signal = void_engine::tick_staleness(db, mon);
                    void_engine::emit_if_changed(&app_handle_staleness, signal);
                }
            }
        });
    }

    // Initialize ACE with configured directories (runs async in background)
    initialize_ace_on_startup(app.handle().clone());

    // ========================================================================
    // Immediate Morning Briefing Check
    // ========================================================================
    // The scheduler ticks every 60 seconds, but we don't want the user to
    // wait up to a minute for their morning briefing on cold boot / autostart.
    // Fire an immediate check 3 seconds after startup (gives the briefing
    // window time to pre-warm its JS listener). This runs the same logic as
    // the scheduler tick: check → notify → synthesize.
    if crate::startup_frontend::victauri_e2e_active() {
        info!(target: "4da::briefing", "Victauri E2E active - skipping immediate morning briefing check");
    } else {
        let briefing_handle = app_handle.clone();
        let briefing_state = get_monitoring_state().clone();
        tauri::async_runtime::spawn(async move {
            // Short delay: let briefing window JS register its listener
            tokio::time::sleep(std::time::Duration::from_secs(3)).await;

            // The catch-up briefing states dependency facts built from the
            // Preemption feed: wait for the startup lockfile rescan (bounded).
            // Still pending past the bound: skip; the scheduler tick delivers
            // the briefing once the inventory is fresh.
            if !crate::inventory_freshness::wait_until_fresh(STARTUP_BRIEFING_INVENTORY_WAIT).await
            {
                warn!(target: "4da::briefing", "Immediate morning briefing skipped: the dependency inventory is still being refreshed");
                return;
            }

            if let Some(briefing) =
                crate::monitoring_notifications::check_morning_briefing(&briefing_state)
            {
                info!(target: "4da::startup",
                    items = briefing.total_relevant,
                    "Immediate morning briefing (cold boot catch-up)"
                );

                // Sovereign Cold Boot — persist this briefing immediately so the
                // NEXT cold boot has it pre-baked. The snapshot will be re-saved
                // once the LLM synthesis completes (below) so the next-boot view
                // includes the narrative paragraph.
                crate::briefing_snapshot::save_snapshot(&briefing);

                crate::monitoring_notifications::send_morning_briefing_notification(
                    &briefing_handle,
                    &briefing,
                );
                // Emit to frontend for in-app briefing card
                let _ = briefing_handle.emit(
                    "morning-briefing-ready",
                    serde_json::json!({
                        "title": briefing.title,
                        "total_relevant": briefing.total_relevant,
                        "items": briefing.items.iter().map(|i| serde_json::json!({
                            "title": i.title,
                            "source_type": i.source_type,
                            "score": i.score,
                            "signal_type": i.signal_type,
                        })).collect::<Vec<_>>(),
                        "data_freshness": briefing.data_freshness,
                    }),
                );

                // Async LLM synthesis — narrative intelligence brief
                {
                    let app_synth = briefing_handle.clone();
                    let briefing_synth = briefing.clone();
                    tauri::async_runtime::spawn(async move {
                        // Summary, or the facts view when it abstains, fails,
                        // times out or has no model (`morning_floor`, AD-054 G4).
                        let mut resolved = briefing_synth.clone();
                        let resolution =
                            crate::morning_floor::resolve_live(&mut resolved, "cold_boot").await;
                        match resolution.narrated {
                            Some(result) => {
                                info!(
                                    target: "4da::briefing",
                                    provider = %result.provider_used,
                                    tier = %result.synthesis_tier,
                                    "Startup brief synthesis ready"
                                );
                                let _ = app_synth.emit_to(
                                    "briefing",
                                    "briefing-synthesis",
                                    &result.prose,
                                );
                                let meta = serde_json::json!({
                                    "provider": &result.provider_used,
                                    "tier": &result.synthesis_tier,
                                });
                                let _ =
                                    app_synth.emit_to("briefing", "briefing-synthesis-meta", &meta);
                                let mut payload = serde_json::json!({ "synthesis": &result.prose });
                                if let Some(ref clusters) = result.clusters {
                                    payload["clusters"] = serde_json::json!(clusters);
                                }
                                payload["provider"] = serde_json::json!(&result.provider_used);
                                payload["tier"] = serde_json::json!(&result.synthesis_tier);
                                let _ = app_synth.emit("morning-briefing-synthesis", payload);

                                let mut enriched = briefing_synth.clone();
                                enriched.synthesis = Some(result.prose);
                                crate::briefing_snapshot::save_snapshot(&enriched);
                            }
                            None => {
                                let reason = resolution.error.unwrap_or_default();
                                info!(
                                    target: "4da::briefing",
                                    outcome = resolution.outcome.as_str(),
                                    reason = %reason,
                                    "Synthesis not shown"
                                );
                                if let Some(facts) = resolved.facts_brief.as_deref() {
                                    let _ = app_synth.emit_to("briefing", "briefing-facts", facts);
                                    crate::briefing_snapshot::save_snapshot(&resolved);
                                } else if let Some(quiet) = resolved.synthesis.as_deref() {
                                    // The abstention line: the window folds it.
                                    let _ =
                                        app_synth.emit_to("briefing", "briefing-synthesis", quiet);
                                } else {
                                    let _ = app_synth.emit_to(
                                        "briefing",
                                        "briefing-synthesis-hint",
                                        &reason,
                                    );
                                }
                            }
                        }
                    });
                }
            }
        });
    }

    // Sovereign Cold Boot — start the steady-state heartbeat writer.
    // Writes data/.healthy every 60s so the frontend can detect a frozen
    // backend via a future IPC command. Also write one immediately so the
    // first heartbeat check doesn't have to wait a minute.
    crate::startup_watchdog::write_heartbeat();
    crate::startup_watchdog::start_heartbeat();

    #[cfg(unix)]
    spawn_termination_listener(app.handle().clone());

    // ========================================================================
    // Calibration Fitter Scheduler (Intelligence Mesh Phase 5b.3)
    // ========================================================================
    // The Filter (calibration_fitter) is authored to be idempotent and
    // cheap — pure local SQL + bucketing, no LLM or network. Running it
    // daily keeps the per-model calibration curves current without user
    // effort. Manual trigger (`fit_calibration_curves_now` Tauri command)
    // remains available from the UI for users who want to force a refit.
    //
    // Boot grace: 5 minutes. Long enough that cold-boot noise (DB
    // migrations, ACE scanning, briefing synthesis) doesn't race with
    // the first fit, short enough that users who open + close the app
    // quickly still get a fit within their session.
    //
    // Cadence: 24h between ticks. Calibration curves at 50-sample
    // minimum don't meaningfully move at sub-daily resolution; hourly
    // ticks would waste cycles for no user-visible benefit.
    //
    // Gating: if no (model, task) pair has enough unprocessed samples,
    // the fitter reports "skipped" per pair and writes no curves — the
    // scheduler logs the zero-curve outcome at debug and moves on.
    // There's no separate "is it worth running?" pre-check because
    // fit_calibration_curves_now already self-gates cheaply.
    if crate::startup_frontend::victauri_e2e_active() {
        info!(target: "4da::calibration", "Victauri E2E active - skipping scheduled calibration fitter");
    } else {
        let app_for_cal = app_handle.clone();
        tauri::async_runtime::spawn(async move {
            // Boot grace: let the rest of startup finish before spinning
            // up the first fit. Prevents lock contention on DB during the
            // first 5 minutes when other tasks are aggressively reading.
            tokio::time::sleep(std::time::Duration::from_mins(5)).await;

            let mut interval = tokio::time::interval(std::time::Duration::from_hours(24));
            // First tick: fires immediately after the sleep (tokio default).
            // Subsequent ticks: aligned 24h apart. If the app is suspended
            // mid-tick, Tokio catches up on wake — we don't over-fit
            // because each sample only processes once (processed_at flip).
            loop {
                interval.tick().await;
                match crate::calibration_commands::fit_calibration_curves_now().await {
                    Ok(report) => {
                        if report.curves_produced > 0 {
                            info!(
                                target: "4da::calibration",
                                candidates = report.total_candidates,
                                curves_produced = report.curves_produced,
                                "Scheduled calibration fit produced curves"
                            );
                            // Notify UI that curves refreshed so any
                            // open receipts panel can reload.
                            if let Err(e) = tauri::Emitter::emit(
                                &app_for_cal,
                                "calibration-curves-updated",
                                &report,
                            ) {
                                debug!(
                                    target: "4da::calibration",
                                    error = %e,
                                    "Failed to emit calibration-curves-updated (non-fatal)"
                                );
                            }
                        } else {
                            debug!(
                                target: "4da::calibration",
                                candidates = report.total_candidates,
                                "Scheduled calibration fit produced no curves"
                            );
                        }
                    }
                    Err(e) => {
                        warn!(
                            target: "4da::calibration",
                            error = %e,
                            "Scheduled calibration fit failed (non-fatal)"
                        );
                    }
                }
            }
        });
    }

    // Sovereign Cold Boot — setup_app fully done. All remaining work is
    // either background tasks or scheduler ticks. The user should already
    // have a window with the cached briefing visible at this point.
    let total_ms = setup_began.elapsed().as_millis();
    info!(
        target: "4da::startup",
        phase = "setup_app",
        elapsed_ms = total_ms,
        "setup_app: complete (background tasks continuing in spawned futures)"
    );

    Ok(())
}

/// Return the main window, RECREATING it from config if it was destroyed.
///
/// The main window is built once from tauri.conf.json at startup and nothing
/// in the app recreates it — so any destruction (observed live 2026-08-19,
/// killer untraced: no CloseRequested fired, no app-side destroy caller)
/// permanently stranded deep links and the tray's "Show 4DA" until an app
/// restart. Recreating from the same config re-runs the normal frontend boot,
/// so pending deep links are collected on mount exactly like a cold start.
pub(crate) fn ensure_main_window<R: tauri::Runtime>(
    handle: &tauri::AppHandle<R>,
) -> Option<tauri::WebviewWindow<R>> {
    if let Some(window) = handle.get_webview_window("main") {
        return Some(window);
    }
    let config = handle
        .config()
        .app
        .windows
        .iter()
        .find(|w| w.label == "main")
        .cloned()?;
    match tauri::WebviewWindowBuilder::from_config(handle, &config).and_then(|b| b.build()) {
        Ok(window) => {
            warn!(target: "4da::window", "Main window was destroyed — recreated from config");
            // The config may leave the window hidden until frontend-ready; a
            // user-triggered recreation must be visible immediately.
            let _ = window.show();
            let _ = window.set_focus();
            Some(window)
        }
        Err(e) => {
            error!(target: "4da::window", error = %e, "Failed to recreate main window");
            None
        }
    }
}

/// Handle the `.run()` event callback for hide-to-tray and shutdown cleanup.
pub(crate) fn handle_run_event(app_handle: &tauri::AppHandle, event: tauri::RunEvent) {
    // Forensics: the main window has died with no CloseRequested and no
    // app-side destroy caller (2026-08-19). Log every window destruction so
    // the next occurrence names its moment instead of vanishing silently.
    // `remaining` counts the windows still alive AFTER this destruction
    // (tauri's manager removes the destroyed window before this callback
    // runs) — remaining=0 means the ExitRequested guard below is what now
    // stands between the app and process death (#501).
    if let tauri::RunEvent::WindowEvent {
        label,
        event: tauri::WindowEvent::Destroyed,
        ..
    } = &event
    {
        let remaining = app_handle.webview_windows().len();
        warn!(target: "4da::window", label = %label, remaining, "Window destroyed");
    }

    // Exit guard (#501): tauri-runtime-wry fires ExitRequested with
    // code=None when the LAST window is destroyed. Unanswered, tao's event
    // loop terminates and `process::exit()`s — no further app code runs and
    // the non-blocking log appender's buffered tail is lost, so the death is
    // silent. The zero-window moment is reachable in normal operation: the
    // notification/briefing "JS never loaded — recreating" recovery destroys
    // its stale window BEFORE the replacement exists. A tray-resident app
    // must survive window teardown; explicit exits (tray quit `app.exit(0)`,
    // restart) carry Some(code) and proceed. `prevent_exit()` must be called
    // synchronously here — the runtime reads the answer with `try_recv`
    // immediately after this callback returns.
    if let tauri::RunEvent::ExitRequested { code, api, .. } = &event {
        let tray_alive = app_handle
            .try_state::<parking_lot::Mutex<Option<tauri::tray::TrayIcon<tauri::Wry>>>>()
            .map(|state| state.lock().is_some())
            .unwrap_or(false);
        if crate::exit_guard::should_prevent_exit(*code, tray_alive) {
            api.prevent_exit();
            warn!(
                target: "4da::shutdown",
                "Exit requested by window teardown (all windows destroyed) — PREVENTED; tray keeps the app alive (#501)"
            );
        } else {
            info!(
                target: "4da::shutdown",
                code = ?code,
                tray_alive,
                "Exit requested — proceeding to shutdown"
            );
        }
    }

    // macOS: a Dock click while no window is on screen (hidden to the menu
    // bar, or a sign-in launch that never opened one) brings the window back.
    // Without this the Dock icon of a running 4DA did nothing at all.
    #[cfg(target_os = "macos")]
    if let tauri::RunEvent::Reopen {
        has_visible_windows: false,
        ..
    } = &event
    {
        if let Some(window) = ensure_main_window(app_handle) {
            let _ = window.show();
            let _ = window.set_focus();
        }
    }

    // Hide-to-tray: intercept window close when enabled
    if let tauri::RunEvent::WindowEvent {
        event: tauri::WindowEvent::CloseRequested { api, .. },
        ..
    } = &event
    {
        // On Linux with GNOME/Pantheon/Unity (no system tray support) the
        // default is false, so the window cannot become unreachable; users who
        // install a tray extension can explicitly enable it. The rule lives in
        // `launch_mode` because a sign-in launch asks the same question.
        let user_pref = get_settings_manager().lock().get().monitoring.close_to_tray;
        // Safety: if tray setup failed, never hide to tray (window becomes unreachable)
        let tray_available = app_handle
            .try_state::<parking_lot::Mutex<Option<tauri::tray::TrayIcon<tauri::Wry>>>>()
            .map(|state| state.lock().is_some())
            .unwrap_or(false);
        if crate::launch_mode::hides_to_tray(user_pref, tray_available) {
            api.prevent_close();
            if let Some(window) = app_handle.get_webview_window("main") {
                let _ = window.hide();
                info!(target: "4da::tray", "Window hidden to tray (close_to_tray enabled)");
            }
        }
    }
    if let tauri::RunEvent::Exit = event {
        info!(target: "4da::shutdown", "Application shutting down - cleaning up...");
        // Disable monitoring to stop scheduler
        let state = get_monitoring_state();
        state.set_enabled(false);

        // Remove our system-tray icon explicitly before the OS event loop ends.
        // On Windows, tao's event loop process::exit()s when it terminates, so
        // this `RunEvent::Exit` callback is the LAST place our code runs — the
        // `App` (and our `Mutex<Option<TrayIcon>>` managed state) is never
        // dropped. The platform tray icon lives in an `Rc` whose `Drop`
        // (Shell_NotifyIcon NIM_DELETE) only fires when the last clone drops.
        // Two strong clones exist at runtime: this managed-state one and the
        // one Tauri keeps in its resources table. Tauri's `cleanup_before_exit`
        // (invoked right after this callback) drops the resources-table clone;
        // dropping OUR clone here takes the refcount to zero so NIM_DELETE
        // actually fires. Without this, a clean quit leaks a "ghost" tray icon
        // that lingers in the Windows tray-overflow flyout until the shell is
        // refreshed. Runs on the main (event-loop) thread that created the icon,
        // so the Win32 teardown happens on the correct thread.
        if let Some(tray_state) =
            app_handle.try_state::<parking_lot::Mutex<Option<tauri::tray::TrayIcon<tauri::Wry>>>>()
        {
            let _ = tray_state.lock().take();
        }

        // Sovereign Cold Boot — remove the startup-watchdog markers so the
        // next launch knows this was a clean shutdown (no crash recovery toast).
        crate::startup_watchdog::mark_clean_shutdown();

        // Sovereign Cold Boot — capture the latest in-memory briefing to disk
        // so the NEXT cold boot can render it as the first paint. This is the
        // shutdown half of the briefing snapshot system; the steady-state half
        // persists snapshots whenever a new briefing fires.
        //
        // Best-effort: a missing/empty snapshot just means the next boot shows
        // its normal first-run state.
        {
            let analysis_state = crate::get_analysis_state().lock();
            if let Some(ref results) = analysis_state.results {
                use crate::monitoring_briefing::{BriefingItem, BriefingNotification};
                let user_lang = crate::i18n::get_user_language();
                let items: Vec<BriefingItem> = results
                    .iter()
                    .filter(|r| r.relevant && !r.excluded)
                    .filter(|r| r.detected_lang == user_lang)
                    .filter(|r| r.top_score >= 0.15)
                    .take(8)
                    .map(|r| BriefingItem {
                        title: r.title.clone(),
                        source_type: r.source_type.clone(),
                        score: r.top_score,
                        signal_type: r.signal_type.clone(),
                        url: r.url.clone(),
                        item_id: Some(r.id as i64),
                        signal_priority: r.signal_priority.clone(),
                        description: r.signal_action.clone(),
                        matched_deps: crate::monitoring_briefing::matched_deps_from_signal_triggers(
                            r.signal_triggers.as_deref(),
                        ),
                        content_type: r
                            .score_breakdown
                            .as_ref()
                            .and_then(|b| b.content_type.clone()),
                        corroboration_count: 0,
                        alt_sources: vec![],
                        section: None,
                        triage_reason: None,
                        exposure: None,
                    })
                    .collect();
                if !items.is_empty() {
                    let total_relevant =
                        results.iter().filter(|r| r.relevant && !r.excluded).count();
                    let briefing = BriefingNotification {
                        title: format!("Brief — {} signals", total_relevant),
                        items,
                        total_relevant,
                        ongoing_topics: vec![],
                        knowledge_gaps: vec![],
                        escalating_chains: vec![],
                        synthesis: None,
                        preemption_alerts: vec![],
                        blind_spot_score: None,
                        labels: None,
                        personalization_context: None,
                        data_freshness: None,
                        corroboration_available: false,
                        coverage_building: false,
                        synthesis_hint: None,
                        facts_brief: None,
                    };
                    drop(analysis_state); // release lock before disk I/O
                    crate::briefing_snapshot::save_snapshot(&briefing);
                    info!(target: "4da::shutdown", "Briefing snapshot persisted for next cold boot");
                }
            }
        }

        // Checkpoint WAL before exit — prevents large WAL persisting to next
        // cold boot. TRUNCATE resets the WAL file to zero length. Without this,
        // users face 100-275MB WAL recovery on every startup.
        if let Ok(db) = get_database() {
            match db
                .conn
                .lock()
                .execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
            {
                Ok(()) => info!(target: "4da::shutdown", "WAL checkpoint complete"),
                Err(e) => warn!(target: "4da::shutdown", error = %e, "WAL checkpoint failed"),
            }
        }

        // Clean up temp extraction directory (cross-platform)
        if let Some(data_dir) = dirs::data_local_dir() {
            let temp_dir = data_dir.join("4da").join("temp");
            if temp_dir.exists() {
                let _ = std::fs::remove_dir_all(&temp_dir);
                info!(target: "4da::shutdown", "Cleaned up temp directory");
            }
        }
        // Last: the database is checkpointed, so a new launch may take over.
        release_instance_lock();
        info!(target: "4da::shutdown", "Cleanup complete");
    }
}

// ============================================================================
// Scheduled Analysis
// ============================================================================

/// Run one scheduled-analysis cycle with panic containment, releasing the
/// scheduler's in-flight gate if the cycle dies before it can release it itself.
///
/// `MonitoringState::is_checking` is claimed with `swap(true, SeqCst)` in
/// `monitoring.rs` *before* the `scheduled-analysis` event is emitted, and every
/// site that clears it — `complete_scheduled_check`, the scoring-error arm of
/// [`run_scheduled_analysis`], the two foreground-collision guards — sits
/// *after* the work. The cycle also runs in a detached `spawn` whose
/// `JoinHandle` is dropped, so an unwind is observed by nobody. Together that
/// means a single panic anywhere in fetch-or-score skips every clear site and
/// latches the gate at `true` for the rest of the process lifetime: each later
/// tick sees `is_checking == true` and silently skips itself. Background
/// refresh stops permanently with no error raised and no UI signal — the feed
/// just goes stale.
///
/// Returns `true` if the cycle completed normally, `false` if it panicked.
async fn run_scheduled_cycle_contained<F>(state: &monitoring::MonitoringState, cycle: F) -> bool
where
    F: std::future::Future<Output = ()>,
{
    if crate::task_guard::contain("scheduled-analysis", cycle)
        .await
        .is_some()
    {
        // Normal completion — the cycle's own paths already released the gate.
        return true;
    }

    // Recovery arm: the only gate release that survives an unwind.
    //
    // Deliberately NOT unconditional. Clearing after a normal completion could
    // race a scheduler tick that has already claimed the gate for the *next*
    // cycle, and would then let two scheduled analyses run against the shared
    // analysis state at once — trading a wedge for a double-run.
    state
        .is_checking
        .store(false, std::sync::atomic::Ordering::SeqCst);
    warn!(
        target: "4da::monitor",
        "Scheduled analysis panicked — in-flight gate released, next tick will retry"
    );
    false
}

/// Execute a scheduled analysis cycle (cache-first approach).
async fn run_scheduled_analysis(handle: tauri::AppHandle) {
    let started = std::time::Instant::now();
    let mut receipt = crate::engine_runs::RunReceipt::begin("scheduled");

    // Step 0: re-read the lockfiles when they changed since the last scan
    // (live 2026-10-24: a merged bump left the startup-scanned inventory
    // stale for hours and the brief named advisories already fixed). One
    // mtime walk when nothing changed; skipped while the startup scan runs.
    crate::dep_rescan::rescan_if_due(&handle).await;

    // Step 1: Fill cache with deep fetch (background, no UI blocking)
    info!(target: "4da::monitor", "Step 1: Filling cache with deep fetch...");
    match fill_cache_background(&handle).await {
        Ok(summary) => {
            receipt.sources_succeeded = summary.succeeded;
            receipt.sources_failed = summary.failed;
            receipt.sources_skipped = summary.skipped_disabled;
            receipt.new_items = summary.new_items;
            receipt.cached_touches = summary.cached_touches;
        }
        Err(e) => {
            warn!(target: "4da::monitor", error = %e, "Cache fill failed, continuing with existing cache");
        }
    }

    // A scheduled cycle may start first, spend ~30-120s fetching, and then enter
    // scoring after the user has manually started a foreground analysis. The
    // event-level guard above only catches jobs that start after the foreground
    // run is already marked running; this second guard prevents the older
    // scheduled job from racing the shared analysis state and emitting a later
    // `analysis-complete` over the user's manual run.
    if crate::get_analysis_state().lock().running {
        info!(
            target: "4da::monitor",
            "Scheduled analysis skipped — foreground analysis started during scheduled fetch"
        );
        let state = get_monitoring_state();
        state
            .is_checking
            .store(false, std::sync::atomic::Ordering::SeqCst);
        return;
    }

    // Step 2: Analyze cached content.
    // Use the SILENT variant so a background/scheduled refresh does not hijack
    // the user's visible progress bar. Terminal UI delivery uses
    // `background-results`, not `analysis-complete`, so a scheduled result can
    // update the feed without clearing a foreground manual analysis state.
    info!(target: "4da::monitor", "Step 2: Analyzing cached content (silent)...");
    match analysis::analyze_cached_content_silent(&handle).await {
        Ok(cycle) => {
            // "New this cycle" = the scored subset (audit item 9). On a
            // differential run the returned set is a merged display corpus;
            // receipts and notifications must count the real work, or every
            // 30-minute cycle re-reports (and re-notifies) the whole feed.
            let new_results: Vec<crate::SourceRelevance> =
                cycle.scored_results().cloned().collect();
            let results = cycle.results;
            let relevant_count = new_results.iter().filter(|r| r.relevant).count();

            // Record this cycle's freshness receipt (engine_runs) so the MCP server and external
            // verifiers can distinguish fresh data from stale — see engine_runs.rs.
            // This receipt is also the next run's differential watermark
            // (`ok=1 AND items_scored>0`, engine_runs::last_scoring_watermark).
            receipt.items_scored = new_results.len();
            receipt.relevant_count = relevant_count;
            receipt.duration_ms = started.elapsed().as_millis() as u64;
            crate::engine_runs::record(receipt);
            // Warm the knowledge-gap cache for this cycle off every caller's path.
            crate::knowledge_decay::refresh_knowledge_gaps_in_background();
            // Same for Preemption: new generation + background pre-warm.
            crate::preemption::refresh_preemption_cache_after_cycle();
            // And Blind Spots (Signal-gated inside; the build is LLM-free).
            crate::blind_spots::refresh_blind_spot_cache_after_cycle();

            // Tier-2 LLM passes (judge + content analysis + LlmReject
            // demotions) — non-blocking, budget- and BYOK-gated inside.
            // Followed by the pending-verdict drain (2026-08-31 audit): the
            // aged deferred-flip backlog gets its reserved retry slice each
            // cycle, sequenced after the judge pass so the two never compete
            // for the same budget headroom in one cycle.
            if let Ok(db) = crate::get_database() {
                let db = db.clone();
                tauri::async_runtime::spawn(async move {
                    let _ = crate::llm_judgments::run_post_cycle_llm_passes(&db).await;
                    let _ = crate::llm_judge::drain::run_pending_verdict_drain(&db).await;
                });
            }

            // Build signal summary for notifications — over the NEWLY scored
            // subset, so a standing critical no longer re-notifies every cycle.
            let signal_summary = build_signal_summary(&new_results);

            // Extract notification info before moving signal_summary
            let notification_info = signal_summary
                .as_ref()
                .map(|s| (s.critical_count, s.high_count));

            let state = get_monitoring_state();
            monitoring::complete_scheduled_check(
                &handle,
                state,
                relevant_count,
                results.len(),
                signal_summary,
            );

            // Pulse heartbeat for notification events
            match notification_info {
                Some((critical, _)) if critical > 0 => {
                    events::void_signal_notification(&handle, true, critical);
                }
                Some((_, high)) if high > 0 => {
                    events::void_signal_notification(&handle, false, high);
                }
                _ if relevant_count > 0 => {
                    events::void_signal_notification(&handle, false, relevant_count);
                }
                _ => {}
            }

            // Emit background results to the frontend if a window is visible.
            // Scheduled checks must not impersonate a foreground manual
            // completion: `analysis-complete` clears the manual loading state
            // and rewrites the status line, while `background-results` merges
            // fresh intelligence quietly.
            events::void_signal_analysis_complete(&handle, &results);
            let _ = handle.emit("background-results", results);

            // Auto-render stale channels after each monitoring cycle
            tauri::async_runtime::spawn(async move {
                if let Err(e) = channel_render::auto_render_stale_channels().await {
                    warn!(target: "4da::channels", error = %e, "Channel auto-render failed");
                }
            });

            // Evaluate standing queries for Signal users
            if crate::settings::is_signal() {
                let standing_handle = handle.clone();
                tauri::async_runtime::spawn(async move {
                    if let Ok(conn) = crate::open_db_connection() {
                        let alerts = standing_queries::evaluate_standing_queries(&conn);
                        if !alerts.is_empty() {
                            let total_new: i64 = alerts.iter().map(|a| a.new_matches).sum();
                            let _ = standing_handle.emit("standing-query-matches", &alerts);
                            if total_new > 0 {
                                events::void_signal_notification(
                                    &standing_handle,
                                    false,
                                    total_new as usize,
                                );
                            }
                        }
                    }
                });
            }
        }
        Err(e) => {
            error!(target: "4da::monitor", error = %e, "Scheduled analysis failed");
            receipt.ok = false;
            receipt.error = Some(e.to_string());
            receipt.duration_ms = started.elapsed().as_millis() as u64;
            crate::engine_runs::record(receipt);
            events::void_signal_error(&handle);
            let state = get_monitoring_state();
            state
                .is_checking
                .store(false, std::sync::atomic::Ordering::Relaxed);
        }
    }
}

/// Build a signal summary from analysis results for notifications.
fn build_signal_summary(results: &[crate::SourceRelevance]) -> Option<monitoring::SignalSummary> {
    let critical_count = results
        .iter()
        .filter(|r| r.signal_priority.as_deref() == Some("critical"))
        .count();
    let high_count = results
        .iter()
        .filter(|r| r.signal_priority.as_deref() == Some("alert"))
        .count();
    // ONE ranking pass for both top_signal and top_item_id. These were two
    // near-identical max_by blocks with DIFFERENT priority ladders
    // ("critical/alert/advisory" vs "critical/high/medium"), so the
    // notification's top_item_id could point at a different item than the
    // top_signal it claimed to describe. The classifier emits
    // critical/alert/advisory (see signals.rs), so that ladder is the
    // correct one.
    let priority_rank = |p: Option<&str>| -> u8 {
        match p {
            Some("critical") => 4,
            Some("alert") => 3,
            Some("advisory") => 2,
            _ => 1,
        }
    };
    let top_item = results
        .iter()
        .filter(|r| r.signal_type.is_some())
        .max_by(|a, b| {
            priority_rank(a.signal_priority.as_deref())
                .cmp(&priority_rank(b.signal_priority.as_deref()))
                .then_with(|| {
                    a.top_score
                        .partial_cmp(&b.top_score)
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
        });
    let top_signal =
        top_item.and_then(|r| Some((r.signal_type.clone()?, r.signal_action.clone()?)));
    let top_item_id = top_item.map(|r| r.id as i64);
    if critical_count > 0 || high_count > 0 {
        Some(monitoring::SignalSummary {
            critical_count,
            high_count,
            top_signal,
            top_item_id,
        })
    } else {
        None
    }
}

// ============================================================================
// ACE Startup Initialization
// ============================================================================

/// Initialize ACE on startup with automatic context discovery.
///
/// This is the core of ACE AUTONOMY -- the system discovers context without manual configuration.
fn initialize_ace_on_startup(app_handle: tauri::AppHandle) {
    if crate::startup_frontend::victauri_e2e_active() {
        info!(target: "4da::startup", "Victauri E2E active - skipping startup ACE initialization");
        return;
    }

    // Check if auto-discovery is needed (no context dirs) and consented to
    let (needs_discovery, discovery_allowed) = {
        let settings = get_settings_manager().lock();
        (
            settings.needs_auto_discovery(),
            settings.startup_discovery_allowed(),
        )
    };

    // Privacy: never scan home folders without consent. Before onboarding the
    // user has not been asked; a user who skipped the scan declined it; a user
    // who was never asked has not consented. Settings → Projects keeps Scan.
    if needs_discovery && !discovery_allowed {
        info!(target: "4da::startup", "No discovery consent — skipping startup ACE discovery");
    } else if needs_discovery {
        info!(target: "4da::startup", "Post-onboarding run with no context dirs — running discovery");
        let _ = app_handle.emit(
            "ace-discovery-started",
            "Discovering your development context...",
        );

        // Phase 1: Discover common dev directories
        let discovered_dirs = crate::settings::discover_dev_directories();

        if discovered_dirs.is_empty() {
            warn!(target: "4da::startup", "No dev directories found. User will need to configure manually");
            // Mark as completed so we don't keep trying
            let mut settings = get_settings_manager().lock();
            if let Err(e) = settings.mark_auto_discovery_completed() {
                warn!(target: "4da::ace", error = %e, "Failed to mark auto-discovery completed");
            }
        } else {
            // Phase 2: Deep scan for actual project directories
            info!(target: "4da::startup", dirs = discovered_dirs.len(), "Scanning directories for projects");
            let project_dirs = crate::settings::find_project_directories(&discovered_dirs, 3);

            // Use discovered dev directories (or project dirs if we want more granular)
            // For now, use the top-level dev dirs to allow ACE scanner to find all projects
            let dirs_to_add = if project_dirs.len() > 50 {
                // Too many projects - use parent directories instead
                debug!(target: "4da::startup", projects = project_dirs.len(), "Too many projects, using parent directories");
                discovered_dirs
            } else if !project_dirs.is_empty() {
                debug!(target: "4da::startup", projects = project_dirs.len(), "Found projects");
                project_dirs
            } else {
                debug!(target: "4da::startup", "No projects found, using discovered directories");
                discovered_dirs
            };

            // Save discovered directories to settings
            {
                let mut settings = get_settings_manager().lock();
                if let Err(e) = settings.add_context_dirs(dirs_to_add.clone()) {
                    error!(target: "4da::startup", error = %e, "Failed to save discovered directories");
                }
                if let Err(e) = settings.mark_auto_discovery_completed() {
                    warn!(target: "4da::ace", error = %e, "Failed to mark auto-discovery completed");
                }
            }

            let _ = app_handle.emit(
                "ace-discovery-complete",
                serde_json::json!({
                    "directories_found": dirs_to_add.len(),
                    "directories": dirs_to_add
                }),
            );
        }
    }

    // Now get all context directories (either pre-configured or just discovered)
    let context_dirs = get_context_dirs();

    if context_dirs.is_empty() {
        warn!(target: "4da::startup", "No context directories available, ACE will wait for configuration");
        // Cleared by `capabilities::get_capability_states` once a folder is
        // added (it reconciles on every read).
        crate::capabilities::reconcile_ace_context(false);
        return;
    }

    info!(target: "4da::startup", dirs = context_dirs.len(), "Initializing ACE");

    // From here until the scan below has re-read the lockfiles, the stored
    // inventory is the previous session's: the brief and the morning
    // briefing wait for it (`inventory_freshness`). The guard moves into the
    // scan task and reopens the gate when it drops (scan done or failed, or a
    // panic) or at the deadline if the scan hangs. On reopening: rebuild the
    // Preemption feed against the inventory and tell the UI, so a brief it
    // deferred is written now.
    let refresh_handle = app_handle.clone();
    let inventory_refresh = crate::inventory_freshness::begin_startup_refresh(move || {
        crate::preemption::refresh_preemption_cache_after_cycle();
        let _ = refresh_handle.emit(crate::inventory_freshness::INVENTORY_FRESH_EVENT, ());
    });

    // Spawn async task for ACE initialization
    tauri::async_runtime::spawn(async move {
        let inventory_refresh = inventory_refresh;
        // ACE full scans are valuable but expensive. Give the hidden webview
        // the first chance to load and report readiness before walking project
        // trees, parsing lockfiles, and analyzing git history.
        if !crate::startup_frontend::wait_until_frontend_ready(std::time::Duration::from_mins(1))
            .await
        {
            warn!(
                target: "4da::startup",
                "Frontend did not report ready before ACE warmup; continuing in background"
            );
        }
        tokio::time::sleep(crate::startup_frontend::heavy_startup_work_grace_after_first_light())
            .await;

        let paths: Vec<String> = context_dirs
            .iter()
            .map(|p| p.display().to_string())
            .collect();

        // Run full scan - this builds the context profile AUTONOMOUSLY
        info!(target: "4da::startup", "Running AUTONOMOUS ACE context scan");
        match ace_commands::ace_full_scan(paths.clone()).await {
            Ok(result) => {
                info!(target: "4da::startup", result = %result, "ACE context scan complete");
                // Pulse the heartbeat to show context was discovered
                events::void_signal_context_change(&app_handle, 0.6);
            }
            Err(e) => {
                error!(target: "4da::startup", error = %e, "ACE scan failed");
            }
        }
        // The lockfiles have been re-read (or the scan failed and nothing
        // newer is coming this session): reopen the dependency-fact gate.
        drop(inventory_refresh);

        // AUTO-SEED: Populate interests from ACE-detected tech if interests are empty
        // This provides immediate value without requiring manual configuration
        if let Err(e) = ace_commands::auto_seed_interests_from_ace().await {
            warn!(target: "4da::startup", error = %e, "Auto-seeding interests failed (non-fatal)");
        }

        // CONTENT INTEGRITY: Auto-verify and clean personalized content data.
        // Removes non-display-worthy tech from tech_stack (e.g. ORMs like drizzle
        // that were incorrectly seeded) and detects phantom tech. Runs every startup.
        if let Ok(conn) = open_db_connection() {
            let report = crate::content_integrity::verify_content_integrity(&conn, true);
            if !report.passed {
                info!(
                    target: "4da::startup",
                    filtered = report.filtered_tech.len(),
                    phantoms = report.phantom_tech.len(),
                    corrected = report.auto_corrected,
                    "Content integrity auto-corrected issues"
                );
            }
        }

        // PASIFA: Index README files from discovered projects for semantic search
        // This makes discovered context contribute to embedding-based relevance
        debug!(target: "4da::startup", "Indexing README files from discovered projects");
        let indexed_count = ace_commands::index_discovered_readmes(&context_dirs).await;
        if indexed_count > 0 {
            info!(target: "4da::startup", count = indexed_count, "Indexed README files for semantic search");
            let _ = app_handle.emit(
                "ace-readme-indexed",
                serde_json::json!({
                    "count": indexed_count
                }),
            );
        }

        // Start file watcher for continuous context updates
        debug!(target: "4da::startup", "Starting ACE FileWatcher for continuous monitoring");
        match ace_commands::ace_start_watcher(paths).await {
            Ok(result) => {
                info!(target: "4da::startup", result = %result, "ACE FileWatcher started");
                // ace-watcher-started event available for future UI wiring
            }
            Err(e) => {
                warn!(target: "4da::startup", error = %e, "ACE FileWatcher failed");
            }
        }

        info!(target: "4da::startup", "ACE AUTONOMOUS initialization complete - context is now being built");
    });
}
