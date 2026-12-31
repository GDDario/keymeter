use std::{
    fs::{self, OpenOptions},
    io,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
};

use keymeter_collector::platform::windows::control;
use windows_sys::Win32::System::Threading::{CREATE_NEW_PROCESS_GROUP, DETACHED_PROCESS};

pub use keymeter_collector::platform::windows::{
    control::{ensure_interactive_session as ensure_session, listen},
    raw_input::start as start_capture,
};

pub fn user_lock() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(|directory| PathBuf::from(directory).join(r"keymeter\keymeter.lock"))
}

pub fn prepare_lock_directory(lock: &Path) -> io::Result<()> {
    lock.parent().map_or(Ok(()), fs::create_dir_all)
}

pub fn make_private(log: &mut OpenOptions) -> &mut OpenOptions {
    log
}

pub fn detach(monitor: &mut Command) -> io::Result<&mut Command> {
    control::keep_standard_handles_private()?;
    Ok(monitor.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP))
}
