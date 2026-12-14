// SPDX-License-Identifier: FSL-1.1-Apache-2.0
//! The task definition and the `schtasks /Query` parsing (see
//! `engine_scheduler_xml.rs`). The captured outputs below are what Windows 10
//! 19045 printed on 2026-12-15 for disabled throwaway tasks registered from
//! this definition.

use super::*;

const DEBUG_EXE: &str = r"D:\4DA\src-tauri\target\debug\fourda.exe";
const DEBUG_VBS: &str = r"D:\4DA\src-tauri\target\debug\run-hidden.vbs";
const RELEASE_EXE: &str = r"C:\Program Files\4DA\fourda.exe";
const START: &str = "2026-12-15T01:30:00";

fn release_xml(interval: u64) -> String {
    let action = task_action(Path::new(RELEASE_EXE), "--engine-once", None);
    task_xml(&action, interval, TASK_TIME_LIMIT_MINUTES, START)
}

/// `<tag>value</tag>` as written, for exactly one occurrence.
fn element<'a>(xml: &'a str, tag: &str) -> &'a str {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    assert_eq!(xml.matches(&open).count(), 1, "one <{tag}> in:\n{xml}");
    let (_, rest) = xml.split_once(&open).unwrap();
    rest.split_once(&close).unwrap().0
}

#[test]
fn the_definition_is_the_one_proven_on_a_throwaway_task() {
    let action = task_action(
        Path::new(DEBUG_EXE),
        "--engine-once",
        Some(Path::new(DEBUG_VBS)),
    );
    let expected = r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <Principals>
    <Principal id="Author">
      <LogonType>InteractiveToken</LogonType>
    </Principal>
  </Principals>
  <Settings>
    <DisallowStartIfOnBatteries>true</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>true</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT30M</ExecutionTimeLimit>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
  </Settings>
  <Triggers>
    <TimeTrigger>
      <StartBoundary>2026-12-15T01:30:00</StartBoundary>
      <Repetition>
        <Interval>PT10M</Interval>
      </Repetition>
    </TimeTrigger>
  </Triggers>
  <Actions Context="Author">
    <Exec>
      <Command>wscript.exe</Command>
      <Arguments>//B //Nologo &quot;D:\4DA\src-tauri\target\debug\run-hidden.vbs&quot; &quot;D:\4DA\src-tauri\target\debug\fourda.exe&quot; --engine-once</Arguments>
    </Exec>
  </Actions>
</Task>
"#;
    assert_eq!(task_xml(&action, 10, 30, START), expected);
}

#[test]
fn the_limit_is_thirty_minutes_and_a_second_instance_is_never_started() {
    let xml = release_xml(10);
    assert_eq!(TASK_TIME_LIMIT_MINUTES, 30);
    assert_eq!(element(&xml, "ExecutionTimeLimit"), "PT30M");
    assert_eq!(element(&xml, "MultipleInstancesPolicy"), "IgnoreNew");
}

#[test]
fn the_task_runs_as_the_logged_on_user_with_no_password_and_no_elevation() {
    let xml = release_xml(10);
    assert_eq!(element(&xml, "LogonType"), "InteractiveToken");
    for absent in [
        "<UserId>",
        "<RunLevel>",
        "Password",
        "<Hidden>",
        "<Enabled>",
    ] {
        assert!(
            !xml.contains(absent),
            "{absent} must not be written:\n{xml}"
        );
    }
}

#[test]
fn the_interval_repeats_without_an_end() {
    for (minutes, iso) in [(1, "PT1M"), (10, "PT10M"), (30, "PT30M"), (60, "PT1H")] {
        assert_eq!(element(&release_xml(minutes), "Interval"), iso);
    }
    assert_eq!(element(&release_xml(90), "Interval"), "PT1H30M");
    assert_eq!(element(&release_xml(0), "Interval"), "PT1M", "never zero");
    let xml = release_xml(10);
    assert!(!xml.contains("<Duration>") && !xml.contains("<EndBoundary>"));
}

#[test]
fn a_release_exe_under_program_files_is_quoted_and_runs_directly() {
    let xml = release_xml(30);
    assert_eq!(
        element(&xml, "Command"),
        r"&quot;C:\Program Files\4DA\fourda.exe&quot;"
    );
    assert_eq!(element(&xml, "Arguments"), "--engine-once");
}

#[test]
fn markup_characters_in_a_path_are_escaped() {
    let exe = Path::new(r"C:\Users\O'Neil & <Co>\4DA\fourda.exe");
    let vbs = Path::new(r"C:\Users\O'Neil & <Co>\4DA\run-hidden.vbs");
    let xml = task_xml(&task_action(exe, "--engine-once", Some(vbs)), 10, 30, START);
    let arguments = element(&xml, "Arguments");
    assert_eq!(
        arguments,
        "//B //Nologo &quot;C:\\Users\\O&apos;Neil &amp; &lt;Co&gt;\\4DA\\run-hidden.vbs&quot; \
         &quot;C:\\Users\\O&apos;Neil &amp; &lt;Co&gt;\\4DA\\fourda.exe&quot; --engine-once"
    );
    // Nothing but the five entities and the document's own tags.
    assert!(!arguments.contains('<') && !arguments.contains('"') && !arguments.contains('\''));
    assert_eq!(arguments.matches('&').count(), 12);

    let direct = task_xml(&task_action(exe, "--engine-once", None), 10, 30, START);
    assert_eq!(
        element(&direct, "Command"),
        r"&quot;C:\Users\O&apos;Neil &amp; &lt;Co&gt;\4DA\fourda.exe&quot;"
    );
}

#[test]
fn the_file_is_utf16_little_endian_with_a_byte_order_mark() {
    let bytes = utf16_le_with_bom("<T>é</T>");
    assert_eq!(&bytes[..2], &[0xFF, 0xFE]);
    assert_eq!(bytes.len(), 2 + 2 * 8);
    assert_eq!(&bytes[2..6], &[b'<', 0, b'T', 0]);
    assert_eq!(&bytes[8..10], &[0xE9, 0x00]);
}

// ---- reading a task back -------------------------------------------------

/// `schtasks /Query /V /FO LIST` for a task registered from this definition.
const QUERY_LIST: &str = r#"
Folder: \
HostName:                             HOST
TaskName:                             \4DA-Throwaway-XmlProof-A
Next Run Time:                        N/A
Status:                               Disabled
Logon Mode:                           Interactive only
Last Run Time:                        30/11/1999 12:00:00 AM
Last Result:                          267011
Author:                               N/A
Task To Run:                          wscript.exe //B //Nologo "C:\4da-wt\proof & test\run-hidden.vbs" "C:\4da-wt\proof & test\fourda.exe" --engine-once
Start In:                             N/A
Comment:                              N/A
Scheduled Task State:                 Disabled
Idle Time:                            Disabled
Power Management:                     Stop On Battery Mode, No Start On Batteries
Run As User:                          Administrator
Delete Task If Not Rescheduled:       Disabled
Stop Task If Runs X Hours and X Mins: 00:30:00
Schedule:                             Scheduling data is not available in this format.
Schedule Type:                        One Time Only, Minute
Start Time:                           1:30:00 AM
Start Date:                           15/12/2026
End Date:                             N/A
Days:                                 N/A
Months:                               N/A
Repeat: Every:                        0 Hour(s), 10 Minute(s)
Repeat: Until: Time:                  None
Repeat: Until: Duration:              Disabled
Repeat: Stop If Still Running:        Disabled
"#;

#[test]
fn status_reads_the_command_and_interval_of_a_task_created_from_xml() {
    assert_eq!(
        parse_field(QUERY_LIST, "Task To Run").as_deref(),
        Some(
            r#"wscript.exe //B //Nologo "C:\4da-wt\proof & test\run-hidden.vbs" "C:\4da-wt\proof & test\fourda.exe" --engine-once"#
        )
    );
    assert_eq!(parse_repeat_minutes(QUERY_LIST), Some(10));
}

#[test]
fn the_printed_command_is_the_one_the_definition_was_built_from() {
    let exe = Path::new(r"C:\4da-wt\proof & test\fourda.exe");
    let vbs = Path::new(r"C:\4da-wt\proof & test\run-hidden.vbs");
    let action = task_action(exe, "--engine-once", Some(vbs));
    assert_eq!(
        parse_field(QUERY_LIST, "Task To Run"),
        Some(action.task_to_run())
    );
    // Captured for the release shape: `"C:\Program Files\4DA\fourda.exe" --engine-once`.
    let release = task_action(Path::new(RELEASE_EXE), "--engine-once", None);
    assert_eq!(
        release.task_to_run(),
        r#""C:\Program Files\4DA\fourda.exe" --engine-once"#
    );
}

#[test]
fn hours_and_minutes_of_a_repeat_interval_add_up() {
    let line = "Repeat: Every:                        1 Hour(s), 30 Minute(s)";
    assert_eq!(parse_repeat_minutes(line), Some(90));
    assert_eq!(parse_repeat_minutes("Repeat: Every:    Disabled"), None);
    assert_eq!(parse_repeat_minutes("no such line"), None);
}

/// `schtasks /Query /XML` for the same task (Task Scheduler adds the URI, the
/// user's SID and its idle defaults).
const QUERY_XML: &str = r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <URI>\4DA Background Refresh</URI>
  </RegistrationInfo>
  <Principals>
    <Principal id="Author">
      <UserId>S-1-5-21-1-2-3-500</UserId>
      <LogonType>InteractiveToken</LogonType>
    </Principal>
  </Principals>
  <Settings>
    <DisallowStartIfOnBatteries>true</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>true</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT30M</ExecutionTimeLimit>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <IdleSettings>
      <StopOnIdleEnd>true</StopOnIdleEnd>
      <RestartOnIdle>false</RestartOnIdle>
    </IdleSettings>
  </Settings>
  <Triggers>
    <TimeTrigger>
      <StartBoundary>2026-12-15T01:30:00</StartBoundary>
      <Repetition>
        <Interval>PT10M</Interval>
      </Repetition>
    </TimeTrigger>
  </Triggers>
  <Actions Context="Author">
    <Exec>
      <Command>wscript.exe</Command>
      <Arguments>//B --engine-once</Arguments>
    </Exec>
  </Actions>
</Task>
"#;

fn legacy_xml() -> String {
    // Task Scheduler leaves its 72-hour default out of the export.
    QUERY_XML.replace("    <ExecutionTimeLimit>PT30M</ExecutionTimeLimit>\n", "")
}

#[test]
fn a_registered_task_reports_its_limit_or_the_absence_of_one() {
    assert_eq!(
        parse_registered_task(QUERY_XML),
        Some(RegisteredTask {
            time_limit: Some("PT30M".to_string()),
            enabled: true,
        })
    );
    assert_eq!(
        parse_registered_task(&legacy_xml()),
        Some(RegisteredTask {
            time_limit: None,
            enabled: true,
        })
    );
    let disabled = legacy_xml().replace("<Settings>", "<Settings>\n    <Enabled>false</Enabled>");
    assert_eq!(
        parse_registered_task(&disabled).map(|t| t.enabled),
        Some(false)
    );
    assert_eq!(
        parse_registered_task("ERROR: The system cannot find the file specified."),
        None
    );
}

// ---- the start-up limit reconcile ----------------------------------------

const DEBUG_TASK: &str = r#"wscript.exe //B //Nologo "D:\4DA\src-tauri\target\debug\run-hidden.vbs" "D:\4DA\src-tauri\target\debug\fourda.exe" --engine-once"#;

fn legacy() -> RegisteredTask {
    RegisteredTask {
        time_limit: None,
        enabled: true,
    }
}

#[test]
fn an_own_task_with_the_default_limit_is_registered_again_unchanged() {
    assert_eq!(
        plan_limit_reconcile(Path::new(DEBUG_EXE), DEBUG_TASK, Some(10), &legacy()),
        LimitReconcile::Reinstall {
            interval_minutes: 10,
            headless_arg: "--engine-once",
        }
    );
    let explicit_default = RegisteredTask {
        time_limit: Some("PT72H".to_string()),
        enabled: true,
    };
    assert!(matches!(
        plan_limit_reconcile(
            Path::new(DEBUG_EXE),
            DEBUG_TASK,
            Some(10),
            &explicit_default
        ),
        LimitReconcile::Reinstall { .. }
    ));
    let engine_binary = r#""C:\Program Files\4DA\fourda-engine.exe" --once"#;
    assert_eq!(
        plan_limit_reconcile(
            Path::new(r"c:\program files\4da\FOURDA-ENGINE.EXE"),
            engine_binary,
            Some(30),
            &legacy()
        ),
        LimitReconcile::Reinstall {
            interval_minutes: 30,
            headless_arg: "--once",
        }
    );
}

#[test]
fn a_task_that_is_limited_disabled_foreign_or_unreadable_is_left_alone() {
    let exe = Path::new(DEBUG_EXE);
    let leave = |task_run: &str, interval: Option<u64>, registered: &RegisteredTask| {
        matches!(
            plan_limit_reconcile(exe, task_run, interval, registered),
            LimitReconcile::Leave(_)
        )
    };
    for limit in ["PT30M", "PT2H", "PT0S"] {
        let limited = RegisteredTask {
            time_limit: Some(limit.to_string()),
            enabled: true,
        };
        assert!(leave(DEBUG_TASK, Some(10), &limited), "{limit}");
    }
    let disabled = RegisteredTask {
        time_limit: None,
        enabled: false,
    };
    assert!(leave(DEBUG_TASK, Some(10), &disabled));
    let worktree = DEBUG_TASK.replace(
        r"D:\4DA\src-tauri",
        r"D:\4DA\.claude\worktrees\wt\src-tauri",
    );
    assert!(
        leave(&worktree, Some(10), &legacy()),
        "another binary's task"
    );
    assert!(leave(DEBUG_TASK, None, &legacy()), "interval not read");
    let other_flag = DEBUG_TASK.replace("--engine-once", "--engine-daemon");
    assert!(leave(&other_flag, Some(10), &legacy()));
    assert!(leave("Task installed.", Some(10), &legacy()));
}
