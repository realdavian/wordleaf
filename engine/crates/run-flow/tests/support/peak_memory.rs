//! The most memory a run of the tool held, in bytes. Each system tells it in its own way, and none of these
//! ways needs unsafe code:
//! - Linux keeps it in `/proc/<pid>/status`, which is read while the process still waits to end.
//! - Windows: PowerShell is asked, also while the process still waits.
//! - macOS: `/usr/bin/time -l` starts the tool and reports it after the tool has ended.

use std::process::Command;

/// The command that starts the tool so that its memory can be told. Such a run must not be killed: on macOS
/// that would kill `time` and leave the tool running.
pub fn command(tool: &str) -> Command {
    if cfg!(target_os = "macos") {
        let mut command = Command::new("/usr/bin/time");
        command.arg("-l").arg(tool);
        command
    } else {
        Command::new(tool)
    }
}

/// Asked while the process is still there.
pub fn of_running(process: u32) -> Option<u64> {
    if cfg!(target_os = "linux") {
        let status = std::fs::read_to_string(format!("/proc/{process}/status")).ok()?;
        let line = status
            .lines()
            .find_map(|line| line.strip_prefix("VmHWM:"))?;
        let kilobytes: u64 = line.trim().strip_suffix(" kB")?.parse().ok()?;
        return Some(kilobytes * 1024);
    }
    if cfg!(windows) {
        let ask = format!("(Get-Process -Id {process}).PeakWorkingSet64");
        let answer = Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", &ask])
            .output()
            .ok()?;
        return String::from_utf8_lossy(&answer.stdout).trim().parse().ok();
    }
    None
}

/// What `time` has written, after the run ended.
pub fn reported(errors: &str) -> Option<u64> {
    let line = errors
        .lines()
        .find_map(|line| line.trim().strip_suffix("maximum resident set size"));
    line?.trim().parse().ok()
}
