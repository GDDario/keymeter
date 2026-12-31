use std::collections::HashMap;

use chrono::{DateTime, Utc};
use windows_sys::Win32::UI::{
    Input::MOUSE_MOVE_ABSOLUTE,
    WindowsAndMessaging::{
        RI_KEY_BREAK, RI_KEY_E0, RI_KEY_E1, RI_MOUSE_BUTTON_4_DOWN, RI_MOUSE_BUTTON_5_DOWN,
        RI_MOUSE_HWHEEL, RI_MOUSE_LEFT_BUTTON_DOWN, RI_MOUSE_MIDDLE_BUTTON_DOWN,
        RI_MOUSE_RIGHT_BUTTON_DOWN, RI_MOUSE_WHEEL, WHEEL_DELTA,
    },
};

use crate::{domain::ActivityEvent, platform::distance::Distance};

#[derive(Clone, Copy)]
pub enum RawInput {
    Key {
        keyboard: usize,
        make_code: u16,
        flags: u16,
        virtual_key: u16,
    },
    Mouse {
        flags: u16,
        button_flags: u16,
        button_data: u16,
        dx: i32,
        dy: i32,
    },
}

const MAX_KEYBOARDS: usize = 16;
const OVERRUN: u16 = 0xFF;
const ADDED_BY_DRIVER: u16 = 0xFF;
const PREFIXES: u16 = (RI_KEY_E0 | RI_KEY_E1) as u16;
const BUTTONS_DOWN: u16 = (RI_MOUSE_LEFT_BUTTON_DOWN
    | RI_MOUSE_RIGHT_BUTTON_DOWN
    | RI_MOUSE_MIDDLE_BUTTON_DOWN
    | RI_MOUSE_BUTTON_4_DOWN
    | RI_MOUSE_BUTTON_5_DOWN) as u16;

#[derive(Default)]
struct Wheel {
    remainder: i32,
}

impl Wheel {
    fn turn(&mut self, delta: i16) -> u32 {
        let total = self.remainder + i32::from(delta);
        self.remainder = total % WHEEL_DELTA as i32;
        (total / WHEEL_DELTA as i32).unsigned_abs()
    }
}

#[derive(Default)]
pub struct Normalizer {
    held: HashMap<usize, (u16, u16)>,
    vertical: Wheel,
    horizontal: Wheel,
    distance: Distance,
}

impl Normalizer {
    pub fn normalize(
        &mut self,
        input: RawInput,
        occurred_at: DateTime<Utc>,
        mut emit: impl FnMut(ActivityEvent) -> bool,
    ) -> bool {
        match input {
            RawInput::Key {
                keyboard,
                make_code,
                flags,
                virtual_key,
            } => {
                if make_code == OVERRUN || virtual_key == ADDED_BY_DRIVER {
                    return true;
                }
                let key = (make_code, flags & PREFIXES);
                if flags & RI_KEY_BREAK as u16 != 0 {
                    if self.held.get(&keyboard) == Some(&key) {
                        self.held.remove(&keyboard);
                    }
                    return true;
                }
                if self.held.len() >= MAX_KEYBOARDS && !self.held.contains_key(&keyboard) {
                    self.held.clear();
                }
                self.held.insert(keyboard, key) == Some(key)
                    || emit(ActivityEvent::KeyPress { occurred_at })
            }
            RawInput::Mouse {
                flags,
                button_flags,
                button_data,
                dx,
                dy,
            } => {
                let clicks = (button_flags & BUTTONS_DOWN).count_ones();
                let mut steps = 0;
                if button_flags & RI_MOUSE_WHEEL as u16 != 0 {
                    steps += self.vertical.turn(button_data as i16);
                }
                if button_flags & RI_MOUSE_HWHEEL as u16 != 0 {
                    steps += self.horizontal.turn(button_data as i16);
                }
                let units = if flags & MOUSE_MOVE_ABSOLUTE == 0 {
                    self.distance.advance(f64::from(dx), f64::from(dy))
                } else {
                    None
                };
                (0..clicks).all(|_| emit(ActivityEvent::Click { occurred_at }))
                    && (0..steps).all(|_| emit(ActivityEvent::Scroll { occurred_at }))
                    && units.is_none_or(|units| emit(ActivityEvent::Motion { occurred_at, units }))
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::domain::{Counts, DailyStatistics};

    const A: u16 = 0x1E;
    const B: u16 = 0x30;
    const CONTROL: u16 = 0x1D;

    fn now() -> DateTime<Utc> {
        "2026-11-09T12:00:00Z".parse().unwrap()
    }

    fn counts(inputs: &[RawInput]) -> Counts {
        let mut normalizer = Normalizer::default();
        let mut statistics = DailyStatistics::new(now().date_naive(), Counts::default()).unwrap();
        for &input in inputs {
            assert!(normalizer.normalize(input, now(), |event| {
                statistics.record(event).unwrap();
                true
            }));
        }
        statistics.counts()
    }

    fn key(keyboard: usize, make_code: u16, flags: u32) -> RawInput {
        RawInput::Key {
            keyboard,
            make_code,
            flags: flags as u16,
            virtual_key: 0x41,
        }
    }

    fn down(make_code: u16) -> RawInput {
        key(1, make_code, 0)
    }

    fn up(make_code: u16) -> RawInput {
        key(1, make_code, RI_KEY_BREAK)
    }

    fn buttons(button_flags: u32) -> RawInput {
        RawInput::Mouse {
            flags: 0,
            button_flags: button_flags as u16,
            button_data: 0,
            dx: 0,
            dy: 0,
        }
    }

    fn wheel(direction: u32, delta: i16) -> RawInput {
        RawInput::Mouse {
            flags: 0,
            button_flags: direction as u16,
            button_data: delta as u16,
            dx: 0,
            dy: 0,
        }
    }

    fn motion(dx: i32, dy: i32) -> RawInput {
        RawInput::Mouse {
            flags: 0,
            button_flags: 0,
            button_data: 0,
            dx,
            dy,
        }
    }

    #[test]
    fn auto_repeat_is_not_a_new_keypress_until_the_key_is_released() {
        assert_eq!(counts(&[down(A), down(A), down(A)]).keypresses, 1);
        assert_eq!(counts(&[down(A), down(A), up(A), down(A)]).keypresses, 2);
    }

    #[test]
    fn overlapping_keys_are_each_counted_once() {
        let rollover = [down(A), down(B), down(B), up(A), down(B), up(B)];
        assert_eq!(counts(&rollover).keypresses, 2);
    }

    #[test]
    fn keys_that_share_a_make_code_are_told_apart_by_their_prefix() {
        let left_and_right_control = [down(CONTROL), key(1, CONTROL, RI_KEY_E0)];
        assert_eq!(counts(&left_and_right_control).keypresses, 2);
    }

    #[test]
    fn the_same_key_held_on_two_keyboards_is_two_keypresses() {
        let interleaved = [key(1, A, 0), key(2, A, 0), key(1, A, 0), key(2, A, 0)];
        assert_eq!(counts(&interleaved).keypresses, 2);
    }

    #[test]
    fn releases_alone_are_not_keypresses() {
        assert_eq!(counts(&[up(A), up(B)]), Counts::default());
    }

    #[test]
    fn scan_codes_added_by_the_keyboard_driver_are_not_keypresses() {
        let added = |make_code, flags: u32| RawInput::Key {
            keyboard: 1,
            make_code,
            flags: flags as u16,
            virtual_key: 0xFF,
        };
        let print_screen = [added(0x2A, RI_KEY_E0), key(1, 0x37, RI_KEY_E0)];
        assert_eq!(counts(&print_screen).keypresses, 1);
        let pause = [key(1, CONTROL, RI_KEY_E1), added(0x45, 0)];
        assert_eq!(counts(&pause).keypresses, 1);
        let overrun = [down(OVERRUN)];
        assert_eq!(counts(&overrun).keypresses, 0);
    }

    #[test]
    fn keyboards_that_never_report_a_release_do_not_accumulate() {
        let mut normalizer = Normalizer::default();
        for keyboard in 0..10_000 {
            normalizer.normalize(key(keyboard, A, 0), now(), |_| true);
        }
        assert!(normalizer.held.len() <= MAX_KEYBOARDS);
    }

    #[test]
    fn every_button_press_is_a_click_and_releases_are_not() {
        let presses = [0x0001, 0x0004, 0x0010, 0x0040, 0x0100].map(buttons);
        assert_eq!(counts(&presses).clicks, 5);
        let releases = [0x0002, 0x0008, 0x0020, 0x0080, 0x0200].map(buttons);
        assert_eq!(counts(&releases), Counts::default());
    }

    #[test]
    fn one_report_can_carry_several_buttons_a_wheel_step_and_motion() {
        let report = RawInput::Mouse {
            flags: 0,
            button_flags: (RI_MOUSE_LEFT_BUTTON_DOWN | RI_MOUSE_RIGHT_BUTTON_DOWN | RI_MOUSE_WHEEL)
                as u16,
            button_data: WHEEL_DELTA as u16,
            dx: 3,
            dy: -4,
        };
        let expected = Counts {
            keypresses: 0,
            clicks: 2,
            scroll_steps: 1,
            motion_units: 5,
        };
        assert_eq!(counts(&[report]), expected);
    }

    #[test]
    fn scroll_steps_count_both_directions_of_both_wheels() {
        let notches = [
            wheel(RI_MOUSE_WHEEL, 120),
            wheel(RI_MOUSE_WHEEL, -120),
            wheel(RI_MOUSE_HWHEEL, 120),
            wheel(RI_MOUSE_HWHEEL, -360),
        ];
        assert_eq!(counts(&notches).scroll_steps, 6);
    }

    #[test]
    fn high_resolution_wheels_accumulate_into_whole_steps_per_direction() {
        assert_eq!(counts(&[wheel(RI_MOUSE_WHEEL, 30); 7]).scroll_steps, 1);
        assert_eq!(counts(&[wheel(RI_MOUSE_WHEEL, -30); 8]).scroll_steps, 2);
        let diagonal = [wheel(RI_MOUSE_WHEEL, 60), wheel(RI_MOUSE_HWHEEL, 60)];
        assert_eq!(counts(&diagonal).scroll_steps, 0);
        let undone = [wheel(RI_MOUSE_WHEEL, 60), wheel(RI_MOUSE_WHEEL, -60)];
        assert_eq!(counts(&undone.repeat(4)).scroll_steps, 0);
    }

    #[test]
    fn motion_is_distance_with_fractions_carried_over() {
        assert_eq!(counts(&[motion(-3, 4)]).motion_units, 5);
        assert_eq!(counts(&[motion(1, 1); 5]).motion_units, 7);
        assert!(counts(&[motion(i32::MIN, i32::MIN)]).motion_units > 3_000_000_000);
    }

    #[test]
    fn absolute_positions_are_not_distance_but_their_buttons_count() {
        let tablet = RawInput::Mouse {
            flags: MOUSE_MOVE_ABSOLUTE,
            button_flags: RI_MOUSE_LEFT_BUTTON_DOWN as u16,
            button_data: 0,
            dx: 30_000,
            dy: 40_000,
        };
        let expected = Counts {
            clicks: 1,
            ..Counts::default()
        };
        assert_eq!(counts(&[tablet]), expected);
    }

    #[test]
    fn a_closed_queue_stops_normalization() {
        let mut normalizer = Normalizer::default();
        let mut offers = 0;
        let both = buttons(RI_MOUSE_LEFT_BUTTON_DOWN | RI_MOUSE_RIGHT_BUTTON_DOWN);
        assert!(!normalizer.normalize(both, now(), |_| {
            offers += 1;
            false
        }));
        assert_eq!(offers, 1);
    }
}
