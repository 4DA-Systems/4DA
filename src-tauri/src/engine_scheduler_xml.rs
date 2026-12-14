// SPDX-License-Identifier: FSL-1.1-Apache-2.0
//! The background-refresh task as a Task Scheduler XML definition, and the
//! parsing of what `schtasks /Query` prints back. Pure text in, text out, so
//! every platform compiles and tests it; only Windows registers the result.
//!
//! `schtasks /Create /SC MINUTE` has no flag for the run-time limit and leaves
//! Task Scheduler's default of 72 hours. With `MultipleInstancesPolicy`
//! `IgnoreNew`, one stuck run then refuses every later one for up to three
//! days (2026-12-14: a suspended, disk-starved run held the task for about six
//! hours; every 10-minute start in between ended 0x800710E0). The definition
//! below is what `schtasks /Create /SC MINUTE /MO N` registers, plus
//! `ExecutionTimeLimit`. Proven on Windows 10 19045 by registering it as a
//! disabled throwaway task and reading it back (2026-12-15).

use std::path::Path;

/// Task Scheduler ends a run that is still alive after this long. Above the
/// engine's own soft deadline (`headless_budget::ENGINE_ONCE_BUDGET`), which
/// is the limit a healthy run obeys; this one is for a run that cannot.
pub(crate) const TASK_TIME_LIMIT_MINUTES: u64 = 30;

/// The task's `<Exec>`: Task Scheduler takes the program and its arguments
/// apart, where `schtasks /TR` took one string and split it itself.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(super) struct TaskAction {
    pub command: String,
    pub arguments: String,
}

impl TaskAction {
    /// What `schtasks /Query` prints as "Task To Run" for this action.
    #[cfg(test)]
    pub(super) fn task_to_run(&self) -> String {
        format!("{} {}", self.command, self.arguments)
    }
}

/// The scheduled task's action.
///
/// Release `fourda.exe` is GUI-subsystem, so it runs directly. A debug build is console-subsystem:
/// launched straight from Task Scheduler, conhost paints its console before `main` can hide it. The
/// large debug binary loading from a busy disk kept that black window up for 25+ seconds, every 30
/// minutes, over whatever the user was doing (Screenshot_3822, 2026-09-25). So a debug build goes
/// through the `hidden_host` script and no window is ever created.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(super) fn task_action(
    exe: &Path,
    headless_arg: &str,
    hidden_host: Option<&Path>,
) -> TaskAction {
    match hidden_host {
        Some(vbs) => TaskAction {
            command: "wscript.exe".to_string(),
            arguments: format!(
                "//B //Nologo \"{}\" \"{}\" {}",
                vbs.display(),
                exe.display(),
                headless_arg
            ),
        },
        // Quoted, as `schtasks /TR` stored it: the path may hold spaces.
        None => TaskAction {
            command: format!("\"{}\"", exe.display()),
            arguments: headless_arg.to_string(),
        },
    }
}

/// The task definition. Runs as the registering user when logged on (no
/// stored password, least privilege), repeats every `interval_minutes` with no
/// end, never starts a second instance, and is ended after `limit_minutes`.
/// `start_boundary` is local time, `YYYY-MM-DDTHH:MM:SS`.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(super) fn task_xml(
    action: &TaskAction,
    interval_minutes: u64,
    limit_minutes: u64,
    start_boundary: &str,
) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <Principals>
    <Principal id="Author">
      <LogonType>InteractiveToken</LogonType>
    </Principal>
  </Principals>
  <Settings>
    <DisallowStartIfOnBatteries>true</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>true</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>{limit}</ExecutionTimeLimit>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
  </Settings>
  <Triggers>
    <TimeTrigger>
      <StartBoundary>{start}</StartBoundary>
      <Repetition>
        <Interval>{interval}</Interval>
      </Repetition>
    </TimeTrigger>
  </Triggers>
  <Actions Context="Author">
    <Exec>
      <Command>{command}</Command>
      <Arguments>{arguments}</Arguments>
    </Exec>
  </Actions>
</Task>
"#,
        limit = iso_minutes(limit_minutes),
        start = xml_escape(start_boundary),
        interval = iso_minutes(interval_minutes.max(1)),
        command = xml_escape(&action.command),
        arguments = xml_escape(&action.arguments),
    )
}

/// The bytes of the definition file: `schtasks /Create /XML` is given UTF-16
/// little-endian with a byte-order mark, the form it writes itself.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(super) fn utf16_le_with_bom(text: &str) -> Vec<u8> {
    let mut bytes = vec![0xFF, 0xFE];
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    bytes
}

fn xml_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            other => out.push(other),
        }
    }
    out
}

/// Minutes as an XML duration: `PT30M`, `PT1H30M`, `PT2H`.
fn iso_minutes(minutes: u64) -> String {
    match (minutes / 60, minutes % 60) {
        (0, m) => format!("PT{m}M"),
        (h, 0) => format!("PT{h}H"),
        (h, m) => format!("PT{h}H{m}M"),
    }
}

/// Extract the value of a `Field:  value` line from `schtasks /FO LIST` output.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(super) fn parse_field(text: &str, field: &str) -> Option<String> {
    text.lines()
        .find(|l| l.trim_start().starts_with(field))
        .and_then(|l| l.split_once(':'))
        .map(|(_, v)| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

/// Best-effort parse of the "Repeat: Every:" interval (e.g. "0 Hour(s), 30 Minute(s)") to minutes.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(super) fn parse_repeat_minutes(text: &str) -> Option<u64> {
    let line = text
        .lines()
        .find(|l| l.contains("Repeat: Every:") || l.trim_start().starts_with("Repeat: Every"))?;
    let mut minutes = 0u64;
    let lower = line.to_lowercase();
    for (idx, tok) in lower.split_whitespace().enumerate() {
        if let Ok(n) = tok.parse::<u64>() {
            let rest = lower.split_whitespace().nth(idx + 1).unwrap_or("");
            if rest.starts_with("hour") {
                minutes += n * 60;
            } else if rest.starts_with("minute") {
                minutes += n;
            }
        }
    }
    (minutes > 0).then_some(minutes)
}

/// What a registered task's own definition (`schtasks /Query /XML`) says
/// about the two things the limit reconcile needs.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(super) struct RegisteredTask {
    /// `ExecutionTimeLimit` as written. `None` means the element is absent,
    /// which is how Task Scheduler exports its 72-hour default.
    pub time_limit: Option<String>,
    /// False when the task or any of its triggers is switched off.
    pub enabled: bool,
}

/// `None` when the text is not a task definition at all.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(super) fn parse_registered_task(xml: &str) -> Option<RegisteredTask> {
    if !xml.contains("<Task") || !xml.contains("</Task>") {
        return None;
    }
    let time_limit = xml
        .split_once("<ExecutionTimeLimit>")
        .and_then(|(_, rest)| rest.split_once("</ExecutionTimeLimit>"))
        .map(|(value, _)| value.trim().to_string());
    Some(RegisteredTask {
        time_limit,
        enabled: !xml.contains("<Enabled>false</Enabled>"),
    })
}

/// The flag a task's "Task To Run" passes to the binary, when it is one of
/// ours: `--engine-once` (`fourda`) or `--once` (`fourda-engine`).
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(super) fn headless_arg_of(task_run: &str) -> Option<&'static str> {
    let last = task_run.split_whitespace().next_back()?;
    ["--engine-once", "--once"].into_iter().find(|a| *a == last)
}

/// What to do about an installed task's run-time limit at start-up.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(super) enum LimitReconcile {
    /// Register it again, unchanged except for the limit.
    Reinstall {
        interval_minutes: u64,
        headless_arg: &'static str,
    },
    /// Leave it alone, and why.
    Leave(&'static str),
}

/// Pure policy: an installed task gets the current limit only when this same
/// executable owns it, it still carries the 72-hour default an older build
/// left, and everything needed to register it again unchanged was read back.
/// A limit someone set by hand, a disabled task and another binary's task are
/// never touched.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(super) fn plan_limit_reconcile(
    exe: &Path,
    task_run: &str,
    interval_minutes: Option<u64>,
    registered: &RegisteredTask,
) -> LimitReconcile {
    let default_limit = registered
        .time_limit
        .as_deref()
        .is_none_or(|limit| limit == "PT72H");
    if !default_limit {
        return LimitReconcile::Leave("the task already has a run-time limit of its own");
    }
    if !registered.enabled {
        return LimitReconcile::Leave("the task is switched off");
    }
    let exe_str = exe.display().to_string().to_lowercase();
    if !task_run.to_lowercase().contains(&exe_str) {
        return LimitReconcile::Leave("the task runs a different executable");
    }
    let Some(headless_arg) = headless_arg_of(task_run) else {
        return LimitReconcile::Leave("the task's command line is not one this build writes");
    };
    let Some(interval_minutes) = interval_minutes else {
        return LimitReconcile::Leave("the task's repeat interval could not be read");
    };
    LimitReconcile::Reinstall {
        interval_minutes,
        headless_arg,
    }
}

#[cfg(test)]
#[path = "engine_scheduler_xml_tests.rs"]
mod tests;
