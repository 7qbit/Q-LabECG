//! HDMI-Ausgang dunkel schalten (`FBIOBLANK`). Braucht nur Zugriff auf `/dev/fb0`.
use std::{fs::OpenOptions, io, os::fd::AsRawFd};

const FBIOBLANK: libc::Ioctl = 0x4611;
const UNBLANK: libc::c_int = 0;
const POWERDOWN: libc::c_int = 4;

pub fn set(on: bool) -> io::Result<()> {
    let framebuffer = OpenOptions::new().read(true).write(true).open("/dev/fb0")?;
    // SAFETY: FBIOBLANK erwartet eine Zahl als Argument, keinen Zeiger.
    let result = unsafe { libc::ioctl(framebuffer.as_raw_fd(), FBIOBLANK, if on { UNBLANK } else { POWERDOWN }) };
    if result < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
