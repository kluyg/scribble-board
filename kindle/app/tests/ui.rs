//! Draws the real interface at Scribe size and types on its keyboard, using
//! Slint's software renderer without a Kindle.

mod common;

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, UNIX_EPOCH};

use common::{FakeMachine, FakePanel, HEIGHT, TestPlatform, WIDTH, draw};
use scribble_board::board::{Board, Panel};
use scribble_board::clock::Clock;
use scribble_board::notes::{Content, DRAWING_SIDE, Store};
use scribble_board::settings::{self, Settings};
use scribble_board::testing::TempDir;
use scribble_board::{AppWindow, Confirm, Screen, connect_keyboard};
use slint::platform::software_renderer::{
    MinimalSoftwareWindow, RenderingRotation, RepaintBufferType,
};
use slint::platform::{PointerEventButton, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, Model, PhysicalSize};
use slint_backend_kindle::{Drawing, PenTool};

/// Draw a heart as wide as a child's pen stroke.
fn heart(drawing: &mut Drawing) {
    for step in 0..6000 {
        let t = step as f32 / 6000.0 * std::f32::consts::TAU;
        let x = 880.0 + 40.0 * 16.0 * t.sin().powi(3);
        let y = 820.0
            - 40.0 * (13.0 * t.cos() - 5.0 * (2.0 * t).cos() - 2.0 * (3.0 * t).cos() - (4.0 * t).cos());
        for dy in -5..=5 {
            for dx in -5..=5 {
                drawing.set((x as i32 + dx) as usize, (y as i32 + dy) as usize, true);
            }
        }
    }
}

/// Taps the screen. Positions are from ui/, in its units of 2 pixels.
struct Finger<'a>(&'a MinimalSoftwareWindow);

impl Finger<'_> {
    fn tap(&self, x: f32, y: f32) {
        let position = LogicalPosition::new(x * 2.0, y * 2.0);
        let button = PointerEventButton::Left;
        self.0.dispatch_event(WindowEvent::PointerPressed { position, button });
        self.0.dispatch_event(WindowEvent::PointerReleased { position, button });
        // As in the event loop, which runs these before it draws.
        slint::platform::update_timers_and_animations();
    }
    fn size(&self) -> (f32, f32) {
        let size = self.0.size();
        (size.width as f32 / 2.0, size.height as f32 / 2.0)
    }
    fn home_clock(&self) {
        let (width, height) = self.size();
        self.tap(if width > height { width - 200.0 } else { 200.0 }, 100.0);
    }
    fn home_big(&self) {
        self.tap(300.0, 500.0);
    }
    /// The small notes on the home screen, counted in reading order.
    fn home_small(&self, index: usize, check: bool) {
        let (width, height) = self.size();
        let (left, top, columns, row_height) = if width > height {
            (width * 2.0 / 3.0 + 12.0, 24.0 + 184.0 + 12.0, 2, 262.0)
        } else {
            (24.0, height - 24.0 - 52.0 - 12.0 - 240.0, 4, 240.0)
        };
        let pitch = (width - 24.0 - left + 12.0) / columns as f32;
        self.tap(
            left + pitch * (index % columns) as f32 + 40.0,
            top + (row_height + 12.0) * (index / columns) as f32
                + if check { row_height - 20.0 } else { 80.0 },
        );
    }
    fn home_all_notes(&self) {
        let (width, height) = self.size();
        self.tap(if width > height { width - 190.0 } else { width - 553.0 }, height - 50.0);
    }
    fn home_draw(&self) {
        let (width, height) = self.size();
        if width > height {
            self.tap(width - 343.0, height - 24.0 - 52.0 - 12.0 - 36.0);
        } else {
            self.tap(width - 411.0, height - 50.0);
        }
    }
    fn home_type(&self) {
        let (width, height) = self.size();
        if width > height {
            self.tap(width - 213.0, height - 24.0 - 52.0 - 12.0 - 36.0);
        } else {
            self.tap(width - 289.0, height - 50.0);
        }
    }
    /// The button in Settings that closes the app.
    fn close_app(&self) {
        self.tap(200.0, 620.0);
    }
    /// In Settings, below the title.
    fn time_format(&self, twelve_hour: bool) {
        self.tap(if twelve_hour { 600.0 } else { 200.0 }, 230.0);
    }
    /// Home, or Settings on the home screen, in the bottom right corner.
    fn last_button(&self) {
        let (width, height) = self.size();
        self.tap(width - 80.0, height - 50.0);
    }
    /// A key by column and row, or in the bottom row by a fraction of the width.
    fn key(&self, column: usize, row: usize) {
        let (width, height) = self.size();
        let keyboard = if width > height { 290.0 } else { 330.0 };
        let (row_pitch, column_pitch) = ((keyboard + 6.0) / 4.0, (width - 42.0) / 10.0);
        self.tap(
            24.0 + column_pitch * (column as f32 + 0.5),
            height - 24.0 - keyboard + row_pitch * (row as f32 + 0.5),
        );
    }
    fn bottom_key(&self, fraction: f32) {
        let (width, height) = self.size();
        self.tap(width * fraction, height - 24.0 - 30.0);
    }
    /// Where the part of the board next to or below the big note starts.
    fn side(&self) -> (f32, f32) {
        let (width, height) = self.size();
        if width > height {
            (width * 2.0 / 3.0 + 12.0, 24.0 + 72.0 + 12.0)
        } else {
            (24.0, height * 2.0 / 3.0 + 12.0)
        }
    }
    fn open_big(&self) {
        self.tap(300.0, 300.0);
    }
    fn check_big(&self) {
        let (width, height) = self.size();
        let bottom = if width > height { height - 24.0 } else { height * 2.0 / 3.0 };
        self.tap(60.0, bottom - 25.0);
    }
    /// The small notes, counted in reading order.
    fn small(&self, index: usize, down: f32) {
        let (width, height) = self.size();
        let (left, top) = self.side();
        let (columns, rows, below) =
            if width > height { (2, 3, 128.0) } else { (4, 1, 64.0) };
        let card_width = (width - 24.0 - left + 12.0) / columns as f32;
        let card_height = (height - 24.0 - below - top + 12.0) / rows as f32;
        self.tap(
            left + card_width * (index % columns) as f32 + 40.0,
            top + card_height * (index / columns) as f32 + (card_height - 12.0) * down,
        );
    }
    fn show_small(&self, index: usize) {
        self.small(index, 0.4);
    }
    fn check_small(&self, index: usize) {
        self.small(index, 0.94);
    }
    fn draw_button(&self) {
        let (width, height) = self.size();
        if width > height {
            self.tap(self.side().0 + 59.0, 60.0);
        } else {
            self.tap(width - 420.0, height - 50.0);
        }
    }
    fn type_button(&self) {
        let (width, height) = self.size();
        if width > height {
            self.tap(self.side().0 + 189.0, 60.0);
        } else {
            self.tap(width - 308.0, height - 50.0);
        }
    }
    /// More, for the next page of small notes.
    fn more_button(&self) {
        let (width, height) = self.size();
        if width > height {
            self.tap(width - 74.0, height - 114.0);
        } else {
            self.tap(404.0, height - 50.0);
        }
    }
    /// The buttons next to the canvas, in order.
    fn tool(&self, index: usize) {
        let (width, height) = self.size();
        if width > height {
            self.tap(100.0, 24.0 + (height - 48.0) / 8.0 * (index as f32 + 0.5));
        } else {
            let row_height = (height - 25.0 - 880.0 - 48.0) / 2.0;
            self.tap(
                24.0 + (width - 48.0) / 4.0 * ((index % 4) as f32 + 0.5),
                24.0 + row_height * ((index / 4) as f32 + 0.5),
            );
        }
    }
    fn answer(&self, yes: bool) {
        let (width, height) = self.size();
        self.tap(width / 2.0 + if yes { -100.0 } else { 100.0 }, height / 2.0 + 40.0);
    }
}

const UPRIGHT: RenderingRotation = RenderingRotation::NoRotation;
const SIDEWAYS: RenderingRotation = RenderingRotation::Rotate90;

/// One test, because Slint allows one platform per process.
#[test]
fn using_the_board() {
    let font = concat!(env!("CARGO_MANIFEST_DIR"), "/fonts/LiberationSans-Regular.ttf");
    // SAFETY: this is the only test in this binary; no other thread reads it.
    unsafe {
        std::env::set_var("SLINT_DEFAULT_FONT", font);
        std::env::set_var("TZ", "UTC0");
    }
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    let awake = Rc::new(Cell::new(Duration::ZERO));
    slint::platform::set_platform(Box::new(TestPlatform {
        window: window.clone(),
        now: awake.clone(),
    })).unwrap();
    let app = AppWindow::new().unwrap();
    connect_keyboard(&app);
    let dir = TempDir::new();
    let panel = Rc::new(FakePanel::new());
    let settings_dir = TempDir::new();
    let settings = Rc::new(Settings::open(&settings_dir.0.join("settings.json")));
    let board = Board::new(&app, panel.clone(), Store::open(&dir.0).unwrap(), settings.clone());
    settings::connect(&app, panel.clone(), settings.clone());
    // Thursday 24 December 2026, 9:41.
    let time = UNIX_EPOCH + Duration::from_secs(1_798_105_260);
    let machine = Rc::new(FakeMachine::new(awake.clone(), time));
    let clock = Clock::new(&app, panel.clone(), machine.clone(), settings.clone());
    // What a restart would find.
    let saved = || Store::open(&dir.0).unwrap();
    let texts = || -> Vec<String> {
        saved()
            .notes()
            .iter()
            .map(|note| match &note.content {
                Content::Typed { text } => text.clone(),
                Content::Drawn => "(drawing)".into(),
                Content::List { .. } => "(list)".into(),
            })
            .collect()
    };
    app.show().unwrap();
    let turn = |width, height| {
        window.set_size(PhysicalSize::new(width, height));
        slint::platform::update_timers_and_animations();
    };
    turn(WIDTH, HEIGHT);
    window.dispatch_event(WindowEvent::WindowActiveChanged(true));
    app.set_battery(43);
    clock.start();
    let finger = Finger(&window);
    // The home screen leads to the apps and back.
    assert_eq!(app.get_screen(), Screen::Home);
    draw(&window, UPRIGHT, "home-empty.png");
    for (width, height) in [(HEIGHT, WIDTH), (WIDTH, HEIGHT)] {
        turn(width, height);
        finger.home_clock();
        assert_eq!(app.get_screen(), Screen::Clock);
        assert_eq!(app.get_clock_time(), "9:41");
        assert_eq!(app.get_clock_weekday(), "Thursday");
        assert_eq!(app.get_clock_date(), "24 December");
        finger.last_button();
        assert_eq!(app.get_screen(), Screen::Home);
        finger.home_all_notes();
        assert_eq!(app.get_screen(), Screen::Board);
        finger.last_button();
        assert_eq!(app.get_screen(), Screen::Home);
        finger.home_draw();
        assert_eq!(app.get_screen(), Screen::Drawing);
        finger.tool(7);
        assert_eq!(app.get_screen(), Screen::Home);

        // The time follows the setting at once.
        machine.time.set(time + Duration::from_secs(12 * 3600));
        finger.last_button();
        assert_eq!((app.get_screen(), app.get_twelve_hour()), (Screen::Settings, false));
        finger.time_format(true);
        assert!(app.get_twelve_hour() && settings.twelve_hour());
        assert_eq!((app.get_clock_time().as_str(), app.get_clock_half().as_str()), ("9:41", "PM"));
        let name = if width > height { "settings-landscape.png" } else { "settings.png" };
        let rotation = if width > height { SIDEWAYS } else { UPRIGHT };
        draw(&window, rotation, name);
        finger.last_button();
        // The widest and longest.
        app.set_clock_time("12:08".into());
        app.set_clock_weekday("Wednesday".into());
        app.set_clock_date("30 September".into());
        let name = if width > height { "home-12-landscape.png" } else { "home-12.png" };
        draw(&window, rotation, name);
        finger.home_clock();
        let name = if width > height { "clock-12-landscape.png" } else { "clock-12.png" };
        draw(&window, rotation, name);
        machine.time.set(time);
        finger.last_button();
        finger.last_button();
        finger.time_format(false);
        assert!(!app.get_twelve_hour() && !settings.twelve_hour());
        assert_eq!((app.get_clock_time().as_str(), app.get_clock_half().as_str()), ("9:41", ""));
        finger.last_button();
        assert_eq!(app.get_screen(), Screen::Home);
    }
    finger.last_button();
    finger.close_app();
    assert_eq!(app.get_confirm(), Confirm::Quit);
    draw(&window, UPRIGHT, "close.png");
    finger.answer(false);
    finger.last_button();
    // The Kindle falling asleep in spite of the clock must not leave a wrong time up.
    finger.home_clock();
    app.invoke_power_changed(true);
    assert_eq!((app.get_screen(), machine.held.get()), (Screen::Board, false));
    app.invoke_power_changed(false);
    assert_eq!((app.get_screen(), machine.held.get()), (Screen::Home, true));
    finger.home_clock();
    app.set_clock_time("20:08".into());
    app.set_clock_weekday("Wednesday".into());
    app.set_clock_date("30 September".into());
    draw(&window, UPRIGHT, "clock.png");
    turn(HEIGHT, WIDTH);
    app.set_clock_resting(true);
    draw(&window, SIDEWAYS, "clock-landscape.png");
    app.set_clock_resting(false);
    finger.last_button();
    draw(&window, SIDEWAYS, "home-empty-landscape.png");
    turn(WIDTH, HEIGHT);
    app.invoke_update_clock();
    finger.home_all_notes();
    draw(&window, UPRIGHT, "empty.png");

    // Type a note. A new one starts with a capital.
    finger.type_button();
    assert_eq!(app.get_screen(), Screen::Typing);
    draw(&window, UPRIGHT, "typing-new.png");
    finger.key(5, 1); // H
    finger.key(7, 0); // i
    assert_eq!(app.get_draft(), "Hi");
    finger.bottom_key(0.5); // Space
    finger.key(9, 0); // p
    finger.bottom_key(0.77); // Delete
    finger.bottom_key(0.95); // Enter
    finger.bottom_key(0.21); // 123
    finger.key(0, 0); // 1
    assert_eq!(app.get_draft(), "Hi \n1");
    // Turning keeps the text, and the keyboard goes on where it was.
    turn(HEIGHT, WIDTH);
    finger.key(1, 0); // 2
    assert_eq!(app.get_draft(), "Hi \n12");
    draw(&window, SIDEWAYS, "typing-landscape.png");
    turn(WIDTH, HEIGHT);
    draw(&window, UPRIGHT, "typing.png");
    let (width, _) = finger.size();
    finger.tap(width - 100.0, 50.0); // Done
    assert_eq!(app.get_screen(), Screen::Board);
    assert_eq!(texts(), ["Hi \n12"]);

    // An empty note leaves nothing behind.
    finger.type_button();
    finger.tap(width - 100.0, 50.0);
    finger.draw_button();
    assert_eq!(app.get_screen(), Screen::Drawing);
    finger.tool(7);
    assert_eq!((app.get_screen(), saved().notes().len()), (Screen::Board, 1));

    // Draw a note, and check the tools and that the canvas is on the screen.
    finger.draw_button();
    let on_screen = |corner: Option<(f32, f32)>| {
        let ((x, y), size) = (corner.unwrap(), window.size());
        let side = DRAWING_SIDE as f32;
        x >= 0.0 && y >= 0.0 && x + side <= size.width as f32 && y + side <= size.height as f32
    };
    assert!(on_screen(panel.corner.get()));
    finger.tool(1);
    assert_eq!(panel.tool.get(), PenTool::Marker);
    finger.tool(2);
    assert_eq!(panel.tool.get(), PenTool::Eraser);
    finger.tool(0);
    assert_eq!(panel.tool.get(), PenTool::Pen);
    finger.tool(3);
    assert_eq!(panel.undone.get(), 1);
    heart(&mut panel.drawing.borrow_mut());
    draw(&window, UPRIGHT, "drawing.png");
    turn(HEIGHT, WIDTH);
    assert!(on_screen(panel.corner.get()));
    draw(&window, SIDEWAYS, "drawing-landscape.png");
    // A question must not be covered by ink.
    finger.tool(5);
    assert_eq!((app.get_confirm(), panel.corner.get()), (Confirm::DeleteNote, None));
    finger.answer(false);
    assert!(on_screen(panel.corner.get()));
    finger.tool(7);
    turn(WIDTH, HEIGHT);
    assert_eq!(panel.corner.get(), None);
    // A turn makes the cards again, but only once, although several sizes change.
    let cards = app.get_cards();
    app.invoke_layout_changed();
    assert!(app.get_cards() == cards);
    turn(HEIGHT, WIDTH);
    assert!(app.get_cards() != cards);
    turn(WIDTH, HEIGHT);
    assert_eq!(texts(), ["(drawing)", "Hi \n12"]);

    // Check it off: it moves behind the others, and back.
    // The big note stays the big one.
    let drawing = saved().notes()[0].id.clone();
    finger.check_big();
    assert_eq!(texts(), ["Hi \n12", "(drawing)"]);
    draw(&window, UPRIGHT, "checked.png");
    assert_eq!(app.get_big_card().id, drawing);
    finger.check_big();
    assert_eq!(texts(), ["(drawing)", "Hi \n12"]);
    // A small one can be checked off without opening it.
    finger.check_small(0);
    assert!(saved().notes()[1].done && app.get_big_card().id == drawing);
    finger.check_small(0);
    assert!(!saved().notes()[1].done);

    // A tap on a small note makes it the big one, and a tap on that edits it. Leaving
    // the notes doesn't change which one is big.
    finger.show_small(0);
    assert_eq!((app.get_screen(), app.get_big_card().text.as_str()), (Screen::Board, "Hi \n12"));
    assert_eq!(app.get_cards().row_data(0).unwrap().id, drawing);
    assert_eq!(saved().last_opened().unwrap().id, app.get_big_card().id.as_str());
    finger.last_button();
    finger.home_all_notes();
    assert_eq!(app.get_big_card().text, "Hi \n12");
    finger.open_big();
    assert_eq!(app.get_draft(), "Hi \n12");
    finger.bottom_key(0.21); // 123
    finger.key(2, 0); // 3, at the end of the text
    finger.tap(width - 100.0, 50.0);
    assert_eq!(texts(), ["(drawing)", "Hi \n123"]);

    // Open the drawing again: the ink is back. Then delete it.
    finger.show_small(0);
    finger.open_big();
    assert!(!panel.drawing().is_blank());
    finger.tool(5);
    finger.answer(true);
    assert_eq!((app.get_screen(), app.get_confirm()), (Screen::Board, Confirm::Nothing));
    assert_eq!(texts(), ["Hi \n123"]);
    assert_eq!((app.get_big_card().text.as_str(), app.get_cards().row_count()), ("Hi \n123", 0));
    draw(&window, UPRIGHT, "one-note.png");

    // Falling asleep saves what is open and shows the board without buttons.
    finger.draw_button();
    heart(&mut panel.drawing.borrow_mut());
    let refreshes = panel.refreshes.get();
    app.invoke_power_changed(true);
    assert!(panel.asleep.get() && app.get_asleep() && panel.refreshes.get() > refreshes);
    assert_eq!(app.get_screen(), Screen::Board);
    assert_eq!(texts(), ["(drawing)", "Hi \n123"]);
    assert!(app.get_big_card().drawn, "a new note is the big one");
    app.invoke_power_changed(false);
    assert!(!panel.asleep.get() && !app.get_asleep());
    assert_eq!(app.get_screen(), Screen::Home);

    // If the message about waking up never comes, the power button still wakes it. The
    // press that put it to sleep, and letting go of it, don't.
    board.power_button(true);
    app.invoke_power_changed(true);
    board.power_button(false);
    awake.set(awake.get() + Duration::from_secs(5));
    slint::platform::update_timers_and_animations();
    assert!(app.get_asleep());
    board.power_button(true);
    awake.set(awake.get() + Duration::from_secs(2));
    slint::platform::update_timers_and_animations();
    assert!(app.get_asleep(), "the Kindle gets time to say so itself");
    awake.set(awake.get() + Duration::from_secs(2));
    slint::platform::update_timers_and_animations();
    assert!(!panel.asleep.get() && !app.get_asleep());
    finger.home_all_notes();

    // A save that fails keeps the note open instead of losing it.
    finger.type_button();
    finger.key(0, 0);
    let hidden = dir.0.with_extension("away");
    std::fs::rename(&dir.0, &hidden).unwrap();
    finger.tap(width - 100.0, 50.0);
    assert_eq!((app.get_screen(), app.get_draft().as_str()), (Screen::Typing, "Q"));
    assert!(app.get_problem().starts_with("Couldn't save"));
    draw(&window, UPRIGHT, "problem.png");
    // The message leaves Done free, and goes away when tapped.
    finger.tap(width - 100.0, 50.0);
    assert!(app.get_problem().starts_with("Couldn't save"));
    finger.tap(300.0, 840.0);
    assert_eq!((app.get_screen(), app.get_problem().as_str()), (Screen::Typing, ""));
    finger.tap(width - 100.0, 50.0);
    std::fs::rename(&hidden, &dir.0).unwrap();
    board.sleep();
    assert_eq!(texts(), ["Q", "(drawing)", "Hi \n123"]);
    board.wake();
    assert_eq!(app.get_screen(), Screen::Home);

    // After a while without a touch, what is open is saved and the home screen is back.
    let count = saved().notes().len();
    let press = || {
        awake.set(awake.get() + Duration::from_secs(3));
        clock.power_button(true);
    };
    finger.home_type();
    assert_eq!(app.get_screen(), Screen::Typing);
    finger.key(0, 0);
    app.set_confirm(Confirm::DeleteNote);
    press();
    assert!(clock.is_resting() && panel.asleep.get());
    assert_eq!((app.get_screen(), app.get_confirm()), (Screen::Home, Confirm::Nothing));
    assert_eq!((saved().notes().len(), app.get_big_card().text.as_str()), (count + 1, "Q"));
    press();
    assert!(!clock.is_resting() && !panel.asleep.get());
    // The Clock app stays open.
    finger.home_clock();
    press();
    assert_eq!(app.get_screen(), Screen::Clock);
    press();
    finger.last_button();
    // If saving fails, the note stays open for the next try.
    finger.home_type();
    finger.key(1, 0);
    std::fs::rename(&dir.0, &hidden).unwrap();
    press();
    assert_eq!((app.get_screen(), app.get_draft().as_str()), (Screen::Typing, "W"));
    draw(&window, UPRIGHT, "problem-resting.png");
    app.set_screen(Screen::Drawing);
    draw(&window, UPRIGHT, "problem-resting-drawing.png");
    app.set_screen(Screen::Typing);
    std::fs::rename(&hidden, &dir.0).unwrap();
    press();
    press();
    assert_eq!((app.get_screen(), app.get_big_card().text.as_str()), (Screen::Home, "W"));
    assert_eq!(app.get_problem(), "");
    press();

    // A note started on the home screen leads back there, also when it is deleted.
    finger.home_draw();
    heart(&mut panel.drawing.borrow_mut());
    finger.tool(7);
    assert_eq!((app.get_screen(), app.get_big_card().drawn), (Screen::Home, true));
    finger.home_type();
    finger.tap(100.0, 50.0);
    finger.answer(true);
    assert_eq!(app.get_screen(), Screen::Home);
    // A tap on a note opens it in Notes, as the big one.
    let small = app.get_cards().row_data(1).unwrap().id;
    finger.home_small(1, false);
    assert_eq!((app.get_screen(), app.get_big_card().id), (Screen::Board, small.clone()));
    finger.last_button();
    finger.home_big();
    assert_eq!((app.get_screen(), app.get_big_card().id), (Screen::Board, small));
    finger.last_button();

    // A full board.
    let mut store = saved();
    for note in store.notes().to_vec() {
        store.delete(&note.id).unwrap();
    }
    for text in [
        "Call the plumber about the kitchen tap",
        "Batteries, light bulbs, dishwasher tablets, printer paper, stamps, bin bags, \
         oat milk, cat food, foil, sponges, birthday candles, wrapping paper and tape",
        "Water the plants",
    ] {
        store.add_typed(text).unwrap();
    }
    let mut picture = Drawing::new(DRAWING_SIDE);
    heart(&mut picture);
    let old = store.add_drawn(&picture).unwrap();
    store.set_done(&old, true).unwrap();
    for text in ["Dentist Tuesday 15:30", "Milk\nEggs\nBread"] {
        store.add_typed(text).unwrap();
    }
    let big = store.add_drawn(&picture).unwrap();
    store.set_last_opened(&big).unwrap();
    let old = store.add_typed("Return library books").unwrap();
    store.set_done(&old, true).unwrap();
    let board = Board::new(&app, panel.clone(), store, settings.clone());
    for (width, height, rotation, end) in
        [(HEIGHT, WIDTH, SIDEWAYS, "-landscape.png"), (WIDTH, HEIGHT, UPRIGHT, ".png")]
    {
        turn(width, height);
        assert_eq!((app.get_screen(), app.get_cards().row_count()), (Screen::Home, 4));
        draw(&window, rotation, &format!("home{end}"));
        // The last one can be checked off here too.
        let last = app.get_cards().row_data(3).unwrap().id;
        let done = || saved().get(&last).unwrap().done;
        finger.home_small(3, true);
        assert!(done());
        app.invoke_toggle_done(last.clone());
        assert!(!done());
        press();
        draw(&window, rotation, &format!("home-resting{end}"));
        app.set_battery(15);
        draw(&window, rotation, &format!("home-resting-low{end}"));
        press();
        app.set_problem("Couldn't save this: No space left on device (os error 28)".into());
        draw(&window, rotation, &format!("home-problem{end}"));
        app.set_problem("".into());
        app.set_battery(43);
    }
    finger.home_all_notes();
    assert_eq!((app.get_pages(), app.get_cards().row_count()), (2, 4));
    draw(&window, UPRIGHT, "board.png");
    // The times on notes follow the setting.
    let date = || app.get_big_card().date;
    assert!(!date().ends_with('M'));
    settings.set_twelve_hour(true).unwrap();
    app.invoke_open_notes();
    assert!(date().ends_with(" AM") || date().ends_with(" PM"));
    draw(&window, UPRIGHT, "board-12.png");
    settings.set_twelve_hour(false).unwrap();
    app.invoke_open_notes();
    finger.more_button();
    assert_eq!((app.get_page(), app.get_cards().row_count()), (1, 3));
    draw(&window, UPRIGHT, "board-page-2.png");
    board.sleep();
    assert_eq!((app.get_page(), app.get_big_card().id.as_str()), (0, big.as_str()));
    // Without the clock looking after sleeping, the notes stay up.
    assert_eq!(app.get_screen(), Screen::Board);
    draw(&window, UPRIGHT, "board-asleep.png");
    turn(HEIGHT, WIDTH);
    draw(&window, SIDEWAYS, "board-asleep-landscape.png");
    board.wake();
    finger.home_all_notes();
    // Landscape has room for more small notes.
    assert_eq!((app.get_pages(), app.get_cards().row_count()), (2, 6));
    finger.more_button();
    assert_eq!((app.get_page(), app.get_cards().row_count()), (1, 1));
    app.invoke_open_notes();
    let long = (0..6).find(|&n| {
        app.get_cards().row_data(n).unwrap().text.starts_with("Batteries")
    });
    finger.show_small(long.unwrap());
    assert!(app.get_big_card().text.starts_with("Batteries"));
    draw(&window, SIDEWAYS, "board-text-landscape.png");
    turn(WIDTH, HEIGHT);
    app.set_problem("Couldn't save this note: No space left on device (os error 28)".into());
    draw(&window, UPRIGHT, "board-text.png");
    turn(HEIGHT, WIDTH);
    draw(&window, SIDEWAYS, "board-problem-landscape.png");
    app.set_problem("".into());
    let drawn = (0..6).find(|&n| app.get_cards().row_data(n).unwrap().id == big.as_str());
    finger.show_small(drawn.unwrap());
    assert_eq!(app.get_big_card().id, big);

    // Slint must turn the picture the way the Kindle backend expects.
    let one_side = draw(&window, SIDEWAYS, "board-landscape.png");
    let other_side = draw(&window, RenderingRotation::Rotate270, "board-landscape-270.png");
    let differing = one_side.iter().zip(&other_side).filter(|(a, b)| a != b).count();
    println!("pixels that differ between the two landscapes: {differing}");
    assert!(differing < one_side.len() / 50);

    // Long notes scroll to where the typing is.
    finger.type_button();
    app.set_draft("".into());
    for _ in 0..25 {
        finger.key(3, 0);
        finger.bottom_key(0.95);
    }
    draw(&window, SIDEWAYS, "typing-long.png");

    // Up and Down turn its pages, without moving the cursor.
    let swipe = |from: f32, to: f32| {
        let at = |y: f32| LogicalPosition::new(300.0, y * 2.0);
        let button = PointerEventButton::Left;
        window.dispatch_event(WindowEvent::PointerPressed { position: at(from), button });
        for step in 1..=10 {
            let position = at(from + (to - from) * step as f32 / 10.0);
            window.dispatch_event(WindowEvent::PointerMoved { position });
        }
        window.dispatch_event(WindowEvent::PointerReleased { position: at(to), button });
        slint::platform::update_timers_and_animations();
    };
    let up = || finger.tap(finger.size().0 / 2.0 - 90.0, 50.0);
    let down = || finger.tap(finger.size().0 / 2.0 + 50.0, 50.0);
    // The line that a tap near the top or the bottom of the paper leads to.
    let line_at = |y: f32| {
        let before = app.get_draft();
        finger.tap(150.0, y);
        finger.bottom_key(0.5);
        let after = app.get_draft();
        let common = before.bytes().zip(after.bytes()).take_while(|(a, b)| a == b).count();
        finger.bottom_key(0.77);
        assert_eq!(app.get_draft(), before);
        before[..common].matches('\n').count()
    };
    let lines: Vec<String> = (0..60).map(|n| format!("Line {n}")).collect();
    for (width, height, rotation, name) in [
        (HEIGHT, WIDTH, SIDEWAYS, "typing-pages-landscape.png"),
        (WIDTH, HEIGHT, UPRIGHT, "typing-pages.png"),
    ] {
        turn(width, height);
        app.set_draft(lines.join("\n").into());
        for _ in 0..6 {
            up();
        }
        assert_eq!(line_at(130.0), 0);
        down();
        draw(&window, rotation, name);
        let second = line_at(130.0);
        assert!(second > 5 && second < 20, "{second}");
        for _ in 0..6 {
            down();
        }
        let bottom = finger.size().1 - if width > height { 290.0 } else { 330.0 } - 24.0 - 14.0;
        assert_eq!(line_at(bottom - 40.0), 59);
        // A swipe must not make the next key replace what it went over.
        swipe(bottom - 40.0, 150.0);
        finger.key(3, 0);
        assert_eq!(app.get_draft().len(), lines.join("\n").len() + 1);
        finger.tap(150.0, 300.0);
        finger.tap(150.0, 300.0);
        finger.bottom_key(0.77);
        assert_eq!(app.get_draft().len(), lines.join("\n").len());
    }
    // Problems while drawing leave the buttons free.
    app.set_draft("".into());
    app.invoke_finish();
    app.invoke_new_drawn();
    for (width, height, rotation, name) in [
        (HEIGHT, WIDTH, SIDEWAYS, "drawing-problem-landscape.png"),
        (WIDTH, HEIGHT, UPRIGHT, "drawing-problem.png"),
    ] {
        turn(width, height);
        app.set_problem("Couldn't save this note: No space left on device (os error 28)".into());
        draw(&window, rotation, name);
        finger.tool(6);
        assert_eq!((app.get_screen(), app.get_problem().as_str()), (Screen::Drawing, ""));
    }
}
