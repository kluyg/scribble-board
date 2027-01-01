//! Works with the Kindle's own power manager, powerd, through its command line
//! tools.
//!
//! powerd puts the Kindle to sleep and wakes it on the power button. The Kindle's
//! sleep screen stays away because the launcher pauses the window manager that
//! would show it, so whatever the app drew last stays on the e-ink.

use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use crate::lipc::{self, Service};

const POWERD: &Service =
    &Service { name: "com.lab126.powerd", patience: Duration::from_secs(3) };
const BATTERY: &str = "/sys/class/power_supply/bd71827_bat";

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
            .args(["-m", "-s", "0", POWERD.name, "goingToScreenSaver,outOfScreenSaver"])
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
    lipc::set(POWERD, property, value)
}

/// Whether powerd is asleep or awake right now, if it says.
pub fn state() -> Option<PowerEvent> {
    let state = lipc::get(POWERD, "state")?;
    let event = PowerEvent::from_state(&state);
    log::info!("power: state {state:?}, {event:?}");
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
    lipc::get(POWERD, "flIntensity")?.parse().ok()
}

pub fn set_front_light(intensity: u32) {
    set("flIntensity", &intensity.to_string());
}

pub fn battery_percent() -> Option<u8> {
    std::fs::read_to_string(Path::new(BATTERY).join("capacity")).ok()?.trim().parse().ok()
}

/// Whether the Kindle gets power from a cable. In doubt it doesn't, as it has to sleep
/// then.
pub fn plugged_in() -> bool {
    std::fs::read_to_string(Path::new(BATTERY).join("status")).is_ok_and(|s| is_plugged_in(&s))
}

fn is_plugged_in(battery_status: &str) -> bool {
    matches!(battery_status.trim(), "Charging" | "Full")
}

/// For the log: what the kernel says about the battery and the USB port.
pub fn cable_state() -> String {
    let read = |path: &Path| std::fs::read_to_string(path).unwrap_or_default().trim().to_owned();
    let ports: Vec<_> = std::fs::read_dir("/sys/class/udc").into_iter().flatten().flatten()
        .map(|port| read(&port.path().join("state"))).collect();
    format!("battery {:?}, USB {ports:?}", read(&Path::new(BATTERY).join("status")))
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
        assert!(is_plugged_in("Charging\n") && is_plugged_in("Full\n"));
        assert!(!is_plugged_in("Discharging\n") && !is_plugged_in(""));
    }
}
