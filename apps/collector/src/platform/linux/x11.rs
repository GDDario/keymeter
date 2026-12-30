use std::{collections::HashMap, error::Error, io};

use chrono::Utc;
use x11rb::{
    connection::Connection,
    protocol::{
        Event,
        xinput::{self, ConnectionExt, DeviceClassData, Fp3232, ValuatorMode, XIEventMask},
    },
    rust_connection::RustConnection,
};

use super::normalize::{Normalizer, RawInput, pointer_delta};
use crate::infrastructure::monitor::EventSink;

type CaptureError = Box<dyn Error + Send + Sync>;

const ALL_DEVICES: u16 = 0;
const ALL_MASTER_DEVICES: u16 = 1;

pub fn ensure_supported_session(
    session_type: Option<&str>,
    wayland_display: Option<&str>,
    display: Option<&str>,
) -> io::Result<()> {
    let unsupported = |message| Err(io::Error::new(io::ErrorKind::Unsupported, message));
    if session_type == Some("wayland") || wayland_display.is_some_and(|name| !name.is_empty()) {
        return unsupported("Wayland sessions are not supported; use an X11 session");
    }
    if display.is_none_or(str::is_empty) {
        return unsupported("no X11 display is available");
    }
    Ok(())
}

pub struct X11Capture {
    connection: RustConnection,
    relative_devices: HashMap<u16, bool>,
    normalizer: Normalizer,
}

impl X11Capture {
    pub fn connect() -> Result<Self, CaptureError> {
        Self::connect_display(None)
    }

    pub fn connect_to(display: &str) -> Result<Self, CaptureError> {
        Self::connect_display(Some(display))
    }

    fn connect_display(display: Option<&str>) -> Result<Self, CaptureError> {
        let (connection, screen) = x11rb::connect(display)?;
        let version = connection.xinput_xi_query_version(2, 2)?.reply()?;
        if (version.major_version, version.minor_version) < (2, 1) {
            return Err("XInput 2.1 or newer is required".into());
        }
        let root = connection
            .setup()
            .roots
            .get(screen)
            .ok_or("X11 screen is unavailable")?
            .root;
        let masks = [
            xinput::EventMask {
                deviceid: ALL_MASTER_DEVICES,
                mask: vec![
                    XIEventMask::RAW_KEY_PRESS
                        | XIEventMask::RAW_BUTTON_PRESS
                        | XIEventMask::RAW_MOTION,
                ],
            },
            xinput::EventMask {
                deviceid: ALL_DEVICES,
                mask: vec![XIEventMask::HIERARCHY],
            },
        ];
        connection.xinput_xi_select_events(root, &masks)?.check()?;
        Ok(Self {
            connection,
            relative_devices: HashMap::new(),
            normalizer: Normalizer::default(),
        })
    }

    pub fn run(mut self, sink: EventSink) -> Result<(), CaptureError> {
        loop {
            let input = match self.connection.wait_for_event()? {
                Event::XinputRawKeyPress(event) => RawInput::Key {
                    repeat: u32::from(event.flags) & u32::from(xinput::KeyEventFlags::KEY_REPEAT)
                        != 0,
                },
                Event::XinputRawButtonPress(event) => RawInput::Button {
                    button: event.detail,
                },
                Event::XinputRawMotion(event) => {
                    if !self.is_relative(event.sourceid) {
                        continue;
                    }
                    let (dx, dy) = pointer_delta(
                        &event.valuator_mask,
                        event.axisvalues_raw.iter().map(|&value| to_f64(value)),
                    );
                    RawInput::Motion { dx, dy }
                }
                Event::XinputHierarchy(_) => {
                    self.relative_devices.clear();
                    continue;
                }
                _ => continue,
            };
            if let Some(event) = self.normalizer.normalize(input, Utc::now())
                && !sink.offer(event)
            {
                return Ok(());
            }
        }
    }

    fn is_relative(&mut self, device: u16) -> bool {
        if let Some(&relative) = self.relative_devices.get(&device) {
            return relative;
        }
        let Some(reply) = self
            .connection
            .xinput_xi_query_device(device)
            .ok()
            .and_then(|cookie| cookie.reply().ok())
        else {
            return false;
        };
        let relative = reply
            .infos
            .iter()
            .flat_map(|info| &info.classes)
            .any(|class| {
                matches!(&class.data, DeviceClassData::Valuator(axis)
                    if axis.number == 0 && axis.mode == ValuatorMode::RELATIVE)
            });
        self.relative_devices.insert(device, relative);
        relative
    }
}

fn to_f64(value: Fp3232) -> f64 {
    f64::from(value.integral) + f64::from(value.frac) / (f64::from(u32::MAX) + 1.0)
}
