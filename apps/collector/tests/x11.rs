#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used)]

use std::{
    collections::HashSet,
    io::{BufRead, BufReader},
    os::unix::fs::MetadataExt,
    path::Path,
    process::{Child, ChildStderr, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use keymeter_collector::{
    domain::ActivityEvent,
    infrastructure::{
        instance,
        monitor::{EventQueue, queue},
    },
    platform::linux::x11::X11Capture,
};
use rusqlite::Connection as Database;
use rustix::process::{Pid, Signal, kill_process};
use tempfile::tempdir;
use x11rb::{
    connection::Connection,
    protocol::{
        Event,
        xinput::{self, ConnectionExt as _, DeviceType, XIEventMask},
        xproto::{self, ConnectionExt as _},
        xtest::ConnectionExt as _,
    },
    rust_connection::RustConnection,
};

struct OwnedChild(Child);

impl Drop for OwnedChild {
    fn drop(&mut self) {
        if !matches!(self.0.try_wait(), Ok(None)) {
            return;
        }
        let pid = Pid::from_child(&self.0);
        let _ = kill_process(pid, Signal::CONT);
        let _ = kill_process(pid, Signal::TERM);
        let deadline = Instant::now() + Duration::from_secs(5);
        while matches!(self.0.try_wait(), Ok(None)) && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn isolated_server() -> (OwnedChild, String) {
    let mut server = OwnedChild(
        Command::new("Xvfb")
            .args(["-displayfd", "1", "-nolisten", "tcp"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let mut display_number = String::new();
    BufReader::new(server.0.stdout.take().unwrap())
        .read_line(&mut display_number)
        .unwrap();
    let number: u16 = display_number.trim().parse().unwrap();
    (server, format!(":{number}"))
}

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
#[ignore = "needs Xvfb and xdotool"]
fn injected_input_is_counted_except_while_paused() {
    let (_server, display) = isolated_server();
    let directory = tempdir().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_keymeter"))
        .env("DISPLAY", &display)
        .env("XDG_SESSION_TYPE", "x11")
        .env_remove("WAYLAND_DISPLAY")
        .env("XDG_RUNTIME_DIR", directory.path())
        .args(["monitor", "--database"])
        .arg(directory.path().join("statistics.sqlite3"))
        .stdout(Stdio::null())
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
    input(&["click", "6"]);
    input(&["click", "7"]);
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
    assert_eq!(committed_totals(&display, directory.path()), [4, 2, 4, 50]);
}

#[test]
#[ignore = "needs Xvfb and xdotool"]
fn background_monitor_is_controlled_from_the_command_line() {
    let (_server, display) = isolated_server();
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
        if name == "start" {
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
    run("xdotool", &display, &["key", "c"]);
    settle();
    assert_eq!(text("stop"), "stopped\n");
    assert_eq!(text("status"), "stopped\n");
    assert_eq!(committed_totals(&display, directory.path()), [2, 0, 0, 0]);
    assert!(text("start").starts_with("started, pid "));
    assert_eq!(text("stop"), "stopped\n");
    assert_eq!(committed_totals(&display, directory.path()), [2, 0, 0, 0]);
}

#[test]
#[ignore = "needs Xvfb and xdotool"]
fn full_adapter_queue_reports_drops_without_blocking_capture() {
    use std::sync::atomic::Ordering;

    let (_server, display) = isolated_server();
    let capture = X11Capture::connect_to(&display).unwrap();
    let (sink, events) = queue(1);
    let dropped = sink.dropped();
    let worker = thread::spawn(move || capture.run(sink));
    run("xdotool", &display, &["key", "a", "b", "c"]);
    settle();
    assert!(events.try_recv().is_ok());
    assert_eq!(dropped.load(Ordering::Relaxed), 2);
    drop(events);
    run("xdotool", &display, &["key", "d"]);
    assert!(worker.join().unwrap().is_ok());
}

#[test]
#[ignore = "needs Xvfb and xdotool"]
fn lost_x_connection_flushes_accepted_input_and_returns_error() {
    let directory = tempdir().unwrap();
    let database = directory.path().join("statistics.sqlite3");
    let (mut server, display) = isolated_server();
    let mut monitor = OwnedChild(
        Command::new(env!("CARGO_BIN_EXE_keymeter"))
            .env("DISPLAY", &display)
            .env("XDG_SESSION_TYPE", "x11")
            .env_remove("WAYLAND_DISPLAY")
            .env("XDG_RUNTIME_DIR", directory.path())
            .args(["monitor", "--database"])
            .arg(&database)
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut stderr = BufReader::new(monitor.0.stderr.take().unwrap());
    let mut ready = String::new();
    stderr.read_line(&mut ready).unwrap();
    assert!(ready.contains("monitoring started"), "{ready}");
    run("xdotool", &display, &["key", "a"]);
    settle();
    let socket = socket_inode(&display);
    server.0.kill().unwrap();
    server.0.wait().unwrap();
    if socket_inode(&display) == socket {
        std::fs::remove_file(socket_path(&display)).unwrap();
    }
    assert!(!monitor.0.wait().unwrap().success());
    assert_eq!(committed_totals(&display, directory.path()), [1, 0, 0, 0]);
}

fn start_capture(display: &str) -> EventQueue {
    let capture = X11Capture::connect_to(display).unwrap();
    let (sink, events) = queue(64);
    thread::spawn(move || capture.run(sink));
    events
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Totals {
    keypresses: u64,
    clicks: u64,
    motion_units: u64,
}

fn totals_before_scroll_marker(display: &str, events: &EventQueue) -> Totals {
    run("xdotool", display, &["click", "4"]);
    let mut totals = Totals::default();
    loop {
        match events.recv_timeout(Duration::from_secs(5)).unwrap() {
            ActivityEvent::KeyPress { .. } => totals.keypresses += 1,
            ActivityEvent::Click { .. } => totals.clicks += 1,
            ActivityEvent::Motion { units, .. } => totals.motion_units += units,
            ActivityEvent::Scroll { .. } => return totals,
        }
    }
}

#[test]
#[ignore = "needs Xvfb and xdotool"]
fn held_key_with_server_auto_repeat_is_one_keypress() {
    let (_server, display) = isolated_server();
    let (observer, screen) = x11rb::connect(Some(&display)).unwrap();
    observer
        .xinput_xi_query_version(2, 2)
        .unwrap()
        .reply()
        .unwrap();
    let root = observer.setup().roots[screen].root;
    let mask = xinput::EventMask {
        deviceid: 1,
        mask: vec![XIEventMask::KEY_PRESS],
    };
    observer
        .xinput_xi_select_events(root, &[mask])
        .unwrap()
        .check()
        .unwrap();
    let events = start_capture(&display);

    run("xdotool", &display, &["keydown", "a"]);
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut repeats = 0;
    while repeats < 2 {
        assert!(Instant::now() < deadline, "auto-repeat is not active");
        match observer.poll_for_event().unwrap() {
            Some(Event::XinputKeyPress(event)) => {
                let flag = u32::from(xinput::KeyEventFlags::KEY_REPEAT);
                repeats += u32::from(u32::from(event.flags) & flag != 0);
            }
            Some(_) => {}
            None => thread::sleep(Duration::from_millis(10)),
        }
    }
    run("xdotool", &display, &["keyup", "a"]);

    assert_eq!(totals_before_scroll_marker(&display, &events).keypresses, 1);
}

fn devices(connection: &RustConnection, kind: DeviceType) -> Vec<xinput::XIDeviceInfo> {
    let reply = connection.xinput_xi_query_device(0u16).unwrap();
    let mut devices = reply.reply().unwrap().infos;
    devices.retain(|device| device.type_ == kind);
    devices
}

fn xtest_slaves(connection: &RustConnection, kind: DeviceType) -> HashSet<u16> {
    devices(connection, kind)
        .iter()
        .filter(|device| String::from_utf8_lossy(&device.name).contains("XTEST"))
        .map(|device| device.deviceid)
        .collect()
}

fn inject_once_per_master_pair(connection: &RustConnection) {
    let fake = |kind: u8, detail: u8, x: i16, y: i16| {
        connection
            .xtest_fake_input(kind, detail, 0, x11rb::NONE, x, y, 0)
            .unwrap()
            .check()
            .unwrap();
    };
    for pointer in devices(connection, DeviceType::MASTER_POINTER) {
        connection
            .xinput_xi_set_client_pointer(x11rb::NONE, pointer.deviceid)
            .unwrap()
            .check()
            .unwrap();
        fake(xproto::KEY_PRESS_EVENT, 38, 0, 0);
        fake(xproto::KEY_RELEASE_EVENT, 38, 0, 0);
        fake(xproto::BUTTON_PRESS_EVENT, 1, 0, 0);
        fake(xproto::BUTTON_RELEASE_EVENT, 1, 0, 0);
        fake(xproto::MOTION_NOTIFY_EVENT, 1, 3, 4);
    }
}

fn assert_two_master_pairs_are_counted_once(created_after_capture_started: bool) {
    let (_server, display) = isolated_server();
    let (observer, screen) = x11rb::connect(Some(&display)).unwrap();
    observer
        .xinput_xi_query_version(2, 2)
        .unwrap()
        .reply()
        .unwrap();
    let create_master = || run("xinput", &display, &["create-master", "keymeter-test"]);
    if !created_after_capture_started {
        create_master();
    }
    let events = start_capture(&display);
    if created_after_capture_started {
        create_master();
    }
    let root = observer.setup().roots[screen].root;
    let mask = xinput::EventMask {
        deviceid: 1,
        mask: vec![XIEventMask::RAW_KEY_PRESS | XIEventMask::RAW_BUTTON_PRESS],
    };
    observer
        .xinput_xi_select_events(root, &[mask])
        .unwrap()
        .check()
        .unwrap();
    let keyboards = xtest_slaves(&observer, DeviceType::SLAVE_KEYBOARD);
    let pointers = xtest_slaves(&observer, DeviceType::SLAVE_POINTER);
    assert_eq!((keyboards.len(), pointers.len()), (2, 2));

    inject_once_per_master_pair(&observer);

    observer.get_input_focus().unwrap().reply().unwrap();
    let mut key_sources = HashSet::new();
    let mut button_sources = HashSet::new();
    while let Some(event) = observer.poll_for_event().unwrap() {
        match event {
            Event::XinputRawKeyPress(event) => {
                key_sources.insert(event.sourceid);
            }
            Event::XinputRawButtonPress(event) => {
                button_sources.insert(event.sourceid);
            }
            _ => {}
        }
    }
    assert_eq!(key_sources, keyboards);
    assert_eq!(button_sources, pointers);
    assert_eq!(
        totals_before_scroll_marker(&display, &events),
        Totals {
            keypresses: 2,
            clicks: 2,
            motion_units: 10,
        }
    );
}

#[test]
#[ignore = "needs Xvfb, xdotool and xinput"]
fn two_master_pairs_are_each_counted_once() {
    assert_two_master_pairs_are_counted_once(false);
}

#[test]
#[ignore = "needs Xvfb, xdotool and xinput"]
fn master_pair_created_after_capture_started_is_counted_once() {
    assert_two_master_pairs_are_counted_once(true);
}

fn keymeter(display: &str, directory: &Path, command: &str) -> Command {
    let mut keymeter = Command::new(env!("CARGO_BIN_EXE_keymeter"));
    keymeter
        .env("DISPLAY", display)
        .env("XDG_SESSION_TYPE", "x11")
        .env_remove("WAYLAND_DISPLAY")
        .env("XDG_RUNTIME_DIR", directory)
        .arg(command);
    if ["monitor", "start"].contains(&command) {
        keymeter
            .arg("--database")
            .arg(directory.join("statistics.sqlite3"));
    }
    keymeter
}

fn succeed(display: &str, directory: &Path, command: &str) -> String {
    let output = keymeter(display, directory, command).output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn spawn_monitor(display: &str, directory: &Path) -> (OwnedChild, BufReader<ChildStderr>) {
    let mut monitor = OwnedChild(
        keymeter(display, directory, "monitor")
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut stderr = BufReader::new(monitor.0.stderr.take().unwrap());
    let mut ready = String::new();
    stderr.read_line(&mut ready).unwrap();
    assert!(ready.contains("monitoring started"), "{ready}");
    (monitor, stderr)
}

fn committed_totals(display: &str, directory: &Path) -> [u64; 4] {
    let table = keymeter(display, directory, "stats")
        .args(["--days", "2", "--database"])
        .arg(directory.join("statistics.sqlite3"))
        .output()
        .unwrap();
    assert!(table.status.success());
    let mut totals = [0; 4];
    for row in String::from_utf8(table.stdout).unwrap().lines().skip(1) {
        for (total, field) in totals.iter_mut().zip(row.split_whitespace().skip(1)) {
            *total += field.parse::<u64>().unwrap();
        }
    }
    totals
}

struct StopOnDrop<'a> {
    display: &'a str,
    directory: &'a Path,
}

impl Drop for StopOnDrop<'_> {
    fn drop(&mut self) {
        let _ = keymeter(self.display, self.directory, "stop").output();
    }
}

#[test]
#[ignore = "needs Xvfb and xdotool"]
fn stopped_processes_resume_counting_without_inventing_input_for_the_gap() {
    let (server, display) = isolated_server();
    let directory = tempdir().unwrap();
    let (mut monitor, _stderr) = spawn_monitor(&display, directory.path());
    let inject = |key: &str| {
        run("xdotool", &display, &["key", key]);
        run("xdotool", &display, &["click", "1"]);
        run("xdotool", &display, &["mousemove_relative", "30", "40"]);
        settle();
    };

    inject("a");
    signal(&monitor.0, "-STOP");
    signal(&server.0, "-STOP");
    thread::sleep(Duration::from_secs(1));
    signal(&server.0, "-CONT");
    signal(&monitor.0, "-CONT");
    inject("b");
    signal(&monitor.0, "-TERM");

    assert!(monitor.0.wait().unwrap().success());
    assert_eq!(committed_totals(&display, directory.path()), [2, 2, 0, 100]);
}

#[test]
#[ignore = "needs Xvfb and xdotool"]
fn killed_monitor_keeps_committed_totals_and_can_be_started_again() {
    let (_server, display) = isolated_server();
    let directory = tempdir().unwrap();
    let directory = directory.path();
    let (mut monitor, _stderr) = spawn_monitor(&display, directory);
    run("xdotool", &display, &["key", "a", "b", "c"]);
    let deadline = Instant::now() + Duration::from_secs(15);
    while committed_totals(&display, directory) != [3, 0, 0, 0] {
        assert!(Instant::now() < deadline, "no periodic flush");
        thread::sleep(Duration::from_millis(100));
    }

    monitor.0.kill().unwrap();
    monitor.0.wait().unwrap();

    assert!(directory.join("keymeter.lock").exists());
    assert!(directory.join("statistics.sqlite3.lock").exists());
    assert_eq!(succeed(&display, directory, "status"), "stopped\n");
    assert_eq!(committed_totals(&display, directory), [3, 0, 0, 0]);
    let _cleanup = StopOnDrop {
        display: &display,
        directory,
    };
    assert!(succeed(&display, directory, "start").starts_with("started, pid "));
    run("xdotool", &display, &["key", "d"]);
    settle();
    assert_eq!(succeed(&display, directory, "stop"), "stopped\n");
    assert_eq!(succeed(&display, directory, "status"), "stopped\n");
    assert_eq!(committed_totals(&display, directory), [4, 0, 0, 0]);
}

#[test]
#[ignore = "needs Xvfb and xdotool"]
fn stop_fails_when_the_final_save_is_blocked() {
    let (_server, display) = isolated_server();
    let directory = tempdir().unwrap();
    let directory = directory.path();
    let (mut monitor, _stderr) = spawn_monitor(&display, directory);
    let blocker = Database::open(directory.join("statistics.sqlite3")).unwrap();
    blocker.execute_batch("BEGIN IMMEDIATE").unwrap();
    run("xdotool", &display, &["key", "a"]);
    settle();

    let output = keymeter(&display, directory, "stop").output().unwrap();

    assert!(!output.status.success());
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(
        error.contains("without confirming the final save"),
        "{error}"
    );
    assert!(!monitor.0.wait().unwrap().success());
    blocker.execute_batch("ROLLBACK").unwrap();
    assert_eq!(committed_totals(&display, directory), [0, 0, 0, 0]);
}

#[test]
#[ignore = "needs Xvfb and xdotool"]
fn second_monitor_on_the_same_database_is_refused() {
    let (_server, display) = isolated_server();
    let directory = tempdir().unwrap();
    let directory = directory.path();
    let other = tempdir().unwrap();
    let (mut monitor, _stderr) = spawn_monitor(&display, directory);
    let first = format!("running, pid {}\n", monitor.0.id());

    for runtime in [Some(other.path()), None] {
        let mut command = keymeter(&display, directory, "monitor");
        match runtime {
            Some(runtime) => command.env("XDG_RUNTIME_DIR", runtime),
            None => command.env_remove("XDG_RUNTIME_DIR"),
        };
        let mut second = OwnedChild(
            command
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap(),
        );
        let mut line = String::new();
        BufReader::new(second.0.stderr.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        assert_eq!(line, "keymeter: another monitor is using this database\n");
        assert!(!second.0.wait().unwrap().success());
    }
    let _cleanup = StopOnDrop {
        display: &display,
        directory: other.path(),
    };
    let start = keymeter(&display, directory, "start")
        .env("XDG_RUNTIME_DIR", other.path())
        .output()
        .unwrap();
    assert!(!start.status.success());
    let error = String::from_utf8_lossy(&start.stderr);
    assert!(
        error.contains("another monitor is using this database"),
        "{error}"
    );

    assert_eq!(succeed(&display, directory, "status"), first);
    run("xdotool", &display, &["key", "a", "b", "c"]);
    settle();
    assert_eq!(succeed(&display, directory, "stop"), "stopped\n");
    assert!(monitor.0.wait().unwrap().success());
    assert_eq!(committed_totals(&display, directory), [3, 0, 0, 0]);
}

#[test]
#[ignore = "needs Xvfb and xdotool"]
fn monitor_is_controlled_by_commands_without_a_runtime_directory() {
    let (_server, display) = isolated_server();
    let directory = tempdir().unwrap();
    let directory = directory.path();
    let (mut monitor, _stderr) = spawn_monitor(&display, directory);
    let text = |name: &str| {
        let output = keymeter(&display, directory, name)
            .env_remove("XDG_RUNTIME_DIR")
            .arg("--database")
            .arg(directory.join("statistics.sqlite3"))
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    };
    let pid = monitor.0.id();

    assert_eq!(text("status"), format!("running, pid {pid}\n"));
    assert_eq!(text("pause"), "paused\n");
    assert_eq!(text("status"), format!("paused, pid {pid}\n"));
    assert_eq!(text("resume"), "resumed\n");
    run("xdotool", &display, &["key", "a"]);
    settle();
    assert_eq!(text("stop"), "stopped\n");
    assert_eq!(text("status"), "stopped\n");
    assert!(monitor.0.wait().unwrap().success());
    assert_eq!(committed_totals(&display, directory), [1, 0, 0, 0]);
}

fn wait_until_taken(child: &Child, signal: Signal) {
    let bit = 1u64 << (signal.as_raw() - 1);
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let status = std::fs::read_to_string(format!("/proc/{}/status", child.id())).unwrap();
        let pending = status
            .lines()
            .find_map(|line| line.strip_prefix("ShdPnd:"))
            .unwrap();
        if u64::from_str_radix(pending.trim(), 16).unwrap() & bit == 0 {
            return;
        }
        assert!(Instant::now() < deadline, "signal still pending");
        thread::yield_now();
    }
}

#[test]
#[ignore = "needs Xvfb and xdotool"]
fn resume_sent_right_after_pause_leaves_the_monitor_counting() {
    let (_server, display) = isolated_server();
    let directory = tempdir().unwrap();
    let directory = directory.path();
    let (mut monitor, _stderr) = spawn_monitor(&display, directory);
    let pid = Pid::from_child(&monitor.0);

    kill_process(pid, Signal::USR1).unwrap();
    wait_until_taken(&monitor.0, Signal::USR1);
    kill_process(pid, Signal::USR2).unwrap();
    settle();

    assert!(succeed(&display, directory, "status").starts_with("running, pid "));
    run("xdotool", &display, &["key", "a"]);
    settle();
    signal(&monitor.0, "-TERM");
    assert!(monitor.0.wait().unwrap().success());
    assert_eq!(committed_totals(&display, directory), [1, 0, 0, 0]);
}

#[test]
#[ignore = "needs Xvfb and xdotool"]
fn database_is_closed_before_the_lock_is_released() {
    let (_server, display) = isolated_server();
    let directory = tempdir().unwrap();
    let directory = directory.path();
    let (mut monitor, _stderr) = spawn_monitor(&display, directory);
    run("xdotool", &display, &["key", "a", "b", "c"]);
    settle();
    let lock = directory.join("keymeter.lock");
    let copy = tempdir().unwrap();

    kill_process(Pid::from_child(&monitor.0), Signal::TERM).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match instance::inspect(&lock) {
            Ok(None) => break,
            Ok(Some(_)) => {}
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(error) => panic!("{error}"),
        }
        assert!(Instant::now() < deadline, "lock never released");
    }
    let log_left = directory.join("statistics.sqlite3-wal").exists();
    std::fs::copy(
        directory.join("statistics.sqlite3"),
        copy.path().join("statistics.sqlite3"),
    )
    .unwrap();

    assert!(!log_left, "the lock was released with the database open");
    assert_eq!(committed_totals(&display, copy.path()), [3, 0, 0, 0]);
    assert!(monitor.0.wait().unwrap().success());
}

fn socket_path(display: &str) -> String {
    format!("/tmp/.X11-unix/X{}", display.trim_start_matches(':'))
}

fn socket_inode(display: &str) -> Option<u64> {
    std::fs::metadata(socket_path(display))
        .ok()
        .map(|socket| socket.ino())
}

#[test]
#[ignore = "needs Xvfb"]
fn dropped_server_removes_its_socket_even_when_stopped() {
    let (server, display) = isolated_server();
    let socket = socket_inode(&display);
    assert!(socket.is_some());
    signal(&server.0, "-STOP");

    drop(server);

    assert_ne!(socket_inode(&display), socket);
}
