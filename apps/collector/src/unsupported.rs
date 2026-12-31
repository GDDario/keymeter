use std::{error::Error, path::Path};

fn unsupported() -> Result<(), Box<dyn Error>> {
    Err("native monitoring is only implemented for Linux X11 and Windows".into())
}

pub fn monitor(_database: &Path) -> Result<(), Box<dyn Error>> {
    unsupported()
}

pub fn start(_database: &Path) -> Result<(), Box<dyn Error>> {
    unsupported()
}

pub fn stop(_database: &Path) -> Result<(), Box<dyn Error>> {
    unsupported()
}

pub fn pause(_database: &Path) -> Result<(), Box<dyn Error>> {
    unsupported()
}

pub fn resume(_database: &Path) -> Result<(), Box<dyn Error>> {
    unsupported()
}

pub fn status(_database: &Path) -> Result<(), Box<dyn Error>> {
    unsupported()
}
