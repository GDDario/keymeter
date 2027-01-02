#![cfg(windows)]
#![allow(clippy::unwrap_used)]
#![allow(unsafe_code)]

use std::{
    io::{BufRead, BufReader},
    os::windows::process::CommandExt,
    path::Path,
    process::{Child, ChildStderr, Command, Stdio},
    ptr::{null, null_mut},
    sync::{
        Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc::channel,
    },
    thread,
    time::{Duration, Instant},
};

use keymeter_collector::{
    domain::ActivityEvent,
    infrastructure::monitor::{EventQueue, queue},
    platform::windows::raw_input,
};
use rusqlite::Connection as Database;
use tempfile::tempdir;
use windows_sys::{
    Win32::{
        Foundation::{HWND, POINT},
        System::{
            Console::{CTRL_BREAK_EVENT, GenerateConsoleCtrlEvent},
            Threading::CREATE_NEW_PROCESS_GROUP,
        },
        UI::{
            Input::KeyboardAndMouse::{
                INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_KEYUP,
                KEYEVENTF_SCANCODE, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN,
                MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_WHEEL, MOUSEEVENTF_XDOWN,
                MOUSEEVENTF_XUP, MOUSEINPUT, SendInput,
            },
            WindowsAndMessaging::{
                CreateWindowExW, DestroyWindow, DispatchMessageW, FindWindowExW, GetCursorPos,
                GetSystemMetrics, GetWindowThreadProcessId, MSG, PM_REMOVE, PeekMessageW,
                SM_CXSCREEN, SM_CYSCREEN, SMTO_NORMAL, SendMessageTimeoutW, WM_ENDSESSION,
                WM_QUERYENDSESSION, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
                WS_VISIBLE, XBUTTON1,
            },
        },
    },
    w,
};

const F23: u16 = 0x6E;
const F24: u16 = 0x76;

fn exclusive_desktop() -> MutexGuard<'static, ()> {
    static DESKTOP: Mutex<()> = Mutex::new(());
    DESKTOP.lock().unwrap_or_else(PoisonError::into_inner)
}

fn settle() {
    thread::sleep(Duration::from_millis(500));
}

fn send(input: INPUT) {
    let size = size_of::<INPUT>() as i32;
    // SAFETY: the pointer refers to one initialized INPUT and the size matches it.
    assert_eq!(unsafe { SendInput(1, &input, size) }, 1);
}

fn key(scan_code: u16, flags: u32) {
    send(INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: 0,
                wScan: scan_code,
                dwFlags: KEYEVENTF_SCANCODE | flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    });
}

fn press(scan_code: u16) {
    key(scan_code, 0);
    key(scan_code, KEYEVENTF_KEYUP);
}

fn mouse(flags: u32, dx: i32, dy: i32, data: i32) {
    send(INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dy,
                mouseData: data as u32,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    });
}

struct ClickShield {
    done: std::sync::Arc<AtomicBool>,
    window: Option<thread::JoinHandle<()>>,
}

impl ClickShield {
    fn under_the_cursor() -> Self {
        let done = std::sync::Arc::new(AtomicBool::new(false));
        let finished = std::sync::Arc::clone(&done);
        let (shown, ready) = channel();
        let window = thread::spawn(move || {
            let mut cursor = POINT { x: 0, y: 0 };
            // SAFETY: every pointer refers to a live local or is documented as optional, and the
            // window is created, pumped and destroyed on this thread.
            unsafe {
                assert_ne!(GetCursorPos(&mut cursor), 0);
                let window = CreateWindowExW(
                    WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                    w!("STATIC"),
                    null(),
                    WS_POPUP | WS_VISIBLE | 0x0100,
                    cursor.x - 100,
                    cursor.y - 100,
                    200,
                    200,
                    null_mut(),
                    null_mut(),
                    null_mut(),
                    null(),
                );
                assert!(!window.is_null());
                shown.send(()).unwrap();
                while !finished.load(Ordering::SeqCst) {
                    let mut message: MSG = std::mem::zeroed();
                    while PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) != 0 {
                        DispatchMessageW(&message);
                    }
                    thread::sleep(Duration::from_millis(1));
                }
                DestroyWindow(window);
            }
        });
        ready.recv().unwrap();
        settle();
        Self {
            done,
            window: Some(window),
        }
    }
}

impl Drop for ClickShield {
    fn drop(&mut self) {
        settle();
        self.done.store(true, Ordering::SeqCst);
        if let Some(window) = self.window.take() {
            let _ = window.join();
        }
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Totals {
    keypresses: u64,
    clicks: u64,
    scroll_steps: u64,
    motion_units: u64,
}

fn captured(events: &EventQueue) -> Totals {
    let mut totals = Totals::default();
    while let Ok(event) = events.recv_timeout(Duration::from_millis(500)) {
        match event {
            ActivityEvent::KeyPress { .. } => totals.keypresses += 1,
            ActivityEvent::Click { .. } => totals.clicks += 1,
            ActivityEvent::Scroll { .. } => totals.scroll_steps += 1,
            ActivityEvent::Motion { units, .. } => totals.motion_units += units,
        }
    }
    totals
}

#[test]
#[ignore = "injects input into the current desktop"]
fn injected_input_reaches_the_queue_while_another_window_has_focus() {
    let _desktop = exclusive_desktop();
    let _shield = ClickShield::under_the_cursor();
    let (sink, events) = queue(64);
    let _capture = raw_input::start(sink).unwrap();

    press(F23);
    press(F24);
    mouse(MOUSEEVENTF_LEFTDOWN, 0, 0, 0);
    mouse(MOUSEEVENTF_LEFTUP, 0, 0, 0);
    mouse(MOUSEEVENTF_XDOWN, 0, 0, i32::from(XBUTTON1));
    mouse(MOUSEEVENTF_XUP, 0, 0, i32::from(XBUTTON1));
    for flags in [MOUSEEVENTF_WHEEL, MOUSEEVENTF_HWHEEL] {
        mouse(flags, 0, 0, 120);
        mouse(flags, 0, 0, -120);
    }
    mouse(MOUSEEVENTF_MOVE, 30, 40, 0);
    mouse(MOUSEEVENTF_MOVE, -30, -40, 0);

    let expected = Totals {
        keypresses: 2,
        clicks: 2,
        scroll_steps: 4,
        motion_units: 100,
    };
    assert_eq!(captured(&events), expected);
}

#[test]
#[ignore = "injects input into the current desktop"]
fn held_key_is_one_keypress_and_absolute_moves_are_not_distance() {
    let _desktop = exclusive_desktop();
    let (sink, events) = queue(64);
    let _capture = raw_input::start(sink).unwrap();

    for _ in 0..5 {
        key(F24, 0);
    }
    key(F24, KEYEVENTF_KEYUP);
    press(F24);
    let mut cursor = POINT { x: 0, y: 0 };
    // SAFETY: the pointer refers to a live local; the metrics calls take no pointers.
    let (width, height) = unsafe {
        assert_ne!(GetCursorPos(&mut cursor), 0);
        (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN))
    };
    let scaled = |position: i32, size: i32| (position * 65_536 + size / 2) / size;
    for offset in [20, 0] {
        mouse(
            MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE,
            scaled(cursor.x + offset, width),
            scaled(cursor.y, height),
            0,
        );
    }

    let expected = Totals {
        keypresses: 2,
        ..Totals::default()
    };
    assert_eq!(captured(&events), expected);
}

#[test]
#[ignore = "injects input into the current desktop"]
fn full_adapter_queue_reports_drops_without_blocking_capture() {
    let _desktop = exclusive_desktop();
    let (sink, events) = queue(1);
    let dropped = sink.dropped();
    let capture = raw_input::start(sink).unwrap();

    for _ in 0..3 {
        press(F24);
    }
    settle();
    assert!(events.try_recv().is_ok());
    assert_eq!(dropped.load(Ordering::Relaxed), 2);
    drop(events);
    press(F24);
    assert!(capture.join().unwrap().is_ok());
}

fn keymeter(directory: &Path, command: &str) -> Command {
    let mut keymeter = Command::new(env!("CARGO_BIN_EXE_keymeter"));
    keymeter.env("LOCALAPPDATA", directory).arg(command);
    if ["monitor", "start"].contains(&command) {
        keymeter
            .arg("--database")
            .arg(directory.join("statistics.sqlite3"));
    }
    keymeter
}

fn succeed(directory: &Path, command: &str) -> String {
    let output = keymeter(directory, command).output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn committed_totals(directory: &Path) -> [u64; 4] {
    let table = keymeter(directory, "stats")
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

struct StopOnDrop<'a>(&'a Path);

impl Drop for StopOnDrop<'_> {
    fn drop(&mut self) {
        let _ = keymeter(self.0, "stop").output();
    }
}

struct OwnedChild(Child);

impl Drop for OwnedChild {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn spawn_monitor(directory: &Path) -> (OwnedChild, BufReader<ChildStderr>) {
    let mut monitor = OwnedChild(
        keymeter(directory, "monitor")
            .creation_flags(CREATE_NEW_PROCESS_GROUP)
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

#[test]
#[ignore = "injects input into the current desktop"]
fn background_monitor_is_controlled_from_the_command_line() {
    let _desktop = exclusive_desktop();
    let directory = tempdir().unwrap();
    let directory = directory.path();
    let _cleanup = StopOnDrop(directory);

    assert!(succeed(directory, "start").starts_with("started, pid "));
    assert!(succeed(directory, "status").starts_with("running, pid "));
    assert!(!keymeter(directory, "start").status().unwrap().success());
    press(F24);
    settle();
    assert_eq!(succeed(directory, "pause"), "paused\n");
    assert!(succeed(directory, "status").starts_with("paused, pid "));
    press(F24);
    settle();
    assert_eq!(succeed(directory, "resume"), "resumed\n");
    press(F24);
    settle();
    assert_eq!(succeed(directory, "stop"), "stopped\n");
    assert_eq!(succeed(directory, "status"), "stopped\n");
    assert_eq!(committed_totals(directory)[0], 2);

    assert!(succeed(directory, "start").starts_with("started, pid "));
    press(F24);
    settle();
    assert_eq!(succeed(directory, "stop"), "stopped\n");
    assert_eq!(committed_totals(directory)[0], 3);
}

#[test]
#[ignore = "injects input into the current desktop"]
fn known_input_updates_every_total_in_stats() {
    let _desktop = exclusive_desktop();
    let _shield = ClickShield::under_the_cursor();
    let directory = tempdir().unwrap();
    let directory = directory.path();
    let _cleanup = StopOnDrop(directory);

    assert!(succeed(directory, "start").starts_with("started, pid "));
    for scan_code in [F23, F24, F23] {
        press(scan_code);
    }
    mouse(MOUSEEVENTF_LEFTDOWN, 0, 0, 0);
    mouse(MOUSEEVENTF_LEFTUP, 0, 0, 0);
    mouse(MOUSEEVENTF_XDOWN, 0, 0, i32::from(XBUTTON1));
    mouse(MOUSEEVENTF_XUP, 0, 0, i32::from(XBUTTON1));
    for flags in [MOUSEEVENTF_WHEEL, MOUSEEVENTF_HWHEEL] {
        mouse(flags, 0, 0, 120);
        mouse(flags, 0, 0, -120);
    }
    mouse(MOUSEEVENTF_MOVE, 30, 40, 0);
    mouse(MOUSEEVENTF_MOVE, -30, -40, 0);
    settle();
    assert_eq!(succeed(directory, "stop"), "stopped\n");
    assert_eq!(committed_totals(directory), [3, 2, 4, 100]);
}

#[test]
#[ignore = "injects input into the current desktop"]
fn killed_monitor_keeps_committed_totals_and_can_be_started_again() {
    let _desktop = exclusive_desktop();
    let directory = tempdir().unwrap();
    let directory = directory.path();
    let (mut monitor, _stderr) = spawn_monitor(directory);
    press(F24);
    let deadline = Instant::now() + Duration::from_secs(15);
    while committed_totals(directory)[0] != 1 {
        assert!(Instant::now() < deadline, "no periodic flush");
        thread::sleep(Duration::from_millis(100));
    }
    monitor.0.kill().unwrap();
    monitor.0.wait().unwrap();

    assert_eq!(succeed(directory, "status"), "stopped\n");
    let _cleanup = StopOnDrop(directory);
    assert!(succeed(directory, "start").starts_with("started, pid "));
    press(F24);
    settle();
    assert_eq!(succeed(directory, "stop"), "stopped\n");
    assert_eq!(committed_totals(directory)[0], 2);
}

#[test]
#[ignore = "injects input into the current desktop"]
fn console_break_saves_pending_counts_and_exits_successfully() {
    let _desktop = exclusive_desktop();
    let directory = tempdir().unwrap();
    let (mut monitor, _stderr) = spawn_monitor(directory.path());
    press(F24);
    settle();
    // SAFETY: the call takes no pointers and targets the process group of the test's own child.
    let sent = unsafe { GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, monitor.0.id()) };
    assert_ne!(sent, 0);
    assert!(monitor.0.wait().unwrap().success());
    assert_eq!(committed_totals(directory.path())[0], 1);
}

fn session_window(pid: u32) -> HWND {
    let mut window = null_mut();
    loop {
        // SAFETY: both windows are optional, and the class name is a static string.
        window = unsafe { FindWindowExW(null_mut(), window, w!("KeyMeterCapture"), null()) };
        assert!(!window.is_null(), "the monitor has no window");
        let mut owner = 0;
        // SAFETY: the pointer refers to a live local.
        unsafe { GetWindowThreadProcessId(window, &mut owner) };
        if owner == pid {
            return window;
        }
    }
}

#[test]
#[ignore = "injects input into the current desktop"]
fn end_of_the_session_saves_pending_counts() {
    let _desktop = exclusive_desktop();
    let directory = tempdir().unwrap();
    let (mut monitor, _stderr) = spawn_monitor(directory.path());
    let window = session_window(monitor.0.id());
    let notify = |message, ending: usize| {
        let mut answer = 0;
        // SAFETY: the pointer refers to a live local, and these messages carry no pointers.
        unsafe { SendMessageTimeoutW(window, message, ending, 0, SMTO_NORMAL, 5000, &mut answer) };
        answer
    };

    assert_eq!(notify(WM_QUERYENDSESSION, 0), 1);
    notify(WM_ENDSESSION, 0);
    press(F24);
    settle();
    assert!(monitor.0.try_wait().unwrap().is_none());

    notify(WM_ENDSESSION, 1);
    assert!(monitor.0.wait().unwrap().success());
    assert_eq!(committed_totals(directory.path())[0], 1);
}

#[test]
#[ignore = "injects input into the current desktop"]
fn stop_fails_when_the_final_save_is_blocked() {
    let _desktop = exclusive_desktop();
    let directory = tempdir().unwrap();
    let directory = directory.path();
    let (mut monitor, _stderr) = spawn_monitor(directory);
    let blocker = Database::open(directory.join("statistics.sqlite3")).unwrap();
    blocker.execute_batch("BEGIN IMMEDIATE").unwrap();
    press(F24);
    settle();

    let output = keymeter(directory, "stop").output().unwrap();

    assert!(!output.status.success());
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(
        error.contains("without confirming the final save"),
        "{error}"
    );
    assert!(!monitor.0.wait().unwrap().success());
    blocker.execute_batch("ROLLBACK").unwrap();
    assert_eq!(committed_totals(directory)[0], 0);
}

#[test]
#[ignore = "injects input into the current desktop"]
fn second_monitor_is_refused_for_the_user_and_for_the_database() {
    let _desktop = exclusive_desktop();
    let directory = tempdir().unwrap();
    let directory = directory.path();
    let other = tempdir().unwrap();
    let (monitor, _stderr) = spawn_monitor(directory);
    let refusal = |user: &Path, database: &Path| {
        let output = Command::new(env!("CARGO_BIN_EXE_keymeter"))
            .env("LOCALAPPDATA", user)
            .args(["monitor", "--database"])
            .arg(database.join("statistics.sqlite3"))
            .output()
            .unwrap();
        assert!(!output.status.success());
        String::from_utf8(output.stderr).unwrap()
    };

    assert_eq!(
        refusal(directory, other.path()),
        "keymeter: another monitor is already running\n"
    );
    assert_eq!(
        refusal(other.path(), directory),
        "keymeter: another monitor is using this database\n"
    );
    let running = format!("running, pid {}\n", monitor.0.id());
    assert_eq!(succeed(directory, "status"), running);
    assert_eq!(succeed(directory, "stop"), "stopped\n");
}
