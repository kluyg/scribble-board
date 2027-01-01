//! The power button, read straight from the kernel's evdev device. Only watched,
//! so the Kindle's own power manager still sees it too.
//!
//! Added for Scribble Board; not part of upstream slint-backend-kindle.

use crate::pen::{EVIOCGRAB, RawEvent, evio_read};

const EV_KEY: u16 = 1;
const EV_ABS: u16 = 3;
const KEY_POWER: u16 = 116;

pub(crate) struct PowerKey {
    fd: libc::c_int,
}

impl PowerKey {
    /// Returns `None` if there is no such button, or if another program has
    /// claimed its events.
    pub(crate) fn open() -> Option<Self> {
        let mut found: Option<(Self, String)> = None;
        for n in 0..32 {
            let path = std::ffi::CString::new(format!("/dev/input/event{n}")).unwrap();
            // SAFETY: `path` is a valid C string.
            let fd = unsafe { libc::open(path.as_ptr(), libc::O_RDONLY | libc::O_NONBLOCK | libc::O_CLOEXEC) };
            if fd < 0 {
                continue;
            }
            let key = Self { fd };
            if !key.is_power_button() {
                continue;
            }
            let name = key.name();
            log::info!("power button: event{n}, {name:?}");
            // Other devices, like headset buttons, can claim to have the key too.
            if found.is_none() || name.contains("pwrkey") {
                found = Some((key, name));
            }
        }
        let Some((key, name)) = found else {
            log::warn!("power button: none found");
            return None;
        };
        if key.is_claimed() {
            log::warn!("power button: {name:?} is claimed by another program");
            return None;
        }
        Some(key)
    }

    pub(crate) fn fd(&self) -> libc::c_int {
        self.fd
    }

    fn bits<const SIZE: usize>(&self, kind: u16) -> [u8; SIZE] {
        let mut bits = [0u8; SIZE];
        // SAFETY: the request size matches the buffer.
        unsafe {
            libc::ioctl(
                self.fd,
                evio_read(0x20 + kind as u32, SIZE as u32) as _,
                bits.as_mut_ptr(),
            )
        };
        bits
    }

    fn is_power_button(&self) -> bool {
        has_power_key(&self.bits::<96>(EV_KEY), &self.bits::<8>(EV_ABS))
    }

    fn name(&self) -> String {
        let mut name = [0u8; 64];
        // SAFETY: the request size matches the buffer.
        unsafe { libc::ioctl(self.fd, evio_read(0x06, 64) as _, name.as_mut_ptr()) };
        let end = name.iter().position(|&b| b == 0).unwrap_or(name.len());
        String::from_utf8_lossy(&name[..end]).into_owned()
    }

    /// Whether another program keeps the events for itself. The kernel only says so
    /// when asked for the same, so this gives them back right away.
    fn is_claimed(&self) -> bool {
        // SAFETY: this request takes a plain number.
        unsafe {
            if libc::ioctl(self.fd, EVIOCGRAB as _, 1) != 0 {
                return true;
            }
            libc::ioctl(self.fd, EVIOCGRAB as _, 0);
        }
        false
    }

    /// Whether the button was pressed or let go since the last call: `Some(true)`
    /// if there was a press.
    pub(crate) fn read(&mut self) -> Option<bool> {
        let mut used = None;
        let mut event = RawEvent::default();
        let size = std::mem::size_of::<RawEvent>();
        // SAFETY: `event` is plain data of exactly `size` bytes.
        while unsafe { libc::read(self.fd, (&mut event as *mut RawEvent).cast(), size) }
            == size as isize
        {
            if (event.kind, event.code) == (EV_KEY, KEY_POWER) {
                used = Some(event.value != 0 || used == Some(true));
            }
        }
        used
    }
}

impl Drop for PowerKey {
    fn drop(&mut self) {
        // SAFETY: `fd` is owned by this value.
        unsafe { libc::close(self.fd) };
    }
}

/// Touch screens can list every key there is, but they also have positions.
fn has_power_key(keys: &[u8], axes: &[u8]) -> bool {
    let bit = KEY_POWER as usize;
    keys[bit / 8] & (1 << (bit % 8)) != 0 && axes.iter().all(|&b| b == 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_the_power_button_from_other_devices() {
        let mut keys = [0u8; 96];
        assert!(!has_power_key(&keys, &[0; 8]));
        keys[14] = 0b1_0000; // 116 = 14 * 8 + 4
        assert!(has_power_key(&keys, &[0; 8]));
        assert!(!has_power_key(&keys, &[3, 0, 0, 0, 0, 0, 0, 0]));
    }
}
