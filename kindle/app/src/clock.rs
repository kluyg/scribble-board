//! Keeps the time on the home screen and in the Clock app right for weeks on battery.
//!
//! After a while without a touch the app rests: it goes back to the home screen,
//! unless the Clock app is open. Then the Kindle suspends, wakes up for each new
//! minute, draws it and suspends again. The Kindle's power manager, powerd, can't do
//! that, because it stays awake for about a minute each time. So powerd is told to
//! keep out, and the power button is handled here.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use slint::{ComponentHandle, Timer, TimerMode, Weak};

use crate::board::Panel;
use crate::settings::Settings;
use crate::time::Local;
use crate::{AppWindow, Screen};

/// Rest after this long without a touch. The other apps get longer than the clock and
/// the home screen, and a note that is open longer still, to leave time to think.
fn idle_limit(screen: Screen) -> Duration {
    Duration::from_secs(match screen {
        Screen::Home | Screen::Clock => 60,
        Screen::Board | Screen::Settings | Screen::Weather | Screen::Town | Screen::Phones => 2 * 60,
        Screen::Typing | Screen::Drawing => 5 * 60,
    })
}

/// How often to look while awake. The Kindle's clock can also be set meanwhile.
const CHECK: Duration = Duration::from_secs(5);
/// Before suspending, so that letting go of the power button doesn't wake it again.
const SETTLE: Duration = Duration::from_secs(2);
/// Ignore the button for this long after it did something, as letting go of it is
/// also reported.
const SAME_PRESS: Duration = Duration::from_millis(1500);
/// Time to hear of the power button after waking up early.
const HEAR_BUTTON: Duration = Duration::from_millis(500);
/// Too close to the next minute to suspend.
const TOO_SHORT: Duration = Duration::from_secs(4);
/// How often to look whether the errand is done.
const ERRAND_CHECK: Duration = Duration::from_secs(1);
/// Kindles refuse to suspend now and then, mostly just after waking up. Then try
/// again, but only this often each minute.
const MAX_FAILURES: u32 = 4;
/// With a cable in, the Kindle has power enough to stay awake. How often to look whether it
/// still is.
const CABLE_CHECK: Duration = Duration::from_secs(10);
/// Don't suspend for this long after the cable was pulled out, while the Kindle still
/// closes the USB connection.
const UNPLUGGED: Duration = Duration::from_secs(20);

/// The parts of the Kindle that the clock needs. Tests use a stand-in.
pub trait Machine {
    fn now(&self) -> SystemTime;
    /// Not counting time suspended.
    fn uptime(&self) -> Instant;
    fn idle_time(&self) -> Duration;
    /// Keep powerd from sleeping, or let it again. Returns whether that worked.
    fn hold(&self, on: bool) -> bool;
    /// Turn the front light off, or back to how it was.
    fn dim(&self, on: bool);
    /// [`Clock::resumed`] is called afterwards.
    fn suspend(&self, delay: Duration);
    fn hears_power_button(&self) -> bool;
    fn battery(&self) -> Option<u8>;
    fn plugged_in(&self) -> bool;
}

/// Since the last line in the log.
#[derive(Default)]
struct Counts {
    suspended: Cell<u32>,
    failed: Cell<u32>,
}

pub struct Clock {
    app: Weak<AppWindow>,
    panel: Rc<dyn Panel>,
    machine: Rc<dyn Machine>,
    settings: Rc<Settings>,
    timer: Timer,
    /// Whether powerd keeps out.
    held: Cell<bool>,
    resting: Cell<bool>,
    /// The minute on the screen, counted since 1970.
    shown: Cell<u64>,
    /// When the button last did something.
    changed: Cell<Option<Instant>>,
    /// Don't suspend before this, see [`SETTLE`].
    settled: Cell<Option<Instant>>,
    /// When the Kindle was meant to wake up.
    alarm: Cell<Option<SystemTime>>,
    /// Attempts to suspend that didn't last, this minute.
    failures: Cell<u32>,
    counts: Counts,
    plugged_in: Cell<bool>,
    /// When the cable was last seen, unless it is in.
    unplugged: Cell<Option<Instant>>,
    /// Something else to do at each look at the time. See [`Clock::set_errand`].
    errand: RefCell<Option<Box<dyn Fn() -> bool>>>,
    /// Whether anything was logged since the clock was started.
    logged: Cell<bool>,
}

impl Clock {
    pub fn new(
        app: &AppWindow,
        panel: Rc<dyn Panel>,
        machine: Rc<dyn Machine>,
        settings: Rc<Settings>,
    ) -> Rc<Self> {
        let clock = Rc::new(Self {
            app: app.as_weak(),
            panel,
            machine,
            settings,
            timer: Timer::default(),
            held: Cell::new(false),
            resting: Cell::new(false),
            shown: Cell::new(0),
            changed: Cell::new(None),
            settled: Cell::new(None),
            alarm: Cell::new(None),
            failures: Cell::new(0),
            counts: Counts::default(),
            plugged_in: Cell::new(false),
            unplugged: Cell::new(None),
            errand: RefCell::new(None),
            logged: Cell::new(false),
        });
        macro_rules! on {
            ($connect:ident, |$clock:ident| $body:expr) => {
                app.$connect({
                    let $clock = Rc::downgrade(&clock);
                    move || {
                        if let Some($clock) = $clock.upgrade() {
                            $body;
                        }
                    }
                })
            };
        }
        on!(on_open_clock, |clock| {
            clock.app().set_screen(Screen::Clock);
            clock.panel.refresh();
        });
        on!(on_start_clock, |clock| clock.start());
        on!(on_stop_clock, |clock| clock.stop());
        on!(on_update_clock, |clock| {
            clock.shown.set(0);
            clock.show_time();
        });
        clock
    }

    fn app(&self) -> AppWindow {
        self.app.upgrade().expect("the window outlives the event loop")
    }

    /// Whether this looks after sleeping, instead of powerd.
    pub fn in_charge(&self) -> bool {
        self.held.get()
    }

    pub fn is_resting(&self) -> bool {
        self.resting.get()
    }

    /// Call this whenever the Kindle is awake anyway: every few seconds while in use, and
    /// each minute while resting. As long as it returns `true`, the Kindle isn't suspended.
    /// It has to return at once, and may not keep the Kindle awake for long.
    pub fn set_errand(&self, errand: impl Fn() -> bool + 'static) {
        *self.errand.borrow_mut() = Some(Box::new(errand));
    }

    /// Keep the time right from now on, and take over from powerd.
    pub fn start(self: &Rc<Self>) {
        self.held.set(self.machine.hold(true));
        if !self.held.get() {
            log::error!("clock: powerd doesn't keep out, so the clock can't stay up");
        }
        self.changed.set(None);
        self.shown.set(0);
        self.logged.set(false);
        self.show_time();
        self.wait(CHECK);
    }

    /// Leave sleeping to powerd again.
    pub fn stop(self: &Rc<Self>) {
        self.wake();
        self.timer.stop();
        if self.held.take() {
            self.machine.hold(false);
        }
    }

    /// Hide the buttons and suspend between minutes.
    fn rest(self: &Rc<Self>) {
        log::info!("clock: resting");
        self.app().invoke_put_away();
        self.resting.set(true);
        self.failures.set(0);
        let now = self.machine.uptime();
        self.changed.set(Some(now));
        self.settled.set(Some(now + SETTLE));
        self.app().set_clock_resting(true);
        self.panel.set_asleep(true);
        self.machine.dim(true);
        self.panel.refresh();
        self.wait(SETTLE);
    }

    /// Someone is there.
    pub fn wake(self: &Rc<Self>) {
        if !self.resting.replace(false) {
            return;
        }
        log::info!("clock: awake");
        self.alarm.set(None);
        self.changed.set(Some(self.machine.uptime()));
        self.show_time();
        self.app().set_clock_resting(false);
        self.panel.set_asleep(false);
        self.machine.dim(false);
        self.panel.refresh();
        // Soon, for an errand that someone may be waiting for.
        self.wait(SETTLE);
    }

    /// The power button was pressed, or let go.
    pub fn power_button(self: &Rc<Self>, pressed: bool) {
        if !self.in_charge() {
            return;
        }
        let now = self.machine.uptime();
        if self.changed.get().is_some_and(|then| now.duration_since(then) < SAME_PRESS) {
            return;
        }
        if self.resting.get() {
            self.wake();
        } else if pressed {
            self.rest();
        }
    }

    /// After an attempt to suspend.
    pub fn resumed(self: &Rc<Self>, suspended: bool) {
        let count = if suspended { &self.counts.suspended } else { &self.counts.failed };
        count.set(count.get() + 1);
        let alarm = self.alarm.take();
        if !self.resting.get() {
            return;
        }
        self.show_time();
        let early = alarm.is_some_and(|alarm| self.machine.now() + Duration::from_secs(2) < alarm);
        if !early {
            return self.wait(Duration::ZERO);
        }
        if suspended && !self.machine.hears_power_button() {
            // Most likely the button.
            return self.wake();
        }
        // If it was the button, `power_button` is called before the time is up.
        self.failures.set(self.failures.get() + 1);
        self.wait(HEAR_BUTTON * self.failures.get());
    }

    fn wait(self: &Rc<Self>, at_most: Duration) {
        let clock = Rc::downgrade(self);
        // A little over, so that the new minute has certainly begun.
        let wait = at_most.min(until_next_minute(self.machine.now()) + Duration::from_millis(20));
        self.timer.start(TimerMode::SingleShot, wait, move || {
            if let Some(clock) = clock.upgrade() {
                clock.tick();
            }
        });
    }

    fn tick(self: &Rc<Self>) {
        self.show_time();
        self.look_at_cable();
        let busy = self.errand.borrow().as_ref().is_some_and(|errand| errand());
        if !self.resting.get() {
            if self.held.get() && self.machine.idle_time() >= idle_limit(self.app().get_screen()) {
                return self.rest();
            }
            return self.wait(CHECK);
        }
        // A new minute can begin in between, and is shown on time.
        let unsettled = self.settled.get().and_then(|then| then.checked_duration_since(self.machine.uptime()));
        if let Some(wait) = unsettled.filter(|wait| !wait.is_zero()) {
            return self.wait(wait);
        }
        if busy {
            return self.wait(ERRAND_CHECK);
        }
        if self.plugged_in.get() {
            return self.wait(CABLE_CHECK);
        }
        if let Some(then) = self.unplugged.get() {
            let wait = UNPLUGGED.saturating_sub(self.machine.uptime().duration_since(then));
            if !wait.is_zero() {
                return self.wait(wait);
            }
            self.unplugged.set(None);
        }
        let left = until_next_minute(self.machine.now());
        if left < TOO_SHORT || self.failures.get() >= MAX_FAILURES {
            return self.wait(Duration::MAX);
        }
        // Alarms are in whole seconds.
        let delay = Duration::from_secs(left.as_secs() + 1);
        self.alarm.set(Some(self.machine.now() + delay));
        self.machine.suspend(delay);
    }

    fn look_at_cable(&self) {
        let plugged_in = self.machine.plugged_in();
        if self.plugged_in.replace(plugged_in) != plugged_in {
            log::info!("clock: cable {}", if plugged_in { "in" } else { "out" });
            self.unplugged.set((!plugged_in).then(|| self.machine.uptime()));
        }
    }

    fn show_time(&self) {
        let now = self.machine.now();
        let minute = now.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() / 60;
        if self.shown.replace(minute) == minute {
            return;
        }
        self.failures.set(0);
        let local = Local::new(now);
        let app = self.app();
        let (time, half) = local.clock(self.settings.twelve_hour());
        app.set_clock_time(time.into());
        app.set_clock_half(half.into());
        app.set_clock_weekday(local.weekday().into());
        app.set_clock_date(local.date().into());
        // Once an hour, clean up what is left of old digits, and note the battery.
        if local.minute() == 0 || !self.logged.replace(true) {
            let battery = self.machine.battery();
            app.set_battery(battery.map_or(-1, i32::from));
            log::info!(
                "clock: {}, battery {battery:?}, suspended {} times, failed {} times",
                local.short(false),
                self.counts.suspended.take(),
                self.counts.failed.take()
            );
            // Not while someone may be drawing.
            if matches!(app.get_screen(), Screen::Home | Screen::Clock) {
                self.panel.refresh();
            }
        }
    }
}

fn until_next_minute(now: SystemTime) -> Duration {
    let since = now.duration_since(UNIX_EPOCH).unwrap_or_default();
    let into = Duration::new(since.as_secs() % 60, since.subsec_nanos());
    Duration::from_secs(60) - into
}
