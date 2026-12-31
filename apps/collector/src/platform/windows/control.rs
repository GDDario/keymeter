#![allow(unsafe_code)]

use std::{
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::null,
    sync::{Arc, atomic::Ordering},
    thread,
    time::Duration,
};

use windows_sys::{
    Win32::{
        Foundation::{
            ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation,
            WAIT_OBJECT_0,
        },
        System::{
            Console::{
                CTRL_BREAK_EVENT, CTRL_C_EVENT, GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE,
                STD_OUTPUT_HANDLE, SetConsoleCtrlHandler,
            },
            StationsAndDesktops::{
                GetProcessWindowStation, GetUserObjectInformationW, UOI_FLAGS, USEROBJECTFLAGS,
            },
            Threading::{
                CreateEventW, EVENT_MODIFY_STATE, INFINITE, OpenEventW, SetEvent,
                WaitForMultipleObjects,
            },
        },
    },
    core::BOOL,
};

use crate::infrastructure::{
    instance::Request,
    monitor::{Controls, PAUSE_REQUEST, RESUME_REQUEST},
};

const REQUESTS: [Request; 3] = [Request::Stop, Request::Pause, Request::Resume];
const WINDOW_STATION_IS_VISIBLE: u32 = 1;
const LONGER_THAN_THE_FINAL_SAVE: Duration = Duration::from_secs(30);

fn event_name(pid: u32, request: Request) -> Vec<u16> {
    let request = match request {
        Request::Stop => "stop",
        Request::Pause => "pause",
        Request::Resume => "resume",
    };
    format!("Local\\keymeter-{pid}-{request}\0")
        .encode_utf16()
        .collect()
}

fn create_event(name: &[u16]) -> io::Result<OwnedHandle> {
    // SAFETY: the name is null-terminated and outlives the call, and default security attributes
    // are requested with a null pointer.
    let event = unsafe { CreateEventW(null(), 0, 0, name.as_ptr()) };
    if event.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the call takes no arguments and directly follows the call it reports on.
    let already_exists = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    // SAFETY: the handle was just opened and nothing else owns it.
    let event = unsafe { OwnedHandle::from_raw_handle(event) };
    if already_exists {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "the control events of this process already exist",
        ));
    }
    Ok(event)
}

pub fn listen(controls: &Controls) -> io::Result<()> {
    let pid = std::process::id();
    let events = REQUESTS
        .iter()
        .map(|&request| create_event(&event_name(pid, request)))
        .collect::<io::Result<Vec<_>>>()?;
    let stop = Arc::clone(&controls.stop);
    let request = Arc::clone(&controls.request);
    thread::Builder::new()
        .name("controls".into())
        .spawn(move || {
            let handles: Vec<HANDLE> = events.iter().map(AsRawHandle::as_raw_handle).collect();
            loop {
                // SAFETY: the handles stay open while `events` lives, and the count matches them.
                let signaled = unsafe {
                    WaitForMultipleObjects(handles.len() as u32, handles.as_ptr(), 0, INFINITE)
                };
                match REQUESTS.get(signaled.wrapping_sub(WAIT_OBJECT_0) as usize) {
                    Some(Request::Stop) => stop.store(true, Ordering::SeqCst),
                    Some(Request::Pause) => request.store(PAUSE_REQUEST, Ordering::SeqCst),
                    Some(Request::Resume) => request.store(RESUME_REQUEST, Ordering::SeqCst),
                    None => {
                        stop.store(true, Ordering::SeqCst);
                        return;
                    }
                }
            }
        })?;
    // SAFETY: the handler is a static function that touches no shared state.
    if unsafe { SetConsoleCtrlHandler(Some(on_console_event), 1) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub fn send(pid: u32, request: Request) -> io::Result<()> {
    let name = event_name(pid, request);
    // SAFETY: the name is null-terminated and outlives the call.
    let event = unsafe { OpenEventW(EVENT_MODIFY_STATE, 0, name.as_ptr()) };
    if event.is_null() {
        let error = io::Error::last_os_error();
        return Err(io::Error::new(
            error.kind(),
            format!("monitor {pid} cannot be controlled from this session: {error}"),
        ));
    }
    // SAFETY: the handle was just opened and nothing else owns it.
    let event = unsafe { OwnedHandle::from_raw_handle(event) };
    // SAFETY: the handle stays open for the duration of the call.
    if unsafe { SetEvent(event.as_raw_handle()) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub fn stop_and_wait_for_exit() {
    if send(std::process::id(), Request::Stop).is_ok() {
        thread::sleep(LONGER_THAN_THE_FINAL_SAVE);
    }
}

unsafe extern "system" fn on_console_event(event: u32) -> BOOL {
    if event == CTRL_C_EVENT || event == CTRL_BREAK_EVENT {
        return BOOL::from(send(std::process::id(), Request::Stop).is_ok());
    }
    stop_and_wait_for_exit();
    0
}

pub fn ensure_interactive_session() -> io::Result<()> {
    let mut flags = USEROBJECTFLAGS::default();
    // SAFETY: the window station handle is owned by the process and must not be closed; the
    // pointer and size describe a live local of the type UOI_FLAGS returns.
    let known = unsafe {
        GetUserObjectInformationW(
            GetProcessWindowStation(),
            UOI_FLAGS,
            (&raw mut flags).cast(),
            size_of::<USEROBJECTFLAGS>() as u32,
            std::ptr::null_mut(),
        )
    };
    if known == 0 {
        return Err(io::Error::last_os_error());
    }
    ensure_visible(flags.dwFlags)
}

fn ensure_visible(window_station_flags: u32) -> io::Result<()> {
    if window_station_flags & WINDOW_STATION_IS_VISIBLE == 0 {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "no interactive desktop is available; run keymeter in a signed-in desktop session",
        ));
    }
    Ok(())
}

pub fn keep_standard_handles_private() -> io::Result<()> {
    for kind in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
        // SAFETY: the call takes no pointers and the returned handle stays owned by the process.
        let handle = unsafe { GetStdHandle(kind) };
        if handle.is_null() {
            continue;
        }
        // SAFETY: the handle belongs to this process, and only its inheritance flag changes.
        if unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0) } == 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::time::Instant;

    use super::*;

    #[test]
    fn requests_reach_the_controls_of_the_listening_process() {
        let controls = Controls::default();
        let pid = std::process::id();
        assert!(send(pid, Request::Stop).is_err());
        listen(&controls).unwrap();
        assert!(listen(&Controls::default()).is_err());
        let wait_for = |done: &dyn Fn() -> bool| {
            let deadline = Instant::now() + Duration::from_secs(5);
            while !done() {
                assert!(Instant::now() < deadline, "the request did not arrive");
                thread::yield_now();
            }
        };
        for (request, expected) in [
            (Request::Pause, PAUSE_REQUEST),
            (Request::Resume, RESUME_REQUEST),
        ] {
            send(pid, request).unwrap();
            wait_for(&|| controls.request.load(Ordering::SeqCst) == expected);
        }
        assert!(!controls.stop.load(Ordering::SeqCst));
        send(pid, Request::Stop).unwrap();
        wait_for(&|| controls.stop.load(Ordering::SeqCst));
    }

    #[test]
    fn session_without_a_visible_desktop_is_refused() {
        let error = ensure_visible(0).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::Unsupported);
        assert!(error.to_string().contains("interactive desktop"));
        assert!(ensure_visible(WINDOW_STATION_IS_VISIBLE).is_ok());
    }
}
