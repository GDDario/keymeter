use chrono::{DateTime, Utc};

use crate::domain::ActivityEvent;
#[cfg(test)]
use crate::domain::{Counts, DailyStatistics};

#[derive(Clone, Copy)]
pub enum RawInput {
    Key { repeat: bool },
    Button { button: u32 },
    Motion { dx: f64, dy: f64 },
}

#[derive(Default)]
pub struct Normalizer {
    fraction: f64,
}

impl Normalizer {
    pub fn normalize(
        &mut self,
        input: RawInput,
        occurred_at: DateTime<Utc>,
    ) -> Option<ActivityEvent> {
        match input {
            RawInput::Key { repeat: false } => Some(ActivityEvent::KeyPress { occurred_at }),
            RawInput::Key { repeat: true } | RawInput::Button { button: 0 } => None,
            RawInput::Button { button: 4..=7 } => Some(ActivityEvent::Scroll { occurred_at }),
            RawInput::Button { .. } => Some(ActivityEvent::Click { occurred_at }),
            RawInput::Motion { dx, dy } => {
                let distance = self.fraction + dx.hypot(dy);
                if !distance.is_finite() {
                    return None;
                }
                self.fraction = distance.fract();
                let units = distance.trunc() as u64;
                (units > 0).then_some(ActivityEvent::Motion { occurred_at, units })
            }
        }
    }
}

pub fn pointer_delta(mask: &[u32], values: impl IntoIterator<Item = f64>) -> (f64, f64) {
    let bits = mask.first().copied().unwrap_or(0);
    let mut values = values.into_iter();
    let mut axis = |index: u32| {
        if bits & (1 << index) == 0 {
            0.0
        } else {
            values.next().unwrap_or(0.0)
        }
    };
    let dx = axis(0);
    let dy = axis(1);
    (dx, dy)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn now() -> DateTime<Utc> {
        "2026-11-09T12:00:00Z".parse().unwrap()
    }

    fn counts(inputs: &[RawInput]) -> Counts {
        let mut normalizer = Normalizer::default();
        let mut statistics = DailyStatistics::new(now().date_naive(), Counts::default()).unwrap();
        for &input in inputs {
            if let Some(event) = normalizer.normalize(input, now()) {
                statistics.record(event).unwrap();
            }
        }
        statistics.counts()
    }

    #[test]
    fn auto_repeat_is_not_a_new_keypress() {
        let inputs = [
            RawInput::Key { repeat: false },
            RawInput::Key { repeat: true },
        ];
        assert_eq!(counts(&inputs).keypresses, 1);
    }

    #[test]
    fn wheel_buttons_are_scroll_steps_and_other_buttons_are_clicks() {
        let inputs: Vec<_> = (0..=9).map(|button| RawInput::Button { button }).collect();
        let totals = counts(&inputs);
        assert_eq!((totals.clicks, totals.scroll_steps), (5, 4));
    }

    #[test]
    fn motion_is_distance_with_fractions_carried_over() {
        let slow = RawInput::Motion { dx: 0.4, dy: 0.0 };
        assert_eq!(counts(&[slow; 5]).motion_units, 2);
        let diagonal = RawInput::Motion { dx: -3.0, dy: 4.0 };
        assert_eq!(counts(&[diagonal]).motion_units, 5);
        let invalid = RawInput::Motion {
            dx: f64::NAN,
            dy: 1.0,
        };
        assert_eq!(counts(&[invalid, diagonal]).motion_units, 5);
    }

    #[test]
    fn only_horizontal_and_vertical_axes_are_motion() {
        assert_eq!(pointer_delta(&[0b1111], [1.0, 2.0, 50.0, 60.0]), (1.0, 2.0));
        assert_eq!(pointer_delta(&[0b0110], [2.0, 50.0]), (0.0, 2.0));
        assert_eq!(pointer_delta(&[], []), (0.0, 0.0));
    }
}
