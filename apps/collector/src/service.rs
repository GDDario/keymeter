use std::{
    error::Error,
    fs::{self, OpenOptions},
    io::{Read, Seek, SeekFrom},
    os::unix::{fs::OpenOptionsExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, atomic::Ordering},
    thread,
    time::{Duration, Instant},
};

use chrono::Utc;
use keymeter_collector::{
    application::Collector,
    infrastructure::{
        instance::{self, InstanceLock, Request, State, Status},
        monitor::{Controls, Notice, PAUSE_REQUEST, RESUME_REQUEST, queue, run},
        sqlite::SqliteRepository,
    },
    platform::linux::x11::{X11Capture, ensure_supported_session},
};
use signal_hook::{
    consts::{SIGHUP, SIGINT, SIGTERM, SIGUSR1, SIGUSR2},
    flag::{register, register_usize},
};

const POLL: Duration = Duration::from_millis(20);
const TIMEOUT: Duration = Duration::from_secs(10);

fn lock_path(database: &Path) -> std::io::Result<PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR").map_or_else(
        || instance::database_lock(database),
        |directory| Ok(PathBuf::from(directory).join("keymeter.lock")),
    )
}

fn ensure_session() -> std::io::Result<()> {
    let variable = |name| std::env::var(name).ok();
    ensure_supported_session(
        variable("XDG_SESSION_TYPE").as_deref(),
        variable("WAYLAND_DISPLAY").as_deref(),
        variable("DISPLAY").as_deref(),
    )
}

pub fn monitor(database: &Path) -> Result<(), Box<dyn Error>> {
    ensure_session()?;
    let controls = Controls::default();
    for signal in [SIGHUP, SIGINT, SIGTERM] {
        register(signal, Arc::clone(&controls.stop))?;
    }
    register_usize(SIGUSR1, Arc::clone(&controls.request), PAUSE_REQUEST)?;
    register_usize(SIGUSR2, Arc::clone(&controls.request), RESUME_REQUEST)?;
    let repository = SqliteRepository::open(database)?;
    let mut lock = InstanceLock::acquire(&lock_path(database)?, database)?;
    let mut collector = Collector::new(repository);
    let (sink, events) = queue(4096);
    let dropped = sink.dropped();
    let capture = X11Capture::connect().map_err(|error| error.to_string())?;
    let capture = thread::spawn(move || capture.run(sink));
    lock.publish(State::Running)?;
    eprintln!("monitoring started, pid {}", std::process::id());
    run(
        &mut collector,
        &events,
        &dropped,
        &controls,
        Duration::from_secs(5),
        |notice| {
            eprintln!("{notice}");
            let state = match notice {
                Notice::Paused => State::Paused,
                Notice::Resumed => State::Running,
                Notice::Problem(_) => return,
            };
            if let Err(error) = lock.publish(state) {
                eprintln!("could not publish monitor state: {error}");
            }
        },
    )?;
    lock.publish(State::Stopped)?;
    println!("{}", crate::summary(&collector, Utc::now().date_naive())?);
    if !controls.stop.load(Ordering::SeqCst) {
        match capture.join() {
            Ok(result) => result.map_err(|error| error.to_string())?,
            Err(_) => return Err("capture thread failed".into()),
        }
    }
    Ok(())
}

pub fn start(database: &Path) -> Result<(), Box<dyn Error>> {
    ensure_session()?;
    let lock = lock_path(database)?;
    if let Some(status) = instance::inspect(&lock)? {
        return Err(format!("already running, pid {}", status.pid).into());
    }
    drop(SqliteRepository::open(database)?);
    let log_path = database.with_file_name("monitor.log");
    let log = OpenOptions::new()
        .append(true)
        .create(true)
        .mode(0o600)
        .open(&log_path)?;
    let log_start = log.metadata()?.len();
    let mut child = Command::new(std::env::current_exe()?)
        .args(["monitor", "--database"])
        .arg(database)
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log)
        .process_group(0)
        .spawn()?;
    let deadline = Instant::now() + TIMEOUT;
    while Instant::now() < deadline {
        if child.try_wait()?.is_some() {
            let mut file = fs::File::open(&log_path)?;
            file.seek(SeekFrom::Start(log_start))?;
            let mut reason = String::new();
            file.read_to_string(&mut reason)?;
            return Err(format!("monitor failed to start: {}", reason.trim()).into());
        }
        if inspect_transient(&lock)?
            .is_some_and(|status| status.pid == child.id() && status.state != State::Starting)
        {
            println!("started, pid {}", child.id());
            return Ok(());
        }
        thread::sleep(POLL);
    }
    child.kill()?;
    child.wait()?;
    Err(format!("monitor did not start in time; see {}", log_path.display()).into())
}

fn inspect_transient(lock: &Path) -> std::io::Result<Option<Status>> {
    match instance::inspect(lock) {
        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => Ok(None),
        result => result,
    }
}

fn wait_until(lock: &Path, done: impl Fn(Option<Status>) -> bool) -> Result<(), Box<dyn Error>> {
    let deadline = Instant::now() + TIMEOUT;
    while Instant::now() < deadline {
        let status = match instance::inspect(lock) {
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(POLL);
                continue;
            }
            result => result?,
        };
        if done(status) {
            return Ok(());
        }
        thread::sleep(POLL);
    }
    Err("the monitor did not respond in time".into())
}

pub fn stop(database: &Path) -> Result<(), Box<dyn Error>> {
    let lock = lock_path(database)?;
    let Some(status) = instance::inspect(&lock)? else {
        println!("not running");
        return Ok(());
    };
    instance::send(status, Request::Stop)?;
    wait_until(&lock, |status| status.is_none())?;
    if !instance::stopped_cleanly(&lock, status.pid)? {
        return Err("monitor exited without confirming the final save; see monitor.log".into());
    }
    println!("stopped");
    Ok(())
}

fn change(database: &Path, request: Request) -> Result<(), Box<dyn Error>> {
    let (expected, message) = match request {
        Request::Pause => (State::Paused, "paused"),
        _ => (State::Running, "resumed"),
    };
    let lock = lock_path(database)?;
    let status = instance::inspect(&lock)?.ok_or("not running")?;
    instance::send(status, request)?;
    let status_pid = status.pid;
    wait_until(&lock, |status| {
        status.is_some_and(|status| status.matches(status_pid, expected))
    })?;
    println!("{message}");
    Ok(())
}

pub fn pause(database: &Path) -> Result<(), Box<dyn Error>> {
    change(database, Request::Pause)
}

pub fn resume(database: &Path) -> Result<(), Box<dyn Error>> {
    change(database, Request::Resume)
}

pub fn status(database: &Path) -> Result<(), Box<dyn Error>> {
    match instance::inspect(&lock_path(database)?)? {
        Some(status) => println!("{}, pid {}", status.state.name(), status.pid),
        None => println!("stopped"),
    }
    Ok(())
}
