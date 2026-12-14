// SPDX-License-Identifier: FSL-1.1-Apache-2.0
//! End-to-end proof of the real install path against Task Scheduler.
//!
//! `#[ignore]`: it registers a task on the machine it runs on, so CI and a
//! plain `cargo test --lib` never run it. Run it by hand after a change to
//! the definition or to `windows::install`:
//!
//! `cargo test --lib engine_scheduler::install_proof -- --ignored --nocapture`
//!
//! It only ever uses a throwaway task name, never `TASK_NAME`, and the task
//! points at an executable that does not exist. The repeat interval is twelve
//! hours and a time trigger does not fire for a start that has already
//! passed, so the earliest the task could run is twelve hours after a test
//! that takes seconds; the guard deletes it even when an assertion fails.

use super::windows;

const PREFIX: &str = "4DA-Throwaway-InstallProof-";
const INTERVAL_MINUTES: u64 = 12 * 60;

/// Deletes the throwaway task through the real uninstall, whatever happened.
struct Cleanup(String);

impl Drop for Cleanup {
    fn drop(&mut self) {
        let _ = windows::uninstall(&self.0);
    }
}

fn assert_registered_as_defined(name: &str, exe: &std::path::Path) {
    let status = windows::status(name);
    println!("status: {status:?}");
    assert!(status.installed, "the task is installed");
    assert_eq!(status.task_name, name);
    assert_eq!(status.interval_minutes, Some(INTERVAL_MINUTES));
    assert!(
        status.detail.contains(&exe.display().to_string())
            && status.detail.ends_with("--engine-once"),
        "Task To Run: {}",
        status.detail
    );

    let xml = windows::registered_xml(name).expect("schtasks /Query /XML");
    for line in xml.lines().filter(|l| !l.trim().is_empty()) {
        println!("registered: {line}");
    }
    for expected in [
        "<ExecutionTimeLimit>PT30M</ExecutionTimeLimit>",
        "<MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>",
        "<Interval>PT12H</Interval>",
        "<LogonType>InteractiveToken</LogonType>",
    ] {
        assert!(xml.contains(expected), "missing {expected}");
    }
    let registered = windows::registered_task(name).expect("parsed definition");
    assert_eq!(registered.time_limit.as_deref(), Some("PT30M"));
    assert!(registered.enabled);
}

#[test]
#[ignore = "registers and deletes a throwaway task in Windows Task Scheduler"]
fn the_real_install_path_registers_overwrites_and_removes_a_task() {
    let dir = tempfile::tempdir().expect("tempdir");
    // The directory exists (a debug build writes run-hidden.vbs beside the
    // exe); the executable itself does not, so nothing could really run.
    let exe = dir.path().join("fourda-does-not-exist.exe");
    let name = format!("{PREFIX}{}", uuid::Uuid::new_v4().simple());
    let cleanup = Cleanup(name.clone());
    println!("throwaway task: {name}");

    // (1) + (2): install through the real function, read back both ways.
    windows::install(&name, INTERVAL_MINUTES, &exe, "--engine-once").expect("first install");
    assert!(
        !windows::definition_file().exists(),
        "the definition file is removed after a successful registration"
    );
    assert_registered_as_defined(&name, &exe);

    // (3): the `/F` overwrite the start-up reconcile relies on.
    windows::install(&name, INTERVAL_MINUTES, &exe, "--engine-once")
        .expect("install over the existing task");
    assert_registered_as_defined(&name, &exe);

    // A registration Task Scheduler refuses also leaves no definition file.
    let refused = format!("{PREFIX}refused|*?");
    let _refused_cleanup = Cleanup(refused.clone());
    let err = windows::install(&refused, INTERVAL_MINUTES, &exe, "--engine-once")
        .expect_err("a task name with illegal characters is refused");
    println!("refused registration: {err}");
    assert!(
        !windows::definition_file().exists(),
        "the definition file is removed after a failed registration"
    );
    assert!(!windows::status(&refused).installed);

    // (4): remove through the real uninstall, and it is gone.
    drop(cleanup);
    let after = windows::status(&name);
    println!("after uninstall: {after:?}");
    assert!(!after.installed, "the throwaway task is deleted");
    assert!(windows::registered_xml(&name).is_none());
    windows::uninstall(&name).expect("uninstalling a missing task is still a success");
}
