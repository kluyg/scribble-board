//! Settings of the Kindle's own services, through its command line tools.

use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

pub struct Service {
    pub name: &'static str,
    /// How long an answer may take. A service that hangs never gives one, and would
    /// otherwise take the app with it.
    pub patience: Duration,
}

/// Returns whether that worked. All the values that the app sets are numbers.
pub fn set(service: &Service, property: &str, value: &str) -> bool {
    let what = format!("setting {property} of {}", service.name);
    let mut command = Command::new("lipc-set-prop");
    command.args(["-i", service.name, property, value]);
    run(&mut command, service.patience, &what).is_some()
}

/// `None` without an answer.
pub fn get(service: &Service, property: &str) -> Option<String> {
    let what = format!("reading {property} of {}", service.name);
    let mut command = Command::new("lipc-get-prop");
    command.args([service.name, property]).stdout(Stdio::piped());
    let mut child = run(&mut command, service.patience, &what)?;
    // A single short line, which fits in the pipe. So it is all there by now.
    let mut value = String::new();
    child.stdout.take()?.read_to_string(&mut value).ok()?;
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_owned())
}

/// The finished program, if it did what it was asked in time.
fn run(command: &mut Command, patience: Duration, what: &str) -> Option<Child> {
    let start = Instant::now();
    let mut child = match command.stdin(Stdio::null()).spawn() {
        Ok(child) => child,
        Err(error) => {
            log::warn!("{what} failed: {error}");
            return None;
        }
    };
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Some(child),
            Ok(None) if start.elapsed() < patience => {
                std::thread::sleep(Duration::from_millis(5));
            }
            Ok(None) => {
                log::error!("{what}: no answer after {} s", patience.as_secs());
                let _ = child.kill();
                // Stuck in the kernel, it may not even end now.
                std::thread::spawn(move || child.wait());
                return None;
            }
            result => {
                log::warn!("{what} failed: {result:?}");
                return None;
            }
        }
    }
}
