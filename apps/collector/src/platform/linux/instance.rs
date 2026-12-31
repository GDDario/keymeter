use std::{
    fs::{self, File, Metadata, OpenOptions},
    io,
    os::unix::fs::{FileExt, MetadataExt, OpenOptionsExt},
    path::Path,
};

use rustix::{
    fs::{FlockOperation, flock},
    process::{Pid, Signal, kill_process},
};

use crate::infrastructure::instance::Request;

#[derive(PartialEq, Eq)]
pub struct FileId(u64, u64);

impl From<Metadata> for FileId {
    fn from(metadata: Metadata) -> Self {
        Self(metadata.dev(), metadata.ino())
    }
}

pub fn identity(file: &File) -> io::Result<FileId> {
    file.metadata().map(FileId::from)
}

pub fn identity_at(path: &Path) -> io::Result<FileId> {
    fs::metadata(path).map(FileId::from)
}

pub fn make_private(options: &mut OpenOptions) -> &mut OpenOptions {
    options.mode(0o600)
}

pub fn lock_exclusive(file: &File) -> io::Result<()> {
    Ok(flock(file, FlockOperation::NonBlockingLockExclusive)?)
}

pub fn lock_shared(file: &File) -> io::Result<()> {
    Ok(flock(file, FlockOperation::NonBlockingLockShared)?)
}

pub fn overwrite(file: &File, contents: &[u8]) -> io::Result<()> {
    file.write_all_at(contents, 0)?;
    file.set_len(contents.len() as u64)
}

pub fn may_hold(pid: u32, file: &File) -> bool {
    let Ok(id) = identity(file) else {
        return false;
    };
    fs::read_dir(format!("/proc/{pid}/fd")).is_ok_and(|descriptors| {
        descriptors
            .flatten()
            .any(|descriptor| identity_at(&descriptor.path()).is_ok_and(|open| open == id))
    })
}

pub fn send(pid: u32, request: Request) -> io::Result<()> {
    let pid = i32::try_from(pid)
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
