use std::{collections::BTreeMap, error::Error, fmt};

use chrono::NaiveDate;

use crate::domain::{ActivityEvent, CountOverflow, DailyStatistics};

pub trait StatisticsRepository {
    type Error: Error + Send + Sync + 'static;

    fn add_batch(&mut self, batch: &[DailyStatistics]) -> Result<(), Self::Error>;
    fn daily(&self, day: NaiveDate) -> Result<Option<DailyStatistics>, Self::Error>;
}

#[derive(Debug)]
pub enum RecordError {
    PendingDaysLimit,
    CountOverflow(CountOverflow),
}

impl fmt::Display for RecordError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PendingDaysLimit => formatter
                .write_str("pending day capacity reached; flush before accepting a new day"),
            Self::CountOverflow(error) => error.fmt(formatter),
        }
    }
}

impl Error for RecordError {}

pub struct Collector<R> {
    repository: R,
    pending: BTreeMap<NaiveDate, DailyStatistics>,
    paused: bool,
}

impl<R: StatisticsRepository> Collector<R> {
    pub fn new(repository: R) -> Self {
        Self {
            repository,
            pending: BTreeMap::new(),
            paused: false,
        }
    }

    pub fn record(&mut self, event: ActivityEvent) -> Result<(), RecordError> {
        if self.paused {
            return Ok(());
        }
        let day = event.occurred_at().date_naive();
        if !self.pending.contains_key(&day) && self.pending.len() >= 32 {
            return Err(RecordError::PendingDaysLimit);
        }
        let statistics = self.pending.entry(day).or_insert(
            DailyStatistics::from_keypresses(day, 0).map_err(RecordError::CountOverflow)?,
        );
        statistics.record(event).map_err(RecordError::CountOverflow)
    }

    pub fn pause(&mut self) {
        self.paused = true;
    }

    pub fn resume(&mut self) {
        self.paused = false;
    }

    pub fn flush(&mut self) -> Result<(), R::Error> {
        if self.pending.is_empty() {
            return Ok(());
        }
        let batch: Vec<_> = self.pending.values().copied().collect();
        self.repository.add_batch(&batch)?;
        self.pending.clear();
        Ok(())
    }

    pub fn daily(&self, day: NaiveDate) -> Result<Option<DailyStatistics>, R::Error> {
        self.repository.daily(day)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::{collections::BTreeMap, io};

    use chrono::NaiveDate;

    use super::*;
    use crate::domain::{ActivityEvent, DailyStatistics};

    #[derive(Default)]
    struct MemoryRepository {
        totals: BTreeMap<NaiveDate, u64>,
        writes: usize,
        fail_next: bool,
    }

    impl StatisticsRepository for MemoryRepository {
        type Error = io::Error;

        fn add_batch(&mut self, batch: &[DailyStatistics]) -> Result<(), Self::Error> {
            if std::mem::take(&mut self.fail_next) {
                return Err(io::Error::other("injected storage failure"));
            }
            for statistics in batch {
                *self.totals.entry(statistics.day()).or_default() += statistics.keypresses();
            }
            self.writes += 1;
            Ok(())
        }

        fn daily(&self, day: NaiveDate) -> Result<Option<DailyStatistics>, Self::Error> {
            Ok(self
                .totals
                .get(&day)
                .map(|&total| DailyStatistics::from_keypresses(day, total).unwrap()))
        }
    }

    fn keypress(timestamp: &str) -> ActivityEvent {
        ActivityEvent::KeyPress {
            occurred_at: timestamp.parse().unwrap(),
        }
    }

    #[test]
    fn records_in_memory_and_flushes_once_without_replaying_acknowledged_counts() {
        let day = "2026-11-09".parse().unwrap();
        let mut collector = Collector::new(MemoryRepository::default());
        collector.record(keypress("2026-11-09T10:00:00Z")).unwrap();
        collector.record(keypress("2026-11-09T11:00:00Z")).unwrap();

        assert_eq!(collector.daily(day).unwrap(), None);
        assert_eq!(collector.repository.writes, 0);
        collector.flush().unwrap();
        collector.flush().unwrap();

        assert_eq!(collector.daily(day).unwrap().unwrap().keypresses(), 2);
        assert_eq!(collector.repository.writes, 1);

        collector.record(keypress("2026-11-09T12:00:00Z")).unwrap();
        collector.flush().unwrap();
        assert_eq!(collector.daily(day).unwrap().unwrap().keypresses(), 3);
    }

    #[test]
    fn failed_flush_keeps_pending_counts_for_retry() {
        let day = "2026-11-09".parse().unwrap();
        let repository = MemoryRepository {
            fail_next: true,
            ..Default::default()
        };
        let mut collector = Collector::new(repository);
        collector.record(keypress("2026-11-09T10:00:00Z")).unwrap();

        assert!(collector.flush().is_err());
        assert_eq!(collector.daily(day).unwrap(), None);
        collector.flush().unwrap();
        assert_eq!(collector.daily(day).unwrap().unwrap().keypresses(), 1);
    }

    #[test]
    fn buckets_use_utc_across_midnight_and_out_of_order_input() {
        let mut collector = Collector::new(MemoryRepository::default());
        collector.record(keypress("2026-11-10T00:00:00Z")).unwrap();
        collector.record(keypress("2026-11-09T23:59:59Z")).unwrap();
        collector
            .record(keypress("2026-11-10T00:30:00+02:00"))
            .unwrap();
        collector.flush().unwrap();

        assert_eq!(
            collector
                .daily("2026-11-09".parse().unwrap())
                .unwrap()
                .unwrap()
                .keypresses(),
            2
        );
        assert_eq!(
            collector
                .daily("2026-11-10".parse().unwrap())
                .unwrap()
                .unwrap()
                .keypresses(),
            1
        );
    }

    #[test]
    fn offsets_and_clock_rollback_do_not_reclassify_committed_days() {
        let mut collector = Collector::new(MemoryRepository::default());
        collector
            .record(keypress("2026-11-10T00:30:00+02:00"))
            .unwrap();
        collector
            .record(keypress("2026-11-09T20:30:00-04:00"))
            .unwrap();
        collector.flush().unwrap();
        collector.record(keypress("2026-11-09T23:00:00Z")).unwrap();
        collector.flush().unwrap();
        assert_eq!(
            collector
                .daily("2026-11-09".parse().unwrap())
                .unwrap()
                .unwrap()
                .keypresses(),
            2
        );
        assert_eq!(
            collector
                .daily("2026-11-10".parse().unwrap())
                .unwrap()
                .unwrap()
                .keypresses(),
            1
        );
    }

    #[test]
    fn pending_days_are_bounded_and_capacity_recovers_after_flush() {
        let mut collector = Collector::new(MemoryRepository::default());
        let start: chrono::DateTime<chrono::Utc> = "2026-01-01T00:00:00Z".parse().unwrap();
        for offset in 0..32 {
            collector
                .record(ActivityEvent::KeyPress {
                    occurred_at: start + chrono::Duration::days(offset),
                })
                .unwrap();
        }
        let next = ActivityEvent::KeyPress {
            occurred_at: start + chrono::Duration::days(32),
        };
        assert!(collector.record(next).is_err());
        collector
            .record(ActivityEvent::KeyPress { occurred_at: start })
            .unwrap();
        collector.flush().unwrap();
        assert_eq!(
            collector
                .daily(start.date_naive())
                .unwrap()
                .unwrap()
                .keypresses(),
            2
        );
        assert_eq!(
            collector
                .daily((start + chrono::Duration::days(32)).date_naive())
                .unwrap(),
            None
        );
        collector.record(next).unwrap();
        collector.flush().unwrap();
        assert_eq!(
            collector
                .daily((start + chrono::Duration::days(32)).date_naive())
                .unwrap()
                .unwrap()
                .keypresses(),
            1
        );
    }

    #[test]
    fn paused_collector_discards_input_instead_of_buffering_it() {
        let day = "2026-11-09".parse().unwrap();
        let mut collector = Collector::new(MemoryRepository::default());
        collector.record(keypress("2026-11-09T10:00:00Z")).unwrap();
        collector.pause();
        collector.record(keypress("2026-11-09T11:00:00Z")).unwrap();
        collector.resume();
        collector.record(keypress("2026-11-09T12:00:00Z")).unwrap();
        collector.flush().unwrap();

        assert_eq!(collector.daily(day).unwrap().unwrap().keypresses(), 2);
    }
}
