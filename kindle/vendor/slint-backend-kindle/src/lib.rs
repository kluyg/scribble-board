//! Slint platform backend for Kindles.
//!
//! # Usage
//!
//! ```no_run
//! slint::include_modules!();
//!
//! static DEFAULT_FONT: &[u8] = include_bytes!("../ui/MyFont.ttf");
//! static SERIF_FONT: &[u8] = include_bytes!("../ui/MySerif.ttf");
//!
//! fn main() {
//!     let backend = slint_backend_kindle::install(DEFAULT_FONT)
//!         .expect("failed to install Kindle backend");
//!     let app = AppWindow::new().expect("failed to create window");
//!     backend.register_font_from_memory(SERIF_FONT).expect("failed to register font");
//!     app.run().expect("event loop error");
//! }
//! ```

mod framebuffer;
mod ink;
mod orientation;
mod pen;
mod platform;
mod power;
mod power_key;
mod touch;
mod wakeup;

pub use ink::{Drawing, PenTool};
use ink::InkLayer;
use platform::KindlePlatform;
use power_key::PowerKey;
use slint::platform::WindowAdapter;
use slint::platform::software_renderer::MinimalSoftwareWindow;
use std::cell::{Cell, RefCell};
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Shared between the app and the event loop. The event loop never holds `ink`
/// borrowed while it calls into the app.
pub(crate) struct PenControl {
    pub(crate) ink: RefCell<InkLayer>,
    /// The ink changed other than by drawing, so all of it has to be shown again.
    pub(crate) ink_changed: Cell<bool>,
    /// Redraw everything, with a refresh that leaves no ghosts.
    pub(crate) full_refresh: Cell<bool>,
    pub(crate) asleep: Cell<bool>,
    pub(crate) last_input: Cell<Instant>,
    pub(crate) on_stroke: RefCell<Option<Box<dyn FnMut(StrokeInfo)>>>,
    pub(crate) on_input_asleep: RefCell<Option<Box<dyn FnMut()>>>,
    /// Suspend for this long before the event loop waits again.
    pub(crate) suspend_for: Cell<Option<Duration>>,
    pub(crate) on_resume: RefCell<Option<Box<dyn FnMut(bool)>>>,
    pub(crate) power_key: RefCell<Option<PowerKey>>,
    pub(crate) on_power_key: RefCell<Option<Box<dyn FnMut(bool)>>>,
}

impl PenControl {
    fn new() -> Self {
        Self {
            ink: RefCell::new(InkLayer::new()),
            ink_changed: Cell::new(false),
            full_refresh: Cell::new(false),
            asleep: Cell::new(false),
            last_input: Cell::new(Instant::now()),
            on_stroke: RefCell::new(None),
            on_input_asleep: RefCell::new(None),
            suspend_for: Cell::new(None),
            on_resume: RefCell::new(None),
            power_key: RefCell::new(PowerKey::open()),
            on_power_key: RefCell::new(None),
        }
    }
}

/// What was measured during one pen stroke.
#[derive(Clone, Copy, Debug, Default)]
pub struct StrokeInfo {
    pub samples: u32,
    pub max_pressure: f32,
    pub duration: Duration,
    /// Screen updates sent while drawing.
    pub updates: u32,
    /// Longest time spent drawing and requesting one screen update.
    pub slowest_update: Duration,
    pub eraser: bool,
}

pub(crate) type OnWakeCallback = Rc<RefCell<Option<Box<dyn FnMut()>>>>;

/// How often to wake from suspend-to-RAM and how long to stay awake afterwards.
///
/// Pass to [`KindleBackend::set_wake_schedule`] to opt in. Without it, the
/// backend never suspends the SoC — the event loop just blocks in `poll(2)`,
/// which is fine for plugged-in use but burns battery.
///
/// Touch activity during the awake window resets `stay_awake`, exactly like
/// the device's normal idle timer.
#[derive(Debug, Clone, Copy)]
pub struct WakeSchedule {
    /// Time between scheduled wakes from suspend.
    pub wake_interval: Duration,
    /// How long to stay awake after a wake or the last touch.
    pub stay_awake: Duration,
}

/// Typestate markers
pub struct NoSchedule;
pub struct Scheduled;

/// Returned by [`install`]. Use it to add more fonts and configure power.
///
/// A new backend is [`NoSchedule`]. Calling
/// [`set_wake_schedule`](KindleBackend::set_wake_schedule) turns it into a
/// [`Scheduled`] one, and only that form has
/// [`on_wake`](KindleBackend::on_wake) — so you can't set a wake callback
/// without first setting up a wake schedule.
pub struct KindleBackend<State = NoSchedule> {
    window: Rc<MinimalSoftwareWindow>,
    wake_schedule: Arc<Mutex<Option<WakeSchedule>>>,
    on_wake: OnWakeCallback,
    black_and_white: Arc<AtomicBool>,
    rotation: Arc<AtomicU32>,
    pen: Rc<PenControl>,
    _state: PhantomData<State>,
}

impl<State> KindleBackend<State> {
    /// Add an extra font (TTF/OTF) from bytes.
    ///
    /// Call this **after** you've created your window (e.g. `AppWindow::new()`).
    /// Fonts can't be added before then because Slint hasn't set up its font
    /// system yet.
    pub fn register_font_from_memory(
        &self,
        data: &'static [u8],
    ) -> Result<(), slint::PlatformError> {
        self.window
            .renderer()
            .register_font_from_memory(data)
            .map_err(|e| slint::PlatformError::Other(format!("{e}")))
    }

    /// Render in **pure black and white** (bilevel) mode: force every pixel to
    /// pure black or white, with no grey levels at all. Useful on devices where
    /// greyscale rendering causes a flicker through black to be displayed.
    ///
    /// Off by default. A change takes effect on the next render, so set it
    /// before your first window draw, toggling it later only affects pixels
    /// redrawn after that.
    pub fn set_black_and_white(&self, enabled: bool) {
        self.black_and_white.store(enabled, Ordering::Relaxed);
    }

    /// Rotate the UI by 0, 90, 180 or 270 degrees relative to the starting orientation.
    pub fn set_rotation(&self, degrees: u32) {
        assert!(
            degrees.is_multiple_of(90),
            "rotation must be a multiple of 90 degrees, got {degrees}"
        );
        self.rotation.store(degrees % 360, Ordering::Relaxed);
    }

    /// Open a drawing for the pen. It stays hidden until it is placed.
    pub fn load_drawing(&self, drawing: Drawing) {
        let mut ink = self.pen.ink.borrow_mut();
        ink.place(None);
        ink.load(drawing);
    }

    /// The open drawing as it is now.
    pub fn drawing(&self) -> Drawing {
        self.pen.ink.borrow().drawing().clone()
    }

    /// Where the open drawing's top left corner is, in window pixels, or `None`
    /// to hide it. The pen draws there, and elsewhere it acts like a finger. Set
    /// it again whenever the layout changes, such as after a turn.
    pub fn place_drawing(&self, corner: Option<(f32, f32)>) {
        let corner = corner.map(|(x, y)| (x.max(0.0) as usize, y.max(0.0) as usize));
        self.pen.ink.borrow_mut().place(corner);
        self.window.request_redraw();
    }

    pub fn set_pen_tool(&self, tool: PenTool) {
        self.pen.ink.borrow_mut().set_tool(tool);
    }

    /// Take back the last stroke or clearing.
    pub fn undo_ink(&self) {
        if self.pen.ink.borrow_mut().undo() {
            self.pen.ink_changed.set(true);
            self.window.request_redraw();
        }
    }

    /// Remove all ink. This can be undone.
    pub fn clear_ink(&self) {
        self.pen.ink.borrow_mut().clear();
        self.pen.ink_changed.set(true);
        self.window.request_redraw();
    }

    /// Draw everything again, with a flash that removes traces of older pictures.
    pub fn refresh_screen(&self) {
        self.pen.full_refresh.set(true);
        self.window.request_redraw();
    }

    /// While asleep, touch and pen do nothing except call
    /// [`on_input_asleep`](Self::on_input_asleep). The motion sensor isn't looked at
    /// regularly, but a turn still shows once the sensor or anything else wakes the
    /// event loop. Suspending the Kindle itself is up to the app.
    pub fn set_asleep(&self, asleep: bool) {
        self.pen.asleep.set(asleep);
        self.pen.last_input.set(Instant::now());
    }

    /// Run `callback` when the screen is touched while asleep.
    pub fn on_input_asleep<F: FnMut() + 'static>(&self, callback: F) {
        *self.pen.on_input_asleep.borrow_mut() = Some(Box::new(callback));
    }

    /// Time since the screen was last touched by a finger or the pen.
    pub fn idle_time(&self) -> Duration {
        self.pen.last_input.get().elapsed()
    }

    /// Suspend the Kindle once the screen has finished changing, for `delay` or until
    /// something else wakes it, such as the power button. The Kindle's own power
    /// manager isn't asked. The result goes to [`on_resume`](Self::on_resume).
    pub fn suspend(&self, delay: Duration) {
        self.pen.suspend_for.set(Some(delay));
    }

    /// Run `callback` after each [`suspend`](Self::suspend), with whether the Kindle
    /// did suspend. `Instant` doesn't count the time asleep.
    pub fn on_resume<F: FnMut(bool) + 'static>(&self, callback: F) {
        *self.pen.on_resume.borrow_mut() = Some(Box::new(callback));
    }

    /// Whether [`on_power_key`](Self::on_power_key) gets to hear of the button.
    pub fn has_power_key(&self) -> bool {
        self.pen.power_key.borrow().is_some()
    }

    /// Run `callback` when the power button is pressed, with `true`, or let go, with
    /// `false`. A quick press and release can arrive as one call with `true`.
    pub fn on_power_key<F: FnMut(bool) + 'static>(&self, callback: F) {
        *self.pen.on_power_key.borrow_mut() = Some(Box::new(callback));
    }

    /// Run `callback` each time the pen is lifted after drawing.
    pub fn on_stroke<F: FnMut(StrokeInfo) + 'static>(&self, callback: F) {
        *self.pen.on_stroke.borrow_mut() = Some(Box::new(callback));
    }

    /// Switch state, keeping the same internals.
    fn into_state<Next>(self) -> KindleBackend<Next> {
        KindleBackend {
            window: self.window,
            wake_schedule: self.wake_schedule,
            on_wake: self.on_wake,
            black_and_white: self.black_and_white,
            rotation: self.rotation,
            pen: self.pen,
            _state: PhantomData,
        }
    }
}

impl KindleBackend<NoSchedule> {
    /// Turn on the wake-from-suspend cycle.
    ///
    /// The device sleeps once your app has been idle for `stay_awake`, then
    /// wakes every `wake_interval` (or earlier, e.g. on a button press) so it
    /// can refresh.
    ///
    /// Returns a [`Scheduled`] backend that lets you set
    /// [`on_wake`](KindleBackend::on_wake).
    pub fn set_wake_schedule(self, schedule: WakeSchedule) -> KindleBackend<Scheduled> {
        *self.wake_schedule.lock().expect("wake schedule poisoned") = Some(schedule);
        self.into_state()
    }
}

impl KindleBackend<Scheduled> {
    /// Change the wake schedule.
    ///
    /// The new schedule takes effect the next time the device is awake (it
    /// can't be reached while asleep).
    pub fn set_wake_schedule(&self, schedule: WakeSchedule) {
        *self.wake_schedule.lock().expect("wake schedule poisoned") = Some(schedule);
    }

    /// Turn the wake cycle back off.
    ///
    /// Forgets the [`on_wake`](KindleBackend::on_wake) callback, since it can't
    /// fire anymore. Takes effect the next time the device is awake.
    pub fn clear_wake_schedule(self) -> KindleBackend<NoSchedule> {
        *self.wake_schedule.lock().expect("wake schedule poisoned") = None;
        *self.on_wake.borrow_mut() = None;
        self.into_state()
    }

    /// Run `callback` once each time the device wakes from a scheduled suspend.
    ///
    /// Fires on the event-loop (UI) thread, after resume but before the next
    /// render. The right place to refresh state that should be current when
    /// the screen redraws after waking up, like polling an HTTP API, reading a sensor, etc.
    /// Don't rely on a `slint::Timer` to align with `wake_interval`; Slint timers
    /// run on their own schedule and may fire before or after the wake.
    ///
    /// Replaces any previously-set callback. Not invoked on the initial start of the app.
    pub fn on_wake<F: FnMut() + 'static>(&self, callback: F) {
        *self.on_wake.borrow_mut() = Some(Box::new(callback));
    }
}

/// Set up the Kindle backend and use `font_data` as the default font.
///
/// You **must** pass a font. The Kindle doesn't ship any usable system fonts,
/// so without one Slint will crash the first time it tries to draw text.
/// We write the font to a temp file and point Slint at it through an
/// environment variable so it gets used everywhere a font is needed.
///
/// Call this once at startup, before creating any windows. Use the returned
/// [`KindleBackend`] to add more fonts later.
///
/// # Errors
///
/// Fails if the temp file can't be written, or if Slint already has a
/// platform set up.
pub fn install(font_data: &[u8]) -> Result<KindleBackend, slint::PlatformError> {
    let path = std::env::temp_dir().join("slint-kindle-default.ttf");
    std::fs::write(&path, font_data)
        .map_err(|e| slint::PlatformError::Other(format!("failed to stage default font: {e}")))?;

    // SAFETY: install() runs once at startup before any threads exist, so nothing else can read this env var at the same time.
    unsafe {
        std::env::set_var("SLINT_DEFAULT_FONT", &path);
    }

    let wake_schedule = Arc::new(Mutex::new(None));
    let on_wake: OnWakeCallback = Rc::new(RefCell::new(None));
    let black_and_white = Arc::new(AtomicBool::new(false));
    let rotation = Arc::new(AtomicU32::new(0));
    let pen = Rc::new(PenControl::new());
    let platform = KindlePlatform::new(
        wake_schedule.clone(),
        on_wake.clone(),
        black_and_white.clone(),
        rotation.clone(),
        pen.clone(),
    )
    .map_err(|e| slint::PlatformError::Other(format!("failed to init Kindle platform: {e}")))?;
    let window = platform.window.clone();
    slint::platform::set_platform(Box::new(platform))
        .map_err(|e| slint::PlatformError::Other(format!("{e}")))?;
    Ok(KindleBackend {
        window,
        wake_schedule,
        on_wake,
        black_and_white,
        rotation,
        pen,
        _state: PhantomData,
    })
}
