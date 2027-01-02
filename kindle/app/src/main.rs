use std::cell::Cell;
use std::io::Write;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use scribble_board::board::Board;
use scribble_board::clock::{Clock, Machine};
use scribble_board::notes::Store;
use scribble_board::power::{self, Listener, PowerEvent};
use scribble_board::settings::{self, Settings};
use scribble_board::sync::Phones;
use scribble_board::watchdog;
use scribble_board::weather::Weather;
use scribble_board::wifi::Wifi;
use scribble_board::{AppWindow, Screen, connect_keyboard};
use slint::{ComponentHandle, Timer, TimerMode};
use slint_backend_kindle::KindleBackend;

static FONT: &[u8] = include_bytes!("../fonts/LiberationSans-Regular.ttf");

/// Outside the app's own folder, so that replacing the app keeps the notes. The
/// settings go next to it.
const NOTES: &str = "/mnt/us/scribble-board/notes";

/// Only for when powerd looks after sleeping, because it didn't keep out for the clock.
/// Sleep after this long without a touch. The screen stays readable, so it can be
/// short. A note that is still open gets longer, to leave time to think.
const IDLE: Duration = Duration::from_secs(2 * 60);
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
            // Not `eprintln`, which ends the app if the log can't be written, as when a
            // computer has the drive.
            let _ = writeln!(std::io::stderr(), "{} {}", record.level(), record.args());
        }
    }
    fn flush(&self) {}
}

struct Scribe {
    backend: Rc<KindleBackend>,
    /// To put back when the app stops resting.
    light: Cell<Option<u32>>,
    plugged_in: Cell<bool>,
}

impl Machine for Scribe {
    fn now(&self) -> SystemTime {
        SystemTime::now()
    }
    fn uptime(&self) -> Instant {
        Instant::now()
    }
    fn idle_time(&self) -> Duration {
        self.backend.idle_time()
    }
    fn hold(&self, on: bool) -> bool {
        if !on {
            // Its idle timer may have run out meanwhile.
            power::stay_awake();
        }
        power::prevent_sleep(on)
    }
    fn dim(&self, on: bool) {
        if on {
            self.light.set(power::front_light().filter(|&light| light > 0));
            if self.light.get().is_some() {
                power::set_front_light(0);
            }
        } else if let Some(light) = self.light.take() {
            power::set_front_light(light);
        }
    }
    fn suspend(&self, delay: Duration) {
        self.backend.suspend(delay);
    }
    fn hears_power_button(&self) -> bool {
        self.backend.has_power_key()
    }
    fn battery(&self) -> Option<u8> {
        power::battery_percent()
    }
    fn plugged_in(&self) -> bool {
        let plugged_in = power::plugged_in();
        if self.plugged_in.replace(plugged_in) != plugged_in {
            log::info!("power: {}", power::cable_state());
        }
        plugged_in
    }
}

/// From `relay.txt` in the app's folder, next to `bin`. Empty without one.
fn relay_address() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|exe| std::fs::read_to_string(exe.parent()?.parent()?.join("relay.txt")).ok())
        .unwrap_or_default()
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

    let settings = Rc::new(Settings::open(&notes.with_file_name("settings.json")));

    let backend = Rc::new(slint_backend_kindle::install(FONT)?);
    let app = AppWindow::new()?;
    connect_keyboard(&app);
    let board = Board::new(&app, backend.clone(), store, settings.clone());
    settings::connect(&app, backend.clone(), settings.clone());
    let scribe = Rc::new(Scribe {
        backend: backend.clone(),
        light: Cell::new(None),
        plugged_in: Cell::new(false),
    });
    let clock = Clock::new(&app, backend.clone(), scribe.clone(), settings.clone());
    let phones = Phones::new(
        &app,
        backend.clone(),
        scribe.clone(),
        settings.clone(),
        board.clone(),
        Arc::new(Wifi),
        &relay_address(),
        notes.with_file_name("sync.json"),
    );
    let weather = Weather::new(
        &app,
        backend.clone(),
        scribe,
        settings,
        Arc::new(Wifi),
        notes.with_file_name("weather.json"),
    );
    // Both, whatever the first one says.
    clock.set_errand(move || weather.tick() | phones.tick());
    show_battery(&app);
    clock.start();

    backend.on_resume({
        let clock = clock.clone();
        move |suspended| clock.resumed(suspended)
    });
    backend.on_power_key({
        let clock = clock.clone();
        let board = board.clone();
        move |pressed| {
            clock.power_button(pressed);
            board.power_button(pressed);
        }
    });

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
        let clock = clock.clone();
        move || {
            let Some(app) = app.upgrade() else { return };
            if app.get_asleep() || clock.in_charge() {
                return;
            }
            let limit = match app.get_screen() {
                Screen::Typing | Screen::Drawing => IDLE_IN_NOTE,
                _ => IDLE,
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
        let clock = clock.clone();
        let last_look = Cell::new(None::<Instant>);
        move || {
            if clock.is_resting() {
                return clock.wake();
            }
            if last_look.get().is_some_and(|t| t.elapsed() < Duration::from_secs(1)) {
                return;
            }
            last_look.set(Some(Instant::now()));
            if power::state() == Some(PowerEvent::Wake) {
                board.wake();
            }
        }
    });

    watchdog::watch(
        watchdog::EVERY,
        watchdog::LIMIT,
        |answer| slint::invoke_from_event_loop(answer).is_ok(),
        watchdog::give_up,
    );

    let result = app.run();
    clock.stop();
    log::info!("closed: {result:?}");
    result
}
