//! Shares notes with a phone, with stand-ins for the Kindle and the relay.
//!
//! With `SCRIBBLE_RELAY` set to the address of a running relay, such as the one of
//! `npx wrangler dev`, that is used instead of the stand-in.

mod common;

use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use common::{FakeMachine, FakePanel, HEIGHT, TestPlatform, WIDTH, draw};
use scribble_board::board::Board;
use scribble_board::clock::Clock;
use scribble_board::notes::{Content, DRAWING_SIDE, Item, Store};
use scribble_board::post::Key;
use scribble_board::settings::{self, Settings};
use scribble_board::sync::{Phones, Relay, Sender};
use scribble_board::testing::TempDir;
use scribble_board::weather::Trouble;
use scribble_board::{AppWindow, Confirm, Screen};
use serde_json::{Value, json};
use slint::platform::software_renderer::{MinimalSoftwareWindow, RenderingRotation, RepaintBufferType};
use slint::platform::{duration_until_next_timer_update, update_timers_and_animations};
use slint::{ComponentHandle, Model, PhysicalSize};
use slint_backend_kindle::Drawing;

/// Thursday 24 December 2026, 9:41.
const START: u64 = 1_798_105_260;

#[derive(Default)]
struct State {
    boards: BTreeMap<String, BTreeMap<String, (u64, Option<String>)>>,
    online: usize,
    trouble: Option<Trouble>,
}

#[derive(Default)]
struct FakeRelay(Mutex<State>);

fn answer(state: &mut State, method: &str, url: &str, token: &str, body: &str) -> (u16, String) {
    if let Ok(relay) = std::env::var("SCRIBBLE_RELAY") {
        let request = ureq::http::Request::builder()
            .method(method)
            .uri(url.replace("https://relay.example", &relay))
            .header("authorization", format!("Bearer {token}"))
            .body(body.to_owned())
            .unwrap();
        let agent: ureq::Agent =
            ureq::Agent::config_builder().http_status_as_error(false).build().into();
        let mut answer = agent.run(request).unwrap();
        return (answer.status().as_u16(), answer.body_mut().read_to_string().unwrap());
    }
    if method == "DELETE" {
        assert!(url.ends_with("/v1/board"));
        state.boards.remove(token);
        return (200, "{}".into());
    }
    assert!(url.ends_with("/v1/sync"));
    let body: Value = serde_json::from_str(body).unwrap();
    if !state.boards.contains_key(token) {
        if body["create"] != true {
            return (404, "{}".into());
        }
        state.boards.insert(token.into(), BTreeMap::new());
    }
    let records = state.boards.get_mut(token).unwrap();
    let mut rev = records.values().map(|(rev, _)| *rev).max().unwrap_or(0);
    let since = body["since"].as_u64().unwrap();
    if since > rev {
        return (200, r#"{"reset":true}"#.into());
    }
    let mut accepted = BTreeMap::new();
    for change in body["changes"].as_array().unwrap() {
        let id = change["id"].as_str().unwrap();
        if records.get(id).map_or(0, |(rev, _)| *rev) == change["base"].as_u64().unwrap() {
            rev += 1;
            records.insert(id.into(), (rev, change["data"].as_str().map(Into::into)));
            accepted.insert(id.to_owned(), rev);
        }
    }
    let news: Vec<Value> = records
        .iter()
        .filter(|(id, (rev, _))| *rev > since && accepted.get(*id) != Some(rev))
        .map(|(id, (rev, data))| json!({"id": id, "rev": rev, "data": data}))
        .collect();
    (200, json!({"rev": rev, "accepted": accepted, "records": news, "more": false}).to_string())
}

impl Relay for FakeRelay {
    fn online(&self, work: &mut dyn FnMut(&Sender) -> Result<(), Trouble>) -> Result<(), Trouble> {
        let mut state = self.0.lock().unwrap();
        state.online += 1;
        if let Some(trouble) = state.trouble {
            return Err(trouble);
        }
        let state = std::cell::RefCell::new(&mut *state);
        work(&|method, url, token, body| Ok(answer(&mut state.borrow_mut(), method, url, token, body)))
    }
    fn updates_blocked(&self) -> bool {
        true
    }
}

/// Knows everything that is at the relay.
struct Phone {
    relay: Arc<FakeRelay>,
    key: Key,
}

impl Phone {
    fn send(&self, changes: Value) -> Value {
        let body = json!({"since": 0, "changes": changes}).to_string();
        let mut state = self.relay.0.lock().unwrap();
        let (status, text) =
            answer(&mut state, "POST", "https://relay.example/v1/sync", &self.key.token(), &body);
        if status == 200 { serde_json::from_str(&text).unwrap() } else { json!({"status": status}) }
    }
    /// The revision, and what it says unless it was deleted.
    fn read(&self, id: &str) -> Option<(u64, Option<Value>)> {
        self.send(json!([]))["records"].as_array()?.iter().find(|r| r["id"] == id).map(|record| {
            let data = record["data"].as_str();
            let data = data.map(|data| self.key.open(id, data).unwrap());
            (record["rev"].as_u64().unwrap(), data.map(|data| serde_json::from_slice(&data).unwrap()))
        })
    }
    fn write(&self, id: &str, data: Option<Value>) {
        let base = self.read(id).map_or(0, |(rev, _)| rev);
        let data = data.map(|data| self.key.seal(id, data.to_string().as_bytes()));
        let answer = self.send(json!([{"id": id, "base": base, "data": data}]));
        assert!(answer["accepted"][id].is_u64(), "{answer}");
    }
}

struct Kindle {
    clock: Rc<Clock>,
    machine: Rc<FakeMachine>,
    relay: Arc<FakeRelay>,
}

impl Kindle {
    fn online(&self) -> usize {
        self.relay.0.lock().unwrap().online
    }
    fn run(&self, time: Duration) {
        let end = self.machine.time.get() + time;
        while self.machine.time.get() < end {
            if let Some(delay) = self.machine.suspend.take() {
                self.machine.time.set(self.machine.time.get() + delay);
                self.clock.resumed(true);
            }
            let wait = duration_until_next_timer_update().unwrap();
            let wait = wait.clamp(Duration::from_millis(1), Duration::from_millis(500));
            self.machine.awake.set(self.machine.awake.get() + wait);
            self.machine.time.set(self.machine.time.get() + wait);
            update_timers_and_animations();
            if wait <= Duration::from_millis(300) {
                // The thread may be working.
                let real = std::env::var_os("SCRIBBLE_RELAY").is_some();
                std::thread::sleep(Duration::from_millis(if real { 25 } else { 5 }));
            }
        }
    }
    fn touch(&self) {
        // It was asleep, and the button ended that.
        self.machine.suspend.take();
        self.clock.wake();
        self.clock.wake();
        self.machine.touched.set(self.machine.awake.get());
    }
}

/// One test, because Slint allows one platform per process.
#[test]
fn shares_notes_with_a_phone() {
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
    let dir = TempDir::new();
    let panel = Rc::new(FakePanel::new());
    let settings = Rc::new(Settings::open(&dir.0.join("settings.json")));
    let mut store = Store::open(&dir.0.join("notes")).unwrap();
    let item = |text: &str, done| Item { text: text.into(), done };
    let plants = store.add_typed("Water the plants").unwrap();
    let list = store.add_list(vec![item("Milk", false), item("Eggs", false)]).unwrap();
    let mut heart = Drawing::new(DRAWING_SIDE);
    for n in 200..1500 {
        for thick in 0..20 {
            heart.set(n, n + thick, true);
        }
    }
    let drawn = store.add_drawn(&heart).unwrap();
    store.set_last_opened(&drawn).unwrap();
    let board = Board::new(&app, panel.clone(), store, settings.clone());
    settings::connect(&app, panel.clone(), settings.clone());
    let machine =
        Rc::new(FakeMachine::new(awake.clone(), UNIX_EPOCH + Duration::from_secs(START)));
    let clock = Clock::new(&app, panel.clone(), machine.clone(), settings.clone());
    let relay = Arc::new(FakeRelay::default());
    let path = dir.0.join("sync.json");
    let start = |address: &str| {
        let phones = Phones::new(
            &app, panel.clone(), machine.clone(), settings.clone(), board.clone(), relay.clone(),
            address, path.clone(),
        );
        clock.set_errand(move || phones.tick());
    };
    start("");
    app.show().unwrap();
    let turn = |wide: bool| {
        let (width, height) = if wide { (HEIGHT, WIDTH) } else { (WIDTH, HEIGHT) };
        window.set_size(PhysicalSize::new(width, height));
        update_timers_and_animations();
    };
    turn(false);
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
    app.set_battery(43);
    clock.start();
    let kindle = Kindle { clock: clock.clone(), machine: machine.clone(), relay: relay.clone() };
    let minutes = |n: u64| Duration::from_secs(n * 60);
    let seconds = Duration::from_secs;
    let items = |id: &str| match board.with_store(|store| store.get(id).unwrap().content.clone()) {
        Content::List { items } => items,
        other => panic!("{other:?}"),
    };
    let millis = |time: SystemTime| time.duration_since(UNIX_EPOCH).unwrap().as_millis() as u64;

    // Without a relay there is nothing to turn on, and nobody goes online before that.
    app.invoke_open_phones();
    assert!(!app.get_phones_ready());
    pictures("phones-none");
    start("https://relay.example/\n");
    app.invoke_open_phones();
    assert!(app.get_phones_ready() && !app.get_phones_on());
    pictures("phones-off");
    kindle.run(minutes(90));
    assert_eq!(kindle.online(), 0);

    // The code only appears once it works.
    kindle.touch();
    app.invoke_open_phones();
    relay.0.lock().unwrap().trouble = Some(Trouble::NoWifi);
    app.invoke_new_code();
    assert!(app.get_phones_on() && !app.get_phones_shown());
    kindle.run(seconds(2));
    assert!(app.get_phones_status().contains("Wi-Fi") && !app.get_phones_shown(), "{} {} {:?}", app.get_phones_status(), kindle.online(), machine.time.get());
    pictures("phones-trouble");
    relay.0.lock().unwrap().trouble = None;
    app.invoke_new_code();
    kindle.run(seconds(2));
    assert!(app.get_phones_shown(), "{}", app.get_phones_status());
    assert!(app.get_phones_code().size().width > 600);
    pictures("phones-code");
    app.invoke_open_settings();
    pictures("settings-phones");

    let key = || -> Key {
        let saved: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        serde_json::from_value(saved["key"].clone()).unwrap()
    };
    let phone = Phone { relay: relay.clone(), key: key() };
    let (_, sent) = phone.read(&drawn).unwrap();
    let sent = sent.unwrap();
    assert_eq!((&sent["kind"], &sent["from"]), (&json!("drawn"), &json!("board")));
    let picture = sent["png"].as_str().unwrap().to_owned();
    assert_eq!(phone.read(&plants).unwrap().1.unwrap()["text"], "Water the plants");
    let status = || phone.read("status").unwrap().1.unwrap();
    assert_eq!((&status()["battery"], &status()["big"], &status()["every"]), (&json!(43), &json!(drawn), &json!(30)));

    // Nothing new, so it looks every half hour during the day, and says when.
    kindle.run(minutes(10));
    assert!(clock.is_resting());
    let online = kindle.online();
    kindle.run(minutes(180));
    assert!((5..=7).contains(&(kindle.online() - online)), "{}", kindle.online() - online);
    let next = status()["next"].as_u64().unwrap();
    assert!(next > millis(machine.time.get()) && next < millis(machine.time.get()) + 31 * 60_000);

    // The phone writes a note, draws one, changes the list and has a wish. Waking the board
    // gets all of that soon.
    let now = || millis(machine.time.get());
    let typed = |id: &str, text: &str| json!({
        "id": id, "created": now(), "updated": now(), "done": false,
        "kind": "typed", "text": text, "from": "phone",
    });
    phone.write("1798120000000-ab12", Some(typed("1798120000000-ab12", "Back at 6:30, please start the rice")));
    let mut copy = sent.clone();
    (copy["id"], copy["from"]) = (json!("1798120000001-cd34"), json!("phone"));
    phone.write("1798120000001-cd34", Some(copy));
    let phone_list = |items: Value| json!({
        "id": list, "created": 1, "updated": now(), "done": false,
        "kind": "list", "items": items, "from": "phone",
    });
    phone.write(&list, Some(phone_list(json!([
        {"text": "Milk", "done": true}, {"text": "Eggs", "done": false}, {"text": "Bread", "done": false},
    ]))));
    // The real relay refuses this one.
    if std::env::var_os("SCRIBBLE_RELAY").is_none() {
        phone.write("../../evil", Some(typed("../../evil", "x")));
    }
    phone.write("wishes", Some(json!({"big": "1798120000000-ab12", "big_at": now(), "every": 60, "every_at": now()})));
    let refreshes = panel.refreshes.get();
    kindle.touch();
    kindle.run(seconds(5));
    assert_eq!(app.get_big_card().text, "Back at 6:30, please start the rice");
    assert!(app.get_big_card().fresh && panel.refreshes.get() > refreshes);
    assert_eq!(items(&list), [item("Milk", true), item("Eggs", false), item("Bread", false)]);
    board.with_store(|store| {
        assert_eq!(store.drawing("1798120000001-cd34").unwrap(), heart);
        assert!(store.get("../../evil").is_none());
    });
    assert_eq!(app.get_cards().iter().filter(|card| card.fresh).count(), 1);
    pictures("home-from-phone");
    // The board says that it has them.
    let (wishes, _) = phone.read("wishes").unwrap();
    assert!(status()["through"].as_u64().unwrap() >= wishes);
    assert_eq!((&status()["big"], &status()["every"]), (&json!("1798120000000-ab12"), &json!(60)));
    // Once it was touched, it isn't new any more. The wish isn't followed again either.
    app.invoke_open_notes_at(drawn.as_str().into());
    app.invoke_open_notes_at("1798120000000-ab12".into());
    assert!(!app.get_big_card().fresh);
    app.invoke_show_big(drawn.as_str().into());

    // A change here goes out with the next look, or at once when it goes to rest.
    app.invoke_toggle_item(list.as_str().into(), 1);
    kindle.run(seconds(30));
    assert!(!clock.is_resting());
    assert_eq!(phone.read(&list).unwrap().1.unwrap()["items"][1]["done"], true);
    kindle.run(minutes(4));
    assert!(clock.is_resting());
    kindle.touch();
    kindle.run(seconds(5));
    app.invoke_toggle_done(plants.as_str().into());
    let online = kindle.online();
    clock.power_button(true);
    kindle.run(seconds(10));
    assert!(clock.is_resting());
    assert_eq!(kindle.online(), online + 1);
    assert_eq!(phone.read(&plants).unwrap().1.unwrap()["done"], true);
    assert_eq!(phone.read(&list).unwrap().1.unwrap()["items"][1], json!({"text": "Eggs", "done": true}));
    assert_eq!((app.get_big_card().id.as_str(), &status()["big"]), (drawn.as_str(), &json!(drawn)));
    // Every hour now, as the phone wished.
    assert_eq!(status()["every"], 60);
    let online = kindle.online();
    kindle.run(minutes(180));
    assert!((2..=4).contains(&(kindle.online() - online)));

    // Both change the list. Here it is found out later, and both changes stay.
    kindle.touch();
    kindle.run(seconds(5));
    app.invoke_clear_checked(list.as_str().into());
    phone.write(&list, Some(phone_list(json!([
        {"text": "Milk", "done": true}, {"text": "Eggs", "done": true},
        {"text": "Bread", "done": true}, {"text": "Tea", "done": false},
    ]))));
    kindle.run(minutes(4));
    let both = [item("Bread", true), item("Tea", false)];
    assert_eq!(items(&list), both);
    let (_, there) = phone.read(&list).unwrap();
    assert_eq!(there.as_ref().unwrap()["items"], serde_json::to_value(&both).unwrap());
    assert_eq!(there.unwrap()["from"], "board");

    // While someone keeps the board awake, notes come soon, without waking it again.
    kindle.touch();
    kindle.run(seconds(10));
    for text in ["Tea", "Honey"] {
        phone.write("1798120000003-ab78", Some(typed("1798120000003-ab78", text)));
        machine.touched.set(awake.get());
        let online = kindle.online();
        kindle.run(seconds(30));
        assert!(!clock.is_resting());
        let there = board.with_store(|store| store.get("1798120000003-ab78").cloned());
        assert!(matches!(there.unwrap().content, Content::Typed { text: here } if here == text));
        assert!((1..=2).contains(&(kindle.online() - online)));
    }
    // Without Wi-Fi it doesn't keep trying.
    relay.0.lock().unwrap().trouble = Some(Trouble::NoWifi);
    machine.touched.set(awake.get());
    let online = kindle.online();
    kindle.run(seconds(55));
    assert!(!clock.is_resting() && kindle.online() == online + 1);
    relay.0.lock().unwrap().trouble = None;
    phone.write("1798120000003-ab78", None);

    // While someone is drawing, nothing arrives.
    kindle.touch();
    kindle.run(seconds(5));
    app.invoke_new_drawn();
    phone.write("1798120000002-ef56", Some(typed("1798120000002-ef56", "Later")));
    for _ in 0..40 {
        kindle.machine.touched.set(awake.get());
        kindle.run(minutes(2));
    }
    assert!(board.with_store(|store| store.get("1798120000002-ef56").is_none()));
    app.invoke_finish();
    kindle.run(minutes(1));
    assert!(board.with_store(|store| store.get("1798120000002-ef56").is_some()));

    // Deleted there, and deleted here. But a note that was changed meanwhile stays.
    phone.write("1798120000002-ef56", None);
    board.with_store(|store| {
        store.delete("1798120000001-cd34").unwrap();
        store.set_text(&plants, "Water the plants twice").unwrap();
    });
    phone.write(&plants, None);
    kindle.run(minutes(90));
    board.with_store(|store| {
        assert!(store.get("1798120000002-ef56").is_none());
        assert!(store.get(&plants).is_some());
    });
    assert!(phone.read("1798120000001-cd34").unwrap().1.is_none());
    assert_eq!(phone.read(&plants).unwrap().1.unwrap()["text"], "Water the plants twice");

    // It stays quiet when nothing happens: no echo of what came or went.
    let (rev, _) = phone.read(&plants).unwrap();
    let list_rev = phone.read(&list).unwrap().0;
    start("https://relay.example");
    kindle.run(minutes(180));
    assert_eq!((phone.read(&plants).unwrap().0, phone.read(&list).unwrap().0), (rev, list_rev));
    assert_eq!(phone.read(&drawn).unwrap().1.unwrap()["png"], picture);

    // The relay forgot everything, and gets it again.
    if std::env::var_os("SCRIBBLE_RELAY").is_none() {
        relay.0.lock().unwrap().boards.clear();
        kindle.touch();
        kindle.run(seconds(10));
        assert_eq!(phone.read(&plants).unwrap().1.unwrap()["text"], "Water the plants twice");
        assert_eq!(phone.read(&drawn).unwrap().1.unwrap()["png"], picture);
    }

    // A new code shuts the phone out, after a question.
    kindle.touch();
    app.invoke_open_phones();
    app.set_confirm(Confirm::NewCode);
    pictures("phones-confirm");
    app.set_confirm(Confirm::Nothing);
    app.invoke_new_code();
    kindle.run(seconds(3));
    assert!(app.get_phones_shown());
    assert_eq!(phone.send(json!([]))["status"], 404);
    let other = Phone { relay: relay.clone(), key: key() };
    assert_ne!(other.key, phone.key);
    assert!(other.read(&plants).is_some());

    // Turned off, nothing is left at the relay and nothing goes online.
    app.invoke_turn_off_phones();
    kindle.run(seconds(3));
    assert!(!app.get_phones_on() && app.get_screen() == Screen::Phones);
    assert_eq!(other.send(json!([]))["status"], 404);
    let online = kindle.online();
    kindle.run(minutes(300));
    assert_eq!(kindle.online(), online);
    assert!(board.with_store(|store| store.get(&plants).is_some()), "the notes stay");
}
