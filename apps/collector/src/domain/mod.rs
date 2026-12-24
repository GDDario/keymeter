use std::{error::Error, fmt};

use chrono::{DateTime, NaiveDate, Utc};

#[derive(Clone, Copy)]
pub enum ActivityEvent {
    KeyPress {
        occurred_at: DateTime<Utc>,
    },
    Click {
        occurred_at: DateTime<Utc>,
    },
    Scroll {
        occurred_at: DateTime<Utc>,
    },
    Motion {
        occurred_at: DateTime<Utc>,
        units: u64,
    },
}

impl ActivityEvent {
    pub fn occurred_at(&self) -> DateTime<Utc> {
        match *self {
            Self::KeyPress { occurred_at }
            | Self::Click { occurred_at }
            | Self::Scroll { occurred_at }
            | Self::Motion { occurred_at, .. } => occurred_at,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CountOverflow;

impl fmt::Display for CountOverflow {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("activity count exceeds supported integer range")
    }
}

impl Error for CountOverflow {}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Counts {
    pub keypresses: u64,
    pub clicks: u64,
    pub scroll_steps: u64,
    pub motion_units: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DailyStatistics {
    day: NaiveDate,
    counts: Counts,
}

impl DailyStatistics {
    pub fn new(day: NaiveDate, counts: Counts) -> Result<Self, CountOverflow> {
        let values = [
            counts.keypresses,
            counts.clicks,
            counts.scroll_steps,
            counts.motion_units,
        ];
        if values.iter().any(|&value| value > i64::MAX as u64) {
            return Err(CountOverflow);
        }
        Ok(Self { day, counts })
    }

    pub fn from_keypresses(day: NaiveDate, keypresses: u64) -> Result<Self, CountOverflow> {
        Self::new(
            day,
            Counts {
                keypresses,
                ..Counts::default()
            },
        )
    }

    pub fn day(&self) -> NaiveDate {
        self.day
    }

    pub fn counts(&self) -> Counts {
        self.counts
    }

    pub fn keypresses(&self) -> u64 {
        self.counts.keypresses
    }

    pub fn record(&mut self, event: ActivityEvent) -> Result<(), CountOverflow> {
        let mut counts = self.counts;
        let (total, amount) = match event {
            ActivityEvent::KeyPress { .. } => (&mut counts.keypresses, 1),
            ActivityEvent::Click { .. } => (&mut counts.clicks, 1),
            ActivityEvent::Scroll { .. } => (&mut counts.scroll_steps, 1),
            ActivityEvent::Motion { units, .. } => (&mut counts.motion_units, units),
        };
        *total = total.checked_add(amount).ok_or(CountOverflow)?;
        *self = Self::new(self.day, counts)?;
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn keypress() -> ActivityEvent {
        ActivityEvent::KeyPress {
            occurred_at: "2026-11-09T12:00:00Z".parse().unwrap(),
        }
    }

    #[test]
    fn keypress_increments_a_daily_total_without_content() {
        let day = "2026-11-09".parse().unwrap();
        let mut statistics = DailyStatistics::from_keypresses(day, 0).unwrap();

        statistics.record(keypress()).unwrap();

        assert_eq!(statistics.day(), day);
        assert_eq!(statistics.keypresses(), 1);
    }

    #[test]
    fn counts_must_fit_sqlite_integer_range() {
        let day = "2026-11-09".parse().unwrap();
        assert_eq!(
            DailyStatistics::from_keypresses(day, i64::MAX as u64 + 1),
            Err(CountOverflow)
        );
        let mut statistics = DailyStatistics::from_keypresses(day, i64::MAX as u64).unwrap();

        assert_eq!(statistics.record(keypress()), Err(CountOverflow));
        assert_eq!(statistics.keypresses(), i64::MAX as u64);
    }

    #[test]
    fn mouse_activity_accumulates_in_its_own_totals() {
        let occurred_at = "2026-11-09T12:00:00Z".parse().unwrap();
        let mut statistics =
            DailyStatistics::new("2026-11-09".parse().unwrap(), Counts::default()).unwrap();
        for event in [
            ActivityEvent::Click { occurred_at },
            ActivityEvent::Scroll { occurred_at },
            ActivityEvent::Motion {
                occurred_at,
                units: 7,
            },
        ] {
            statistics.record(event).unwrap();
        }

        assert_eq!(
            statistics.counts(),
            Counts {
                keypresses: 0,
                clicks: 1,
                scroll_steps: 1,
                motion_units: 7,
            }
        );
    }

    #[test]
    fn motion_overflow_leaves_totals_unchanged() {
        let counts = Counts {
            motion_units: i64::MAX as u64,
            ..Counts::default()
        };
        let mut statistics = DailyStatistics::new("2026-11-09".parse().unwrap(), counts).unwrap();
        let event = ActivityEvent::Motion {
            occurred_at: "2026-11-09T12:00:00Z".parse().unwrap(),
            units: u64::MAX,
        };

        assert_eq!(statistics.record(event), Err(CountOverflow));
        assert_eq!(statistics.counts(), counts);
    }
}
