//! The weather on the home screen and in its app.
//!
//! A new forecast comes a few times a day, on one of the wake-ups that the clock has
//! anyway. Getting it takes some seconds and happens on a thread of its own, and never
//! while someone may be drawing or typing. Until it is there, the last one is shown.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use slint::{ComponentHandle, ModelRc, SharedString, Timer, TimerMode, VecModel, Weak};

use crate::board::Panel;
use crate::clock::Machine;
use crate::forecast::{self, Forecast, Place};
use crate::notes::write_file;
use crate::settings::Settings;
use crate::time::Local;
use crate::{AppWindow, Screen, WeatherSlot};

const UPDATE_EVERY: Duration = Duration::from_secs(4 * 3600);
/// Not at night, when nobody looks. The first one is there for breakfast.
const UPDATE_HOURS: std::ops::Range<i32> = 5..23;
/// Say how old a forecast is once it is older than this.
const OLD: Duration = Duration::from_secs(12 * 3600);
/// How long to wait after the first failure, the second and all others.
const RETRY: [Duration; 3] =
    [Duration::from_secs(15 * 60), Duration::from_secs(3600), UPDATE_EVERY];
/// The Kindle doesn't stay awake for longer than this. The thread gives up earlier, so
/// this is only for when something hangs.
const PATIENCE: Duration = Duration::from_secs(90);
/// How often to look for the answer.
const POLL: Duration = Duration::from_millis(300);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    NoWifi,
    NoAnswer,
    NotSecure,
    /// The answer makes no sense. Some networks answer with a page to log in.
    Unreadable,
    /// Only from the relay for the phones.
    Full,
}

impl Trouble {
    fn message(self) -> &'static str {
        match self {
            Self::NoWifi => "Couldn't connect to Wi-Fi. Close Scribble Board and check it on the Kindle.",
            Self::NoAnswer | Self::Full => "The weather service didn't answer. Try again later.",
            Self::NotSecure => "No secure connection. Check that the date on the Kindle is right.",
            Self::Unreadable => "The weather service sent something unexpected. Try again later.",
        }
    }
}

/// The way to the internet. Tests use a stand-in.
pub trait Internet: Send + Sync {
    /// Called on another thread. May take a while, but has to end.
    fn get(&self, url: &str) -> Result<String, Trouble>;
    /// Whether the Kindle can't update itself once it is online.
    fn updates_blocked(&self) -> bool;
}

/// What is on disk, next to the notes.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    place: Option<Place>,
    /// In seconds since 1970.
    updated: u64,
    forecast: Forecast,
}

#[derive(Clone, PartialEq)]
enum Job {
    Search(String),
    Update(Place),
}

enum Answer {
    Places(Vec<Place>),
    Forecast(Forecast),
}

struct Running {
    job: Job,
    since: Instant,
    answer: Receiver<Result<Answer, Trouble>>,
}

pub struct Weather {
    app: Weak<AppWindow>,
    panel: Rc<dyn Panel>,
    machine: Rc<dyn Machine>,
    settings: Rc<Settings>,
    internet: Arc<dyn Internet>,
    path: PathBuf,
    saved: RefCell<Saved>,
    found: RefCell<Vec<Place>>,
    running: RefCell<Option<Running>>,
    /// For after that.
    next: RefCell<Option<Job>>,
    poll: Timer,
    /// In a row.
    failures: Cell<usize>,
    /// When the last failure was.
    failed: Cell<Option<SystemTime>>,
    /// The hour on the screen, counted since 1970.
    shown: Cell<u64>,
}

impl Weather {
    pub fn new(
        app: &AppWindow,
        panel: Rc<dyn Panel>,
        machine: Rc<dyn Machine>,
        settings: Rc<Settings>,
        internet: Arc<dyn Internet>,
        path: PathBuf,
    ) -> Rc<Self> {
        let saved = std::fs::read(&path)
            .and_then(|json| Ok(serde_json::from_slice(&json)?))
            .unwrap_or_else(|error| {
                if error.kind() != std::io::ErrorKind::NotFound {
                    log::error!("weather: can't read what was saved: {error}");
                }
                Saved::default()
            });
        let weather = Rc::new(Self {
            app: app.as_weak(),
            panel,
            machine,
            settings,
            internet,
            path,
            saved: RefCell::new(saved),
            found: RefCell::default(),
            running: RefCell::new(None),
            next: RefCell::new(None),
            poll: Timer::default(),
            failures: Cell::new(0),
            failed: Cell::new(None),
            shown: Cell::new(0),
        });
        macro_rules! on {
            ($connect:ident, |$weather:ident $(, $arg:ident)*| $body:expr) => {
                app.$connect({
                    let $weather = Rc::downgrade(&weather);
                    move |$($arg),*| {
                        if let Some($weather) = $weather.upgrade() {
                            $body;
                        }
                    }
                })
            };
        }
        on!(on_open_weather, |weather| weather.open(Screen::Weather));
        on!(on_choose_town, |weather| {
            let app = weather.app();
            app.set_town_draft("".into());
            app.set_town_status("".into());
            app.set_updates_blocked(weather.internet.updates_blocked());
            weather.set_found(Vec::new());
            weather.open(Screen::Town);
        });
        on!(on_search_town, |weather, name| weather.search(&name));
        on!(on_pick_town, |weather, index| weather.pick(index as usize));
        on!(on_remove_town, |weather| weather.set_place(None));
        on!(on_update_forecast, |weather| weather.update());
        on!(on_update_weather, |weather| weather.show());
        log::info!(
            "weather: {}, system updates {}",
            if weather.saved.borrow().place.is_some() { "on" } else { "off" },
            if weather.internet.updates_blocked() { "blocked" } else { "not blocked" }
        );
        weather.show();
        weather
    }

    fn app(&self) -> AppWindow {
        self.app.upgrade().expect("the window outlives the event loop")
    }

    fn open(&self, screen: Screen) {
        self.app().set_screen(screen);
        self.show();
        self.panel.refresh();
    }

    /// The clock's errand: see [`crate::clock::Clock::set_errand`].
    pub fn tick(self: &Rc<Self>) -> bool {
        if self.shown.get() != hour(self.machine.now()) {
            self.show();
        }
        if self.is_due() {
            self.update();
        }
        let now = self.machine.uptime();
        self.running.borrow().as_ref().is_some_and(|run| now.duration_since(run.since) < PATIENCE)
    }

    fn is_due(&self) -> bool {
        let saved = self.saved.borrow();
        if saved.place.is_none()
            || self.running.borrow().is_some()
            || matches!(self.app().get_screen(), Screen::Typing | Screen::Drawing | Screen::Town)
        {
            return false;
        }
        let now = self.machine.now();
        // A time that is still to come means that the Kindle's clock was set back.
        let passed = |since: SystemTime, time| now.duration_since(since).is_ok_and(|d| d < time);
        if let Some(failed) = self.failed.get() {
            let wait = RETRY[self.failures.get().clamp(1, RETRY.len()) - 1];
            if passed(failed, wait) {
                return false;
            }
        }
        let updated = UNIX_EPOCH + Duration::from_secs(saved.updated);
        saved.updated == 0
            || UPDATE_HOURS.contains(&Local::new(now).hour()) && !passed(updated, UPDATE_EVERY)
    }

    fn update(self: &Rc<Self>) {
        let place = self.saved.borrow().place.clone();
        if let Some(place) = place {
            self.start(Job::Update(place));
        }
    }

    fn search(self: &Rc<Self>, name: &str) {
        if !name.trim().is_empty() {
            self.set_found(Vec::new());
            self.app().set_town_status("Searching\u{2026}".into());
            self.start(Job::Search(name.trim().to_owned()));
        }
    }

    fn pick(self: &Rc<Self>, index: usize) {
        let Some(place) = self.found.borrow().get(index).cloned() else { return };
        if let Err(error) = self.settings.suggest_fahrenheit(place.uses_fahrenheit()) {
            log::error!("settings: can't save: {error}");
        }
        self.app().set_fahrenheit(self.settings.fahrenheit());
        self.set_place(Some(place));
        self.update();
        self.open(Screen::Weather);
    }

    fn set_place(&self, place: Option<Place>) {
        *self.saved.borrow_mut() = Saved { place, ..Default::default() };
        self.failures.set(0);
        self.failed.set(None);
        self.app().set_weather_status("".into());
        self.save();
        self.show();
    }

    fn save(&self) {
        let result = serde_json::to_vec(&*self.saved.borrow())
            .map_err(Into::into)
            .and_then(|json| write_file(&self.path, &json));
        if let Err(error) = result {
            log::error!("weather: can't save: {error}");
            self.app().set_problem(format!("Couldn't save the weather: {error}").into());
        }
    }

    /// Only one at a time, as each turns Wi-Fi on and off.
    fn start(self: &Rc<Self>, job: Job) {
        if let Some(running) = &*self.running.borrow() {
            *self.next.borrow_mut() = (running.job != job).then_some(job);
            return;
        }
        if matches!(job, Job::Update(_)) {
            self.app().set_weather_status("Updating\u{2026}".into());
        }
        let (send, answer) = channel();
        let (internet, work) = (self.internet.clone(), job.clone());
        let thread = std::thread::Builder::new().name("weather".into()).spawn(move || {
            let _ = send.send(run(&*internet, &work));
        });
        if let Err(error) = thread {
            log::error!("weather: {error}");
        }
        *self.running.borrow_mut() = Some(Running { job, since: self.machine.uptime(), answer });
        let weather = Rc::downgrade(self);
        self.poll.start(TimerMode::Repeated, POLL, move || {
            if let Some(weather) = weather.upgrade() {
                weather.look_for_answer();
            }
        });
    }

    fn look_for_answer(self: &Rc<Self>) {
        let Some(running) = self.running.take() else { return self.poll.stop() };
        let answer = match running.answer.try_recv() {
            Ok(answer) => answer,
            Err(TryRecvError::Disconnected) => Err(Trouble::NoAnswer),
            Err(TryRecvError::Empty) => {
                *self.running.borrow_mut() = Some(running);
                return;
            }
        };
        self.poll.stop();
        let took = self.machine.uptime().duration_since(running.since);
        match &answer {
            Ok(_) => log::info!("weather: got an answer in {:.1} s", took.as_secs_f32()),
            Err(trouble) => log::warn!("weather: {trouble:?} after {:.1} s", took.as_secs_f32()),
        }
        self.finished(running.job, answer);
        if let Some(next) = self.next.take() {
            self.start(next);
        }
    }

    fn finished(&self, job: Job, answer: Result<Answer, Trouble>) {
        let app = self.app();
        match (job, answer) {
            (Job::Search(_), Ok(Answer::Places(places))) => {
                app.set_town_status(match places.is_empty() {
                    true => "Nothing found. Check the spelling, or try a bigger town nearby.".into(),
                    false => "".into(),
                });
                self.set_found(places);
            }
            (Job::Search(_), Err(trouble)) => app.set_town_status(trouble.message().into()),
            // Another town was chosen meanwhile, or none.
            (Job::Update(place), _) if self.saved.borrow().place.as_ref() != Some(&place) => {}
            (Job::Update(place), Ok(Answer::Forecast(forecast))) => {
                self.failures.set(0);
                self.failed.set(None);
                let updated = self.machine.now().duration_since(UNIX_EPOCH).unwrap_or_default();
                *self.saved.borrow_mut() =
                    Saved { place: Some(place), updated: updated.as_secs(), forecast };
                app.set_weather_status("".into());
                self.save();
                self.show();
                if matches!(app.get_screen(), Screen::Home | Screen::Weather) {
                    self.panel.refresh();
                }
            }
            (Job::Update(_), Err(trouble)) => {
                self.failures.set(self.failures.get() + 1);
                self.failed.set(Some(self.machine.now()));
                app.set_weather_status(trouble.message().into());
            }
            _ => unreachable!("each job has its own kind of answer"),
        }
    }

    fn set_found(&self, places: Vec<Place>) {
        let names: Vec<SharedString> = places.iter().map(|p| p.full_name().into()).collect();
        self.app().set_towns(ModelRc::new(VecModel::from(names)));
        *self.found.borrow_mut() = places;
    }

    /// Fill the home screen and the app from the last forecast.
    fn show(&self) {
        let app = self.app();
        let saved = self.saved.borrow();
        let now = self.machine.now();
        self.shown.set(hour(now));
        let (twelve_hour, fahrenheit) = (self.settings.twelve_hour(), self.settings.fahrenheit());
        let degrees = |celsius| forecast::degrees(celsius, fahrenheit).into();
        let chance = |rain: Option<u8>| rain.map_or(String::new(), |rain| format!("{rain}%")).into();

        app.set_town(saved.place.as_ref().map_or("", |place| &place.name).into());
        let (today, days) = saved.forecast.days(now);
        let current = saved.forecast.now(now);
        app.set_weather_now(match current {
            None => WeatherSlot::default(),
            Some(hour) => {
                let (label, icon) = forecast::describe(hour.code, hour.daylight);
                WeatherSlot {
                    label: label.into(),
                    icon: icon.into(),
                    temperature: degrees(hour.temperature),
                    low: today.map(|day| degrees(day.low)).unwrap_or_default(),
                    high: today.map(|day| degrees(day.high)).unwrap_or_default(),
                    rain: chance(today.and_then(|day| day.rain)),
                }
            }
        });
        let hours = saved.forecast.later(now).take(6).map(|hour| {
            let (time, half) = Local::new(hour.start()).clock(twelve_hour);
            WeatherSlot {
                label: if half.is_empty() {
                    time.into()
                } else {
                    // Without the minutes, to fit.
                    format!("{} {half}", time.split(':').next().unwrap_or_default()).into()
                },
                icon: forecast::describe(hour.code, hour.daylight).1.into(),
                temperature: degrees(hour.temperature),
                rain: chance(hour.rain),
                ..Default::default()
            }
        });
        app.set_weather_hours(ModelRc::new(VecModel::from_iter(hours)));
        let days = days.take(6).map(|day| WeatherSlot {
            label: Local::new(day.noon()).weekday().into(),
            icon: forecast::describe(day.code, true).1.into(),
            low: degrees(day.low),
            high: degrees(day.high),
            rain: chance(day.rain),
            ..Default::default()
        });
        app.set_weather_days(ModelRc::new(VecModel::from_iter(days)));

        let updated = UNIX_EPOCH + Duration::from_secs(saved.updated);
        let from = Local::new(updated).short(twelve_hour);
        app.set_weather_updated(match saved.updated {
            0 => "".into(),
            _ => format!("Updated {from}").into(),
        });
        app.set_weather_note(match (saved.updated, current) {
            (0, _) => "No forecast yet".into(),
            (_, None) => "No new forecast".into(),
            _ if now.duration_since(updated).is_ok_and(|age| age > OLD) => {
                format!("From {from}").into()
            }
            _ => "".into(),
        });
    }
}

fn hour(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() / 3600
}

fn run(internet: &dyn Internet, job: &Job) -> Result<Answer, Trouble> {
    let answer = match job {
        Job::Search(name) => {
            forecast::read_places(&internet.get(&forecast::search_url(name))?).map(Answer::Places)
        }
        Job::Update(place) => forecast::read_forecast(&internet.get(&forecast::forecast_url(place))?)
            .map(Answer::Forecast),
    };
    answer.map_err(|error| {
        // Not the answer itself, as it says where the Kindle is.
        log::warn!("weather: can't read the answer, line {}", error.line());
        Trouble::Unreadable
    })
}
