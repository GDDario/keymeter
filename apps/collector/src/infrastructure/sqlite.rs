use std::{error::Error, fmt, fs, io, path::Path, time::Duration};

use chrono::NaiveDate;
use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior, params};

use crate::{
    application::StatisticsRepository,
    domain::{Counts, DailyStatistics},
};

#[derive(Debug)]
pub enum StorageError {
    Io(io::Error),
    Sqlite(rusqlite::Error),
    UnsupportedSchema(i64),
}

impl fmt::Display for StorageError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "database file error: {error}"),
            Self::Sqlite(error) => write!(formatter, "SQLite error: {error}"),
            Self::UnsupportedSchema(version) => {
                write!(formatter, "unsupported database schema version {version}")
            }
        }
    }
}

impl Error for StorageError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Sqlite(error) => Some(error),
            Self::UnsupportedSchema(_) => None,
        }
    }
}

impl From<io::Error> for StorageError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<rusqlite::Error> for StorageError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Sqlite(error)
    }
}

pub struct SqliteRepository {
    connection: Connection,
}

impl SqliteRepository {
    pub fn open(path: &Path) -> Result<Self, StorageError> {
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            let mut builder = fs::DirBuilder::new();
            builder.recursive(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            builder.create(parent)?;
        }
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        match options.open(path) {
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.into()),
        }
        let mut connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        connection.busy_timeout(Duration::from_secs(2))?;
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let version: i64 =
            transaction.pragma_query_value(None, "user_version", |row| row.get(0))?;
        if !(0..=2).contains(&version) {
            return Err(StorageError::UnsupportedSchema(version));
        }
        if version < 1 {
            transaction.execute_batch(include_str!("migrations/0001_daily_statistics.sql"))?;
        }
        if version < 2 {
            transaction.execute_batch(include_str!("migrations/0002_mouse_statistics.sql"))?;
            transaction.pragma_update(None, "user_version", 2)?;
        }
        transaction.commit()?;
        connection.pragma_update(None, "journal_mode", "WAL")?;
        connection.pragma_update(None, "synchronous", "FULL")?;
        Ok(Self { connection })
    }
}

impl StatisticsRepository for SqliteRepository {
    type Error = StorageError;

    fn add_batch(&mut self, batch: &[DailyStatistics]) -> Result<(), Self::Error> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        {
            let mut statement = transaction.prepare(
                "INSERT INTO daily_statistics (day, keypresses, clicks, scroll_steps, motion_units)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(day) DO UPDATE SET
                     keypresses = daily_statistics.keypresses + excluded.keypresses,
                     clicks = daily_statistics.clicks + excluded.clicks,
                     scroll_steps = daily_statistics.scroll_steps + excluded.scroll_steps,
                     motion_units = daily_statistics.motion_units + excluded.motion_units",
            )?;
            for statistics in batch {
                let counts = statistics.counts();
                statement.execute(params![
                    statistics.day().to_string(),
                    counts.keypresses,
                    counts.clicks,
                    counts.scroll_steps,
                    counts.motion_units
                ])?;
            }
        }
        transaction.commit()?;
        Ok(())
    }

    fn daily(&self, day: NaiveDate) -> Result<Option<DailyStatistics>, Self::Error> {
        self.connection
            .query_row(
                "SELECT keypresses, clicks, scroll_steps, motion_units
                 FROM daily_statistics WHERE day = ?1",
                [day.to_string()],
                |row| {
                    let counts = Counts {
                        keypresses: row.get(0)?,
                        clicks: row.get(1)?,
                        scroll_steps: row.get(2)?,
                        motion_units: row.get(3)?,
                    };
                    DailyStatistics::new(day, counts).map_err(|error| {
                        rusqlite::Error::FromSqlConversionFailure(
                            0,
                            rusqlite::types::Type::Integer,
                            Box::new(error),
                        )
                    })
                },
            )
            .optional()
            .map_err(StorageError::from)
    }
}
