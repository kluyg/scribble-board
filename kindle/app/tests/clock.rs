//! Runs the clock against a stand-in for the Kindle, where time only passes when the
//! test says so.

mod common;

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, UNIX_EPOCH};

use common::{FakeMachine, FakePanel, TestPlatform};
use scribble_board::clock::Clock;
use scribble_board::settings::Settings;
use scribble_board::testing::TempDir;
use scribble_board::{AppWindow, Screen};
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{duration_until_next_timer_update, update_timers_and_animations};

/// What happens when the clock asks to suspend.
#[derive(Clone, Copy, PartialEq)]
enum Sleep {
    /// Wakes up when asked.
    Sound,
    /// Refused every time, as on some chargers.
    Refused,
    /// Refused twice each time before it works, as just after waking up.
    RefusedTwice,
    /// Woken after ten seconds by something that isn't a person.
    Disturbed,
}

struct Kindle {
    app: AppWindow,
    clock: Rc<Clock>,
    machine: Rc<FakeMachine>,
    refused: Cell<u32>,
    suspended: Cell<Duration>,
}

impl Kindle {
    fn seconds(&self) -> u64 {
        self.machine.time.get().duration_since(UNIX_EPOCH).unwrap().as_secs()
    }

    /// Awake for this long.
    fn pass(&self, time: Duration) {
        self.machine.awake.set(self.machine.awake.get() + time);
        self.machine.time.set(self.machine.time.get() + time);
        update_timers_and_animations();
    }

    /// Asleep for this long.
    fn pass_suspended(&self, time: Duration) {
        self.machine.time.set(self.machine.time.get() + time);
        self.suspended.set(self.suspended.get() + time);
    }

    /// Run the event loop for this long, checking that the time on the screen is
    /// never more than a second and a half behind.
    fn run(&self, time: Duration, sleep: Sleep) {
        let end = self.machine.time.get() + time;
        while self.machine.time.get() < end {
            if let Some(delay) = self.machine.suspend.take() {
                let refuse = match sleep {
                    Sleep::Refused => true,
                    Sleep::RefusedTwice => self.refused.replace(self.refused.get() + 1) % 3 < 2,
                    _ => false,
                };
                if !refuse {
                    let long = if sleep == Sleep::Disturbed { 10 } else { u64::MAX };
                    self.pass_suspended(delay.min(Duration::from_secs(long)));
                }
                self.clock.resumed(!refuse);
            }
            let wait = duration_until_next_timer_update().expect("the clock keeps going");
            let step = wait.clamp(Duration::from_millis(1), Duration::from_millis(100));
            self.pass(step);
            let shown = self.app.get_clock_time();
            let then = self.machine.time.get() - Duration::from_millis(1500);
            let then = then.duration_since(UNIX_EPOCH).unwrap().as_secs();
            let right = |s: u64| format!("{}:{:02}", s / 3600 % 24, s / 60 % 60);
            assert!(
                shown == right(self.seconds()) || shown == right(then),
                "{shown} at {}, {} s",
                right(self.seconds()),
                self.seconds() % 60
            );
        }
    }

    fn suspended_since(&self, before: Duration) -> Duration {
        self.suspended.get() - before
    }
}

/// One test, because Slint allows one platform per process.
#[test]
fn keeps_time() {
    let font = concat!(env!("CARGO_MANIFEST_DIR"), "/fonts/LiberationSans-Regular.ttf");
    // SAFETY: this is the only test in this binary; no other thread reads it.
    unsafe {
        std::env::set_var("SLINT_DEFAULT_FONT", font);
        std::env::set_var("TZ", "UTC0");
    }
    let awake = Rc::new(Cell::new(Duration::ZERO));
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform { window, now: awake.clone() })).unwrap();
    let app = AppWindow::new().unwrap();
    let panel = Rc::new(FakePanel::new());
    let start = UNIX_EPOCH + Duration::from_millis(1_798_105_283_700);
    let machine = Rc::new(FakeMachine::new(awake, start));
    let dir = TempDir::new();
    let settings = Rc::new(Settings::open(&dir.0.join("settings.json")));
    let clock = Clock::new(&app, panel.clone(), machine.clone(), settings);
    let kindle = Kindle {
        app,
        clock,
        machine,
        refused: Cell::new(0),
        suspended: Cell::new(Duration::ZERO),
    };
    let Kindle { app, clock, machine, .. } = &kindle;
    let minutes = |n: u64| Duration::from_secs(60 * n);

    // Rests a minute after the last touch, and then sleeps nearly all the time.
    clock.start();
    assert_eq!(app.get_screen(), Screen::Home);
    assert!(clock.in_charge() && machine.held.get());
    kindle.run(Duration::from_secs(50), Sleep::Sound);
    assert!(!clock.is_resting());
    machine.touched.set(machine.awake.get());
    kindle.run(Duration::from_secs(50), Sleep::Sound);
    assert!(!clock.is_resting());
    kindle.run(Duration::from_secs(20), Sleep::Sound);
    assert!(clock.is_resting() && app.get_clock_resting() && machine.dimmed.get());
    assert!(panel.asleep.get());
    let before = kindle.suspended.get();
    let refreshes = panel.refreshes.get();
    kindle.run(minutes(180), Sleep::Sound);
    let slept = kindle.suspended_since(before);
    println!("suspended {slept:?} of 3 hours");
    assert!(slept > minutes(170));
    assert_eq!(panel.refreshes.get() - refreshes, 3, "one clean-up an hour");

    // Trouble with suspending costs battery, but the time stays right.
    let before = kindle.suspended.get();
    kindle.run(minutes(60), Sleep::RefusedTwice);
    let slept = kindle.suspended_since(before);
    println!("suspended {slept:?} of 1 hour, refused twice each time");
    assert!(slept > minutes(50));
    kindle.run(minutes(10), Sleep::Refused);
    kindle.run(minutes(10), Sleep::Disturbed);
    assert!(clock.is_resting());

    // Never suspends with a cable in, nor just after that.
    machine.plugged_in.set(true);
    kindle.run(minutes(1), Sleep::Sound);
    let before = kindle.suspended.get();
    kindle.run(minutes(5), Sleep::Sound);
    machine.plugged_in.set(false);
    kindle.run(Duration::from_secs(10), Sleep::Sound);
    assert_eq!(kindle.suspended_since(before), Duration::ZERO);
    kindle.run(minutes(5), Sleep::Sound);
    assert!(kindle.suspended_since(before) > minutes(4));
    assert!(clock.is_resting());

    // The power button wakes it. Letting go of it does nothing.
    kindle.run(minutes(1), Sleep::Sound);
    while machine.suspend.get().is_none() {
        kindle.pass(Duration::from_millis(10));
    }
    machine.suspend.take();
    kindle.pass_suspended(Duration::from_secs(1));
    clock.resumed(true);
    clock.power_button(true);
    assert!(!clock.is_resting() && !app.get_clock_resting() && !machine.dimmed.get());
    machine.touched.set(machine.awake.get());
    kindle.pass(Duration::from_millis(300));
    clock.power_button(false);
    assert!(!clock.is_resting());
    kindle.run(Duration::from_secs(50), Sleep::Sound);
    assert!(!clock.is_resting());

    // Pressed again, it rests at once.
    clock.power_button(true);
    kindle.pass(Duration::from_millis(300));
    clock.power_button(false);
    assert!(clock.is_resting());

    // Also when it is pressed just before a new minute, which must not cut short the
    // wait before suspending: the first press after that has to wake it.
    kindle.pass(Duration::from_secs(3));
    clock.power_button(true);
    assert!(!clock.is_resting());
    while machine.time.get().duration_since(UNIX_EPOCH).unwrap().as_millis() % 60_000 < 59_800 {
        machine.touched.set(machine.awake.get());
        kindle.pass(Duration::from_millis(10));
    }
    machine.suspend.take();
    clock.power_button(true);
    let pressed = machine.awake.get();
    while machine.suspend.get().is_none() {
        kindle.pass(Duration::from_millis(10));
    }
    assert!(machine.awake.get() - pressed >= Duration::from_secs(2));
    machine.suspend.take();
    kindle.pass_suspended(Duration::from_secs(5));
    clock.resumed(true);
    clock.power_button(true);
    assert!(!clock.is_resting());
    kindle.pass(Duration::from_secs(3));
    clock.power_button(true);
    assert!(clock.is_resting());

    // Without hearing the button, waking up early has to do.
    machine.hears.set(false);
    kindle.run(minutes(2), Sleep::Sound);
    assert!(clock.is_resting());
    while machine.suspend.get().is_none() {
        kindle.pass(Duration::from_millis(10));
    }
    machine.suspend.take();
    kindle.pass_suspended(Duration::from_secs(1));
    clock.resumed(true);
    assert!(!clock.is_resting());

    // The other apps are left alone for longer, and an open note for longer still.
    for (screen, limit) in [
        (Screen::Home, 60),
        (Screen::Clock, 60),
        (Screen::Board, 120),
        (Screen::Settings, 120),
        (Screen::Typing, 300),
        (Screen::Drawing, 300),
    ] {
        app.set_screen(screen);
        machine.touched.set(machine.awake.get());
        kindle.run(Duration::from_secs(limit - 5), Sleep::Sound);
        assert!(!clock.is_resting(), "{screen:?}");
        kindle.run(Duration::from_secs(12), Sleep::Sound);
        assert!(clock.is_resting(), "{screen:?}");
        // The Kindle suspends as soon as it is asked to, so this can't be left over.
        machine.suspend.take();
        clock.wake();
    }

    // No flash every hour while someone draws.
    app.set_screen(Screen::Drawing);
    let refreshes = panel.refreshes.get();
    for _ in 0..61 {
        machine.touched.set(machine.awake.get());
        kindle.run(minutes(1), Sleep::Sound);
    }
    assert_eq!(panel.refreshes.get(), refreshes);
    app.set_screen(Screen::Home);

    // Stopping gives the power button and the front light back to the Kindle.
    clock.power_button(true);
    assert!(clock.is_resting() && machine.dimmed.get());
    clock.stop();
    assert!(!clock.in_charge() && !machine.held.get());
    assert!(!clock.is_resting() && !machine.dimmed.get());
    clock.power_button(true);
    assert!(!clock.is_resting());

    // If powerd doesn't keep out, never rest: waking up again wouldn't work.
    machine.can_hold.set(false);
    clock.start();
    kindle.run(minutes(5), Sleep::Sound);
    assert!(!clock.is_resting() && !clock.in_charge());
}
