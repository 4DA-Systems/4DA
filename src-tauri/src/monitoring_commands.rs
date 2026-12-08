// SPDX-License-Identifier: FSL-1.1-Apache-2.0
//! Monitoring Tauri commands for background analysis scheduling.
//!
//! Extracted from lib.rs. Provides commands for checking monitoring status,
//! enabling/disabling monitoring, and setting intervals.

use tauri::AppHandle;
use tracing::{info, warn};

use crate::error::{Result, ResultExt};
use crate::{get_monitoring_state, get_settings_manager, monitoring, settings};

// ============================================================================
// Monitoring Commands (Phase 3)
// ============================================================================

/// Get monitoring status
#[tauri::command]
pub async fn get_monitoring_status() -> Result<serde_json::Value> {
    let state = get_monitoring_state();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let last_check = state.last_check.load(std::sync::atomic::Ordering::Relaxed);
    let secs_since_check = if last_check > 0 { now - last_check } else { 0 };

    // Include settings from config
    let (notification_threshold, close_to_tray, notification_style) = {
        let settings = get_settings_manager().lock();
        let m = &settings.get().monitoring;
        (
            m.notification_threshold.clone(),
            m.close_to_tray.unwrap_or(true),
            m.notification_style.clone(),
        )
    };

    let gate_policy = crate::scheduler_gate::current_policy();

    let (learned_facets_count, hot_topics_count, compression_chars_saved) =
        crate::open_db_connection()
            .map(|conn| {
                let facets: i64 = conn
                    .query_row(
                        "SELECT COUNT(*) FROM learned_facets WHERE state IN ('active', 'provisional')",
                        [],
                        |row| row.get(0),
                    )
                    .unwrap_or(0);
                let hot: i64 = conn
                    .query_row(
                        "SELECT COUNT(*) FROM topic_hotness WHERE materialized = 1",
                        [],
                        |row| row.get(0),
                    )
                    .unwrap_or(0);
                // Briefing seals retired with the seal replay (AD-050): the
                // table is no longer written, so its counts would only freeze.
                let chars = crate::compression_rules::chars_saved();
                (facets, hot, chars)
            })
            .unwrap_or((0, 0, 0));

    // What the header's freshness line states (audit 2026-11-11): the last
    // cycle that actually fetched, and where the advisory check stands —
    // the same readiness Preemption and Signal read. An unreadable database
    // reads as "never", never as fresh.
    let last_cycle_at = crate::open_db_connection()
        .ok()
        .and_then(|conn| crate::engine_runs::last_successful_cycle_at(&conn));
    let advisory_sync = crate::get_database()
        .ok()
        .map(|db| crate::osv::readiness::advisory_sync(db));

    Ok(serde_json::json!({
        "last_cycle_at": last_cycle_at,
        "advisory_sync": advisory_sync,
        "enabled": state.is_enabled(),
        "interval_secs": state.get_interval(),
        "interval_mins": state.get_interval() / 60,
        // The frontend's MonitoringStatus reads `interval_minutes`.
        "interval_minutes": state.get_interval() / 60,
        "is_checking": state.is_checking.load(std::sync::atomic::Ordering::Relaxed),
        "last_check": last_check,
        "secs_since_check": secs_since_check,
        "last_relevant_count": state.last_relevant_count.load(std::sync::atomic::Ordering::Relaxed),
        "total_checks": state.total_checks.load(std::sync::atomic::Ordering::Relaxed),
        "notification_threshold": notification_threshold,
        "close_to_tray": close_to_tray,
        "notification_style": notification_style,
        "gate_policy": gate_policy.to_string(),
        "compound_lattice": {
            "learned_facets": learned_facets_count,
            "hot_topics": hot_topics_count,
            "compression_chars_saved": compression_chars_saved,
        }
    }))
}

/// Enable or disable monitoring
#[tauri::command]
pub async fn set_monitoring_enabled(enabled: bool) -> Result<serde_json::Value> {
    let state = get_monitoring_state();
    state.set_enabled(enabled);

    if enabled {
        // Set last_check to 0 to trigger immediate check
        state
            .last_check
            .store(0, std::sync::atomic::Ordering::Relaxed);
    }

    // Persist to settings (preserve existing notification_threshold)
    {
        let mut settings = get_settings_manager().lock();
        let interval = state.get_interval() / 60;
        let existing = settings.get().monitoring.clone();
        settings
            .set_monitoring_config(settings::MonitoringConfig {
                enabled,
                interval_minutes: interval,
                ..existing
            })
            .context("Failed to persist monitoring config")?;
    }

    info!(target: "4da::monitor", enabled = enabled, "Monitoring state persisted");

    Ok(serde_json::json!({
        "enabled": enabled,
        "message": if enabled { "Monitoring started" } else { "Monitoring stopped" }
    }))
}

/// Set monitoring interval
#[tauri::command]
pub async fn set_monitoring_interval(minutes: u64) -> Result<serde_json::Value> {
    let minutes = minutes.clamp(1, 1440);

    // Tier-based minimum interval enforcement
    {
        let manager = get_settings_manager();
        let guard = manager.lock();
        let license = &guard.get().license;
        let is_paid = matches!(
            license.tier.as_str(),
            "signal" | "pro" | "team" | "enterprise"
        ) || settings::is_trial_active(license);

        if is_paid {
            if minutes < 5 {
                return Err("Minimum monitoring interval is 5 minutes.".into());
            }
        } else if minutes < 30 {
            return Err(
                "Free tier minimum monitoring interval is 30 minutes. Upgrade to Signal for intervals as low as 5 minutes."
                    .into(),
            );
        }
    }

    let state = get_monitoring_state();
    let secs = minutes * 60;
    state.set_interval(secs);

    // Persist to settings (preserve existing notification_threshold)
    {
        let mut settings = get_settings_manager().lock();
        let existing = settings.get().monitoring.clone();
        settings
            .set_monitoring_config(settings::MonitoringConfig {
                enabled: state.is_enabled(),
                interval_minutes: minutes,
                ..existing
            })
            .context("Failed to persist monitoring config")?;
    }

    info!(target: "4da::monitor", interval_mins = minutes, "Interval persisted");

    Ok(serde_json::json!({
        "interval_mins": minutes,
        "interval_secs": secs
    }))
}

/// Set notification quality threshold
#[tauri::command]
pub async fn set_notification_threshold(threshold: String) -> Result<serde_json::Value> {
    // Validate the threshold value
    let valid = ["critical_only", "high_and_above", "all"];
    if !valid.contains(&threshold.as_str()) {
        return Err(format!(
            "Invalid threshold '{}'. Must be one of: {}",
            threshold,
            valid.join(", ")
        )
        .into());
    }

    // Persist to settings (preserve existing enabled/interval)
    {
        let mut settings = get_settings_manager().lock();
        let state = crate::get_monitoring_state();
        let existing = settings.get().monitoring.clone();
        settings
            .set_monitoring_config(settings::MonitoringConfig {
                enabled: state.is_enabled(),
                interval_minutes: state.get_interval() / 60,
                notification_threshold: threshold.clone(),
                ..existing
            })
            .context("Failed to persist monitoring config")?;
    }

    info!(target: "4da::monitor", threshold = %threshold, "Notification threshold updated");

    Ok(serde_json::json!({
        "threshold": threshold,
        "message": format!("Notification threshold set to {}", threshold)
    }))
}

/// Test notification delivery (default: low digest)
#[tauri::command]
pub async fn trigger_notification_test(app: AppHandle) -> Result<serde_json::Value> {
    monitoring::send_notification(&app, 3, 30);
    Ok(serde_json::json!({
        "success": true,
        "message": "Test notification sent"
    }))
}

/// Test notification with specific priority and content
#[tauri::command]
pub async fn trigger_notification_preview(
    app: AppHandle,
    priority: String,
) -> Result<serde_json::Value> {
    let data = match priority.as_str() {
        "critical" => crate::notification_window::NotificationData {
            variant: "signal".to_string(),
            priority: "critical".to_string(),
            signal_type: Some("security_alert".to_string()),
            title: "CVE-2026-1234 in SQLite: RCE vulnerability".to_string(),
            action: Some("Update dependency immediately".to_string()),
            source: Some("cve".to_string()),
            matched_deps: vec!["sqlite".to_string(), "rusqlite".to_string()],
            count: None,
            chain_sources: None,
            chain_phase: None,
            chain_links_filled: None,
            chain_links_total: None,
            time_ago: "just now".to_string(),
            item_id: Some(42),
        },
        "alert" => crate::notification_window::NotificationData {
            variant: "signal".to_string(),
            priority: "alert".to_string(),
            signal_type: Some("breaking_change".to_string()),
            title: "React 20 drops class components — migration guide".to_string(),
            action: Some("Check migration path".to_string()),
            source: Some("hackernews".to_string()),
            matched_deps: vec!["react".to_string(), "react-dom".to_string()],
            count: None,
            chain_sources: None,
            chain_phase: None,
            chain_links_filled: None,
            chain_links_total: None,
            time_ago: "5m ago".to_string(),
            item_id: None,
        },
        "advisory" => crate::notification_window::NotificationData {
            variant: "signal".to_string(),
            priority: "advisory".to_string(),
            signal_type: Some("tool_discovery".to_string()),
            title: "Show HN: A new Rust testing framework".to_string(),
            action: Some("via hackernews".to_string()),
            source: Some("hackernews".to_string()),
            matched_deps: vec!["rust".to_string()],
            count: None,
            chain_sources: None,
            chain_phase: None,
            chain_links_filled: None,
            chain_links_total: None,
            time_ago: "12m ago".to_string(),
            item_id: None,
        },
        _ => crate::notification_window::NotificationData {
            variant: "digest".to_string(),
            priority: "watch".to_string(),
            signal_type: None,
            title: "3 new items match your interests".to_string(),
            action: Some("Click to review in briefing".to_string()),
            source: None,
            matched_deps: vec![],
            count: Some(3),
            chain_sources: None,
            chain_phase: None,
            chain_links_filled: None,
            chain_links_total: None,
            time_ago: "just now".to_string(),
            item_id: None,
        },
    };

    // Explicit user action (the settings preview button) — bypasses the
    // interruption gate, or previewing during a game would silently show nothing.
    crate::notification_window::show_notification_now(&app, data);
    Ok(serde_json::json!({ "success": true, "priority": priority }))
}

/// Set notification style ("custom" for Glyph-powered or "native" for OS toasts)
#[tauri::command]
pub async fn set_notification_style(style: String) -> Result<serde_json::Value> {
    let valid = ["custom", "native"];
    if !valid.contains(&style.as_str()) {
        return Err(
            format!("Invalid notification style '{style}'. Must be 'custom' or 'native'.").into(),
        );
    }

    {
        let mut settings = get_settings_manager().lock();
        let existing = settings.get().monitoring.clone();
        settings
            .set_monitoring_config(settings::MonitoringConfig {
                notification_style: style.clone(),
                ..existing
            })
            .context("Failed to persist monitoring config")?;
    }

    info!(target: "4da::monitor", style = %style, "Notification style updated");

    Ok(serde_json::json!({
        "notification_style": style
    }))
}

/// Toggle close-to-tray behavior
#[tauri::command]
pub async fn set_close_to_tray(enabled: bool) -> Result<serde_json::Value> {
    {
        let mut settings = get_settings_manager().lock();
        let state = crate::get_monitoring_state();
        let m = settings.get().monitoring.clone();
        settings
            .set_monitoring_config(settings::MonitoringConfig {
                close_to_tray: Some(enabled),
                ..m
            })
            .context("Failed to persist monitoring config")?;
        let _ = state; // keep reference alive
    }

    info!(target: "4da::monitor", close_to_tray = enabled, "Close-to-tray updated");

    Ok(serde_json::json!({
        "close_to_tray": enabled,
        // Either way 4DA keeps running in the tray: closing never quits it
        // (the helper windows and the exit guard, #501, keep the process).
        // Until 2026-11-22 the "off" message said "Window will quit on close".
        "message": if enabled {
            "The window stays loaded when closed; 4DA keeps running in the tray"
        } else {
            "The window is closed and reloads when reopened; 4DA keeps running in the tray"
        }
    }))
}

/// Set whether 4DA launches at system startup.
///
/// Returns the ACTUAL autostart state after the operation, not the requested
/// state. If OS registration fails (permissions, unsupported desktop, etc.),
/// the response includes `registration_failed: true` so the frontend can warn
/// the user instead of silently lying about the state.
///
/// Debug builds refuse to register — the debug binary is a console-subsystem
/// executable that expects a Vite dev server. Registering it for autostart
/// causes a broken boot loop (console window + "can't reach this page").
#[tauri::command]
pub async fn set_launch_at_startup(
    app: tauri::AppHandle,
    enabled: bool,
) -> Result<serde_json::Value> {
    use tauri_plugin_autostart::ManagerExt;

    // Guard: debug builds must never register for autostart.
    // The debug binary is PE console-subsystem (shows a black terminal window)
    // and expects a Vite dev server at localhost:4444 that won't exist at boot.
    #[cfg(debug_assertions)]
    if enabled {
        warn!(target: "4da::settings", "Autostart refused: debug builds cannot register for system startup");
        return Ok(serde_json::json!({
            "launch_at_startup": false,
            "registration_failed": true,
            "message": "Autostart is only available in production builds. Debug builds require a dev server that won't be running at system startup."
        }));
    }

    let autostart = app.autolaunch();

    // Attempt the OS-level registration
    let registration_failed = if enabled {
        autostart.enable().err()
    } else {
        autostart.disable().err()
    };

    if let Some(ref e) = registration_failed {
        warn!(target: "4da::settings", error = %e, enabled, "Autostart registration failed");
    }

    // Verify the actual state — trust the OS, not our request
    let actual_enabled = autostart.is_enabled().unwrap_or(false);

    // Persist the ACTUAL state, not the requested state
    {
        let mut settings = get_settings_manager().lock();
        let m = settings.get().monitoring.clone();
        settings
            .set_monitoring_config(settings::MonitoringConfig {
                launch_at_startup: Some(actual_enabled),
                ..m
            })
            .context("Failed to persist monitoring config")?;
    }

    info!(target: "4da::settings",
        requested = enabled,
        actual = actual_enabled,
        failed = registration_failed.is_some(),
        "Startup launch updated"
    );

    Ok(serde_json::json!({
        "launch_at_startup": actual_enabled,
        "registration_failed": registration_failed.is_some(),
        "message": if registration_failed.is_some() {
            "Failed to register autostart with the operating system. Check permissions or desktop environment support."
        } else if actual_enabled {
            "4DA will launch at system startup"
        } else {
            "4DA will not launch at system startup"
        }
    }))
}

/// Re-register an ENABLED launch-at-login entry so it carries the current
/// arguments. Call only when the entry reads as enabled.
///
/// Entries written before `--autostart` existed have no flag, so 4DA could
/// not tell a sign-in launch from a click and opened its window at every
/// sign-in. Registration is idempotent. An entry the person switched off (in
/// Settings, or in the operating system's own startup list) reads as not
/// enabled, so the caller never reaches this and their choice stands.
///
/// Debug builds never register (see `set_launch_at_startup`): the entry they
/// can see belongs to an installed release build and must keep pointing at it.
pub(crate) fn refresh_launch_at_startup_entry(app: &tauri::AppHandle) {
    #[cfg(debug_assertions)]
    let _ = app;

    #[cfg(not(debug_assertions))]
    {
        use tauri_plugin_autostart::ManagerExt;
        if let Err(e) = app.autolaunch().enable() {
            warn!(target: "4da::settings", error = %e, "Could not refresh the launch-at-login entry");
        }
    }
}

/// Get current autostart state.
#[tauri::command]
pub async fn get_launch_at_startup(app: tauri::AppHandle) -> Result<bool> {
    use tauri_plugin_autostart::ManagerExt;
    let autostart = app.autolaunch();
    Ok(autostart.is_enabled().unwrap_or(false))
}

// ============================================================================
// Morning Briefing Configuration
// ============================================================================

/// Set whether the morning intelligence briefing is enabled.
#[tauri::command]
pub async fn set_morning_briefing_enabled(enabled: bool) -> Result<serde_json::Value> {
    {
        let mut settings = get_settings_manager().lock();
        let m = settings.get().monitoring.clone();
        settings
            .set_monitoring_config(settings::MonitoringConfig {
                morning_briefing: Some(enabled),
                ..m
            })
            .context("Failed to persist monitoring config")?;
    }
    info!(target: "4da::settings", morning_briefing = enabled, "Morning briefing updated");
    Ok(serde_json::json!({
        "morning_briefing": enabled,
        "message": if enabled { "Morning briefing enabled" } else { "Morning briefing disabled" }
    }))
}

/// Get the current morning briefing configuration.
#[tauri::command]
pub async fn get_morning_briefing_config() -> Result<serde_json::Value> {
    let settings = get_settings_manager().lock();
    let m = &settings.get().monitoring;
    Ok(serde_json::json!({
        "enabled": m.morning_briefing.unwrap_or(true),
        "time": m.briefing_time.clone().unwrap_or_else(|| "08:00".to_string()),
    }))
}

/// Set the morning briefing time (HH:MM format).
#[tauri::command]
pub async fn set_briefing_time(time: String) -> Result<serde_json::Value> {
    // Validate HH:MM format
    let parts: Vec<&str> = time.split(':').collect();
    if parts.len() != 2 {
        return Err("Invalid time format — use HH:MM".into());
    }
    let hour = parts[0].parse::<u32>().map_err(|_| "Invalid hour")?;
    let minute = parts[1].parse::<u32>().map_err(|_| "Invalid minute")?;
    if hour > 23 || minute > 59 {
        return Err("Time out of range (00:00–23:59)".into());
    }
    let validated = format!("{hour:02}:{minute:02}");

    {
        let mut settings = get_settings_manager().lock();
        let m = settings.get().monitoring.clone();
        settings
            .set_monitoring_config(settings::MonitoringConfig {
                briefing_time: Some(validated.clone()),
                ..m
            })
            .context("Failed to persist monitoring config")?;
    }
    info!(target: "4da::settings", briefing_time = %validated, "Briefing time updated");
    Ok(serde_json::json!({
        "briefing_time": validated,
        "message": format!("Briefing time set to {}", validated)
    }))
}

/// Trigger the intelligence briefing window manually for testing/preview.
#[tauri::command]
pub async fn trigger_briefing_preview(app: tauri::AppHandle) -> Result<serde_json::Value> {
    use crate::monitoring_briefing::{
        BriefingItem, BriefingNotification, ChainSummary, KnowledgeGap,
    };

    let now = chrono::Local::now();
    let preview = BriefingNotification {
        title: format!("4DA Intelligence Briefing — {}", now.format("%d %b %Y")),
        items: vec![
            BriefingItem {
                title: "Critical RCE in SQLite 3.50 — affects all platforms".to_string(),
                source_type: "hackernews".to_string(),
                score: 0.95,
                signal_type: Some("security_alert".to_string()),
                url: Some("https://example.com/sqlite-cve".to_string()),
                item_id: Some(1),
                signal_priority: Some("critical".to_string()),
                description: Some(
                    "Patch SQLite immediately — your projects depend on it".to_string(),
                ),
                matched_deps: vec!["sqlite".to_string(), "rusqlite".to_string()],
                content_type: Some("security_advisory".to_string()),
                corroboration_count: 0,
                alt_sources: vec![],
                section: None,
                triage_reason: None,
                exposure: None,
            },
            BriefingItem {
                title: "Tauri 3.0 drops macOS 11 support — migration guide".to_string(),
                source_type: "github".to_string(),
                score: 0.82,
                signal_type: Some("breaking_change".to_string()),
                url: Some("https://example.com/tauri3".to_string()),
                item_id: Some(2),
                signal_priority: Some("alert".to_string()),
                description: Some("Review migration guide before upgrading".to_string()),
                matched_deps: vec!["tauri".to_string()],
                content_type: Some("release_note".to_string()),
                corroboration_count: 0,
                alt_sources: vec![],
                section: None,
                triage_reason: None,
                exposure: None,
            },
            BriefingItem {
                title: "Show HN: Rust testing framework 10x faster than cargo test".to_string(),
                source_type: "hackernews".to_string(),
                score: 0.71,
                signal_type: Some("tool_discovery".to_string()),
                url: None,
                item_id: Some(3),
                signal_priority: Some("advisory".to_string()),
                description: Some("Evaluate for your Rust workflow".to_string()),
                matched_deps: vec![],
                content_type: Some("show_and_tell".to_string()),
                corroboration_count: 0,
                alt_sources: vec![],
                section: None,
                triage_reason: None,
                exposure: None,
            },
        ],
        total_relevant: 3,
        ongoing_topics: vec!["WebAssembly".to_string(), "AI agents".to_string()],
        knowledge_gaps: vec![KnowledgeGap {
            topic: "React".to_string(),
            days_since_last: 12,
        }],
        escalating_chains: vec![ChainSummary {
            name: "SQLite security chain (3 events)".to_string(),
            phase: "escalating".to_string(),
            link_count: 3,
            action: "Review security implications for SQLite in your projects".to_string(),
            confidence: 0.87,
        }],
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

    crate::briefing_window::show_briefing(&app, &preview);

    info!(target: "4da::settings", "Briefing preview triggered");
    Ok(serde_json::json!({ "message": "Briefing preview shown" }))
}

#[cfg(test)]
mod tests {
    use crate::monitoring::{BatchedNotification, MonitoringState};
    use std::sync::atomic::Ordering;

    // ---- MonitoringState construction & defaults ----

    #[test]
    fn test_monitoring_state_default() {
        let state = MonitoringState::new();
        assert!(!state.is_enabled());
        assert_eq!(state.get_interval(), 1800); // 30 minutes default
        assert!(!state.is_checking.load(Ordering::Relaxed));
        assert_eq!(state.last_check.load(Ordering::Relaxed), 0);
        assert_eq!(state.last_relevant_count.load(Ordering::Relaxed), 0);
        assert_eq!(state.total_checks.load(Ordering::Relaxed), 0);
    }

    // ---- MonitoringState enable/disable ----

    #[test]
    fn test_monitoring_state_enable_disable() {
        let state = MonitoringState::new();
        assert!(!state.is_enabled());

        state.set_enabled(true);
        assert!(state.is_enabled());

        state.set_enabled(false);
        assert!(!state.is_enabled());
    }

    // ---- MonitoringState interval ----

    #[test]
    fn test_monitoring_state_set_interval() {
        let state = MonitoringState::new();
        state.set_interval(3600);
        assert_eq!(state.get_interval(), 3600);
    }

    #[test]
    fn test_monitoring_state_interval_clamped_low() {
        let state = MonitoringState::new();
        // set_interval clamps to [60, 86400]
        state.set_interval(10);
        assert_eq!(state.get_interval(), 60);
    }

    #[test]
    fn test_monitoring_state_interval_clamped_high() {
        let state = MonitoringState::new();
        state.set_interval(100_000);
        assert_eq!(state.get_interval(), 86400);
    }

    // ---- BatchedNotification construction ----

    #[test]
    fn test_batched_notification_construction() {
        let notification = BatchedNotification {
            title: "New Rust RFC".to_string(),
            source_type: "hackernews".to_string(),
            score: 0.85,
        };
        assert_eq!(notification.title, "New Rust RFC");
        assert_eq!(notification.source_type, "hackernews");
        assert!(notification.score > 0.8);
    }

    // ---- MonitoringState batched_items ----

    #[test]
    fn test_monitoring_state_batched_items() {
        let state = MonitoringState::new();
        {
            let mut items = state.batched_items.lock();
            assert!(items.is_empty());
            items.push(BatchedNotification {
                title: "Test".to_string(),
                source_type: "test".to_string(),
                score: 0.5,
            });
        }
        let items = state.batched_items.lock();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "Test");
    }

    // ---- Notification threshold validation logic ----

    #[test]
    fn test_notification_threshold_valid_values() {
        let valid = ["critical_only", "high_and_above", "all"];
        assert!(valid.contains(&"critical_only"));
        assert!(valid.contains(&"high_and_above"));
        assert!(valid.contains(&"all"));
        assert!(!valid.contains(&"invalid"));
        assert!(!valid.contains(&""));
    }

    // ---- Minutes clamping logic (from set_monitoring_interval) ----

    #[test]
    fn test_minutes_clamping() {
        // Mirrors the clamping logic in set_monitoring_interval
        let clamp = |m: u64| m.clamp(1, 1440);
        assert_eq!(clamp(0), 1);
        assert_eq!(clamp(1), 1);
        assert_eq!(clamp(30), 30);
        assert_eq!(clamp(1440), 1440);
        assert_eq!(clamp(9999), 1440);
    }
}
