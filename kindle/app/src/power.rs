//! Works with the Kindle's own power manager, powerd, through its command line
//! tools.
//!
//! powerd puts the Kindle to sleep and wakes it on the power button. The Kindle's
//! sleep screen stays away because the launcher pauses the window manager that
//! would show it, so whatever the app drew last stays on the e-ink.

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};

const POWERD: &str = "com.lab126.powerd";
const BATTERY: &str = "/sys/class/power_supply/bd71827_bat/capacity";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PowerEvent {
    /// The sleep screen would appear now. The Kindle suspends about a minute later.
    Sleep,
    Wake,
}

impl PowerEvent {
    fn from_line(line: &str) -> Option<Self> {
        match line.split_whitespace().next()? {
            "goingToScreenSaver" => Some(Self::Sleep),
            "outOfScreenSaver" => Some(Self::Wake),
            _ => None,
        }
    }

    fn from_state(state: &str) -> Option<Self> {
        match state.trim() {
            "active" => Some(Self::Wake),
            "screenSaver" | "readyToSuspend" | "suspended" => Some(Self::Sleep),
            _ => None,
        }
    }
}

/// Reports sleep and wake until dropped.
pub struct Listener(Child);

impl Listener {
    /// `report` is called on another thread.
    pub fn start(report: impl Fn(PowerEvent) + Send + 'static) -> std::io::Result<Self> {
        let mut child = Command::new("lipc-wait-event")
            .args(["-m", "-s", "0", POWERD, "goingToScreenSaver,outOfScreenSaver"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()?;
        let lines = BufReader::new(child.stdout.take().expect("stdout is piped")).lines();
        std::thread::spawn(move || {
            for line in lines.map_while(Result::ok) {
                log::info!("power: {}", line.trim());
                if let Some(event) = PowerEvent::from_line(&line) {
                    report(event);
                }
            }
            log::warn!("power: no more events");
        });
        Ok(Self(child))
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn set(property: &str, value: &str) -> bool {
    let result = Command::new("lipc-set-prop")
        .args(["-i", POWERD, property, value])
        .stdin(Stdio::null())
        .status();
    let ok = result.as_ref().is_ok_and(|status| status.success());
    if !ok {
        log::warn!("power: setting {property} failed: {result:?}");
    }
    ok
}

/// Whether powerd is asleep or awake right now, if it says.
pub fn state() -> Option<PowerEvent> {
    let output = Command::new("lipc-get-prop").args([POWERD, "state"]).output().ok()?;
    let state = String::from_utf8_lossy(&output.stdout).into_owned();
    let event = PowerEvent::from_state(&state);
    log::info!("power: state {:?}, {event:?}", state.trim());
    event
}

/// Ask for sleep, the way a press of the power button does. That is a toggle, so
/// only call this while awake.
pub fn request_sleep() {
    set("powerButton", "1");
}

/// Restart powerd's own idle timer. It doesn't see our touches.
pub fn stay_awake() {
    set("touchScreenSaverTimeout", "1");
}

/// Keep powerd from going to sleep, also on a press of the power button, or let it
/// again. Returns whether that worked.
pub fn prevent_sleep(on: bool) -> bool {
    set("preventScreenSaver", if on { "1" } else { "0" })
}

/// Brightness of the front light, if powerd says.
pub fn front_light() -> Option<u32> {
    let output = Command::new("lipc-get-prop").args([POWERD, "flIntensity"]).output().ok()?;
    String::from_utf8_lossy(&output.stdout).trim().parse().ok()
}

pub fn set_front_light(intensity: u32) {
    set("flIntensity", &intensity.to_string());
}

pub fn battery_percent() -> Option<u8> {
    std::fs::read_to_string(BATTERY).ok()?.trim().parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn understands_powerd() {
        assert_eq!(PowerEvent::from_line("goingToScreenSaver 2 \n"), Some(PowerEvent::Sleep));
        assert_eq!(PowerEvent::from_line("outOfScreenSaver 1"), Some(PowerEvent::Wake));
        assert_eq!(PowerEvent::from_line("charging"), None);
        assert_eq!(PowerEvent::from_line(""), None);
        assert_eq!(PowerEvent::from_state("active\n"), Some(PowerEvent::Wake));
        assert_eq!(PowerEvent::from_state("screenSaver"), Some(PowerEvent::Sleep));
        assert_eq!(PowerEvent::from_state(""), None);
    }
}
