#![allow(clippy::unwrap_used)]

use std::{
    path::Path,
    sync::{Arc, atomic::AtomicBool, atomic::Ordering},
    time::Duration,
};

use chrono::NaiveDate;
use keymeter_collector::{
    application::{Collector, StatisticsRepository},
    domain::{ActivityEvent, Counts, DailyStatistics},
    infrastructure::{
        monitor::{Controls, Notice, queue, run},
        sqlite::{SqliteRepository, StorageError},
    },
};
use rusqlite::Connection;
use tempfile::tempdir;

#[test]
fn synthetic_keypresses_survive_reopen_and_add_to_existing_daily_statistics() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("statistics.sqlite3");
    let day = "2026-11-09".parse().unwrap();
    {
        let mut collector = Collector::new(SqliteRepository::open(&path).unwrap());
        for _ in 0..2 {
            collector
                .record(ActivityEvent::KeyPress {
                    occurred_at: "2026-11-09T12:00:00Z".parse().unwrap(),
                })
                .unwrap();
        }
        assert_eq!(collector.daily(day).unwrap(), None);
        collector.flush().unwrap();
        assert_eq!(collector.daily(day).unwrap().unwrap().keypresses(), 2);
    }
    let mut collector = Collector::new(SqliteRepository::open(&path).unwrap());
    assert_eq!(collector.daily(day).unwrap().unwrap().keypresses(), 2);
    collector
        .record(ActivityEvent::KeyPress {
            occurred_at: "2026-11-09T15:00:00Z".parse().unwrap(),
        })
        .unwrap();
    collector.flush().unwrap();
    collector.flush().unwrap();
    assert_eq!(collector.daily(day).unwrap().unwrap().keypresses(), 3);
    assert_eq!(
        collector.daily("2026-11-10".parse().unwrap()).unwrap(),
        None
    );
}

#[test]
fn migrations_are_versioned_and_reopening_does_not_reset_totals() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("statistics.sqlite3");
    let mut repository = SqliteRepository::open(&path).unwrap();
    repository
        .add_batch(&[DailyStatistics::from_keypresses("2026-11-09".parse().unwrap(), 5).unwrap()])
        .unwrap();
    drop(repository);
    let repository = SqliteRepository::open(&path).unwrap();
    assert_eq!(
        repository
            .daily("2026-11-09".parse().unwrap())
            .unwrap()
            .unwrap()
            .keypresses(),
        5
    );
    let connection = Connection::open(&path).unwrap();
    assert_eq!(
        connection
            .pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
            .unwrap(),
        2
    );
    assert_eq!(
        connection
            .pragma_query_value(None, "journal_mode", |row| row.get::<_, String>(0))
            .unwrap(),
        "wal"
    );
    let columns: Vec<String> = connection
        .prepare("PRAGMA table_info(daily_statistics)")
        .unwrap()
        .query_map([], |row| row.get(1))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(
        columns,
        [
            "day",
            "keypresses",
            "clicks",
            "scroll_steps",
            "motion_units"
        ]
    );
}

#[test]
fn unknown_schema_is_rejected_without_downgrading_it() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("future.sqlite3");
    let connection = Connection::open(&path).unwrap();
    connection.pragma_update(None, "user_version", 99).unwrap();

    let error = SqliteRepository::open(&path).err().unwrap();
    assert!(error.to_string().contains("schema version 99"));
    assert_eq!(
        connection
            .pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
            .unwrap(),
        99
    );
}

#[test]
fn a_failed_migration_does_not_advance_the_schema_version() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("conflict.sqlite3");
    let connection = Connection::open(&path).unwrap();
    connection
        .execute_batch("CREATE TABLE daily_statistics (existing TEXT);")
        .unwrap();

    assert!(SqliteRepository::open(&path).is_err());
    assert_eq!(
        connection
            .pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
            .unwrap(),
        0
    );
    connection
        .execute("INSERT INTO daily_statistics VALUES (?1)", ["preserved"])
        .unwrap();
}

#[test]
fn integer_overflow_rolls_back_the_entire_batch() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("statistics.sqlite3");
    let mut repository = SqliteRepository::open(&path).unwrap();
    let first_day = "2026-11-09".parse().unwrap();
    let full_day = "2026-11-10".parse().unwrap();
    repository
        .add_batch(&[DailyStatistics::from_keypresses(full_day, i64::MAX as u64).unwrap()])
        .unwrap();

    assert!(
        repository
            .add_batch(&[
                DailyStatistics::from_keypresses(first_day, 1).unwrap(),
                DailyStatistics::from_keypresses(full_day, 1).unwrap(),
            ])
            .is_err()
    );

    assert_eq!(repository.daily(first_day).unwrap(), None);
    assert_eq!(
        repository.daily(full_day).unwrap().unwrap().keypresses(),
        i64::MAX as u64
    );
}

#[test]
fn invalid_database_reports_an_error_without_replacing_the_file() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("invalid.sqlite3");
    std::fs::write(&path, b"not a database").unwrap();
    assert!(SqliteRepository::open(&path).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), b"not a database");
}

#[cfg(unix)]
#[test]
fn new_database_and_new_parent_directory_are_private() {
    use std::os::unix::fs::PermissionsExt;

    let directory = tempdir().unwrap();
    let parent = directory.path().join("keymeter");
    let path = parent.join("statistics.sqlite3");
    let repository = SqliteRepository::open(&path).unwrap();
    assert_eq!(
        std::fs::metadata(&parent).unwrap().permissions().mode() & 0o777,
        0o700
    );
    assert_eq!(
        std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    drop(repository);
}

#[test]
fn version_one_database_gains_mouse_totals_without_losing_keypresses() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("statistics.sqlite3");
    let connection = Connection::open(&path).unwrap();
    connection
        .execute_batch(
            "CREATE TABLE daily_statistics (
                 day TEXT PRIMARY KEY NOT NULL,
                 keypresses INTEGER NOT NULL CHECK (keypresses >= 0)
             ) STRICT;
             INSERT INTO daily_statistics VALUES ('2026-11-09', 5);
             PRAGMA user_version = 1;",
        )
        .unwrap();
    drop(connection);
    let day = "2026-11-09".parse().unwrap();
    let mut repository = SqliteRepository::open(&path).unwrap();
    let delta = Counts {
        keypresses: 1,
        clicks: 2,
        scroll_steps: 3,
        motion_units: 4,
    };
    for _ in 0..2 {
        repository
            .add_batch(&[DailyStatistics::new(day, delta).unwrap()])
            .unwrap();
    }

    assert_eq!(
        repository.daily(day).unwrap().unwrap().counts(),
        Counts {
            keypresses: 7,
            clicks: 4,
            scroll_steps: 6,
            motion_units: 8,
        }
    );
}

fn keypress(timestamp: &str) -> ActivityEvent {
    ActivityEvent::KeyPress {
        occurred_at: timestamp.parse().unwrap(),
    }
}

fn committed_keypresses(path: &Path, day: &str) -> u64 {
    SqliteRepository::open(path)
        .unwrap()
        .daily(day.parse().unwrap())
        .unwrap()
        .map_or(0, |statistics| statistics.keypresses())
}

struct StopAfterCommit {
    sqlite: SqliteRepository,
    stop: Arc<AtomicBool>,
}

impl StatisticsRepository for StopAfterCommit {
    type Error = StorageError;

    fn add_batch(&mut self, batch: &[DailyStatistics]) -> Result<(), Self::Error> {
        self.sqlite.add_batch(batch)?;
        self.stop.store(true, Ordering::SeqCst);
        Ok(())
    }

    fn daily(&self, day: NaiveDate) -> Result<Option<DailyStatistics>, Self::Error> {
        self.sqlite.daily(day)
    }
}

#[test]
fn flush_blocked_by_a_write_lock_is_retried_without_losing_or_doubling_counts() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("statistics.sqlite3");
    let controls = Controls::default();
    let mut collector = Collector::new(StopAfterCommit {
        sqlite: SqliteRepository::open(&path).unwrap(),
        stop: Arc::clone(&controls.stop),
    });
    let blocker = Connection::open(&path).unwrap();
    blocker.execute_batch("BEGIN IMMEDIATE").unwrap();
    let (sink, events) = queue(8);
    sink.offer(keypress("2026-11-09T12:00:00Z"));
    let mut failures = 0;

    run(
        &mut collector,
        &events,
        &sink.dropped(),
        &controls,
        Duration::ZERO,
        |notice| {
            assert!(
                matches!(&notice, Notice::Problem(message) if message.contains("database is locked")),
                "{notice}"
            );
            failures += 1;
            blocker.execute_batch("ROLLBACK").unwrap();
            sink.offer(keypress("2026-11-09T13:00:00Z"));
        },
    )
    .unwrap();

    assert_eq!(failures, 1);
    drop(collector);
    assert_eq!(committed_keypresses(&path, "2026-11-09"), 2);
}

#[test]
fn events_on_both_sides_of_utc_midnight_are_saved_to_their_own_days_on_stop() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("statistics.sqlite3");
    let controls = Controls::default();
    controls.stop.store(true, Ordering::SeqCst);
    let mut collector = Collector::new(SqliteRepository::open(&path).unwrap());
    let (sink, events) = queue(8);
    sink.offer(keypress("2026-11-09T23:59:59.999Z"));
    sink.offer(keypress("2026-11-10T00:00:00Z"));

    run(
        &mut collector,
        &events,
        &sink.dropped(),
        &controls,
        Duration::from_secs(5),
        |notice| panic!("{notice}"),
    )
    .unwrap();

    drop(collector);
    assert_eq!(committed_keypresses(&path, "2026-11-09"), 1);
    assert_eq!(committed_keypresses(&path, "2026-11-10"), 1);
}
