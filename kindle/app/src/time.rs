//! Dates and times in the Kindle's time zone.

use std::time::{SystemTime, UNIX_EPOCH};

const DAYS: [&str; 7] = [
    "Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday",
];
const MONTHS: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September",
    "October", "November", "December",
];

pub struct Local(libc::tm);

impl Local {
    pub fn new(time: SystemTime) -> Self {
        let seconds = time.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() as _;
        // SAFETY: `tm` is plain data, and both pointers are valid for the call. If
        // it fails, `tm` stays at zero.
        Self(unsafe {
            let mut local: libc::tm = std::mem::zeroed();
            libc::localtime_r(&seconds, &mut local);
            local
        })
    }

    pub fn minute(&self) -> i32 {
        self.0.tm_min
    }

    /// Like "18:05".
    pub fn clock(&self) -> String {
        format!("{}:{:02}", self.0.tm_hour, self.0.tm_min)
    }

    /// Like "Thursday, 24 December".
    pub fn day(&self) -> String {
        let day = DAYS[self.0.tm_wday.clamp(0, 6) as usize];
        format!("{day}, {} {}", self.0.tm_mday, self.month())
    }

    /// Like "24 Dec, 18:05".
    pub fn short(&self) -> String {
        format!("{} {}, {}", self.0.tm_mday, &self.month()[..3], self.clock())
    }

    fn month(&self) -> &'static str {
        MONTHS[self.0.tm_mon.clamp(0, 11) as usize]
    }
}
