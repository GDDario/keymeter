#![allow(unsafe_code)]

use std::{
    io,
    mem::MaybeUninit,
    ptr::{null, null_mut},
    sync::{atomic::Ordering, mpsc::sync_channel},
    thread::{self, JoinHandle},
};

use chrono::Utc;
use windows_sys::{
    Win32::{
        Foundation::{ERROR_CLASS_ALREADY_EXISTS, HWND, LPARAM, LRESULT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Input::{
                GetRawInputData, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER, RID_INPUT,
                RIDEV_INPUTSINK, RIM_TYPEKEYBOARD, RIM_TYPEMOUSE, RegisterRawInputDevices,
            },
            WindowsAndMessaging::{
                CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, MSG,
                RegisterClassW, WM_ENDSESSION, WM_INPUT, WNDCLASSW,
            },
        },
    },
    core::PCWSTR,
    w,
};

use super::{
    control,
    normalize::{Normalizer, RawInput},
};
use crate::infrastructure::monitor::EventSink;

const WINDOW_CLASS: PCWSTR = w!("KeyMeterCapture");
const GENERIC_DESKTOP_PAGE: u16 = 1;
const MOUSE_USAGE: u16 = 2;
const KEYBOARD_USAGE: u16 = 6;

struct CaptureWindow(HWND);

impl CaptureWindow {
    fn create() -> io::Result<Self> {
        // SAFETY: a null name requests the module of the running executable.
        let instance = unsafe { GetModuleHandleW(null()) };
        let class = WNDCLASSW {
            lpfnWndProc: Some(on_window_message),
            hInstance: instance,
            lpszClassName: WINDOW_CLASS,
            ..WNDCLASSW::default()
        };
        // SAFETY: the class name is a static string and the procedure is a static function.
        if unsafe { RegisterClassW(&class) } == 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() != Some(ERROR_CLASS_ALREADY_EXISTS as i32) {
                return Err(error);
            }
        }
        // SAFETY: the class is registered, and the remaining pointers are optional.
        let window = unsafe {
            CreateWindowExW(
                0,
                WINDOW_CLASS,
                null(),
                0,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                instance,
                null(),
            )
        };
        if window.is_null() {
            return Err(io::Error::last_os_error());
        }
        let window = Self(window);
        let devices = [MOUSE_USAGE, KEYBOARD_USAGE].map(|usage| RAWINPUTDEVICE {
            usUsagePage: GENERIC_DESKTOP_PAGE,
            usUsage: usage,
            dwFlags: RIDEV_INPUTSINK,
            hwndTarget: window.0,
        });
        // SAFETY: the pointer and count describe a live array, and the size matches its elements.
        let registered = unsafe {
            RegisterRawInputDevices(
                devices.as_ptr(),
                devices.len() as u32,
                size_of::<RAWINPUTDEVICE>() as u32,
            )
        };
        if registered == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(window)
    }

    fn pump(&self, sink: &EventSink) -> io::Result<()> {
        let mut normalizer = Normalizer::default();
        let dropped = sink.dropped();
        loop {
            let mut message = MSG::default();
            // SAFETY: the pointer refers to a live local; a null window selects this thread.
            match unsafe { GetMessageW(&mut message, null_mut(), 0, 0) } {
                -1 => return Err(io::Error::last_os_error()),
                0 => return Err(io::Error::other("the capture window was closed")),
                _ => {}
            }
            if message.message == WM_INPUT {
                match read(message.lParam as HRAWINPUT) {
                    Ok(Some(input)) => {
                        if !normalizer.normalize(input, Utc::now(), |event| sink.offer(event)) {
                            return Ok(());
                        }
                    }
                    Ok(None) => {}
                    Err(_) => {
                        dropped.fetch_add(1, Ordering::Relaxed);
                    }
                }
            }
            // SAFETY: the message was filled by GetMessageW. Dispatching WM_INPUT lets the default
            // procedure release its data.
            unsafe { DispatchMessageW(&message) };
        }
    }
}

impl Drop for CaptureWindow {
    fn drop(&mut self) {
        // SAFETY: the window was created by this thread and is destroyed once.
        unsafe { DestroyWindow(self.0) };
    }
}

unsafe extern "system" fn on_window_message(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_ENDSESSION && wparam != 0 {
        control::stop_and_wait_for_exit();
        return 0;
    }
    // SAFETY: the arguments are forwarded unchanged from the system.
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

fn read(handle: HRAWINPUT) -> io::Result<Option<RawInput>> {
    let mut input = MaybeUninit::<RAWINPUT>::zeroed();
    let mut size = size_of::<RAWINPUT>() as u32;
    // SAFETY: the pointer and size describe a live, aligned local. A stale handle is reported as an
    // error, and only keyboards and mice are registered, so the data fits.
    let copied = unsafe {
        GetRawInputData(
            handle,
            RID_INPUT,
            input.as_mut_ptr().cast(),
            &mut size,
            size_of::<RAWINPUTHEADER>() as u32,
        )
    };
    if copied == u32::MAX {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the value was zeroed, which is valid for every field, and then filled by the system.
    let input = unsafe { input.assume_init() };
    Ok(match input.header.dwType {
        RIM_TYPEKEYBOARD => {
            // SAFETY: the header identifies the active union field.
            let keyboard = unsafe { input.data.keyboard };
            Some(RawInput::Key {
                keyboard: input.header.hDevice as usize,
                make_code: keyboard.MakeCode,
                flags: keyboard.Flags,
                virtual_key: keyboard.VKey,
            })
        }
        RIM_TYPEMOUSE => {
            // SAFETY: the header identifies the active union field, and the button fields are plain
            // integers that overlap an integer of the same size.
            let (mouse, buttons) = unsafe {
                let mouse = input.data.mouse;
                (mouse, mouse.Anonymous.Anonymous)
            };
            Some(RawInput::Mouse {
                flags: mouse.usFlags,
                button_flags: buttons.usButtonFlags,
                button_data: buttons.usButtonData,
                dx: mouse.lLastX,
                dy: mouse.lLastY,
            })
        }
        _ => None,
    })
}

pub fn start(sink: EventSink) -> io::Result<JoinHandle<io::Result<()>>> {
    let (ready, started) = sync_channel(1);
    let capture = thread::Builder::new()
        .name("capture".into())
        .spawn(move || {
            let window = match CaptureWindow::create() {
                Ok(window) => window,
                Err(error) => {
                    let _ = ready.send(Err(error));
                    return Ok(());
                }
            };
            let _ = ready.send(Ok(()));
            window.pump(&sink)
        })?;
    started
        .recv()
        .map_err(|_| io::Error::other("capture thread failed to start"))??;
    Ok(capture)
}
