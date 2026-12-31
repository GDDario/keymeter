#![allow(clippy::unwrap_used)]

use std::process::{Command, Output};

use tempfile::tempdir;

#[cfg(windows)]
const USER_DIRECTORY: &str = "LOCALAPPDATA";
#[cfg(not(windows))]
const USER_DIRECTORY: &str = "XDG_RUNTIME_DIR";

fn collector() -> Command {
    Command::new(env!("CARGO_BIN_EXE_keymeter"))
}

fn stdout(output: &Output) -> &str {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    std::str::from_utf8(&output.stdout).unwrap()
}

#[test]
fn synthetic_command_flushes_retrieves_and_accumulates_across_processes() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("statistics.sqlite3");
    for total in 1..=2 {
        let output = collector()
            .args([
                "synthetic-keypress",
                "2026-11-10T00:30:00+02:00",
                "--database",
            ])
            .arg(&path)
            .output()
            .unwrap();
        assert_eq!(stdout(&output), format!("2026-11-09 keypresses={total}\n"));
    }
}

#[cfg(target_os = "linux")]
#[test]
fn default_database_is_under_the_user_data_directory() {
    let directory = tempdir().unwrap();
    let output = collector()
        .env("HOME", directory.path())
        .env("XDG_DATA_HOME", directory.path())
        .args(["synthetic-keypress", "2026-11-09T12:00:00Z"])
        .output()
        .unwrap();
    assert_eq!(stdout(&output), "2026-11-09 keypresses=1\n");
    assert!(
        directory
            .path()
            .join("keymeter/statistics.sqlite3")
            .is_file()
    );
}

#[test]
fn invalid_arguments_fail_before_creating_a_database() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("statistics.sqlite3");
    for arguments in [
        vec!["synthetic-keypress", "invalid", "--database"],
        vec!["synthetic-keypress", "2026-11-09T12:00:00", "--database"],
        vec!["synthetic-keypress", "2026-11-09T12:00:00Z", "--unknown"],
    ] {
        let output = collector().args(arguments).arg(&path).output().unwrap();
        assert!(!output.status.success());
        assert!(!output.stderr.is_empty());
        assert!(!path.exists());
    }
    for arguments in [
        vec![],
        vec!["unknown"],
        vec!["monitor", "extra"],
        vec!["stats", "yesterday"],
        vec!["stats", "--days", "0"],
        vec!["stats", "--days", "367"],
        vec!["start", "extra"],
        vec!["status", "extra"],
        vec!["synthetic-keypress"],
        vec!["synthetic-keypress", "2026-11-09T12:00:00Z", "--database"],
        vec!["--help", "extra"],
    ] {
        assert!(
            !collector()
                .args(arguments)
                .output()
                .unwrap()
                .status
                .success()
        );
    }
    let output = collector()
        .args(["synthetic-keypress", "2026-11-09T12:00:00Z", "--database"])
        .arg(&path)
        .arg("extra")
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(!path.exists());
}

#[test]
fn help_describes_the_synthetic_command_without_opening_storage() {
    let directory = tempdir().unwrap();
    let output = collector()
        .env("HOME", directory.path())
        .env("XDG_DATA_HOME", directory.path())
        .arg("--help")
        .output()
        .unwrap();
    assert!(stdout(&output).starts_with("Usage: keymeter <command>"));
    assert!(stdout(&output).contains("synthetic-keypress"));
    assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 0);
}

#[test]
fn storage_failure_returns_a_nonzero_exit_code() {
    let directory = tempdir().unwrap();
    let output = collector()
        .args(["synthetic-keypress", "2026-11-09T12:00:00Z", "--database"])
        .arg(directory.path())
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(!output.stderr.is_empty());
    assert!(output.stdout.is_empty());
}

#[cfg(unix)]
#[test]
fn database_paths_need_not_be_utf8() {
    use std::{ffi::OsString, os::unix::ffi::OsStringExt};

    let directory = tempdir().unwrap();
    let path = directory
        .path()
        .join(OsString::from_vec(b"statistics-\xff.sqlite3".to_vec()));
    let output = collector()
        .args(["synthetic-keypress", "2026-11-09T12:00:00Z", "--database"])
        .arg(&path)
        .output()
        .unwrap();
    assert_eq!(stdout(&output), "2026-11-09 keypresses=1\n");
    assert!(path.exists());
}

#[test]
fn stats_shows_a_table_of_committed_totals_oldest_first() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("statistics.sqlite3");
    let output = collector()
        .args(["synthetic-keypress", "2026-11-09T12:00:00Z", "--database"])
        .arg(&path)
        .output()
        .unwrap();
    assert!(output.status.success());
    let output = collector()
        .args(["stats", "2026-11-10", "--days", "2", "--database"])
        .arg(&path)
        .output()
        .unwrap();
    assert_eq!(
        stdout(&output),
        "day (UTC)   keypresses  clicks  scroll_steps  motion_units\n\
         2026-11-09           1       0             0             0\n\
         2026-11-10           0       0             0             0\n"
    );
}

#[test]
fn stats_defaults_to_today_alone() {
    let directory = tempdir().unwrap();
    let output = collector()
        .args(["stats", "--database"])
        .arg(directory.path().join("statistics.sqlite3"))
        .output()
        .unwrap();
    assert_eq!(stdout(&output).lines().count(), 2);
}

#[test]
fn days_and_totals_do_not_depend_on_the_time_zone() {
    let directory = tempdir().unwrap();
    let zones = ["Pacific/Kiritimati", "Pacific/Pago_Pago"];
    let tables = zones.map(|zone| {
        let path = directory.path().join(zone.replace('/', "-"));
        let run = |arguments: &[&str]| {
            let output = collector()
                .env("TZ", zone)
                .args(arguments)
                .arg("--database")
                .arg(&path)
                .output()
                .unwrap();
            stdout(&output).to_owned()
        };
        for instant in ["2026-11-09T00:30:00Z", "2026-11-09T23:30:00Z"] {
            run(&["synthetic-keypress", instant]);
        }
        run(&["stats", "2026-11-10", "--days", "3"])
    });
    for table in tables {
        assert_eq!(
            table,
            "day (UTC)   keypresses  clicks  scroll_steps  motion_units\n\
             2026-11-08           0       0             0             0\n\
             2026-11-09           2       0             0             0\n\
             2026-11-10           0       0             0             0\n"
        );
    }
}

#[cfg(any(target_os = "linux", windows))]
#[test]
fn controls_report_a_stopped_monitor() {
    let directory = tempdir().unwrap();
    let control = |command: &str| {
        collector()
            .env(USER_DIRECTORY, directory.path())
            .arg(command)
            .output()
            .unwrap()
    };
    assert_eq!(stdout(&control("status")), "stopped\n");
    assert_eq!(stdout(&control("stop")), "not running\n");
    for command in ["pause", "resume"] {
        let output = control(command);
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("not running"));
    }
    assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 0);
}

#[cfg(any(target_os = "linux", windows))]
#[test]
fn controls_without_a_runtime_directory_leave_a_missing_database_alone() {
    let directory = tempdir().unwrap();
    let control = |command: &str| {
        collector()
            .env_remove(USER_DIRECTORY)
            .args([command, "--database"])
            .arg(directory.path().join("missing/statistics.sqlite3"))
            .output()
            .unwrap()
    };
    assert_eq!(stdout(&control("status")), "stopped\n");
    assert_eq!(stdout(&control("stop")), "not running\n");
    for command in ["pause", "resume"] {
        let output = control(command);
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("not running"));
    }
    assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 0);
}

#[cfg(target_os = "linux")]
#[test]
fn monitor_refuses_wayland_and_missing_display_without_creating_storage() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("statistics.sqlite3");
    for (session, display, expected) in [("wayland", ":0", "Wayland"), ("x11", "", "X11 display")] {
        for command in ["monitor", "start"] {
            let output = collector()
                .env_remove("WAYLAND_DISPLAY")
                .env("XDG_SESSION_TYPE", session)
                .env("XDG_RUNTIME_DIR", directory.path())
                .env("DISPLAY", display)
                .args([command, "--database"])
                .arg(&path)
                .output()
                .unwrap();
            assert!(!output.status.success());
            assert!(String::from_utf8_lossy(&output.stderr).contains(expected));
            assert!(!path.exists());
        }
    }
}

#[cfg(target_os = "linux")]
fn held(path: &std::path::Path) -> std::fs::File {
    let file = std::fs::File::create(path).unwrap();
    rustix::fs::flock(&file, rustix::fs::FlockOperation::NonBlockingLockExclusive).unwrap();
    file
}

#[cfg(target_os = "linux")]
#[test]
fn occupied_lock_without_state_does_not_report_stopped() {
    let directory = tempdir().unwrap();
    let _starting = held(&directory.path().join("keymeter.lock"));
    for command in ["status", "stop"] {
        let output = collector()
            .env("XDG_RUNTIME_DIR", directory.path())
            .arg(command)
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("occupied"));
    }
}

#[cfg(target_os = "linux")]
#[test]
fn start_waits_through_a_child_that_has_not_published_yet() {
    let directory = tempdir().unwrap();
    let _database_in_use = held(&directory.path().join("statistics.sqlite3.lock"));
    let output = collector()
        .env_remove("WAYLAND_DISPLAY")
        .env("XDG_SESSION_TYPE", "x11")
        .env("DISPLAY", "no-server")
        .env("XDG_RUNTIME_DIR", directory.path())
        .args(["start", "--database"])
        .arg(directory.path().join("statistics.sqlite3"))
        .output()
        .unwrap();
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(
        error.contains("another monitor is using this database"),
        "{error}"
    );
}
