use std::ffi::c_void;
use std::fs::{File, OpenOptions};
use std::os::fd::AsRawFd;
use std::path::Path;

use crate::Result;
use crate::aura::hidraw_ioctl;

unsafe extern "C" {
    fn ioctl(fd: i32, request: usize, argp: *mut c_void) -> i32;
}

pub struct FeatureDevice {
    file: File,
    report_id: u8,
    report_len: usize,
}

impl FeatureDevice {
    pub fn open(path: &Path, report_id: u8, report_len: usize) -> Result<Self> {
        if report_len == 0 {
            return Err("Feature report length cannot be zero".into());
        }
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
            .map_err(|error| format!("open {}: {error}", path.display()))?;
        Ok(Self {
            file,
            report_id,
            report_len,
        })
    }

    pub fn set(&self, command: &[u8]) -> Result<()> {
        if command.first().copied() != Some(self.report_id) {
            return Err("Feature command report ID does not match endpoint".into());
        }
        if command.len() > self.report_len {
            return Err(format!(
                "{}-byte command exceeds {}-byte Feature report",
                command.len(),
                self.report_len
            )
            .into());
        }
        let mut report = vec![0u8; self.report_len];
        report[..command.len()].copy_from_slice(command);
        self.ioctl(0x06, &mut report)?;
        Ok(())
    }

    pub fn query(&self, command: &[u8]) -> Result<Vec<u8>> {
        self.set(command)?;
        let mut report = vec![0u8; self.report_len];
        report[0] = self.report_id;
        let transferred = self.ioctl(0x07, &mut report)?;
        if transferred > 0 && transferred <= report.len() {
            report.truncate(transferred);
        }
        Ok(report)
    }

    fn ioctl(&self, number: u32, report: &mut [u8]) -> Result<usize> {
        let request = hidraw_ioctl(3, number, report.len());
        let result = unsafe {
            ioctl(
                self.file.as_raw_fd(),
                request,
                report.as_mut_ptr().cast::<c_void>(),
            )
        };
        if result < 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(result as usize)
    }
}
