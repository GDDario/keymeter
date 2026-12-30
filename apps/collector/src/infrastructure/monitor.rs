use std::{
    error::Error,
    fmt,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError, sync_channel},
    },
    time::{Duration, Instant},
};

use crate::{
    application::{Collector, StatisticsRepository},
    domain::ActivityEvent,
};

const CONTROL_LATENCY: Duration = Duration::from_millis(100);
const DRAIN_LIMIT: usize = 65_536;
const NO_REQUEST: usize = 0;
pub const PAUSE_REQUEST: usize = 1;
pub const RESUME_REQUEST: usize = 2;

#[derive(Debug, PartialEq, Eq)]
pub enum Notice {
    Paused,
    Resumed,
    Problem(String),
}

impl fmt::Display for Notice {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Paused => formatter.write_str("paused"),
            Self::Resumed => formatter.write_str("resumed"),
            Self::Problem(message) => formatter.write_str(message),
        }
    }
}

#[derive(Default)]
pub struct Controls {
    pub stop: Arc<AtomicBool>,
    pub request: Arc<AtomicUsize>,
}

pub struct EventSink {
    sender: Arc<Mutex<Option<SyncSender<ActivityEvent>>>>,
    dropped: Arc<AtomicU64>,
}

impl EventSink {
    pub fn offer(&self, event: ActivityEvent) -> bool {
        let sender = match self.sender.try_lock() {
            Ok(sender) => sender,
            Err(_) => return false,
        };
        let Some(sender) = sender.as_ref() else {
            return false;
        };
        match sender.try_send(event) {
            Ok(()) => true,
            Err(TrySendError::Full(_)) => {
                self.dropped.fetch_add(1, Ordering::Relaxed);
                true
            }
            Err(TrySendError::Disconnected(_)) => false,
        }
    }

    pub fn dropped(&self) -> Arc<AtomicU64> {
        Arc::clone(&self.dropped)
    }
}

impl Drop for EventSink {
    fn drop(&mut self) {
        match self.sender.lock() {
            Ok(mut sender) => {
                sender.take();
            }
            Err(poisoned) => {
                poisoned.into_inner().take();
            }
        }
    }
}

pub struct EventQueue {
    receiver: Receiver<ActivityEvent>,
    sender: Arc<Mutex<Option<SyncSender<ActivityEvent>>>>,
}

impl std::ops::Deref for EventQueue {
    type Target = Receiver<ActivityEvent>;
    fn deref(&self) -> &Self::Target {
        &self.receiver
    }
}

pub fn queue(capacity: usize) -> (EventSink, EventQueue) {
    let (sender, receiver) = sync_channel(capacity);
    let sink = EventSink {
        sender: Arc::new(Mutex::new(Some(sender))),
        dropped: Arc::default(),
    };
    let events = EventQueue {
        receiver,
        sender: Arc::clone(&sink.sender),
    };
    (sink, events)
}

fn record<R: StatisticsRepository>(
    collector: &mut Collector<R>,
    event: ActivityEvent,
    rejected: &mut u64,
) {
    if collector.record(event).is_err() {
        *rejected = rejected.saturating_add(1);
    }
}

fn drain<R: StatisticsRepository>(
    collector: &mut Collector<R>,
    events: &Receiver<ActivityEvent>,
    rejected: &mut u64,
) {
    for event in events.try_iter().take(DRAIN_LIMIT) {
        record(collector, event, rejected);
    }
}

pub fn run<R: StatisticsRepository>(
    collector: &mut Collector<R>,
    events: &EventQueue,
    dropped: &AtomicU64,
    controls: &Controls,
    flush_every: Duration,
    mut report: impl FnMut(Notice),
) -> Result<(), R::Error>
where
    R::Error: Error,
{
    let mut flushed_at = Instant::now();
    let mut reported_drops = 0;
    let mut rejected = 0;
    let mut reported_rejections = 0;
    loop {
        match controls.request.swap(NO_REQUEST, Ordering::SeqCst) {
            PAUSE_REQUEST => {
                drain(collector, events, &mut rejected);
                collector.pause();
                report(Notice::Paused);
            }
            RESUME_REQUEST => {
                drain(collector, events, &mut rejected);
                collector.resume();
                report(Notice::Resumed);
            }
            _ => {}
        }
        let mut finished = controls.stop.load(Ordering::SeqCst);
        if !finished {
            match events.recv_timeout(CONTROL_LATENCY) {
                Ok(event) => record(collector, event, &mut rejected),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => finished = true,
            }
        }
        if finished {
            match events.sender.lock() {
                Ok(mut sender) => {
                    sender.take();
                }
                Err(poisoned) => {
                    poisoned.into_inner().take();
                }
            }
            for event in events.try_iter() {
                record(collector, event, &mut rejected);
            }
        }
        let due = finished || flushed_at.elapsed() >= flush_every;
        let drops = dropped.load(Ordering::Relaxed);
        if due && drops != reported_drops {
            report(Notice::Problem(format!("dropped {drops} events")));
            reported_drops = drops;
        }
        if due && rejected != reported_rejections {
            report(Notice::Problem(format!(
                "monitoring degraded: rejected {rejected} events over the pending day or count limit"
            )));
            reported_rejections = rejected;
        }
        if finished {
            return collector.flush();
        }
        if flushed_at.elapsed() >= flush_every {
            if let Err(error) = collector.flush() {
                report(Notice::Problem(format!(
                    "flush failed, will retry: {error}"
                )));
            }
            flushed_at = Instant::now();
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::{io, sync::atomic::Ordering, time::Duration};

    use chrono::NaiveDate;

    use super::*;
    use crate::{
        application::{Collector, StatisticsRepository},
        domain::{ActivityEvent, DailyStatistics},
    };

    #[derive(Default)]
    struct Memory {
        keypresses: u64,
        broken: bool,
    }

    impl StatisticsRepository for Memory {
        type Error = io::Error;

        fn add_batch(&mut self, batch: &[DailyStatistics]) -> io::Result<()> {
            if self.broken {
                return Err(io::Error::other("injected storage failure"));
            }
            self.keypresses += batch.iter().map(DailyStatistics::keypresses).sum::<u64>();
            Ok(())
        }

        fn daily(&self, day: NaiveDate) -> io::Result<Option<DailyStatistics>> {
            Ok(DailyStatistics::from_keypresses(day, self.keypresses).ok())
        }
    }

    fn keypress() -> ActivityEvent {
        ActivityEvent::KeyPress {
            occurred_at: "2026-11-09T12:00:00Z".parse().unwrap(),
        }
    }

    fn total(collector: &Collector<Memory>) -> u64 {
        collector
            .daily("2026-11-09".parse().unwrap())
            .unwrap()
            .unwrap()
            .keypresses()
    }

    fn execute(collector: &mut Collector<Memory>, controls: &Controls) -> io::Result<()> {
        let (sink, events) = queue(8);
        for _ in 0..3 {
            sink.offer(keypress());
        }
        run(
            collector,
            &events,
            &sink.dropped(),
            controls,
            Duration::from_secs(5),
            |_| {},
        )
    }

    #[test]
    fn every_offer_accepted_during_stop_is_recorded_or_reported_as_dropped() {
        for _ in 0..2_000 {
            let (sink, events) = queue(16);
            let dropped = sink.dropped();
            let (started, offering) = std::sync::mpsc::channel();
            let producer = std::thread::spawn(move || {
                let mut accepted = 0;
                while sink.offer(keypress()) {
                    accepted += 1;
                    if accepted == 1 {
                        started.send(()).unwrap();
                    }
                }
                accepted
            });
            offering.recv().unwrap();
            let controls = Controls::default();
            controls.stop.store(true, Ordering::SeqCst);
            let mut reported = 0;
            let mut collector = Collector::new(Memory::default());
            run(
                &mut collector,
                &events,
                &dropped,
                &controls,
                Duration::from_secs(5),
                |notice| {
                    let message = notice.to_string();
                    let count = message.split_whitespace().nth(1).unwrap();
                    reported = count.parse::<u64>().unwrap();
                },
            )
            .unwrap();
            assert_eq!(producer.join().unwrap(), total(&collector) + reported);
        }
    }

    #[test]
    fn stop_drains_accepted_events_and_flushes() {
        let controls = Controls::default();
        controls.stop.store(true, Ordering::SeqCst);
        let mut collector = Collector::new(Memory::default());
        execute(&mut collector, &controls).unwrap();
        assert_eq!(total(&collector), 3);
    }

    #[test]
    fn pause_keeps_earlier_input_and_resume_discards_input_from_the_pause() {
        let controls = Controls::default();
        controls.request.store(PAUSE_REQUEST, Ordering::SeqCst);
        controls.stop.store(true, Ordering::SeqCst);
        let mut collector = Collector::new(Memory::default());
        execute(&mut collector, &controls).unwrap();
        assert_eq!(total(&collector), 3);

        controls.request.store(RESUME_REQUEST, Ordering::SeqCst);
        execute(&mut collector, &controls).unwrap();
        assert_eq!(total(&collector), 3);
    }

    fn input_after(controls: &Controls) -> (Vec<Notice>, u64) {
        let (sink, events) = queue(8);
        sink.offer(keypress());
        let mut notices = Vec::new();
        let mut collector = Collector::new(Memory::default());
        let fallback = Arc::clone(&controls.stop);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(1));
            fallback.store(true, Ordering::SeqCst);
        });
        run(
            &mut collector,
            &events,
            &sink.dropped(),
            controls,
            Duration::from_secs(5),
            |notice| {
                if notices.is_empty() {
                    sink.offer(keypress());
                    controls.stop.store(true, Ordering::SeqCst);
                }
                notices.push(notice);
            },
        )
        .unwrap();
        (notices, total(&collector))
    }

    #[test]
    fn resume_requested_after_pause_leaves_the_monitor_running() {
        let controls = Controls::default();
        controls.request.store(PAUSE_REQUEST, Ordering::SeqCst);
        controls.request.store(RESUME_REQUEST, Ordering::SeqCst);
        assert_eq!(input_after(&controls), (vec![Notice::Resumed], 2));
    }

    #[test]
    fn pause_requested_after_resume_leaves_the_monitor_paused() {
        let controls = Controls::default();
        controls.request.store(RESUME_REQUEST, Ordering::SeqCst);
        controls.request.store(PAUSE_REQUEST, Ordering::SeqCst);
        assert_eq!(input_after(&controls), (vec![Notice::Paused], 1));
    }

    #[test]
    fn offer_contending_with_the_final_close_is_refused_and_not_counted() {
        let (sink, _events) = queue(8);
        let closing = sink.sender.lock().unwrap();
        assert!(!sink.offer(keypress()));
        drop(closing);
        assert_eq!(sink.dropped().load(Ordering::SeqCst), 0);
    }

    #[test]
    fn closed_source_flushes_and_returns() {
        let (sink, events) = queue(8);
        sink.offer(keypress());
        let dropped = sink.dropped();
        drop(sink);
        let mut collector = Collector::new(Memory::default());
        run(
            &mut collector,
            &events,
            &dropped,
            &Controls::default(),
            Duration::from_secs(5),
            |_| {},
        )
        .unwrap();
        assert_eq!(total(&collector), 1);
    }

    #[test]
    fn periodic_failure_retries_pending_batch_once_in_sqlite_after_gap() {
        use crate::infrastructure::sqlite::SqliteRepository;
        struct FailOnce {
            sqlite: SqliteRepository,
            fail: bool,
            stop: Arc<AtomicBool>,
        }
        impl StatisticsRepository for FailOnce {
            type Error = io::Error;
            fn add_batch(&mut self, batch: &[DailyStatistics]) -> Result<(), Self::Error> {
                if std::mem::take(&mut self.fail) {
                    return Err(io::Error::other("injected failure"));
                }
                self.sqlite.add_batch(batch).map_err(io::Error::other)?;
                self.stop.store(true, Ordering::SeqCst);
                Ok(())
            }
            fn daily(&self, day: NaiveDate) -> Result<Option<DailyStatistics>, Self::Error> {
                self.sqlite.daily(day).map_err(io::Error::other)
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("statistics.sqlite3");
        let controls = Controls::default();
        let mut collector = Collector::new(FailOnce {
            sqlite: SqliteRepository::open(&path).unwrap(),
            fail: true,
            stop: Arc::clone(&controls.stop),
        });
        let (sink, events) = queue(8);
        sink.offer(keypress());
        sink.offer(ActivityEvent::KeyPress {
            occurred_at: "2026-11-09T18:00:00Z".parse().unwrap(),
        });
        let mut notices = Vec::new();
        run(
            &mut collector,
            &events,
            &sink.dropped(),
            &controls,
            Duration::ZERO,
            |notice| notices.push(notice),
        )
        .unwrap();
        assert!(notices.iter().any(
            |notice| matches!(notice, Notice::Problem(message) if message.contains("flush failed"))
        ));
        drop(collector);
        let sqlite = SqliteRepository::open(&path).unwrap();
        assert_eq!(
            sqlite
                .daily("2026-11-09".parse().unwrap())
                .unwrap()
                .unwrap()
                .keypresses(),
            2
        );
    }

    #[test]
    fn unconfirmed_final_flush_is_an_error() {
        let controls = Controls::default();
        controls.stop.store(true, Ordering::SeqCst);
        let mut collector = Collector::new(Memory {
            broken: true,
            ..Memory::default()
        });
        assert!(execute(&mut collector, &controls).is_err());
    }

    #[test]
    fn rejected_events_are_reported_as_one_aggregate_count() {
        let (sink, events) = queue(64);
        let start: chrono::DateTime<chrono::Utc> = "2026-01-01T00:00:00Z".parse().unwrap();
        for offset in (0..32).chain([32; 4]) {
            sink.offer(ActivityEvent::KeyPress {
                occurred_at: start + chrono::Duration::days(offset),
            });
        }
        sink.offer(ActivityEvent::Motion {
            occurred_at: start,
            units: u64::MAX,
        });
        let controls = Controls::default();
        controls.stop.store(true, Ordering::SeqCst);
        let mut messages = Vec::new();
        let mut collector = Collector::new(Memory::default());
        run(
            &mut collector,
            &events,
            &sink.dropped(),
            &controls,
            Duration::from_secs(5),
            |notice| messages.push(notice.to_string()),
        )
        .unwrap();
        assert_eq!(
            messages,
            ["monitoring degraded: rejected 5 events over the pending day or count limit"]
        );
    }

    #[test]
    fn rejected_count_is_reported_at_the_flush_cadence() {
        let (sink, events) = queue(8);
        sink.offer(ActivityEvent::Motion {
            occurred_at: "2026-11-09T12:00:00Z".parse().unwrap(),
            units: u64::MAX,
        });
        let controls = Controls::default();
        let fallback = Arc::clone(&controls.stop);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(5));
            fallback.store(true, Ordering::SeqCst);
        });
        let mut reports = Vec::new();
        let mut collector = Collector::new(Memory::default());
        run(
            &mut collector,
            &events,
            &sink.dropped(),
            &controls,
            Duration::ZERO,
            |notice| {
                reports.push((notice.to_string(), sink.offer(keypress())));
                controls.stop.store(true, Ordering::SeqCst);
            },
        )
        .unwrap();
        assert_eq!(
            reports,
            [(
                "monitoring degraded: rejected 1 events over the pending day or count limit"
                    .to_string(),
                true
            )]
        );
    }

    #[test]
    fn full_queue_drops_the_newest_event_and_reports_the_count() {
        let (sink, events) = queue(1);
        sink.offer(keypress());
        sink.offer(keypress());
        let controls = Controls::default();
        controls.stop.store(true, Ordering::SeqCst);
        let mut messages = Vec::new();
        let mut collector = Collector::new(Memory::default());
        run(
            &mut collector,
            &events,
            &sink.dropped(),
            &controls,
            Duration::from_secs(5),
            |message| {
                messages.push(message.to_string());
            },
        )
        .unwrap();
        assert_eq!(total(&collector), 1);
        assert!(messages.iter().any(|message| message == "dropped 1 events"));
    }
}
