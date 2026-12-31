use std::{
    error::Error,
    fs::OpenOptions,
    io,
    os::unix::{fs::OpenOptionsExt, process::CommandExt},
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
    thread::{self, JoinHandle},
};

use keymeter_collector::{
    infrastructure::monitor::{Controls, EventSink, PAUSE_REQUEST, RESUME_REQUEST},
    platform::linux::x11::{X11Capture, ensure_supported_session},
};
use signal_hook::{
    consts::{SIGHUP, SIGINT, SIGTERM, SIGUSR1, SIGUSR2},
    flag::{register, register_usize},
};

pub fn user_lock() -> Option<PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(|directory| PathBuf::from(directory).join("keymeter.lock"))
}

pub fn ensure_session() -> io::Result<()> {
    let variable = |name| std::env::var(name).ok();
    ensure_supported_session(
        variable("XDG_SESSION_TYPE").as_deref(),
        variable("WAYLAND_DISPLAY").as_deref(),
        variable("DISPLAY").as_deref(),
    )
}

pub fn listen(controls: &Controls) -> io::Result<()> {
    for signal in [SIGHUP, SIGINT, SIGTERM] {
        register(signal, Arc::clone(&controls.stop))?;
    }
    register_usize(SIGUSR1, Arc::clone(&controls.request), PAUSE_REQUEST)?;
    register_usize(SIGUSR2, Arc::clone(&controls.request), RESUME_REQUEST)?;
    Ok(())
}

type Capture = JoinHandle<Result<(), Box<dyn Error + Send + Sync>>>;

pub fn start_capture(sink: EventSink) -> Result<Capture, Box<dyn Error>> {
    let capture = X11Capture::connect().map_err(|error| error.to_string())?;
    Ok(thread::spawn(move || capture.run(sink)))
}

pub fn prepare_lock_directory(_lock: &Path) -> io::Result<()> {
    Ok(())
}

pub fn make_private(log: &mut OpenOptions) -> &mut OpenOptions {
    log.mode(0o600)
}

pub fn detach(monitor: &mut Command) -> io::Result<&mut Command> {
    Ok(monitor.process_group(0))
}
