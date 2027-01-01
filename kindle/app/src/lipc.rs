//! Settings of the Kindle's own services, through its command line tools.

use std::process::{Command, Stdio};

/// Returns whether that worked. All the values that the app sets are numbers.
pub fn set(service: &str, property: &str, value: &str) -> bool {
    let result = Command::new("lipc-set-prop")
        .args(["-i", service, property, value])
        .stdin(Stdio::null())
        .status();
    let ok = result.as_ref().is_ok_and(|status| status.success());
    if !ok {
        log::warn!("setting {property} of {service} failed: {result:?}");
    }
    ok
}

/// `None` without an answer.
pub fn get(service: &str, property: &str) -> Option<String> {
    let output = Command::new("lipc-get-prop").args([service, property]).output().ok()?;
    let value = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    (output.status.success() && !value.is_empty()).then_some(value)
}
