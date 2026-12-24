use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use scribble_board::board::Board;
use scribble_board::notes::Store;
use scribble_board::power::{self, Listener, PowerEvent};
use scribble_board::{AppWindow, Screen, connect_keyboard};
use slint::{ComponentHandle, Timer, TimerMode};

static FONT: &[u8] = include_bytes!("../fonts/LiberationSans-Regular.ttf");

/// Outside the app's own folder, so that replacing the app keeps the notes.
const NOTES: &str = "/mnt/us/scribble-board/notes";

/// Sleep after this long without a touch. The board stays readable, so it can be
/// short. A note that is still open gets longer, to leave time to think.
const IDLE_ON_BOARD: Duration = Duration::from_secs(2 * 60);
const IDLE_IN_NOTE: Duration = Duration::from_secs(5 * 60);
const IDLE_CHECK: Duration = Duration::from_secs(15);

/// Logs to stderr, which the launch script saves. What notes say is never logged.
struct StderrLog;

impl log::Log for StderrLog {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= log::Level::Info
    }
    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            eprintln!("{} {}", record.level(), record.args());
        }
    }
    fn flush(&self) {}
}

fn show_battery(app: &AppWindow) {
    let percent = power::battery_percent();
    log::info!("battery: {percent:?}");
    app.set_battery(percent.map_or(-1, i32::from));
}

fn main() -> Result<(), slint::PlatformError> {
    let _ = log::set_logger(&StderrLog);
    log::set_max_level(log::LevelFilter::Info);
    log::info!("scribble-board {}", env!("CARGO_PKG_VERSION"));

    let notes = std::env::var_os("SCRIBBLE_BOARD_NOTES").map_or(NOTES.into(), PathBuf::from);
    let store = Store::open(&notes)
        .map_err(|e| slint::PlatformError::Other(format!("{}: {e}", notes.display())))?;
    log::info!("notes: {} read, {} unreadable", store.notes().len(), store.unreadable);

    let backend = Rc::new(slint_backend_kindle::install(FONT)?);
    let app = AppWindow::new()?;
    connect_keyboard(&app);
    let board = Board::new(&app, backend.clone(), store);
    show_battery(&app);

    app.on_quit(|| {
        let _ = slint::quit_event_loop();
    });

    let listener = Listener::start({
        let app = app.as_weak();
        move |event| {
            let _ = app.upgrade_in_event_loop(move |app| {
                show_battery(&app);
                app.invoke_power_changed(event == PowerEvent::Sleep);
            });
        }
    });
    if let Err(error) = &listener {
        log::error!("power: can't listen for sleep: {error}");
    }

    let idle_check = Timer::default();
    idle_check.start(TimerMode::Repeated, IDLE_CHECK, {
        let app = app.as_weak();
        let backend = backend.clone();
        let board = board.clone();
        move || {
            let Some(app) = app.upgrade() else { return };
            if app.get_asleep() {
                return;
            }
            let limit = if app.get_screen() == Screen::Board {
                IDLE_ON_BOARD
            } else {
                IDLE_IN_NOTE
            };
            if backend.idle_time() < limit {
                power::stay_awake();
            } else if power::state() == Some(PowerEvent::Sleep) {
                // Its message got lost. Asking again would wake it up.
                board.sleep();
            } else {
                power::request_sleep();
            }
        }
    });

    // Touches should do nothing while asleep. But if the message about waking up
    // got lost, they are the way out.
    backend.on_input_asleep({
        let board = board.clone();
        let last_look = Cell::new(None::<Instant>);
        move || {
            if last_look.get().is_some_and(|t| t.elapsed() < Duration::from_secs(1)) {
                return;
            }
            last_look.set(Some(Instant::now()));
            if power::state() == Some(PowerEvent::Wake) {
                board.wake();
            }
        }
    });

    let result = app.run();
    log::info!("closed: {result:?}");
    result
}
