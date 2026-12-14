// SPDX-License-Identifier: FSL-1.1-Apache-2.0
//! Background-refresh OS task management.
//!
//! Installs (or removes) an operating-system scheduled task that runs the shipped binary in headless
//! mode (`fourda --engine-once`) on an interval, so the SQLite database stays fresh for the MCP
//! server even when the GUI is never opened. The scheduled task itself is the source of truth for
//! "is background refresh enabled" — there is no mirrored setting to drift out of sync.
//!
//! Windows is implemented via `schtasks`. macOS (launchd) and Linux (systemd-user timers) return an
//! honest "not yet supported" error rather than pretending to succeed — the doctrine is never to
//! claim an action the system can't stand behind.
//!
//! The task is registered from an XML definition (`engine_scheduler_xml`) so that it carries a
//! run-time limit: Task Scheduler ends a run that outlives [`TASK_TIME_LIMIT_MINUTES`].

use std::path::Path;

use serde::Serialize;

#[path = "engine_scheduler_xml.rs"]
mod xml;

pub(crate) use xml::TASK_TIME_LIMIT_MINUTES;

/// The scheduled-task name, shared by install/uninstall/status so they refer to the same task.
pub(crate) const TASK_NAME: &str = "4DA Background Refresh";

/// Default refresh cadence when the caller does not specify one.
pub(crate) const DEFAULT_INTERVAL_MINUTES: u64 = 30;

/// Reported state of the background-refresh task. Serialized to the frontend by the Tauri commands.
#[derive(Debug, Clone, Serialize)]
pub struct SchedulerStatus {
    /// Whether the scheduled task currently exists.
    pub installed: bool,
    /// Whether this platform supports background-refresh scheduling at all.
    pub supported: bool,
    /// `windows` | `macos` | `linux` | other.
    pub platform: String,
    /// The scheduled-task name.
    pub task_name: String,
    /// Configured interval in minutes, if it could be determined.
    pub interval_minutes: Option<u64>,
    /// Human-readable detail (the task command, or why it's unsupported).
    pub detail: String,
}

impl SchedulerStatus {
    /// Used only on platforms without a scheduler implementation (macOS/Linux); on Windows the
    /// `schtasks` path never constructs an "unsupported" status, so cfg it out there to stay warning-clean.
    #[cfg(not(target_os = "windows"))]
    fn unsupported(platform: &str) -> Self {
        Self {
            installed: false,
            supported: false,
            platform: platform.to_string(),
            task_name: TASK_NAME.to_string(),
            interval_minutes: None,
            detail: format!(
                "Background-refresh scheduling is not yet implemented on {platform}. \
                 Run `fourda --engine-once` from a {platform} scheduler (cron/launchd/systemd) manually."
            ),
        }
    }
}

// ============================================================================
// Public API (platform-dispatched)
// ============================================================================

/// Install/replace the background-refresh task to run `<exe> <headless_arg>` every `interval_minutes`.
pub fn install(
    interval_minutes: u64,
    exe: &Path,
    headless_arg: &str,
) -> Result<SchedulerStatus, String> {
    let interval = interval_minutes.max(1);
    #[cfg(target_os = "windows")]
    {
        let existing = status();
        check_install(
            exe,
            existing.installed.then_some(existing.detail.as_str()),
            std::env::var("FOURDA_DATA_DIR").ok().as_deref(),
            cfg!(debug_assertions),
        )?;
        windows::install(TASK_NAME, interval, exe, headless_arg)?;
        Ok(status())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (interval, exe, headless_arg);
        Err(status().detail)
    }
}

/// Refuse an install whose scheduled refresh would feed a different database than the one the
/// installing instance is showing. There is one task per user, so an install also re-points every
/// refresh on the machine.
///
/// - A `FOURDA_DATA_DIR` override cannot travel with the task (schtasks runs the bare binary), so the
///   task would refresh the binary's default data dir while the user watches the override's.
/// - A debug build never re-points an existing task at itself: dev builds live in throwaway worktrees
///   with their own `data/`. On 2026-09-24 a worktree dev app did exactly this, and the live corpus
///   went unrefreshed for hours while a fresh 26 MB worktree database took every run.
///
/// `existing_task_run` is the installed task's "Task To Run" (None when no task is installed).
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn check_install(
    exe: &Path,
    existing_task_run: Option<&str>,
    data_dir_override: Option<&str>,
    is_debug: bool,
) -> Result<(), String> {
    if let Some(dir) = data_dir_override.map(str::trim).filter(|d| !d.is_empty()) {
        return Err(format!(
            "Background refresh was not changed: this instance uses FOURDA_DATA_DIR={dir}, which a \
             scheduled task cannot carry, so it would refresh a different database than this one."
        ));
    }
    if let Some(task_run) = existing_task_run {
        let exe_str = exe.display().to_string().to_lowercase();
        let same_exe = task_run.to_lowercase().contains(&exe_str);
        if is_debug && !same_exe {
            return Err(format!(
                "Background refresh was not changed: the installed task runs {task_run}. A \
                 development build does not re-point it at {}.",
                exe.display()
            ));
        }
    }
    Ok(())
}

/// Hidden-launch host written next to a debug exe: `wscript.exe` is GUI-subsystem (owns no
/// console) and `Run(cmd, 0, True)` starts the child with SW_HIDE, waiting so the task sees its
/// exit code.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
const RUN_HIDDEN_VBS: &str =
    "' Written by 4DA engine_scheduler: run a console exe with no visible window.\r\n\
Dim args, cmd, i\r\n\
Set args = WScript.Arguments\r\n\
If args.Count < 1 Then WScript.Quit 2\r\n\
For i = 0 To args.Count - 1\r\n\
  cmd = cmd & \"\"\"\" & Replace(args(i), \"\"\"\", \"\"\"\"\"\") & \"\"\" \"\r\n\
Next\r\n\
WScript.Quit CreateObject(\"WScript.Shell\").Run(Trim(cmd), 0, True)\r\n";

/// Remove the background-refresh task. Succeeds (idempotently) if it does not exist.
pub fn uninstall() -> Result<SchedulerStatus, String> {
    #[cfg(target_os = "windows")]
    {
        windows::uninstall(TASK_NAME)?;
        Ok(status())
    }
    #[cfg(not(target_os = "windows"))]
    {
        Err(status().detail)
    }
}

/// Report whether the task exists and, best-effort, its interval.
pub fn status() -> SchedulerStatus {
    #[cfg(target_os = "windows")]
    {
        windows::status(TASK_NAME)
    }
    #[cfg(target_os = "macos")]
    {
        SchedulerStatus::unsupported("macos")
    }
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        SchedulerStatus::unsupported("linux")
    }
}

// ============================================================================
// Tauri commands — the settings-UI background-refresh toggle (MonitoringSection.tsx)
// ============================================================================

/// Enable background refresh: install a scheduled task running the shipped binary `--engine-once`
/// every `interval_minutes` (default 30). Returns the resulting status.
#[tauri::command]
pub async fn install_background_refresh(
    interval_minutes: Option<u64>,
) -> Result<SchedulerStatus, String> {
    crate::ipc_blocking::off_ui_thread("install_background_refresh", move || {
        install_background_refresh_blocking(interval_minutes)
    })
    .await
}

fn install_background_refresh_blocking(
    interval_minutes: Option<u64>,
) -> Result<SchedulerStatus, String> {
    let exe = std::env::current_exe()
        .map_err(|e| format!("Could not resolve the 4DA executable path: {e}"))?;
    install(
        interval_minutes.unwrap_or(DEFAULT_INTERVAL_MINUTES),
        &exe,
        "--engine-once",
    )
}

/// Disable background refresh: remove the scheduled task.
#[tauri::command]
pub async fn uninstall_background_refresh() -> Result<SchedulerStatus, String> {
    crate::ipc_blocking::off_ui_thread("uninstall_background_refresh", move || {
        uninstall_background_refresh_blocking()
    })
    .await
}

fn uninstall_background_refresh_blocking() -> Result<SchedulerStatus, String> {
    uninstall()
}

/// Current background-refresh status (installed? interval? platform support?).
#[tauri::command]
pub async fn background_refresh_status() -> std::result::Result<SchedulerStatus, String> {
    crate::ipc_blocking::off_ui_thread_infallible("background_refresh_status", move || {
        background_refresh_status_blocking()
    })
    .await
}

fn background_refresh_status_blocking() -> SchedulerStatus {
    status()
}

/// Give a task that an older build of this executable registered the current run-time limit.
///
/// Older builds registered with `schtasks /Create /SC MINUTE`, which leaves Task Scheduler's
/// 72-hour default. Called once per desktop-app start, off the UI thread. It goes through
/// [`install`], so every guard in [`check_install`] holds: a debug build never re-points another
/// binary's task, and an instance under `FOURDA_DATA_DIR` changes nothing. Whatever it cannot
/// read back with certainty it leaves alone (`xml::plan_limit_reconcile`).
pub(crate) fn reconcile_time_limit() {
    #[cfg(target_os = "windows")]
    {
        let Some(registered) = windows::registered_task(TASK_NAME) else {
            return;
        };
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        let existing = status();
        let plan = xml::plan_limit_reconcile(
            &exe,
            &existing.detail,
            existing.interval_minutes,
            &registered,
        );
        match plan {
            xml::LimitReconcile::Leave(why) => {
                tracing::debug!(target: "4da::scheduler", why, "Background-refresh task left as it is");
            }
            xml::LimitReconcile::Reinstall {
                interval_minutes,
                headless_arg,
            } => match install(interval_minutes, &exe, headless_arg) {
                Ok(_) => tracing::info!(
                    target: "4da::scheduler",
                    interval_minutes,
                    limit_minutes = TASK_TIME_LIMIT_MINUTES,
                    "Background-refresh task registered again with a run-time limit (it had the 72-hour default)"
                ),
                Err(e) => tracing::info!(
                    target: "4da::scheduler",
                    reason = %e,
                    "Background-refresh task keeps its 72-hour run-time limit"
                ),
            },
        }
    }
}

// ============================================================================
// Windows implementation (schtasks)
// ============================================================================

#[cfg(target_os = "windows")]
mod windows {
    use super::xml::{self, RegisteredTask};
    use super::{SchedulerStatus, RUN_HIDDEN_VBS, TASK_TIME_LIMIT_MINUTES};
    use std::os::windows::process::CommandExt;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    /// Spawn schtasks with no console window. fourda.exe is a GUI-subsystem binary, so a
    /// console-subsystem child spawned without this flag makes Windows allocate a fresh console —
    /// a black window flashes on the user's desktop every time we install/uninstall/query the task.
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    /// `schtasks /Create /XML` — registers the definition from `xml::task_xml`: the quoted exe +
    /// headless arg, repeated every N minutes, ended after [`TASK_TIME_LIMIT_MINUTES`]; `/F`
    /// overwrites an existing task. Runs in the user context when logged on (no admin, no stored
    /// password), which is correct for refreshing the user's local database.
    ///
    /// Every function here takes the task name: production passes `TASK_NAME`, and the
    /// end-to-end test registers a throwaway name so it never touches the real task.
    pub(super) fn install(
        task_name: &str,
        interval_minutes: u64,
        exe: &Path,
        headless_arg: &str,
    ) -> Result<(), String> {
        // A debug (console-subsystem) exe runs through a hidden wscript host written beside it.
        let hidden_host = if cfg!(debug_assertions) {
            let vbs = exe.with_file_name("run-hidden.vbs");
            std::fs::write(&vbs, RUN_HIDDEN_VBS)
                .map_err(|e| format!("Could not write {}: {e}", vbs.display()))?;
            Some(vbs)
        } else {
            None
        };
        let action = xml::task_action(exe, headless_arg, hidden_host.as_deref());
        // Repetition counts from now, as `/SC MINUTE` did.
        let start = chrono::Local::now().format("%Y-%m-%dT%H:%M:00").to_string();
        let definition = xml::task_xml(&action, interval_minutes, TASK_TIME_LIMIT_MINUTES, &start);
        let file = definition_file();
        std::fs::write(&file, xml::utf16_le_with_bom(&definition))
            .map_err(|e| format!("Could not write {}: {e}", file.display()))?;
        let output = Command::new("schtasks")
            .args(["/Create", "/F", "/TN", task_name, "/XML"])
            .arg(&file)
            .creation_flags(CREATE_NO_WINDOW)
            .output();
        // Removed before the result is looked at, so a refused registration leaves none behind.
        let _ = std::fs::remove_file(&file);
        let output = output.map_err(|e| format!("Failed to run schtasks: {e}"))?;
        if output.status.success() {
            Ok(())
        } else {
            Err(format!(
                "schtasks /Create failed (exit {:?}): {}{}",
                output.status.code(),
                String::from_utf8_lossy(&output.stdout).trim(),
                String::from_utf8_lossy(&output.stderr).trim(),
            ))
        }
    }

    /// Where the definition is written for the moment `schtasks` reads it.
    pub(super) fn definition_file() -> PathBuf {
        std::env::temp_dir().join(format!("4da-background-refresh-{}.xml", std::process::id()))
    }

    /// `schtasks /Delete /F`. Treats "task does not exist" as success (idempotent disable).
    pub(super) fn uninstall(task_name: &str) -> Result<(), String> {
        let output = Command::new("schtasks")
            .args(["/Delete", "/F", "/TN", task_name])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("Failed to run schtasks: {e}"))?;
        if output.status.success() {
            return Ok(());
        }
        let stderr = String::from_utf8_lossy(&output.stderr);
        // ERROR: The specified task name ... does not exist — already disabled, treat as success.
        if stderr.contains("does not exist") || stderr.contains("cannot find") {
            return Ok(());
        }
        Err(format!(
            "schtasks /Delete failed (exit {:?}): {}",
            output.status.code(),
            stderr.trim(),
        ))
    }

    /// `schtasks /Query /V /FO LIST` — exit 0 means the task exists; parse the repeat interval and
    /// task-to-run from the verbose listing where available (field names are locale-sensitive, so
    /// parsing is best-effort and never fatal).
    pub(super) fn status(task_name: &str) -> SchedulerStatus {
        let output = Command::new("schtasks")
            .args(["/Query", "/TN", task_name, "/V", "/FO", "LIST"])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
        match output {
            Ok(out) if out.status.success() => {
                let text = String::from_utf8_lossy(&out.stdout);
                SchedulerStatus {
                    installed: true,
                    supported: true,
                    platform: "windows".to_string(),
                    task_name: task_name.to_string(),
                    interval_minutes: xml::parse_repeat_minutes(&text),
                    detail: xml::parse_field(&text, "Task To Run")
                        .unwrap_or_else(|| "Task installed.".to_string()),
                }
            }
            _ => SchedulerStatus {
                installed: false,
                supported: true,
                platform: "windows".to_string(),
                task_name: task_name.to_string(),
                interval_minutes: None,
                detail: "No background-refresh task is installed.".to_string(),
            },
        }
    }

    /// The installed task's own definition (`schtasks /Query /XML`); `None` when no task is
    /// installed or the definition could not be read.
    pub(super) fn registered_task(task_name: &str) -> Option<RegisteredTask> {
        xml::parse_registered_task(&registered_xml(task_name)?)
    }

    /// `schtasks /Query /XML` as printed; `None` when the query fails.
    pub(super) fn registered_xml(task_name: &str) -> Option<String> {
        let output = Command::new("schtasks")
            .args(["/Query", "/TN", task_name, "/XML"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .ok()?;
        output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
    }
}

#[cfg(all(test, target_os = "windows"))]
#[path = "engine_scheduler_install_proof.rs"]
mod install_proof;

#[cfg(test)]
mod tests {
    use super::check_install;
    use super::xml::task_action;
    use std::path::Path;

    const MAIN: &str = r"D:\4DA\src-tauri\target\debug\fourda.exe";
    const WORKTREE: &str = r"D:\4DA\.claude\worktrees\wt\src-tauri\target\debug\fourda.exe";
    const MAIN_TASK: &str = r#""D:\4DA\src-tauri\target\debug\fourda.exe" --engine-once"#;

    #[test]
    fn a_data_dir_override_blocks_the_install() {
        let err = check_install(Path::new(MAIN), None, Some(r"D:\4DA\data"), false).unwrap_err();
        assert!(err.contains("FOURDA_DATA_DIR"), "{err}");
    }

    #[test]
    fn a_blank_override_is_no_override() {
        assert!(check_install(Path::new(MAIN), None, Some("  "), true).is_ok());
    }

    #[test]
    fn a_debug_build_does_not_repoint_another_binarys_task() {
        let err = check_install(Path::new(WORKTREE), Some(MAIN_TASK), None, true).unwrap_err();
        assert!(err.contains("does not re-point"), "{err}");
    }

    #[test]
    fn a_debug_build_may_reinstall_its_own_task_case_insensitively() {
        let task = MAIN_TASK.to_uppercase();
        assert!(check_install(Path::new(MAIN), Some(&task), None, true).is_ok());
    }

    #[test]
    fn a_debug_build_may_install_when_no_task_exists() {
        assert!(check_install(Path::new(WORKTREE), None, None, true).is_ok());
    }

    #[test]
    fn a_release_build_may_move_the_task_to_a_new_install_location() {
        assert!(check_install(Path::new(WORKTREE), Some(MAIN_TASK), None, false).is_ok());
    }

    #[test]
    fn a_release_exe_runs_directly() {
        assert_eq!(
            task_action(Path::new(MAIN), "--engine-once", None).task_to_run(),
            MAIN_TASK
        );
    }

    #[test]
    fn a_debug_exe_runs_through_the_hidden_host() {
        let vbs = Path::new(r"D:\4DA\src-tauri\target\debug\run-hidden.vbs");
        let task = task_action(Path::new(MAIN), "--engine-once", Some(vbs)).task_to_run();
        assert_eq!(
            task,
            r#"wscript.exe //B //Nologo "D:\4DA\src-tauri\target\debug\run-hidden.vbs" "D:\4DA\src-tauri\target\debug\fourda.exe" --engine-once"#
        );
    }

    #[test]
    fn a_wrapped_task_still_counts_as_the_same_exe() {
        let vbs = Path::new(r"D:\4DA\src-tauri\target\debug\run-hidden.vbs");
        let task = task_action(Path::new(MAIN), "--engine-once", Some(vbs)).task_to_run();
        assert!(check_install(Path::new(MAIN), Some(&task), None, true).is_ok());
        assert!(check_install(Path::new(WORKTREE), Some(&task), None, true).is_err());
    }
}
