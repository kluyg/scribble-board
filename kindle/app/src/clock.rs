//! The clock, which stays right for weeks on battery.
//!
//! After a while without a touch it rests: the Kindle suspends, wakes up for each
//! new minute, draws it and suspends again. The Kindle's power manager, powerd,
//! can't do that, because it stays awake for about a minute each time. So while the
//! clock is open powerd is told to keep out, and the clock handles the power button.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use slint::{ComponentHandle, Timer, TimerMode, Weak};

use crate::board::Panel;
use crate::settings::Settings;
use crate::time::Local;
use crate::{AppWindow, Screen};

/// Rest after this long without a touch.
const IDLE: Duration = Duration::from_secs(60);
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
/// Kindles refuse to suspend now and then, mostly just after waking up. Then try
/// again, but only this often each minute.
const MAX_FAILURES: u32 = 4;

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
    open: Cell<bool>,
    held: Cell<bool>,
    resting: Cell<bool>,
    /// The minute on the screen, counted since 1970.
    shown: Cell<u64>,
    /// When the button last did something.
    changed: Cell<Option<Instant>>,
    /// When the Kindle was meant to wake up.
    alarm: Cell<Option<SystemTime>>,
    /// Attempts to suspend that didn't last, this minute.
    failures: Cell<u32>,
    counts: Counts,
    /// Whether anything was logged since the clock was opened.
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
            open: Cell::new(false),
            held: Cell::new(false),
            resting: Cell::new(false),
            shown: Cell::new(0),
            changed: Cell::new(None),
            alarm: Cell::new(None),
            failures: Cell::new(0),
            counts: Counts::default(),
            logged: Cell::new(false),
        });
        app.on_open_clock({
            let clock = Rc::downgrade(&clock);
            move || {
                if let Some(clock) = clock.upgrade() {
                    clock.open();
                }
            }
        });
        app.on_leave_clock({
            let clock = Rc::downgrade(&clock);
            move || {
                if let Some(clock) = clock.upgrade() {
                    clock.leave();
                }
            }
        });
        clock
    }

    fn app(&self) -> AppWindow {
        self.app.upgrade().expect("the window outlives the event loop")
    }

    /// Whether the clock looks after sleeping, instead of powerd.
    pub fn in_charge(&self) -> bool {
        self.open.get() && self.held.get()
    }

    pub fn is_resting(&self) -> bool {
        self.resting.get()
    }

    fn open(self: &Rc<Self>) {
        self.held.set(self.machine.hold(true));
        if !self.held.get() {
            log::error!("clock: powerd doesn't keep out, so the clock can't stay up");
        }
        self.open.set(true);
        self.changed.set(None);
        self.shown.set(0);
        self.logged.set(false);
        self.show_time();
        self.app().set_screen(Screen::Clock);
        self.panel.refresh();
        self.wait(CHECK);
    }

    fn leave(self: &Rc<Self>) {
        if !self.open.get() {
            return;
        }
        self.wake();
        self.open.set(false);
        self.timer.stop();
        if self.held.take() {
            self.machine.hold(false);
        }
        self.app().set_screen(Screen::Home);
        self.panel.refresh();
    }

    /// Hide the button and suspend between minutes.
    fn rest(self: &Rc<Self>) {
        log::info!("clock: resting");
        self.resting.set(true);
        self.failures.set(0);
        self.changed.set(Some(self.machine.uptime()));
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
        self.wait(CHECK);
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
        if !self.resting.get() {
            if self.held.get() && self.machine.idle_time() >= IDLE {
                return self.rest();
            }
            return self.wait(CHECK);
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
        app.set_clock_day(local.day().into());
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
            self.panel.refresh();
        }
    }
}

fn until_next_minute(now: SystemTime) -> Duration {
    let since = now.duration_since(UNIX_EPOCH).unwrap_or_default();
    let into = Duration::new(since.as_secs() % 60, since.subsec_nanos());
    Duration::from_secs(60) - into
}
