use std::{
    fs::{self, File, Metadata, OpenOptions},
    io::{self, Read},
    os::unix::fs::{FileExt, MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

use rustix::{
    fs::{FlockOperation, flock},
    process::{Pid, Signal, kill_process},
};

const ALREADY_RUNNING: &str = "another monitor is already running";
const DATABASE_IN_USE: &str = "another monitor is using this database";
const LONGER_THAN_ANY_RECORD: u64 = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Starting,
    Running,
    Paused,
    Stopped,
}

impl State {
    pub fn name(self) -> &'static str {
        match self {
            Self::Starting => "starting",
            Self::Running => "running",
            Self::Paused => "paused",
            Self::Stopped => "stopped",
        }
    }

    fn parse(name: &str) -> Option<Self> {
        [Self::Starting, Self::Running, Self::Paused, Self::Stopped]
            .into_iter()
            .find(|state| state.name() == name)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Status {
    pub pid: u32,
    pub state: State,
}

impl Status {
    pub fn matches(self, pid: u32, state: State) -> bool {
        self.pid == pid && self.state == state
    }

    fn record(self) -> String {
        format!("{} {}\n", self.pid, self.state.name())
    }
}

#[derive(Debug, Clone, Copy)]
pub enum Request {
    Stop,
    Pause,
    Resume,
}

pub fn database_lock(database: &Path) -> io::Result<PathBuf> {
    let resolved = match fs::canonicalize(database) {
        Ok(path) => path,
        Err(error) if error.kind() == io::ErrorKind::NotFound => database.to_path_buf(),
        Err(error) => return Err(error),
    };
    let mut name = resolved.as_os_str().to_os_string();
    name.push(".lock");
    Ok(PathBuf::from(name))
}

fn named(path: &Path, error: io::Error) -> io::Error {
    io::Error::new(
        error.kind(),
        format!("lock file {}: {error}", path.display()),
    )
}

fn open_lock(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(path)
        .map_err(|error| named(path, error))
}

fn same_file(first: &Metadata, second: &Metadata) -> bool {
    (first.dev(), first.ino()) == (second.dev(), second.ino())
}

fn refuse_database(lock: &Metadata, database: &Metadata) -> io::Result<()> {
    if same_file(lock, database) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the database cannot also be a lock file",
        ));
    }
    Ok(())
}

fn contents(file: &File) -> io::Result<Vec<u8>> {
    let mut contents = Vec::new();
    file.take(LONGER_THAN_ANY_RECORD)
        .read_to_end(&mut contents)?;
    Ok(contents)
}

pub struct InstanceLock {
    files: Vec<File>,
}

impl InstanceLock {
    pub fn acquire(control: &Path, database: &Path) -> io::Result<Self> {
        let beside = database_lock(database)?;
        let database = fs::metadata(database)?;
        let control_file = open_lock(control)?;
        let control_metadata = control_file.metadata()?;
        refuse_database(&control_metadata, &database)?;
        let shared = match fs::metadata(&beside) {
            Ok(metadata) => {
                refuse_database(&metadata, &database)?;
                same_file(&metadata, &control_metadata)
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => false,
            Err(error) => return Err(named(&beside, error)),
        };
        let mut lock = Self { files: Vec::new() };
        if shared {
            lock.hold(control_file, DATABASE_IN_USE)?;
        } else {
            lock.hold(control_file, ALREADY_RUNNING)?;
            lock.hold(open_lock(&beside)?, DATABASE_IN_USE)?;
        }
        for (file, path) in lock.files.iter().zip([control, &beside]) {
            let contents = contents(file).map_err(|error| named(path, error))?;
            if !contents.is_empty() && parse(&contents).is_none() && !interrupted_record(&contents)
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "{} is not a KeyMeter lock file; it was left untouched",
                        path.display()
                    ),
                ));
            }
        }
        lock.publish(State::Starting)?;
        Ok(lock)
    }

    fn hold(&mut self, file: File, refusal: &str) -> io::Result<()> {
        let mut attempts = 0;
        while let Err(error) = flock(&file, FlockOperation::NonBlockingLockExclusive) {
            let error = io::Error::from(error);
            if error.kind() != io::ErrorKind::WouldBlock {
                return Err(error);
            }
            attempts += 1;
            if attempts == 10 {
                return Err(io::Error::new(error.kind(), refusal));
            }
            thread::sleep(Duration::from_millis(10));
        }
        self.files.push(file);
        Ok(())
    }

    pub fn publish(&mut self, state: State) -> io::Result<()> {
        let pid = std::process::id();
        let record = Status { pid, state }.record();
        let mut result = Ok(());
        for file in &self.files {
            let written = file
                .write_all_at(record.as_bytes(), 0)
                .and_then(|()| file.set_len(record.len() as u64));
            result = result.and(written);
        }
        result
    }
}

fn parse(contents: &[u8]) -> Option<Status> {
    let line = std::str::from_utf8(contents).ok()?.strip_suffix('\n')?;
    let (pid, state) = line.split_once(' ')?;
    let status = Status {
        pid: pid.parse().ok()?,
        state: State::parse(state)?,
    };
    (status.record().as_bytes() == contents).then_some(status)
}

fn interrupted_record(contents: &[u8]) -> bool {
    let Some(end) = contents.iter().position(|byte| *byte == b'\n') else {
        return false;
    };
    if parse(&contents[..=end]).is_none() {
        return false;
    }
    let suffix = &contents[end + 1..];
    if suffix.is_empty() {
        return false;
    }
    [
        State::Starting,
        State::Running,
        State::Paused,
        State::Stopped,
    ]
    .into_iter()
    .any(|state| {
        (1..=10).any(|digits| {
            let tail = format!(" {}\n", state.name());
            let length = digits + tail.len();
            if length != contents.len() || end + 1 >= length {
                return false;
            }
            suffix.iter().enumerate().all(|(offset, byte)| {
                let position = end + 1 + offset;
                if position < digits {
                    byte.is_ascii_digit()
                } else {
                    *byte == tail.as_bytes()[position - digits]
                }
            })
        })
    })
}

fn has_open(pid: u32, file: &Metadata) -> bool {
    fs::read_dir(format!("/proc/{pid}/fd")).is_ok_and(|descriptors| {
        descriptors.flatten().any(|descriptor| {
            fs::metadata(descriptor.path()).is_ok_and(|open| same_file(&open, file))
        })
    })
}

pub fn inspect(path: &Path) -> io::Result<Option<Status>> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(named(path, error)),
    };
    match flock(&file, FlockOperation::NonBlockingLockShared).map_err(io::Error::from) {
        Ok(()) => Ok(None),
        Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
            let metadata = file.metadata()?;
            parse(&contents(&file)?)
                .filter(|status| has_open(status.pid, &metadata))
                .map(Some)
                .ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::WouldBlock,
                        "monitor lock is occupied without a verifiable state",
                    )
                })
        }
        Err(error) => Err(error),
    }
}

pub fn stopped_cleanly(path: &Path, pid: u32) -> io::Result<bool> {
    let file = File::open(path).map_err(|error| named(path, error))?;
    Ok(parse(&contents(&file)?).is_some_and(|status| status.matches(pid, State::Stopped)))
}

pub fn send(status: Status, request: Request) -> io::Result<()> {
    let pid = i32::try_from(status.pid)
        .ok()
        .and_then(Pid::from_raw)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "invalid monitor pid"))?;
    let signal = match request {
        Request::Stop => Signal::TERM,
        Request::Pause => Signal::USR1,
        Request::Resume => Signal::USR2,
    };
    Ok(kill_process(pid, signal)?)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    fn database_in(directory: &Path) -> PathBuf {
        let database = directory.join("statistics.sqlite3");
        fs::write(&database, "data").unwrap();
        database
    }

    fn refusal(control: &Path, database: &Path) -> String {
        InstanceLock::acquire(control, database)
            .err()
            .map(|error| error.to_string())
            .unwrap_or_default()
    }

    #[test]
    fn distinct_full_database_names_have_distinct_locks() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("metrics.sqlite3");
        let b = dir.path().join("metrics.db");
        let c = dir.path().join(".lock");
        for path in [&a, &b, &c] {
            fs::write(path, "data").unwrap();
        }
        let _a = InstanceLock::acquire(&dir.path().join("a"), &a).unwrap();
        let _b = InstanceLock::acquire(&dir.path().join("b"), &b).unwrap();
        assert!(InstanceLock::acquire(&dir.path().join("c"), &c).is_ok());
    }

    #[test]
    fn interrupted_shorter_publication_is_recognized() {
        let dir = tempfile::tempdir().unwrap();
        let database = database_in(dir.path());
        let control = dir.path().join("control");
        fs::write(&control, b"123 paused\n\n").unwrap();
        assert!(InstanceLock::acquire(&control, &database).is_ok());
        fs::write(&control, b"1 paused\n0 running\n").unwrap();
        assert!(InstanceLock::acquire(&control, &database).is_ok());
    }

    fn rejects_successor(state: State) {
        let successor = Status { pid: 42, state };
        assert!(!successor.matches(41, state));
        assert!(successor.matches(42, state));
    }

    #[test]
    fn stop_confirmation_rejects_successor() {
        rejects_successor(State::Stopped);
    }

    #[test]
    fn pause_confirmation_rejects_successor() {
        rejects_successor(State::Paused);
    }

    #[test]
    fn resume_confirmation_rejects_successor() {
        rejects_successor(State::Running);
    }

    #[test]
    fn only_one_instance_holds_the_lock_at_a_time() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("keymeter.lock");
        let database = database_in(directory.path());
        let other = directory.path().join("other.sqlite3");
        fs::write(&other, "data").unwrap();
        let first = InstanceLock::acquire(&path, &database).unwrap();
        assert_eq!(refusal(&path, &other), ALREADY_RUNNING);
        drop(first);
        assert!(InstanceLock::acquire(&path, &database).is_ok());
    }

    #[test]
    fn database_in_use_is_refused_from_another_runtime_directory() {
        let directory = tempfile::tempdir().unwrap();
        let database = database_in(directory.path());
        let first = directory.path().join("first.lock");
        let second = directory.path().join("second.lock");
        let held = InstanceLock::acquire(&first, &database).unwrap();
        assert_eq!(refusal(&second, &database), DATABASE_IN_USE);
        let beside = database_lock(&database).unwrap();
        assert_eq!(refusal(&beside, &database), DATABASE_IN_USE);
        drop(held);
        assert!(InstanceLock::acquire(&second, &database).is_ok());
    }

    #[test]
    fn different_databases_and_runtime_directories_do_not_exclude_each_other() {
        let directory = tempfile::tempdir().unwrap();
        let database = database_in(directory.path());
        let other = directory.path().join("other.sqlite3");
        fs::write(&other, "data").unwrap();
        let _first =
            InstanceLock::acquire(&directory.path().join("first.lock"), &database).unwrap();
        assert!(InstanceLock::acquire(&directory.path().join("second.lock"), &other).is_ok());
    }

    #[test]
    fn one_file_named_by_both_lock_paths_is_taken_once() {
        let directory = tempfile::tempdir().unwrap();
        let database = database_in(directory.path());
        let beside = database_lock(&database).unwrap();
        drop(InstanceLock::acquire(&beside, &database).unwrap());
        let link = directory.path().join("keymeter.lock");
        std::os::unix::fs::symlink(&beside, &link).unwrap();
        let _held = InstanceLock::acquire(&link, &database).unwrap();
        assert_eq!(refusal(&beside, &database), DATABASE_IN_USE);
    }

    #[test]
    fn every_state_is_published_to_both_lock_files() {
        let directory = tempfile::tempdir().unwrap();
        let database = database_in(directory.path());
        let control = directory.path().join("keymeter.lock");
        let beside = database_lock(&database).unwrap();
        let mut lock = InstanceLock::acquire(&control, &database).unwrap();
        for state in [State::Running, State::Paused] {
            lock.publish(state).unwrap();
            let status = Some(Status {
                pid: std::process::id(),
                state,
            });
            assert_eq!(inspect(&control).unwrap(), status);
            assert_eq!(inspect(&beside).unwrap(), status);
        }
        lock.publish(State::Stopped).unwrap();
        drop(lock);
        assert!(stopped_cleanly(&control, std::process::id()).unwrap());
        assert!(stopped_cleanly(&beside, std::process::id()).unwrap());
    }

    #[test]
    fn lock_files_are_private_and_left_in_place() {
        let directory = tempfile::tempdir().unwrap();
        let database = database_in(directory.path());
        let control = directory.path().join("keymeter.lock");
        drop(InstanceLock::acquire(&control, &database).unwrap());
        for path in [control, database_lock(&database).unwrap()] {
            let mode = fs::metadata(path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[test]
    fn links_and_relative_paths_to_a_database_share_its_lock() {
        let directory = tempfile::tempdir_in(".").unwrap();
        let database = database_in(directory.path());
        let elsewhere = tempfile::tempdir().unwrap();
        let link = elsewhere.path().join("link.sqlite3");
        std::os::unix::fs::symlink(fs::canonicalize(&database).unwrap(), &link).unwrap();
        let relative = Path::new(directory.path().file_name().unwrap()).join("statistics.sqlite3");
        let expected = database_lock(&database).unwrap();
        assert!(relative.is_relative());
        assert_eq!(database_lock(&link).unwrap(), expected);
        assert_eq!(database_lock(&relative).unwrap(), expected);
    }

    #[test]
    fn missing_database_has_a_lock_path_and_nothing_is_created() {
        let directory = tempfile::tempdir().unwrap();
        let database = directory.path().join("missing/statistics.sqlite3");
        let lock = database_lock(&database).unwrap();
        assert_eq!(lock, PathBuf::from(format!("{}.lock", database.display())));
        assert_eq!(inspect(&lock).unwrap(), None);
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 0);
    }

    #[test]
    fn database_that_would_be_its_own_lock_file_is_refused_untouched() {
        let directory = tempfile::tempdir().unwrap();
        let database = directory.path().join("statistics.lock");
        fs::write(&database, "data").unwrap();
        let control = directory.path().join("keymeter.lock");
        assert!(InstanceLock::acquire(&control, &database).is_ok());
        assert_eq!(fs::read_to_string(&database).unwrap(), "data");
        let other = database_in(directory.path());
        assert!(InstanceLock::acquire(&database, &database).is_err());
        assert!(InstanceLock::acquire(&database, &other).is_err());
        assert_eq!(fs::read_to_string(&database).unwrap(), "data");
    }

    const LEFTOVER: &str = "1 stopped\n";

    fn foreign_contents() -> [&'static [u8]; 7] {
        [
            b"my notes\n",
            b"SQLite format 3\0\x10\0\x02\x02\xff\xfe",
            b"1 stopped\nmy notes\n",
            b"1 stopped",
            b"1 sleeping\n",
            b"+1 stopped\n",
            b"\n",
        ]
    }

    #[test]
    fn foreign_content_in_a_lock_path_is_refused_and_nothing_is_altered() {
        for content in foreign_contents() {
            for foreign_is_control in [true, false] {
                let directory = tempfile::tempdir().unwrap();
                let database = database_in(directory.path());
                let control = directory.path().join("keymeter.lock");
                let beside = database_lock(&database).unwrap();
                let (foreign, other) = if foreign_is_control {
                    (&control, &beside)
                } else {
                    (&beside, &control)
                };
                fs::write(foreign, content).unwrap();
                fs::write(other, LEFTOVER).unwrap();

                let error = refusal(&control, &database);

                assert!(error.contains(foreign.to_str().unwrap()), "{error}");
                assert_eq!(fs::read(foreign).unwrap(), content);
                assert_eq!(fs::read_to_string(other).unwrap(), LEFTOVER);
            }
        }
    }

    #[test]
    fn huge_file_in_a_lock_path_is_refused_without_being_read_whole() {
        let directory = tempfile::tempdir().unwrap();
        let database = database_in(directory.path());
        let beside = database_lock(&database).unwrap();
        File::create(&beside).unwrap().set_len(1 << 40).unwrap();
        let control = directory.path().join("keymeter.lock");
        assert!(refusal(&control, &database).contains("statistics.sqlite3.lock"));
        assert_eq!(fs::metadata(&beside).unwrap().len(), 1 << 40);
    }

    #[test]
    fn link_to_a_foreign_file_is_refused_and_the_file_is_untouched() {
        let directory = tempfile::tempdir().unwrap();
        let database = database_in(directory.path());
        let document = directory.path().join("document.txt");
        fs::write(&document, "my notes").unwrap();
        let beside = database_lock(&database).unwrap();
        std::os::unix::fs::symlink(&document, &beside).unwrap();
        let control = directory.path().join("keymeter.lock");
        assert!(refusal(&control, &database).contains("statistics.sqlite3.lock"));
        assert_eq!(fs::read_to_string(&document).unwrap(), "my notes");
    }

    #[test]
    fn empty_lock_files_and_leftover_records_are_accepted() {
        let directory = tempfile::tempdir().unwrap();
        let database = database_in(directory.path());
        let control = directory.path().join("keymeter.lock");
        for content in [
            "",
            "4294967295 starting\n",
            "1 running\n",
            "1 paused\n",
            LEFTOVER,
        ] {
            fs::write(&control, content).unwrap();
            fs::write(database_lock(&database).unwrap(), content).unwrap();
            assert_eq!(refusal(&control, &database), "");
        }
    }

    #[test]
    fn held_lock_without_a_record_of_its_holder_reports_no_monitor() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("keymeter.lock");
        for content in ["", "1 stopped\n", "1 running\n"] {
            fs::write(&path, content).unwrap();
            let holder = File::open(&path).unwrap();
            flock(&holder, FlockOperation::NonBlockingLockExclusive).unwrap();
            assert!(inspect(&path).is_err(), "{content:?}");
        }
    }

    #[test]
    fn state_reaches_the_other_lock_file_when_one_cannot_be_written() {
        let directory = tempfile::tempdir().unwrap();
        let database = database_in(directory.path());
        let control = directory.path().join("keymeter.lock");
        let mut lock = InstanceLock::acquire(&control, &database).unwrap();
        lock.files[0] = File::open(&control).unwrap();
        assert!(lock.publish(State::Stopped).is_err());
        assert!(stopped_cleanly(&database_lock(&database).unwrap(), std::process::id()).unwrap());
    }

    #[test]
    fn lock_file_that_cannot_be_opened_is_named() {
        let directory = tempfile::tempdir().unwrap();
        let database = database_in(directory.path());
        let control = directory.path().join("missing/keymeter.lock");
        let error = InstanceLock::acquire(&control, &database).err().unwrap();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        assert!(
            error.to_string().contains(control.to_str().unwrap()),
            "{error}"
        );
    }

    #[test]
    fn already_running_refusal_creates_nothing_beside_the_other_database() {
        let directory = tempfile::tempdir().unwrap();
        let database = database_in(directory.path());
        let other = directory.path().join("other.sqlite3");
        fs::write(&other, "data").unwrap();
        let control = directory.path().join("keymeter.lock");
        let _held = InstanceLock::acquire(&control, &database).unwrap();
        assert_eq!(refusal(&control, &other), ALREADY_RUNNING);
        assert!(!database_lock(&other).unwrap().exists());
    }

    #[test]
    fn running_state_is_visible_only_while_the_lock_is_held() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("keymeter.lock");
        assert_eq!(inspect(&path).unwrap(), None);
        let database = database_in(directory.path());
        let mut lock = InstanceLock::acquire(&path, &database).unwrap();
        let pid = std::process::id();
        let status = |state| Some(Status { pid, state });
        assert_eq!(inspect(&path).unwrap(), status(State::Starting));
        for state in [State::Running, State::Paused, State::Running] {
            lock.publish(state).unwrap();
            assert_eq!(inspect(&path).unwrap(), status(state));
        }
        assert!(!stopped_cleanly(&path, std::process::id()).unwrap());
        lock.publish(State::Stopped).unwrap();
        drop(lock);
        assert_eq!(inspect(&path).unwrap(), None);
        assert!(stopped_cleanly(&path, std::process::id()).unwrap());
    }
}
