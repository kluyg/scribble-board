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

    pub fn hour(&self) -> i32 {
        self.0.tm_hour
    }

    /// The same for two times on the same day.
    pub fn day(&self) -> (i32, i32) {
        (self.0.tm_year, self.0.tm_yday)
    }

    /// Like "18:05" and "", or "6:05" and "PM".
    pub fn clock(&self, twelve_hour: bool) -> (String, &'static str) {
        let (hour, minute) = (self.0.tm_hour, self.0.tm_min);
        if !twelve_hour {
            return (format!("{hour}:{minute:02}"), "");
        }
        let half = if hour < 12 { "AM" } else { "PM" };
        // Midnight and noon are both 12.
        (format!("{}:{minute:02}", (hour + 11) % 12 + 1), half)
    }

    /// Like "Thursday".
    pub fn weekday(&self) -> &'static str {
        DAYS[self.0.tm_wday.clamp(0, 6) as usize]
    }

    /// Like "24 December".
    pub fn date(&self) -> String {
        format!("{} {}", self.0.tm_mday, self.month())
    }

    /// Like "24 Dec, 18:05" or "24 Dec, 6:05 PM".
    pub fn short(&self, twelve_hour: bool) -> String {
        let (clock, half) = self.clock(twelve_hour);
        let space = if half.is_empty() { "" } else { " " };
        format!("{} {}, {clock}{space}{half}", self.0.tm_mday, &self.month()[..3])
    }

    fn month(&self) -> &'static str {
        MONTHS[self.0.tm_mon.clamp(0, 11) as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn twelve_hours_start_at_twelve() {
        let at = |hour, minute| {
            // SAFETY: `tm` is plain data.
            let mut time: libc::tm = unsafe { std::mem::zeroed() };
            (time.tm_hour, time.tm_min, time.tm_mday, time.tm_mon) = (hour, minute, 24, 11);
            Local(time)
        };
        for (hour, minute, expected) in [
            (0, 5, "24 Dec, 12:05 AM"),
            (1, 0, "24 Dec, 1:00 AM"),
            (11, 59, "24 Dec, 11:59 AM"),
            (12, 0, "24 Dec, 12:00 PM"),
            (18, 5, "24 Dec, 6:05 PM"),
            (23, 59, "24 Dec, 11:59 PM"),
        ] {
            assert_eq!(at(hour, minute).short(true), expected);
        }
        assert_eq!(at(0, 5).short(false), "24 Dec, 0:05");
        assert_eq!(at(18, 5).clock(false), ("18:05".into(), ""));
    }
}
