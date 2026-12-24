use std::{io, path::PathBuf};

use directories::ProjectDirs;

pub fn default_database_path() -> io::Result<PathBuf> {
    ProjectDirs::from("", "", "keymeter")
        .map(|directories| directories.data_local_dir().join("statistics.sqlite3"))
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "user data directory is unavailable",
            )
        })
}
