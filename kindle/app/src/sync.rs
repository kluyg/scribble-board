//! Shares the notes with the phones, through a relay on the internet.
//!
//! The Kindle sleeps with Wi-Fi off, so the phones can't reach it. It goes online by itself
//! instead: every now and then on one of the clock's wake-ups, again and again while someone
//! keeps it awake, and after a note was changed. Like the weather, that happens on a thread of its own and never
//! while someone may be drawing or typing. What is sent is described in
//! `protocol/README.md`.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use slint::{ComponentHandle, Image, Rgb8Pixel, SharedPixelBuffer, Timer, TimerMode, Weak};

use crate::board::{Board, Panel};
use crate::clock::Machine;
use crate::merge::{Version, merge};
use crate::notes::{Content, Note, Store, is_id, write_file};
use crate::post::{Answer, Change, Key, Request, fingerprint, from_base64, to_base64};
use crate::settings::Settings;
use crate::time::Local;
use crate::weather::Trouble;
use crate::{AppWindow, Screen};

/// How often to look, in minutes. The phones can choose another of these.
const EVERY: u32 = 30;
const CHOICES: [u32; 4] = [15, 30, 60, 240];
const HOURS: std::ops::Range<i32> = 5..23;
/// How long to wait after the first failure, the second and all others. Waking the board
/// always tries again.
const RETRY: [Duration; 3] = [
    Duration::from_secs(15 * 60),
    Duration::from_secs(3600),
    Duration::from_secs(4 * 3600),
];
/// How long to wait between looks while it is awake, as someone may be there with a phone. It
/// rests a minute or two after the last touch, so that is never for long.
const AWAKE: Duration = Duration::from_secs(20);
/// Give up after this long, as in [`crate::weather`].
const PATIENCE: Duration = Duration::from_secs(90);
const POLL: Duration = Duration::from_millis(300);
/// How much to send at once, in characters.
const BATCH: usize = 1_000_000;
/// Against going back and forth forever.
const MAX_ROUNDS: usize = 50;

const STATUS: &str = "status";
const WISHES: &str = "wishes";

/// The way to the relay. Tests use a stand-in.
pub trait Relay: Send + Sync {
    /// Go online, do this, and go offline again. Called on another thread.
    fn online(&self, work: &mut dyn FnMut(&Sender) -> Result<(), Trouble>) -> Result<(), Trouble>;
    /// As in [`crate::weather::Internet`].
    fn updates_blocked(&self) -> bool;
}

/// Method, address, token and body to the status and the body of the answer.
pub type Sender<'a> = dyn Fn(&str, &str, &str, &str) -> Result<(u16, String), Trouble> + 'a;

/// What the relay and the board agreed on.
#[derive(Clone, Serialize, Deserialize)]
struct Known {
    rev: u64,
    /// The note back then, unless it was deleted there.
    base: Option<Version>,
}

/// What is on disk, next to the notes.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    /// Without one, nothing goes online.
    key: Option<Key>,
    since: u64,
    records: BTreeMap<String, Known>,
    status_rev: u64,
    /// When it last worked, in seconds since 1970.
    last: u64,
    every: Option<u32>,
    /// Which wishes of the phones were followed already.
    big_at: u64,
    every_at: u64,
    /// Boards to delete at the relay.
    retired: Vec<Key>,
}

#[derive(Serialize)]
struct Status {
    at: u64,
    next: u64,
    through: u64,
    battery: Option<u8>,
    big: Option<String>,
    every: u32,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Wishes {
    big: Option<String>,
    big_at: u64,
    every: Option<u32>,
    every_at: u64,
}

impl Wishes {
    /// Unless that was followed already.
    fn new_big(&self, followed: u64) -> Option<&str> {
        self.big.as_deref().filter(|_| self.big_at != followed)
    }
    fn new_every(&self, followed: u64) -> Option<u32> {
        self.every.filter(|every| self.every_at != followed && CHOICES.contains(every))
    }
}

/// A note as it is sent, or as it came.
#[derive(Serialize, Deserialize)]
struct Letter {
    #[serde(flatten)]
    note: Note,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    png: Option<String>,
    #[serde(default)]
    from: String,
}

struct Job {
    relay: String,
    key: Option<Key>,
    retired: Vec<Key>,
    since: u64,
    /// Records, their revision and what they say now.
    changes: Vec<(String, u64, Option<Vec<u8>>)>,
    status: Status,
    status_rev: u64,
    /// The notes here, and which wishes were followed.
    notes: Vec<String>,
    big_at: u64,
    every_at: u64,
}

#[derive(Default)]
struct Outcome {
    since: u64,
    accepted: BTreeMap<String, u64>,
    /// `None` inside if it was deleted.
    arrived: Vec<(String, u64, Option<Vec<u8>>)>,
    status_rev: u64,
    reset: bool,
}

struct Running {
    /// The notes as they are being sent.
    sent: BTreeMap<String, Option<Version>>,
    key: Option<Key>,
    /// What [`Store::changes`] was.
    changes: u64,
    since: Instant,
    answer: Receiver<Result<Outcome, Trouble>>,
}

pub struct Phones {
    app: Weak<AppWindow>,
    panel: Rc<dyn Panel>,
    machine: Rc<dyn Machine>,
    settings: Rc<Settings>,
    board: Rc<Board>,
    relay: Arc<dyn Relay>,
    /// Its address, or empty.
    address: String,
    path: PathBuf,
    saved: RefCell<Saved>,
    running: RefCell<Option<Running>>,
    poll: Timer,
    /// Look as soon as possible.
    asked: Cell<bool>,
    failed: Cell<Option<SystemTime>>,
    /// In a row.
    failures: Cell<usize>,
    /// What [`Store::changes`] was when everything was sent.
    sent: Cell<Option<u64>>,
    was_resting: Cell<bool>,
}

impl Phones {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        app: &AppWindow,
        panel: Rc<dyn Panel>,
        machine: Rc<dyn Machine>,
        settings: Rc<Settings>,
        board: Rc<Board>,
        relay: Arc<dyn Relay>,
        address: &str,
        path: PathBuf,
    ) -> Rc<Self> {
        let saved = std::fs::read(&path)
            .and_then(|json| Ok(serde_json::from_slice::<Saved>(&json)?))
            .unwrap_or_else(|error| {
                if error.kind() != std::io::ErrorKind::NotFound {
                    log::error!("sync: can't read what was saved: {error}");
                }
                Saved::default()
            });
        let address = address.trim().trim_end_matches('/');
        let address = if address.starts_with("https://") { address } else { "" };
        log::info!(
            "sync: {}, {}",
            if saved.key.is_some() { "on" } else { "off" },
            if address.is_empty() { "without a relay" } else { "with a relay" }
        );
        let sync = Rc::new(Self {
            app: app.as_weak(),
            panel,
            machine,
            settings,
            board,
            relay,
            address: address.to_owned(),
            path,
            asked: Cell::new(saved.key.is_some()),
            saved: RefCell::new(saved),
            running: RefCell::new(None),
            poll: Timer::default(),
            failed: Cell::new(None),
            failures: Cell::new(0),
            sent: Cell::new(None),
            was_resting: Cell::new(false),
        });
        macro_rules! on {
            ($connect:ident, |$sync:ident| $body:expr) => {
                app.$connect({
                    let $sync = Rc::downgrade(&sync);
                    move || {
                        if let Some($sync) = $sync.upgrade() {
                            $body;
                        }
                    }
                })
            };
        }
        on!(on_open_phones, |sync| {
            let app = sync.app();
            app.set_problem("".into());
            app.set_phones_ready(!sync.address.is_empty());
            app.set_updates_blocked(sync.relay.updates_blocked());
            app.set_screen(Screen::Phones);
            sync.show();
            sync.panel.refresh();
        });
        on!(on_new_code, |sync| sync.change_key(Some(Key::new())));
        on!(on_turn_off_phones, |sync| sync.change_key(None));
        sync.show();
        sync
    }

    fn app(&self) -> AppWindow {
        self.app.upgrade().expect("the window outlives the event loop")
    }

    /// The clock's errand: see [`crate::clock::Clock::set_errand`].
    pub fn tick(self: &Rc<Self>) -> bool {
        let resting = self.app().get_clock_resting();
        if self.was_resting.replace(resting) && !resting && self.age().is_none_or(|age| age > AWAKE) {
            self.asked.set(true);
        }
        if self.is_due(resting) {
            self.start();
        }
        let now = self.machine.uptime();
        self.running.borrow().as_ref().is_some_and(|run| now.duration_since(run.since) < PATIENCE)
    }

    /// How long ago it last worked. `None` if it never did, or if the Kindle's clock was
    /// set back.
    fn age(&self) -> Option<Duration> {
        let last = UNIX_EPOCH + Duration::from_secs(self.saved.borrow().last);
        self.machine.now().duration_since(last).ok()
    }

    fn every(&self) -> u32 {
        self.saved.borrow().every.unwrap_or(EVERY)
    }

    fn is_busy(&self) -> bool {
        matches!(self.app().get_screen(), Screen::Typing | Screen::Drawing | Screen::Town)
    }

    fn is_due(&self, resting: bool) -> bool {
        {
            let saved = self.saved.borrow();
            if self.address.is_empty()
                || saved.key.is_none() && saved.retired.is_empty()
                || self.running.borrow().is_some()
                || self.is_busy()
            {
                return false;
            }
        }
        if self.asked.get() {
            return true;
        }
        let now = self.machine.now();
        let wait = RETRY[self.failures.get().clamp(1, RETRY.len()) - 1];
        if self.failed.get().is_some_and(|failed| now.duration_since(failed).is_ok_and(|d| d < wait)) {
            return false;
        }
        // What changed since the last look while it was awake.
        if resting && self.sent.get() != Some(self.board.with_store(|store| store.changes())) {
            return true;
        }
        if !resting && self.age().is_none_or(|age| age >= AWAKE) {
            return true;
        }
        // A little early, rather than a minute late.
        let every = Duration::from_secs(u64::from(self.every()) * 60 - 20);
        HOURS.contains(&Local::new(now).hour()) && self.age().is_none_or(|age| age >= every)
    }

    /// Nobody but this board knows the new key, until a phone scans it.
    fn change_key(self: &Rc<Self>, key: Option<Key>) {
        {
            let mut saved = self.saved.borrow_mut();
            let mut retired = std::mem::take(&mut saved.retired);
            retired.extend(saved.key.take());
            *saved = Saved { key, retired, every: saved.every, ..Saved::default() };
        }
        self.failed.set(None);
        self.sent.set(None);
        self.asked.set(true);
        self.save();
        self.show();
        self.app().set_phones_status("Connecting\u{2026}".into());
        self.panel.refresh();
        if self.is_due(false) {
            self.start();
        }
    }

    fn save(&self) {
        let result = serde_json::to_vec(&*self.saved.borrow())
            .map_err(Into::into)
            .and_then(|json| write_file(&self.path, &json));
        if let Err(error) = result {
            log::error!("sync: can't save: {error}");
            self.app().set_problem(format!("Couldn't save what was sent: {error}").into());
        }
    }

    fn start(self: &Rc<Self>) {
        let now = self.machine.now();
        let (job, sent, changes) = self.board.with_store(|store| {
            let saved = self.saved.borrow();
            let mut sent = BTreeMap::new();
            let mut letters = Vec::new();
            if saved.key.is_some() {
                for (id, rev, version, letter) in plan(store, &saved.records) {
                    sent.insert(id.clone(), version);
                    letters.push((id, rev, letter));
                }
            }
            let job = Job {
                relay: self.address.clone(),
                key: saved.key.clone(),
                retired: saved.retired.clone(),
                since: saved.since,
                changes: letters,
                status: Status {
                    at: millis(now),
                    next: millis(next_look(now, self.every())),
                    through: saved.since,
                    battery: self.machine.battery(),
                    big: store.last_opened().map(|note| note.id.clone()),
                    every: self.every(),
                },
                status_rev: saved.status_rev,
                notes: store.notes().iter().map(|note| note.id.clone()).collect(),
                big_at: saved.big_at,
                every_at: saved.every_at,
            };
            (job, sent, store.changes())
        });
        self.asked.set(false);
        let key = job.key.clone();
        let (send, answer) = channel();
        let relay = self.relay.clone();
        let thread = std::thread::Builder::new().name("sync".into()).spawn(move || {
            let mut outcome = Outcome::default();
            let result = relay.online(&mut |send| {
                outcome = run(send, &job)?;
                Ok(())
            });
            let _ = send.send(result.map(|()| outcome));
        });
        if let Err(error) = thread {
            log::error!("sync: {error}");
        }
        *self.running.borrow_mut() =
            Some(Running { sent, key, changes, since: self.machine.uptime(), answer });
        let sync = Rc::downgrade(self);
        self.poll.start(TimerMode::Repeated, POLL, move || {
            if let Some(sync) = sync.upgrade() {
                sync.look_for_answer();
            }
        });
    }

    fn look_for_answer(self: &Rc<Self>) {
        // Someone opened a note meanwhile. The answer can wait until that is closed.
        if self.is_busy() {
            return;
        }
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
        let app = self.app();
        let before = (app.get_phones_shown(), app.get_phones_status());
        let took = self.machine.uptime().duration_since(running.since).as_secs_f32();
        let current = running.key == self.saved.borrow().key;
        match answer {
            Ok(outcome) => {
                log::info!(
                    "sync: sent {} and got {} in {took:.1} s",
                    outcome.accepted.len(),
                    outcome.arrived.len()
                );
                self.failed.set(None);
                self.failures.set(0);
                self.saved.borrow_mut().retired.clear();
                // A new code was asked for meanwhile, and its turn is next.
                if current {
                    self.finished(running, outcome);
                } else if let Some(key) = running.key {
                    self.saved.borrow_mut().retired.push(key);
                }
                self.save();
                self.show();
            }
            Err(trouble) => {
                log::warn!("sync: {trouble:?} after {took:.1} s");
                self.failed.set(Some(self.machine.now()));
                self.failures.set(self.failures.get() + 1);
                if current {
                    self.app().set_phones_status(message(trouble).into());
                }
            }
        }
        // Not for a new time alone, as the screen flashes and someone may be scanning the code.
        let news = app.get_phones_shown() != before.0
            || self.failed.get().is_some() && app.get_phones_status() != before.1;
        if news && app.get_screen() == Screen::Phones {
            self.panel.refresh();
        }
        if self.asked.get() && self.is_due(false) {
            self.start();
        }
    }

    fn finished(&self, running: Running, outcome: Outcome) {
        let mut saved = self.saved.borrow_mut();
        if outcome.reset {
            log::warn!("sync: the relay starts over");
            (saved.since, saved.status_rev) = (0, 0);
            saved.records.clear();
            self.asked.set(true);
            return;
        }
        for (id, version) in running.sent {
            let Some(&rev) = outcome.accepted.get(&id) else { continue };
            match version {
                Some(version) => {
                    saved.records.insert(id, Known { rev, base: Some(version) });
                }
                None => {
                    saved.records.remove(&id);
                }
            }
        }
        let mut wishes = None;
        let mut changed = Vec::new();
        let mut merged = false;
        let before = self.board.with_store(|store| store.changes());
        for (id, rev, data) in outcome.arrived {
            if id == WISHES {
                wishes = data.and_then(|data| serde_json::from_slice::<Wishes>(&data).ok());
                continue;
            }
            let base = match saved.records.get(&id) {
                // Seen already, or sent from here.
                Some(known) if known.rev >= rev => continue,
                known => known.and_then(|known| known.base.clone()),
            };
            let result = self.board.with_store(|store| receive(store, &id, base.as_ref(), data.as_deref()));
            match result {
                Ok(Received { base, change, different }) => {
                    match base {
                        None if !different => {
                            saved.records.remove(&id);
                        }
                        base => {
                            saved.records.insert(id.clone(), Known { rev, base });
                        }
                    }
                    merged |= different;
                    if let Some(new) = change {
                        changed.push((id, new));
                    }
                }
                // Without this one rather than without all that follow.
                Err(error) => log::error!("sync: can't take over a note: {error}"),
            }
        }
        saved.since = outcome.since;
        saved.status_rev = outcome.status_rev;
        saved.last = millis(self.machine.now()) / 1000;
        let wishes: Wishes = wishes.unwrap_or_default();
        let big = wishes.new_big(saved.big_at).map(str::to_owned);
        if let Some(every) = wishes.new_every(saved.every_at) {
            saved.every = Some(every);
        }
        if wishes.big_at != 0 {
            saved.big_at = wishes.big_at;
        }
        if wishes.every_at != 0 {
            saved.every_at = wishes.every_at;
        }
        drop(saved);
        // What changed here while this was going on is still to be sent, and so is what was
        // merged.
        if before == running.changes && !merged {
            self.sent.set(Some(self.board.with_store(|store| store.changes())));
        }
        if merged {
            self.asked.set(true);
        }
        let opened = self.board.arrived(&changed, big.as_deref());
        if opened && self.sent.get().is_some() {
            self.sent.set(Some(self.board.with_store(|store| store.changes())));
        }
    }

    /// Fill the screen with the code.
    fn show(&self) {
        let app = self.app();
        let saved = self.saved.borrow();
        app.set_phones_on(saved.key.is_some());
        app.set_phones_code(match &saved.key {
            // Without the board at the relay a phone couldn't connect yet.
            Some(key) if saved.last != 0 => qr_code(&key.link(&self.address)),
            _ => Image::default(),
        });
        app.set_phones_shown(saved.key.is_some() && saved.last != 0);
        app.set_phones_status(match saved.last {
            0 => "".into(),
            last => {
                let last = UNIX_EPOCH + Duration::from_secs(last);
                let time = Local::new(last).short(self.settings.twelve_hour());
                format!("Last online {time}").into()
            }
        });
    }
}

/// The notes that differ from what the relay has: their id and revision there, what they are
/// now, and what to send.
type Plan = Vec<(String, u64, Option<Version>, Option<Vec<u8>>)>;

fn plan(store: &Store, records: &BTreeMap<String, Known>) -> Plan {
    let mut plan = Vec::new();
    for note in store.notes() {
        let known = records.get(&note.id);
        let base = known.and_then(|known| known.base.as_ref());
        // Every change also changes the time.
        if base.is_some_and(|base| base.note.updated == note.updated) || !is_id(&note.id) {
            continue;
        }
        let picture = match note.content {
            Content::Drawn => match store.picture(&note.id) {
                Ok(picture) => Some(picture),
                Err(error) => {
                    log::error!("sync: can't read drawing {}: {error}", note.id);
                    continue;
                }
            },
            _ => None,
        };
        let version = Version {
            note: note.clone(),
            picture: picture.as_deref().map(fingerprint).unwrap_or_default(),
        };
        let letter = Letter {
            note: note.clone(),
            png: picture.as_deref().map(to_base64),
            from: "board".into(),
        };
        let letter = serde_json::to_vec(&letter).expect("notes can be written as JSON");
        plan.push((note.id.clone(), known.map_or(0, |known| known.rev), Some(version), Some(letter)));
    }
    for (id, known) in records {
        // Never because of a file that couldn't be read.
        if known.base.is_some() && store.get(id).is_none() && !store.is_unreadable(id) {
            plan.push((id.clone(), known.rev, None, None));
        }
    }
    plan
}

struct Received {
    /// What the relay has now.
    base: Option<Version>,
    /// Whether the note changed here, and then whether it is new.
    change: Option<bool>,
    /// The note here is now another than at the relay.
    different: bool,
}

fn receive(
    store: &mut Store,
    id: &str,
    base: Option<&Version>,
    data: Option<&[u8]>,
) -> std::io::Result<Received> {
    let here = match store.get(id).cloned() {
        None => None,
        Some(note) => {
            let picture = match note.content {
                Content::Drawn => fingerprint(&store.picture(id)?),
                _ => String::new(),
            };
            Some(Version { note, picture })
        }
    };
    let Some(data) = data else {
        // Deleted there, and here too unless it was changed.
        let different = here.is_some() && here.as_ref() != base;
        if here.is_some() && !different {
            store.delete(id)?;
        }
        let change = (here.is_some() && !different).then_some(false);
        return Ok(Received { base: None, change, different });
    };
    let letter: Letter = serde_json::from_slice(data)?;
    if letter.note.id != id {
        return Err(std::io::Error::other("another note than it should be"));
    }
    let picture = letter.png.as_deref().and_then(from_base64);
    let there = Version {
        note: letter.note,
        picture: picture.as_deref().map(fingerprint).unwrap_or_default(),
    };
    let result = match &here {
        Some(here) if Some(here) != base => merge(base, here, &there),
        // Unchanged here. Or deleted, but it was changed there since.
        _ => there.clone(),
    };
    let change = (here.as_ref() != Some(&result)).then_some(here.is_none());
    if change.is_some() {
        let stays = here.is_some_and(|here| here.picture == result.picture);
        store.put(result.note.clone(), picture.as_deref().filter(|_| !stays))?;
    }
    Ok(Received { different: result != there, base: Some(there), change })
}

/// On the other thread: everything that goes back and forth.
fn run(send: &Sender, job: &Job) -> Result<Outcome, Trouble> {
    for old in &job.retired {
        let (status, _) = send("DELETE", &format!("{}/v1/board", job.relay), &old.token(), "")?;
        if status != 200 {
            return Err(Trouble::NoAnswer);
        }
    }
    let mut outcome =
        Outcome { since: job.since, status_rev: job.status_rev, ..Outcome::default() };
    let Some(key) = &job.key else { return Ok(outcome) };
    let (url, token) = (format!("{}/v1/sync", job.relay), key.token());
    let status = |outcome: &Outcome| {
        let mut status = Status { through: outcome.since, big: job.status.big.clone(), ..job.status };
        // The wishes are about to be followed, and the phones should know that too.
        let arrived = |id: &str| outcome.arrived.iter().rev().find(|(other, ..)| other == id);
        if let Some((_, _, Some(wishes))) = arrived(WISHES)
            && let Ok(wishes) = serde_json::from_slice::<Wishes>(wishes)
        {
            if let Some(big) = wishes.new_big(job.big_at)
                && arrived(big).map_or_else(|| job.notes.iter().any(|id| id == big), |(.., data)| data.is_some())
            {
                status.big = Some(big.to_owned());
            }
            if let Some(every) = wishes.new_every(job.every_at) {
                status.every = every;
                let now = UNIX_EPOCH + Duration::from_millis(status.at);
                status.next = millis(next_look(now, every));
            }
        }
        let json = serde_json::to_vec(&status).expect("it can be written as JSON");
        Change { id: STATUS.into(), base: outcome.status_rev, data: Some(key.seal(STATUS, &json)) }
    };

    let mut left = job.changes.iter().peekable();
    let mut told = None;
    for _ in 0..MAX_ROUNDS {
        let mut changes = vec![status(&outcome)];
        let telling = outcome.since;
        let mut size = 0;
        while let Some((id, base, data)) = left.peek()
            && (size == 0 || size + data.as_ref().map_or(0, Vec::len) * 4 / 3 < BATCH)
            && changes.len() < 200
        {
            let data = data.as_ref().map(|data| key.seal(id, data));
            size += data.as_ref().map_or(1, String::len);
            changes.push(Change { id: id.clone(), base: *base, data });
            left.next();
        }
        let body = Request { since: outcome.since, changes: &changes, create: true };
        let body = serde_json::to_string(&body).expect("it can be written as JSON");
        let answer: Answer = match send("POST", &url, &token, &body)? {
            (200, text) => serde_json::from_str(&text).map_err(|_| Trouble::Unreadable)?,
            (403 | 507, _) => return Err(Trouble::Full),
            (status, _) => {
                log::warn!("sync: the relay answered with {status}");
                return Err(Trouble::NoAnswer);
            }
        };
        if answer.reset {
            return Ok(Outcome { reset: true, ..Outcome::default() });
        }
        outcome.since = answer.rev;
        let accepted = answer.accepted.contains_key(STATUS);
        for (id, rev) in answer.accepted {
            if id == STATUS {
                outcome.status_rev = rev;
            } else {
                outcome.accepted.insert(id, rev);
            }
        }
        let mut news = false;
        for record in answer.records {
            if record.id == STATUS {
                // From before this board forgot what it knew.
                outcome.status_rev = outcome.status_rev.max(record.rev);
                continue;
            }
            if outcome.accepted.get(&record.id) == Some(&record.rev) {
                continue;
            }
            news = true;
            let data = match &record.data {
                None => None,
                Some(data) => match key.open(&record.id, data) {
                    Some(opened) => Some(opened),
                    None => {
                        log::error!("sync: can't decrypt a record");
                        continue;
                    }
                },
            };
            outcome.arrived.push((record.id, record.rev, data));
        }
        if accepted {
            told = Some(telling);
        }
        // Once everything is here, the phones should know. What the board itself wrote
        // doesn't need that.
        let done = left.peek().is_none() && !answer.more;
        if done && !news && told.is_some() {
            return Ok(outcome);
        }
    }
    Err(Trouble::Unreadable)
}

fn message(trouble: Trouble) -> &'static str {
    match trouble {
        Trouble::NoWifi => "Couldn't connect to Wi-Fi. Close Scribble Board and check it on the Kindle.",
        Trouble::NoAnswer | Trouble::Unreadable => "The relay didn't answer. Try again later.",
        Trouble::NotSecure => "No secure connection. Check that the date on the Kindle is right.",
        Trouble::Full => "The relay has no room for another board.",
    }
}

fn millis(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64
}

/// When it looks again if nobody wakes it. Not at night.
fn next_look(now: SystemTime, every: u32) -> SystemTime {
    let mut next = now + Duration::from_secs(u64::from(every) * 60);
    while !HOURS.contains(&Local::new(next).hour()) {
        let into = Duration::from_secs(Local::new(next).minute() as u64 * 60);
        next = next + Duration::from_secs(3600) - into;
    }
    next
}

/// Black on white, with the margin that scanners want.
fn qr_code(text: &str) -> Image {
    let code = qrcodegen::QrCode::encode_text(text, qrcodegen::QrCodeEcc::Medium)
        .expect("the address is short enough");
    // Whole pixels, so that it is sharp.
    let scale = (CODE_SIDE / (code.size() + 8)).max(1);
    let side = (code.size() + 8) * scale;
    let mut buffer = SharedPixelBuffer::<Rgb8Pixel>::new(side as u32, side as u32);
    for (index, pixel) in buffer.make_mut_slice().iter_mut().enumerate() {
        let (x, y) = (index as i32 % side / scale - 4, index as i32 / side / scale - 4);
        let shade = if code.get_module(x, y) { 0 } else { 255 };
        *pixel = Rgb8Pixel::new(shade, shade, shade);
    }
    Image::from_rgb8(buffer)
}

/// At most this many pixels wide.
const CODE_SIDE: i32 = 1040;
