use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use crate::Result;

pub fn read_trim(path: impl AsRef<Path>) -> Option<String> {
    fs::read_to_string(path)
        .ok()
        .map(|value| value.trim().to_owned())
}

pub fn read_bytes(path: impl AsRef<Path>) -> Option<Vec<u8>> {
    fs::read(path).ok()
}

pub fn read_i64(path: impl AsRef<Path>) -> Option<i64> {
    read_trim(path)?.parse().ok()
}

pub fn sorted_dirs(path: impl AsRef<Path>) -> Vec<PathBuf> {
    let mut paths: Vec<_> = match fs::read_dir(path) {
        Ok(entries) => entries
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .filter(|path| path.is_dir())
            .collect(),
        Err(_) => return Vec::new(),
    };
    paths.sort();
    paths
}

pub fn sorted_entries(path: impl AsRef<Path>) -> Vec<PathBuf> {
    let mut paths: Vec<_> = match fs::read_dir(path) {
        Ok(entries) => entries
            .filter_map(|entry| entry.ok().map(|e| e.path()))
            .collect(),
        Err(_) => return Vec::new(),
    };
    paths.sort();
    paths
}

pub fn write_value(path: impl AsRef<Path>, value: &str) -> Result<()> {
    let path = path.as_ref();
    let mut file = OpenOptions::new().write(true).open(path)?;
    file.write_all(value.as_bytes())?;
    Ok(())
}

/// Write a sysfs value and wait for the kernel/firmware readback to converge.
/// Some ASUS controls update asynchronously, so an immediate read can still
/// expose the previous value even though the write was accepted.
pub fn write_value_checked(
    path: impl AsRef<Path>,
    value: &str,
    timeout: Duration,
) -> Result<String> {
    let path = path.as_ref();
    write_value(path, value)?;

    let deadline = Instant::now() + timeout;
    loop {
        if let Some(current) = read_trim(path)
            && current == value
        {
            return Ok(current);
        }
        if Instant::now() >= deadline {
            let current = read_trim(path).unwrap_or_else(|| "<unreadable>".into());
            return Err(format!(
                "readback mismatch for {}: requested {value}, got {current}",
                path.display()
            )
            .into());
        }
        thread::sleep(Duration::from_millis(50));
    }
}

pub fn basename(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}
