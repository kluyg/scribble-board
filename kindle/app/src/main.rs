use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use scribe_test::{AppWindow, connect_keyboard};
use slint::{ComponentHandle, Timer};

static FONT: &[u8] = include_bytes!("../fonts/LiberationSans-Regular.ttf");

/// The app closes itself after this long, so a test that goes wrong can't lock
/// anyone out of the Kindle. The launch script enforces a slightly longer limit.
const TIME_LIMIT: Duration = Duration::from_secs(10 * 60);

/// Logs to stderr, which the launch script saves. Typed text is never logged.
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

fn main() -> Result<(), slint::PlatformError> {
    let _ = log::set_logger(&StderrLog);
    log::set_max_level(log::LevelFilter::Info);
    log::info!("scribe-test {}", env!("CARGO_PKG_VERSION"));

    let backend = Rc::new(slint_backend_kindle::install(FONT)?);
    let app = AppWindow::new()?;
    connect_keyboard(&app);

    app.on_quit(|| {
        let _ = slint::quit_event_loop();
    });
    app.on_clear_ink({
        let backend = backend.clone();
        move || backend.clear_ink()
    });
    app.on_turn({
        let backend = backend.clone();
        let degrees = Cell::new(0);
        move || {
            degrees.set((degrees.get() + 90) % 360);
            log::info!("turned by hand: {}", degrees.get());
            backend.set_rotation(degrees.get());
        }
    });
    app.on_flip_input({
        let backend = backend.clone();
        let flipped = Cell::new(false);
        move || {
            flipped.set(!flipped.get());
            log::info!("touch and pen: flipped by hand: {}", flipped.get());
            backend.set_input_flipped(flipped.get());
        }
    });
    backend.on_stroke({
        let app = app.as_weak();
        move |stroke| {
            log::info!("pen: {stroke:?}");
            if let Some(app) = app.upgrade() {
                app.set_pen_status(
                    format!(
                        "{} points in {} ms, top pressure {}%, slowest update {} ms{}",
                        stroke.samples,
                        stroke.duration.as_millis(),
                        (stroke.max_pressure * 100.0).round(),
                        stroke.slowest_update.as_millis(),
                        if stroke.eraser { " (eraser)" } else { "" },
                    )
                    .into(),
                );
            }
        }
    });

    // Runs again whenever a turn changes the layout.
    app.on_layout_changed({
        let app = app.as_weak();
        let backend = backend.clone();
        move || {
            let Some(app) = app.upgrade() else { return };
            backend.set_ink_area(
                app.get_ink_x(),
                app.get_ink_y(),
                app.get_ink_width(),
                app.get_ink_height(),
            );
            let size = app.window().size();
            app.set_status(
                format!(
                    "Screen {} x {}. Closes by itself after {} minutes.",
                    size.width,
                    size.height,
                    TIME_LIMIT.as_secs() / 60
                )
                .into(),
            );
        }
    });
    // The window gets its size when the event loop starts, so ask afterwards.
    Timer::single_shot(Duration::from_millis(100), {
        let app = app.as_weak();
        move || {
            if let Some(app) = app.upgrade() {
                app.invoke_layout_changed();
            }
        }
    });
    Timer::single_shot(TIME_LIMIT, || {
        log::info!("time limit reached");
        let _ = slint::quit_event_loop();
    });

    let result = app.run();
    log::info!("closed: {result:?}");
    result
}
