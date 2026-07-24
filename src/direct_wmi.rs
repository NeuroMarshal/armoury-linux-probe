use std::ffi::c_void;
use std::fs::{File, OpenOptions};
use std::os::fd::AsRawFd;
use std::path::Path;

use crate::Result;

pub const DEVICE: &str = "/dev/asus-wmi-dsts";
const INDEXED: u32 = 1;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct Query {
    device_id: u32,
    argument: u32,
    flags: u32,
    status: u32,
}

unsafe extern "C" {
    fn ioctl(fd: i32, request: usize, argument: *mut c_void) -> i32;
}

pub struct DirectDsts {
    file: File,
}

impl DirectDsts {
    pub fn open() -> Result<Option<Self>> {
        if !Path::new(DEVICE).exists() {
            return Ok(None);
        }
        let file = OpenOptions::new().read(true).open(DEVICE)?;
        Ok(Some(Self { file }))
    }

    pub fn query(&self, device_id: u32) -> Result<u32> {
        self.execute(device_id, 0, false)
    }

    pub fn query_indexed(&self, device_id: u32, index: u32) -> Result<u32> {
        self.execute(device_id, index, true)
    }

    fn execute(&self, device_id: u32, argument: u32, indexed: bool) -> Result<u32> {
        let mut query = Query {
            device_id,
            argument,
            flags: if indexed { INDEXED } else { 0 },
            status: 0,
        };
        let result = unsafe {
            ioctl(
                self.file.as_raw_fd(),
                ioctl_number(),
                (&mut query as *mut Query).cast::<c_void>(),
            )
        };
        if result < 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(query.status)
    }
}

const fn ioctl_number() -> usize {
    // Linux asm-generic _IOWR, direction=3, type=0xA5, nr=0, size=16.
    ((3u32 << 30) | (16u32 << 16) | (0xa5u32 << 8)) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bridge_ioctl_matches_kernel_iowr() {
        assert_eq!(ioctl_number(), 0xc010_a500);
        assert_eq!(std::mem::size_of::<Query>(), 16);
    }
}
