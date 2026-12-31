#[cfg(any(target_os = "linux", windows))]
mod service;
#[cfg(not(any(target_os = "linux", windows)))]
#[path = "unsupported.rs"]
mod service;

use std::{error::Error, ffi::OsString, io, path::PathBuf, process::ExitCode};

use chrono::{DateTime, Days, NaiveDate, Utc};
use keymeter_collector::{
    application::Collector,
    domain::{ActivityEvent, Counts, DailyStatistics},
    infrastructure::{sqlite::SqliteRepository, storage::default_database_path},
};

const USAGE: &str = "Usage: keymeter <command> [--database <PATH>]

  start    Count keyboard and mouse activity in the background (Linux X11 or Windows)
  stop     Save the counts and stop
  pause    Stop counting without exiting
  resume   Count again
  status   Show whether the monitor is running or paused
  stats    Show daily totals: stats [YYYY-MM-DD] [--days <1-366>]
  monitor  Run in the foreground; Ctrl+C stops
  synthetic-keypress <RFC3339>   Inject one test event

Days are UTC.";

fn invalid_arguments() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, USAGE)
}

fn database_path(mut arguments: impl Iterator<Item = OsString>) -> Result<PathBuf, io::Error> {
    let path = match arguments.next() {
        None => default_database_path()?,
        Some(flag) if flag == "--database" => {
            PathBuf::from(arguments.next().ok_or_else(invalid_arguments)?)
        }
        Some(_) => return Err(invalid_arguments()),
    };
    if arguments.next().is_some() {
        return Err(invalid_arguments());
    }
    Ok(path)
}

fn parsed<T: std::str::FromStr>(argument: Option<OsString>) -> Result<T, io::Error> {
    argument
        .as_deref()
        .and_then(|value| value.to_str())
        .and_then(|value| value.parse().ok())
        .ok_or_else(invalid_arguments)
}

fn counts(
    collector: &Collector<SqliteRepository>,
    day: NaiveDate,
) -> Result<Counts, Box<dyn Error>> {
    Ok(collector
        .daily(day)?
        .as_ref()
        .map_or_else(Counts::default, DailyStatistics::counts))
}

#[cfg(any(target_os = "linux", windows))]
fn summary(
    collector: &Collector<SqliteRepository>,
    day: NaiveDate,
) -> Result<String, Box<dyn Error>> {
    let counts = counts(collector, day)?;
    Ok(format!(
        "{day} keypresses={} clicks={} scroll_steps={} motion_units={}",
        counts.keypresses, counts.clicks, counts.scroll_steps, counts.motion_units
    ))
}

fn stats(arguments: impl Iterator<Item = OsString>) -> Result<(), Box<dyn Error>> {
    let mut arguments = arguments.peekable();
    let last = match arguments.next_if(|argument| !argument.to_string_lossy().starts_with("--")) {
        Some(day) => parsed(Some(day))?,
        None => Utc::now().date_naive(),
    };
    let days: u64 = match arguments.next_if(|argument| argument == "--days") {
        Some(_) => parsed(arguments.next())?,
        None => 1,
    };
    if !(1..=366).contains(&days) {
        return Err(invalid_arguments().into());
    }
    let collector = Collector::new(SqliteRepository::open(&database_path(arguments)?)?);
    println!("day (UTC)   keypresses  clicks  scroll_steps  motion_units");
    for offset in (0..days).rev() {
        let day = last
            .checked_sub_days(Days::new(offset))
            .ok_or_else(invalid_arguments)?;
        let counts = counts(&collector, day)?;
        println!(
            "{day}  {:>10}  {:>6}  {:>12}  {:>12}",
            counts.keypresses, counts.clicks, counts.scroll_steps, counts.motion_units
        );
    }
    Ok(())
}

fn run() -> Result<(), Box<dyn Error>> {
    let mut arguments = std::env::args_os().skip(1);
    let command = arguments.next().ok_or_else(invalid_arguments)?;
    match command.to_str() {
        Some("--help") if arguments.len() == 0 => println!("{USAGE}"),
        Some("start") => service::start(&database_path(arguments)?)?,
        Some("stop") => service::stop(&database_path(arguments)?)?,
        Some("pause") => service::pause(&database_path(arguments)?)?,
        Some("resume") => service::resume(&database_path(arguments)?)?,
        Some("status") => service::status(&database_path(arguments)?)?,
        Some("stats") => stats(arguments)?,
        Some("monitor") => service::monitor(&database_path(arguments)?)?,
        Some("synthetic-keypress") => {
            let occurred_at: DateTime<Utc> = parsed(arguments.next())?;
            let path = database_path(arguments)?;
            let mut collector = Collector::new(SqliteRepository::open(&path)?);
            collector.record(ActivityEvent::KeyPress { occurred_at })?;
            collector.flush()?;
            let statistics = collector
                .daily(occurred_at.date_naive())?
                .ok_or_else(|| io::Error::other("committed daily statistics are unavailable"))?;
            println!(
                "{} keypresses={}",
                statistics.day(),
                statistics.keypresses()
            );
        }
        _ => return Err(invalid_arguments().into()),
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("keymeter: {error}");
            ExitCode::FAILURE
        }
    }
}
