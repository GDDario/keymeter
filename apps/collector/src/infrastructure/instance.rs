use std::{
    fs::{self, File, OpenOptions},
    io,
    os::unix::fs::{FileExt, OpenOptionsExt},
    path::Path,
    thread,
    time::Duration,
};

use rustix::{
    fs::{FlockOperation, flock},
    process::{Pid, Signal, kill_process},
};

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

#[derive(Debug, Clone, Copy)]
pub enum Request {
    Stop,
    Pause,
    Resume,
}

pub struct InstanceLock {
    file: File,
}

impl InstanceLock {
    pub fn acquire(path: &Path) -> io::Result<Self> {
        let file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(path)?;
        let mut attempts = 0;
        while let Err(error) = flock(&file, FlockOperation::NonBlockingLockExclusive) {
            let error = io::Error::from(error);
            if error.kind() != io::ErrorKind::WouldBlock {
                return Err(error);
            }
            attempts += 1;
            if attempts == 10 {
                return Err(io::Error::new(
                    error.kind(),
                    "another monitor is already running",
                ));
            }
            thread::sleep(Duration::from_millis(10));
        }
        let mut lock = Self { file };
        lock.publish(State::Starting)?;
        Ok(lock)
    }

    pub fn publish(&mut self, state: State) -> io::Result<()> {
        let record = format!("{} {}\n", std::process::id(), state.name());
        self.file.write_all_at(record.as_bytes(), 0)?;
        self.file.set_len(record.len() as u64)
    }
}

fn parse(record: &str) -> Option<Status> {
    let (pid, state) = record.lines().next()?.split_once(' ')?;
    Some(Status {
        pid: pid.parse().ok()?,
        state: State::parse(state)?,
    })
}

pub fn inspect(path: &Path) -> io::Result<Option<Status>> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    match flock(&file, FlockOperation::NonBlockingLockShared).map_err(io::Error::from) {
        Ok(()) => Ok(None),
        Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
            parse(&fs::read_to_string(path)?).map(Some).ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "a monitor is running but its state is unreadable",
                )
            })
        }
        Err(error) => Err(error),
    }
}

pub fn stopped_cleanly(path: &Path) -> io::Result<bool> {
    Ok(parse(&fs::read_to_string(path)?).is_some_and(|status| status.state == State::Stopped))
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
    use super::*;

    #[test]
    fn only_one_instance_holds_the_lock_at_a_time() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("keymeter.lock");
        let first = InstanceLock::acquire(&path).unwrap();
        assert!(InstanceLock::acquire(&path).is_err());
        drop(first);
        assert!(InstanceLock::acquire(&path).is_ok());
    }

    #[test]
    fn running_state_is_visible_only_while_the_lock_is_held() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("keymeter.lock");
        assert_eq!(inspect(&path).unwrap(), None);
        let mut lock = InstanceLock::acquire(&path).unwrap();
        let pid = std::process::id();
        let status = |state| Some(Status { pid, state });
        assert_eq!(inspect(&path).unwrap(), status(State::Starting));
        for state in [State::Running, State::Paused, State::Running] {
            lock.publish(state).unwrap();
            assert_eq!(inspect(&path).unwrap(), status(state));
        }
        assert!(!stopped_cleanly(&path).unwrap());
        lock.publish(State::Stopped).unwrap();
        drop(lock);
        assert_eq!(inspect(&path).unwrap(), None);
        assert!(stopped_cleanly(&path).unwrap());
    }
}
