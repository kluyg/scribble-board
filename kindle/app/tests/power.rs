//! Runs the power code against stand-ins for the Kindle's command line tools.

use std::os::unix::fs::PermissionsExt;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use scribble_board::power::{self, Listener, PowerEvent};
use scribble_board::testing::TempDir;

#[test]
fn talks_to_powerd() {
    let dir = TempDir::new();
    let tool = |name: &str, script: &str| {
        let path = dir.0.join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    };
    let log = dir.0.join("log");
    tool(
        "lipc-wait-event",
        "echo 'goingToScreenSaver 2 '; echo 'outOfScreenSaver 1 '; exec sleep 60",
    );
    tool("lipc-get-prop", "[ \"$2\" = state ] && echo screenSaver || echo 12");
    tool("lipc-set-prop", &format!("echo \"$@\" >>{}", log.display()));
    let path = format!("{}:{}", dir.0.display(), std::env::var("PATH").unwrap());
    // SAFETY: this is the only test in this binary; no other thread reads it.
    unsafe { std::env::set_var("PATH", path) };

    let (send, events) = mpsc::channel();
    let listener = Listener::start(move |event| send.send(event).unwrap()).unwrap();
    let next = || events.recv_timeout(Duration::from_secs(10));
    assert_eq!(next(), Ok(PowerEvent::Sleep));
    assert_eq!(next(), Ok(PowerEvent::Wake));
    drop(listener);
    assert_eq!(next(), Err(mpsc::RecvTimeoutError::Disconnected), "the tool was stopped");

    assert_eq!(power::state(), Some(PowerEvent::Sleep));
    power::request_sleep();
    power::stay_awake();
    assert!(power::prevent_sleep(true));
    assert_eq!(power::front_light(), Some(12));
    power::set_front_light(0);
    assert_eq!(
        std::fs::read_to_string(log).unwrap(),
        "-i com.lab126.powerd powerButton 1\n-i com.lab126.powerd touchScreenSaverTimeout 1\n\
         -i com.lab126.powerd preventScreenSaver 1\n-i com.lab126.powerd flIntensity 0\n"
    );

    // A powerd that hangs doesn't take the app with it.
    tool("lipc-get-prop", "exec sleep 60");
    tool("lipc-set-prop", "exec sleep 60");
    let start = Instant::now();
    assert!(!power::prevent_sleep(true));
    assert_eq!(power::front_light(), None);
    assert!(start.elapsed() < Duration::from_secs(10));
}
