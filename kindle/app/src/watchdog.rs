//! Notices when the app hangs, and gives the Kindle back. Otherwise only holding the
//! power button until the Kindle restarts would help.

use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::Duration;

/// How often to look. Only time awake counts, here and below.
pub const EVERY: Duration = Duration::from_secs(20);
/// Much longer than anything that the app waits for.
pub const LIMIT: Duration = Duration::from_secs(30);

/// Set by the launch script: the process that restores the Kindle's own interface.
const LAUNCHER: &str = "SCRIBBLE_BOARD_LAUNCHER";

/// `ask` has the event loop run what it is given, and returns whether there still is an
/// event loop. Without an answer within `limit`, `hangs` is called, once.
pub fn watch(
    every: Duration,
    limit: Duration,
    ask: impl Fn(Box<dyn FnOnce() + Send>) -> bool + Send + 'static,
    hangs: impl FnOnce() + Send + 'static,
) {
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(every);
            let (send, answer) = channel();
            let asked = ask(Box::new(move || {
                let _ = send.send(());
            }));
            if !asked {
                return;
            }
            match answer.recv_timeout(limit) {
                Ok(()) => {}
                Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => return hangs(),
            }
        }
    });
}

/// Log what the app hangs in, and have the launch script end it.
pub fn give_up() {
    // On a thread of its own, because the drive with the log may be what hangs.
    let (send, logged) = channel();
    std::thread::spawn(move || {
        log_threads();
        let _ = send.send(());
    });
    let _ = logged.recv_timeout(Duration::from_secs(5));

    let launcher = std::env::var(LAUNCHER).ok().and_then(|pid| pid.parse().ok());
    if let Some(launcher) = launcher.filter(|&pid: &i32| pid > 1) {
        // SAFETY: this only sends a signal.
        unsafe { libc::kill(launcher, libc::SIGTERM) };
        // It ends this process too.
        std::thread::sleep(Duration::from_secs(20));
    }
    // SAFETY: ends the process right away, without waiting for other threads.
    unsafe { libc::_exit(70) };
}

/// Where in the kernel each thread is. What notes say is never in there.
fn log_threads() {
    log::error!("watchdog: the app hangs, closing it");
    for task in std::fs::read_dir("/proc/self/task").into_iter().flatten().flatten() {
        let read = |name| std::fs::read_to_string(task.path().join(name)).unwrap_or_default();
        let status = read("status");
        let state = status.lines().find(|line| line.starts_with("State:")).unwrap_or_default();
        log::error!(
            "watchdog: thread {:?}, {state:?}, in {:?}, system call {:?}, stack {:?}",
            task.file_name(),
            read("wchan").trim(),
            read("syscall").trim(),
            read("stack").trim(),
        );
    }
}
