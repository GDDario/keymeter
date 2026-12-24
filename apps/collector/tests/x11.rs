#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used)]

use std::{
    io::{BufRead, BufReader, Read},
    process::{Child, Command, Stdio},
    thread,
    time::Duration,
};

use tempfile::tempdir;

fn run(program: &str, display: &str, arguments: &[&str]) {
    let status = Command::new(program)
        .env("DISPLAY", display)
        .args(arguments)
        .status()
        .unwrap();
    assert!(status.success());
}

fn settle() {
    thread::sleep(Duration::from_millis(500));
}

fn signal(child: &Child, name: &str) {
    run("kill", "", &[name, &child.id().to_string()]);
    settle();
}

#[test]
#[ignore = "needs an isolated X server in KEYMETER_TEST_DISPLAY and xdotool"]
fn injected_input_is_counted_except_while_paused() {
    let display = std::env::var("KEYMETER_TEST_DISPLAY").unwrap();
    let directory = tempdir().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_keymeter"))
        .env("DISPLAY", &display)
        .env("XDG_SESSION_TYPE", "x11")
        .env_remove("WAYLAND_DISPLAY")
        .env("XDG_RUNTIME_DIR", directory.path())
        .args(["monitor", "--database"])
        .arg(directory.path().join("statistics.sqlite3"))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stderr = BufReader::new(child.stderr.take().unwrap());
    let mut line = String::new();
    stderr.read_line(&mut line).unwrap();
    assert!(line.contains("monitoring started"), "{line}");

    let input = |arguments: &[&str]| run("xdotool", &display, arguments);
    input(&["key", "a", "b", "c"]);
    input(&["click", "1"]);
    input(&["click", "3"]);
    input(&["click", "4"]);
    input(&["click", "5"]);
    input(&["mousemove_relative", "30", "40"]);
    settle();
    signal(&child, "-USR1");
    input(&["key", "d", "e"]);
    input(&["click", "1"]);
    settle();
    signal(&child, "-USR2");
    input(&["key", "f"]);
    settle();
    signal(&child, "-TERM");

    assert!(child.wait().unwrap().success());
    let mut output = String::new();
    child
        .stdout
        .take()
        .unwrap()
        .read_to_string(&mut output)
        .unwrap();
    assert!(
        output.ends_with(" keypresses=4 clicks=2 scroll_steps=2 motion_units=50\n"),
        "{output}"
    );
}

#[test]
#[ignore = "needs an isolated X server in KEYMETER_TEST_DISPLAY and xdotool"]
fn background_monitor_is_controlled_from_the_command_line() {
    let display = std::env::var("KEYMETER_TEST_DISPLAY").unwrap();
    let directory = tempdir().unwrap();
    let database = directory.path().join("statistics.sqlite3");
    let command = |name: &str| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_keymeter"));
        command
            .env("DISPLAY", &display)
            .env("XDG_SESSION_TYPE", "x11")
            .env_remove("WAYLAND_DISPLAY")
            .env("XDG_RUNTIME_DIR", directory.path())
            .arg(name);
        if name == "start" || name == "stats" {
            command.arg("--database").arg(&database);
        }
        command.output().unwrap()
    };
    let text = |name: &str| {
        let output = command(name);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    };

    assert!(text("start").starts_with("started, pid "));
    assert!(text("status").starts_with("running, pid "));
    assert!(!command("start").status.success());
    run("xdotool", &display, &["key", "a"]);
    settle();
    assert_eq!(text("pause"), "paused\n");
    assert!(text("status").starts_with("paused, pid "));
    run("xdotool", &display, &["key", "b"]);
    settle();
    assert_eq!(text("resume"), "resumed\n");
    assert_eq!(text("stop"), "stopped\n");
    assert_eq!(text("status"), "stopped\n");
    let row = text("stats");
    let fields: Vec<_> = row.lines().last().unwrap().split_whitespace().collect();
    assert_eq!(fields[1..], ["1", "0", "0", "0"]);
}
