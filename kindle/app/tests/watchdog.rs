//! Lets an event loop hang, and runs the launch script with an app that hangs.

use std::os::unix::fs::PermissionsExt;
use std::process::Command;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use scribble_board::testing::TempDir;
use scribble_board::watchdog;

type Job = Box<dyn FnOnce() + Send>;

const LIMIT: Duration = Duration::from_millis(300);

/// An event loop that has the watchdog watching it.
fn event_loop() -> (mpsc::Receiver<Job>, mpsc::Receiver<()>) {
    let (send, jobs) = mpsc::channel::<Job>();
    let (hung, hangs) = mpsc::channel();
    watchdog::watch(
        Duration::from_millis(10),
        LIMIT,
        move |job| send.send(job).is_ok(),
        move || hung.send(()).unwrap(),
    );
    (jobs, hangs)
}

#[test]
fn tells_hanging_from_working() {
    let (jobs, hangs) = event_loop();
    let start = Instant::now();
    while start.elapsed() < 3 * LIMIT {
        jobs.recv().unwrap()();
    }
    assert_eq!(hangs.try_recv(), Err(mpsc::TryRecvError::Empty));
    // From here on nothing is answered.
    assert_eq!(hangs.recv_timeout(10 * LIMIT), Ok(()));

    // Closing the app isn't hanging.
    let (jobs, hangs) = event_loop();
    jobs.recv().unwrap()();
    drop(jobs);
    assert_eq!(hangs.recv_timeout(10 * LIMIT), Err(mpsc::RecvTimeoutError::Disconnected));
}

/// What the launch script runs as the app in the test below.
#[test]
#[ignore = "only for the launch script"]
fn give_up() {
    watchdog::give_up();
}

#[test]
fn launch_script_gives_the_kindle_back() {
    let dir = TempDir::new();
    let program = |name: &str, script: &str| {
        let path = dir.0.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    };
    let calls = dir.0.join("calls");
    let note = format!("echo \"$(basename \"$0\") $*\" >>{}", calls.display());
    for tool in ["killall", "start", "stop"] {
        program(&format!("tools/{tool}"), &note);
    }
    program("tools/pidof", "exit 1");
    program("tools/lipc-get-prop", "echo 1");
    // powerd hangs once the app runs.
    program(
        "tools/lipc-set-prop",
        &format!("{note}\ncase \"$*\" in *powerd*) exec sleep 60;; esac"),
    );
    let this = std::env::current_exe().unwrap();
    program(
        "app/bin/scribble-board",
        &format!("exec {} --ignored --exact give_up --nocapture", this.display()),
    );
    let script = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../package/extensions/scribble-board/run.sh"
    );
    std::fs::copy(script, dir.0.join("app/run.sh")).unwrap();
    std::fs::write(dir.0.join("app/log.txt"), "last time").unwrap();

    let start = Instant::now();
    let path = format!("{}:{}", dir.0.join("tools").display(), std::env::var("PATH").unwrap());
    let status = Command::new("sh").arg(dir.0.join("app/run.sh")).env("PATH", path).status();
    assert!(start.elapsed() < Duration::from_secs(25), "{:?}", start.elapsed());
    assert_eq!(status.unwrap().code(), Some(1));

    let calls = std::fs::read_to_string(calls).unwrap();
    let at = |call: &str| calls.find(call).unwrap_or_else(|| panic!("no {call:?} in {calls}"));
    assert!(at("killall -STOP awesome volumd") < at("killall -CONT volumd awesome"));
    assert!(at("killall -CONT volumd awesome") < at("app://com.lab126.booklet.home"));
    let read = |name| std::fs::read_to_string(dir.0.join("app").join(name)).unwrap();
    assert_eq!(read("log-previous.txt"), "last time");
    let log = read("log.txt");
    assert!(log.contains("Kindle interface restored"), "{log}");
}
