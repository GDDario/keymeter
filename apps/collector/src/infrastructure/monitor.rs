use std::{
    error::Error,
    fmt,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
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
    pub pause: Arc<AtomicBool>,
    pub resume: Arc<AtomicBool>,
}

pub struct EventSink {
    sender: SyncSender<ActivityEvent>,
    dropped: Arc<AtomicU64>,
}

impl EventSink {
    pub fn offer(&self, event: ActivityEvent) -> bool {
        match self.sender.try_send(event) {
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

pub fn queue(capacity: usize) -> (EventSink, Receiver<ActivityEvent>) {
    let (sender, receiver) = sync_channel(capacity);
    let sink = EventSink {
        sender,
        dropped: Arc::default(),
    };
    (sink, receiver)
}

fn record<R: StatisticsRepository>(
    collector: &mut Collector<R>,
    event: ActivityEvent,
    report: &mut impl FnMut(Notice),
) {
    if let Err(error) = collector.record(event) {
        report(Notice::Problem(format!("monitoring degraded: {error}")));
    }
}

fn drain<R: StatisticsRepository>(
    collector: &mut Collector<R>,
    events: &Receiver<ActivityEvent>,
    report: &mut impl FnMut(Notice),
) {
    for event in events.try_iter().take(DRAIN_LIMIT) {
        record(collector, event, report);
    }
}

pub fn run<R: StatisticsRepository>(
    collector: &mut Collector<R>,
    events: &Receiver<ActivityEvent>,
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
    loop {
        if controls.resume.swap(false, Ordering::SeqCst) {
            drain(collector, events, &mut report);
            collector.resume();
            report(Notice::Resumed);
        }
        if controls.pause.swap(false, Ordering::SeqCst) {
            drain(collector, events, &mut report);
            collector.pause();
            report(Notice::Paused);
        }
        let mut finished = controls.stop.load(Ordering::SeqCst);
        if !finished {
            match events.recv_timeout(CONTROL_LATENCY) {
                Ok(event) => record(collector, event, &mut report),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => finished = true,
            }
        }
        if finished {
            drain(collector, events, &mut report);
        }
        let drops = dropped.load(Ordering::Relaxed);
        if drops != reported_drops && (finished || flushed_at.elapsed() >= flush_every) {
            report(Notice::Problem(format!("dropped {drops} events")));
            reported_drops = drops;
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
        controls.pause.store(true, Ordering::SeqCst);
        controls.stop.store(true, Ordering::SeqCst);
        let mut collector = Collector::new(Memory::default());
        execute(&mut collector, &controls).unwrap();
        assert_eq!(total(&collector), 3);

        controls.resume.store(true, Ordering::SeqCst);
        execute(&mut collector, &controls).unwrap();
        assert_eq!(total(&collector), 3);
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
