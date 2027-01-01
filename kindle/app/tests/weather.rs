//! Chooses a town and lets days pass, with stand-ins for the Kindle and the internet.

mod common;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use common::{FakeMachine, FakePanel, HEIGHT, TestPlatform, WIDTH, draw};
use scribble_board::board::Board;
use scribble_board::clock::Clock;
use scribble_board::notes::Store;
use scribble_board::settings::{self, Settings};
use scribble_board::testing::TempDir;
use scribble_board::weather::{Internet, Trouble, Weather};
use scribble_board::{AppWindow, Screen, connect_keyboard};
use slint::platform::software_renderer::{MinimalSoftwareWindow, RenderingRotation, RepaintBufferType};
use slint::platform::{
    PointerEventButton, WindowEvent, duration_until_next_timer_update, update_timers_and_animations,
};
use slint::{ComponentHandle, LogicalPosition, Model, PhysicalSize};

/// Thursday 24 December 2026, 9:41.
const START: u64 = 1_798_105_260;

struct FakeInternet {
    asked: Mutex<Vec<String>>,
    /// What the next answers are about: when they are given, or what went wrong.
    answer: Mutex<Result<u64, Trouble>>,
    blocked: bool,
}

impl Internet for FakeInternet {
    fn get(&self, url: &str) -> Result<String, Trouble> {
        self.asked.lock().unwrap().push(url.into());
        let now = (*self.answer.lock().unwrap())?;
        if url.contains("name=Nowhere") {
            return Ok(r#"{"generationtime_ms":0.1}"#.into());
        }
        if url.contains("/v1/search") {
            return Ok(r#"{"results":[
                {"name":"Springfield","latitude":10,"longitude":20,"country_code":"US","admin1":"North","country":"United States"},
                {"name":"Springfield","latitude":11,"longitude":21,"country_code":"US","admin1":"South","country":"United States"}
            ]}"#.into());
        }
        let midnight = now / 86400 * 86400;
        let hours: Vec<u64> = (0..168).map(|hour| midnight + hour * 3600).collect();
        let codes = [0, 1, 61, 0, 2, 71, 95, 51];
        let hourly = |value: &dyn Fn(u64) -> i64| (0..168).map(value).collect::<Vec<_>>();
        Ok(serde_json::json!({
            "hourly": {
                "time": hours,
                "temperature_2m": hourly(&|hour| hour as i64 % 24 / 2 - 6),
                "weather_code": hourly(&|hour| codes[hour as usize / 3 % 8]),
                "is_day": hourly(&|hour| (8..17).contains(&(hour % 24)).into()),
                "precipitation_probability": hourly(&|hour| hour as i64 * 7 % 100),
            },
            "daily": {
                "time": (0..7).map(|day| midnight + day * 86400).collect::<Vec<_>>(),
                "weather_code": [2, 61, 0, 73, 3, 45, 95],
                "temperature_2m_max": [5.4, 7, 9, -2, 0, 3, 12],
                "temperature_2m_min": [-6, 2, 1, -11, -8, -1, 4],
                "precipitation_probability_max": [40, 95, 0, 80, 10, 5, 100],
            }
        })
        .to_string())
    }
    fn updates_blocked(&self) -> bool {
        self.blocked
    }
}

struct Kindle {
    clock: Rc<Clock>,
    machine: Rc<FakeMachine>,
    internet: Arc<FakeInternet>,
    suspended: Cell<Duration>,
}

impl Kindle {
    fn asked(&self) -> usize {
        self.internet.asked.lock().unwrap().len()
    }

    fn pass(&self, time: Duration) {
        self.machine.awake.set(self.machine.awake.get() + time);
        self.machine.time.set(self.machine.time.get() + time);
        update_timers_and_animations();
    }

    /// Let the thread and then the app get on with it.
    fn settle(&self) {
        std::thread::sleep(Duration::from_millis(30));
        for _ in 0..4 {
            self.pass(Duration::from_millis(300));
        }
    }

    fn run(&self, time: Duration) {
        let end = self.machine.time.get() + time;
        while self.machine.time.get() < end {
            if let Some(delay) = self.machine.suspend.take() {
                self.machine.time.set(self.machine.time.get() + delay);
                self.suspended.set(self.suspended.get() + delay);
                self.clock.resumed(true);
            }
            let asked = self.asked();
            let wait = duration_until_next_timer_update().unwrap();
            self.pass(wait.clamp(Duration::from_millis(1), Duration::from_millis(500)));
            if self.asked() != asked || wait <= Duration::from_millis(300) {
                // A thread may be working.
                std::thread::sleep(Duration::from_millis(1));
            }
        }
    }
}

/// One test, because Slint allows one platform per process.
#[test]
fn shows_the_weather() {
    // SAFETY: this is the only test in this binary; no other thread reads it.
    unsafe {
        std::env::set_var(
            "SLINT_DEFAULT_FONT",
            concat!(env!("CARGO_MANIFEST_DIR"), "/fonts/LiberationSans-Regular.ttf"),
        );
        std::env::set_var("TZ", "UTC0");
    }
    let awake = Rc::new(Cell::new(Duration::ZERO));
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    let platform = TestPlatform { window: window.clone(), now: awake.clone() };
    slint::platform::set_platform(Box::new(platform)).unwrap();
    let app = AppWindow::new().unwrap();
    connect_keyboard(&app);
    let dir = TempDir::new();
    let panel = Rc::new(FakePanel::new());
    let settings = Rc::new(Settings::open(&dir.0.join("settings.json")));
    let mut store = Store::open(&dir.0.join("notes")).unwrap();
    for text in ["Water the plants", "Dentist Tuesday 15:30", "Milk\nEggs\nBread", "Have a great day!"] {
        store.add_typed(text).unwrap();
    }
    let _board = Board::new(&app, panel.clone(), store, settings.clone());
    settings::connect(&app, panel.clone(), settings.clone());
    let time = |seconds| UNIX_EPOCH + Duration::from_secs(seconds);
    let machine = Rc::new(FakeMachine::new(awake.clone(), time(START)));
    let clock = Clock::new(&app, panel.clone(), machine.clone(), settings.clone());
    let internet = Arc::new(FakeInternet {
        asked: Mutex::default(),
        answer: Mutex::new(Ok(START)),
        blocked: false,
    });
    let path = dir.0.join("weather.json");
    let start = || {
        let weather = Weather::new(
            &app, panel.clone(), machine.clone(), settings.clone(), internet.clone(), path.clone(),
        );
        clock.set_errand(move || weather.tick());
    };
    start();
    app.show().unwrap();
    let turn = |wide: bool| {
        let (width, height) = if wide { (HEIGHT, WIDTH) } else { (WIDTH, HEIGHT) };
        window.set_size(PhysicalSize::new(width, height));
        update_timers_and_animations();
    };
    turn(false);
    window.dispatch_event(WindowEvent::WindowActiveChanged(true));
    app.set_battery(43);
    clock.start();
    // In the units of 2 pixels of ui/.
    let tap = |x: f32, y: f32| {
        let position = LogicalPosition::new(x * 2.0, y * 2.0);
        let button = PointerEventButton::Left;
        window.dispatch_event(WindowEvent::PointerPressed { position, button });
        window.dispatch_event(WindowEvent::PointerReleased { position, button });
        update_timers_and_animations();
    };
    let pictures = |name: &str| {
        for wide in [true, false] {
            turn(wide);
            let (rotation, end) = match wide {
                true => (RenderingRotation::Rotate90, "-landscape.png"),
                false => (RenderingRotation::NoRotation, ".png"),
            };
            draw(&window, rotation, &format!("{name}{end}"));
        }
    };
    let kindle = Kindle {
        clock: clock.clone(),
        machine: machine.clone(),
        internet: internet.clone(),
        suspended: Cell::new(Duration::ZERO),
    };
    let hours = |n: u64| Duration::from_secs(n * 3600);

    // Nothing goes online before someone chooses a town.
    kindle.run(hours(1));
    assert!(clock.is_resting() && kindle.asked() == 0);
    clock.wake();
    machine.time.set(time(START));
    machine.touched.set(awake.get());

    // Choose one in Settings, by typing its name.
    app.invoke_open_settings();
    tap(200.0, 450.0);
    assert_eq!(app.get_screen(), Screen::Town);
    pictures("town-new");
    for (column, row) in [(1, 1), (9, 0)] {
        let pitch = (930.0 - 42.0) / 10.0;
        tap(24.0 + pitch * (column as f32 + 0.5), 1240.0 - 24.0 - 330.0 + 84.0 * (row as f32 + 0.5));
    }
    assert_eq!(app.get_town_draft(), "Sp");
    // Nobody finds this one.
    app.set_town_draft("Nowhere".into());
    tap(800.0, 138.0);
    assert!(app.get_town_status().starts_with("Searching"));
    kindle.settle();
    assert!(app.get_town_status().starts_with("Nothing found"));
    app.set_town_draft("Springfield".into());
    *internet.answer.lock().unwrap() = Err(Trouble::NoWifi);
    tap(800.0, 138.0);
    kindle.settle();
    assert!(app.get_town_status().contains("Wi-Fi"));
    *internet.answer.lock().unwrap() = Ok(START);
    // Enter does the same as the button.
    tap(880.0, 1240.0 - 24.0 - 30.0);
    kindle.settle();
    assert_eq!(app.get_towns().row_count(), 2);
    pictures("town");

    // Without an answer yet.
    let asked = kindle.asked();
    *internet.answer.lock().unwrap() = Err(Trouble::NoAnswer);
    tap(400.0, 24.0 + 164.0 + 72.0 + 30.0);
    assert_eq!((app.get_screen(), app.get_town().as_str()), (Screen::Weather, "Springfield"));
    kindle.settle();
    assert_eq!(kindle.asked(), asked + 1);
    assert!(internet.asked.lock().unwrap()[asked].contains("latitude=11.00&longitude=21.00"));
    assert!(app.get_weather_status().contains("didn't answer"));
    assert_eq!(app.get_weather_note(), "No forecast yet");
    pictures("weather-none");
    app.invoke_go_home();
    pictures("home-weather-none");

    // It tries again by itself, less and less often.
    *internet.answer.lock().unwrap() = Err(Trouble::NoWifi);
    machine.touched.set(awake.get());
    kindle.run(hours(1));
    assert_eq!(kindle.asked(), asked + 2);
    kindle.run(hours(7));
    assert_eq!(kindle.asked(), asked + 4);
    clock.wake();

    // The button doesn't wait.
    machine.time.set(time(START));
    *internet.answer.lock().unwrap() = Ok(START);
    app.invoke_open_weather();
    tap(930.0 - 24.0 - 200.0, 1240.0 - 50.0);
    assert!(app.get_weather_status().starts_with("Updating"));
    kindle.settle();
    assert_eq!((app.get_weather_status().as_str(), app.get_weather_note().as_str()), ("", ""));
    // In °F, as the town is in the United States: -2 °C.
    assert!(settings.fahrenheit());
    assert_eq!(app.get_weather_now().temperature, "28°");
    app.invoke_choose_fahrenheit(false);
    let now = app.get_weather_now();
    assert_eq!((now.label.as_str(), now.temperature.as_str()), ("Sunny", "\u{2212}2°"));
    assert_eq!((now.high.as_str(), now.low.as_str(), now.rain.as_str()), ("5°", "\u{2212}6°", "40%"));
    assert_eq!((app.get_weather_hours().row_count(), app.get_weather_days().row_count()), (6, 6));
    assert_eq!(app.get_weather_hours().row_data(0).unwrap().label, "12:00");
    assert_eq!(app.get_weather_days().row_data(0).unwrap().label, "Friday");
    pictures("weather");
    app.invoke_go_home();
    pictures("home-weather");
    app.invoke_choose_twelve_hour(true);
    assert_eq!(app.get_weather_hours().row_data(0).unwrap().label, "12 PM");
    // The widest.
    app.set_clock_time("12:08".into());
    app.set_clock_weekday("Wednesday".into());
    app.set_clock_date("30 September".into());
    let mut wide = app.get_weather_now();
    (wide.temperature, wide.high, wide.low) = ("\u{2212}18°".into(), "\u{2212}11°".into(), "\u{2212}23°".into());
    app.set_weather_now(wide);
    pictures("home-weather-12");
    app.invoke_open_weather();
    pictures("weather-12");
    app.invoke_choose_twelve_hour(false);
    app.invoke_open_settings();
    pictures("settings-weather");
    app.invoke_go_home();
    // The weather on the home screen leads to its app.
    for (wide, x, y) in [(false, 850.0, 70.0), (true, 1000.0, 245.0)] {
        turn(wide);
        tap(x, y);
        assert_eq!(app.get_screen(), Screen::Weather);
        app.invoke_go_home();
    }
    turn(false);

    // A few times a day, not at night, and the Kindle still sleeps nearly all the time.
    let answer = |now: SystemTime| {
        *internet.answer.lock().unwrap() = Ok(now.duration_since(UNIX_EPOCH).unwrap().as_secs());
    };
    machine.touched.set(awake.get());
    let asked = kindle.asked();
    let slept = kindle.suspended.get();
    let mut per_hour = [0; 24];
    for _ in 0..48 {
        answer(machine.time.get());
        let before = kindle.asked();
        let hour = machine.time.get().duration_since(UNIX_EPOCH).unwrap().as_secs() / 3600 % 24;
        kindle.run(hours(1));
        per_hour[hour as usize] += kindle.asked() - before;
    }
    let updates = kindle.asked() - asked;
    println!("{updates} updates in two days: {per_hour:?}");
    assert!((8..=10).contains(&updates));
    assert_eq!(per_hour[23] + per_hour[..4].iter().sum::<usize>(), 0);
    assert!(kindle.suspended.get() - slept > hours(45));
    assert!(clock.is_resting());
    // The weather follows the time without asking: it is 9:41 again.
    assert_eq!(app.get_weather_now().temperature, "\u{2212}2°");

    // Never while someone is drawing, but then right after.
    clock.wake();
    app.invoke_new_drawn();
    let asked = kindle.asked();
    for _ in 0..5 * 30 {
        machine.touched.set(awake.get());
        kindle.run(Duration::from_secs(120));
    }
    assert_eq!((app.get_screen(), kindle.asked()), (Screen::Drawing, asked));
    app.invoke_finish();
    answer(machine.time.get());
    kindle.run(Duration::from_secs(10));
    assert_eq!(kindle.asked(), asked + 1);

    // Without Wi-Fi the last forecast stays, and says how old it is.
    *internet.answer.lock().unwrap() = Err(Trouble::NoWifi);
    kindle.run(hours(30));
    assert!(app.get_weather_note().starts_with("From 26 Dec"), "{}", app.get_weather_note());
    assert!(!app.get_weather_now().temperature.is_empty());
    pictures("home-weather-old");
    // It is also there after a restart.
    start();
    assert!(!app.get_weather_now().temperature.is_empty());
    kindle.run(hours(24 * 7));
    assert_eq!(app.get_weather_note(), "No new forecast");
    assert!(app.get_weather_now().temperature.is_empty());

    // Turned off, nothing goes online any more.
    clock.wake();
    app.invoke_remove_town();
    let asked = kindle.asked();
    kindle.run(hours(12));
    assert_eq!((kindle.asked(), app.get_town().as_str()), (asked, ""));
}
