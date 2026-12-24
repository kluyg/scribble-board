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
    /// On the home screen, counted in reading order.
    fn tile(&self, index: usize) {
        let (width, height) = self.size();
        let (x, y) = if width > height {
            (404.0 * (index as f32 - 1.0), 0.0)
        } else {
            ([-200.0, 200.0][index % 2], [-200.0, 200.0][index / 2])
        };
        self.tap(width / 2.0 + x, height / 2.0 + y);
    }
    /// In Settings, below the title.
    fn time_format(&self, twelve_hour: bool) {
        self.tap(if twelve_hour { 600.0 } else { 200.0 }, 230.0);
    }
    /// Home or Close, in the bottom right corner.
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
    /// Counted in reading order.
    fn card(&self, index: usize, down: f32) {
        let (width, height) = self.size();
        let (columns, rows) = if width > height { (3, 2) } else { (2, 3) };
        let card_width = (width - 48.0 + 12.0) / columns as f32;
        let card_height = (height - 48.0 - 72.0 - 52.0 - 12.0) / rows as f32;
        self.tap(
            24.0 + card_width * (index % columns) as f32 + 60.0,
            24.0 + 72.0 + 12.0 + card_height * ((index / columns) as f32) + (card_height - 12.0) * down,
        );
    }
    fn open_card(&self, index: usize) {
        self.card(index, 0.4);
    }
    fn check_card(&self, index: usize) {
        self.card(index, 0.94);
    }
    fn draw_button(&self) {
        self.tap(self.size().0 - 24.0 - 300.0, 60.0);
    }
    fn type_button(&self) {
        self.tap(self.size().0 - 24.0 - 100.0, 60.0);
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
    let machine = Rc::new(FakeMachine::new(awake, time));
    let _clock = Clock::new(&app, panel.clone(), machine.clone(), settings.clone());
    // What a restart would find.
    let saved = || Store::open(&dir.0).unwrap();
    let texts = || -> Vec<String> {
        saved()
            .notes()
            .iter()
            .map(|note| match &note.content {
                Content::Typed { text } => text.clone(),
                Content::Drawn => "(drawing)".into(),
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
    let finger = Finger(&window);
    // The home screen leads to the apps and back.
    assert_eq!(app.get_screen(), Screen::Home);
    draw(&window, UPRIGHT, "home.png");
    for (width, height) in [(HEIGHT, WIDTH), (WIDTH, HEIGHT)] {
        turn(width, height);
        finger.tile(1);
        assert_eq!((app.get_screen(), machine.held.get()), (Screen::Clock, true));
        assert_eq!(app.get_clock_time(), "9:41");
        assert_eq!(app.get_clock_day(), "Thursday, 24 December");
        finger.last_button();
        assert_eq!((app.get_screen(), machine.held.get()), (Screen::Home, false));
        finger.tile(0);
        assert_eq!(app.get_screen(), Screen::Board);
        finger.last_button();
        assert_eq!(app.get_screen(), Screen::Home);

        finger.tile(2);
        assert_eq!((app.get_screen(), app.get_twelve_hour()), (Screen::Settings, false));
        finger.time_format(true);
        assert!(app.get_twelve_hour() && settings.twelve_hour());
        let name = if width > height { "settings-landscape.png" } else { "settings.png" };
        draw(&window, if width > height { SIDEWAYS } else { UPRIGHT }, name);
        finger.last_button();
        machine.time.set(time + Duration::from_secs(12 * 3600));
        finger.tile(1);
        assert_eq!((app.get_clock_time().as_str(), app.get_clock_half().as_str()), ("9:41", "PM"));
        // The widest.
        app.set_clock_time("12:08".into());
        let name = if width > height { "clock-12-landscape.png" } else { "clock-12.png" };
        draw(&window, if width > height { SIDEWAYS } else { UPRIGHT }, name);
        machine.time.set(time);
        finger.last_button();
        finger.tile(2);
        finger.time_format(false);
        assert!(!app.get_twelve_hour() && !settings.twelve_hour());
        finger.last_button();
        assert_eq!(app.get_screen(), Screen::Home);
    }
    finger.last_button();
    assert_eq!(app.get_confirm(), Confirm::Quit);
    draw(&window, UPRIGHT, "close.png");
    finger.answer(false);
    // The Kindle falling asleep in spite of the clock must not leave a wrong time up.
    finger.tile(1);
    app.invoke_power_changed(true);
    assert_eq!((app.get_screen(), machine.held.get()), (Screen::Home, false));
    draw(&window, UPRIGHT, "home-asleep.png");
    app.invoke_power_changed(false);
    finger.tile(1);
    // The widest and longest.
    app.set_clock_time("20:08".into());
    app.set_clock_day("Wednesday, 30 September".into());
    draw(&window, UPRIGHT, "clock.png");
    turn(HEIGHT, WIDTH);
    app.set_clock_resting(true);
    draw(&window, SIDEWAYS, "clock-landscape.png");
    app.set_clock_resting(false);
    finger.last_button();
    draw(&window, SIDEWAYS, "home-landscape.png");
    turn(WIDTH, HEIGHT);
    finger.tile(0);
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
    assert_eq!(texts(), ["(drawing)", "Hi \n12"]);

    // Check it off: it moves behind the others, and back.
    finger.check_card(0);
    assert_eq!(texts(), ["Hi \n12", "(drawing)"]);
    draw(&window, UPRIGHT, "checked.png");
    finger.check_card(1);
    assert_eq!(texts(), ["(drawing)", "Hi \n12"]);

    // Edit an existing note.
    finger.open_card(1);
    assert_eq!(app.get_draft(), "Hi \n12");
    finger.bottom_key(0.21); // 123
    finger.key(2, 0); // 3, at the end of the text
    finger.tap(width - 100.0, 50.0);
    assert_eq!(texts(), ["(drawing)", "Hi \n123"]);

    // Open the drawing again: the ink is back. Then delete it.
    finger.open_card(0);
    assert!(!panel.drawing().is_blank());
    finger.tool(5);
    finger.answer(true);
    assert_eq!((app.get_screen(), app.get_confirm()), (Screen::Board, Confirm::Nothing));
    assert_eq!(texts(), ["Hi \n123"]);

    // Falling asleep saves what is open and shows the board without buttons.
    finger.draw_button();
    heart(&mut panel.drawing.borrow_mut());
    let refreshes = panel.refreshes.get();
    app.invoke_power_changed(true);
    assert!(panel.asleep.get() && app.get_asleep() && panel.refreshes.get() > refreshes);
    assert_eq!(app.get_screen(), Screen::Board);
    assert_eq!(texts(), ["(drawing)", "Hi \n123"]);
    app.invoke_power_changed(false);
    assert!(!panel.asleep.get() && !app.get_asleep());

    // A save that fails keeps the note open instead of losing it.
    finger.type_button();
    finger.key(0, 0);
    let hidden = dir.0.with_extension("away");
    std::fs::rename(&dir.0, &hidden).unwrap();
    finger.tap(width - 100.0, 50.0);
    assert_eq!((app.get_screen(), app.get_draft().as_str()), (Screen::Typing, "Q"));
    assert!(app.get_problem().starts_with("Couldn't save"));
    draw(&window, UPRIGHT, "problem.png");
    std::fs::rename(&hidden, &dir.0).unwrap();
    board.sleep();
    assert_eq!(texts(), ["Q", "(drawing)", "Hi \n123"]);
    board.wake();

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
    store.add_drawn(&picture).unwrap();
    let old = store.add_typed("Return library books").unwrap();
    store.set_done(&old, true).unwrap();
    let board = Board::new(&app, panel.clone(), store, settings.clone());
    assert_eq!((app.get_pages(), app.get_cards().row_count()), (2, 6));
    draw(&window, UPRIGHT, "board.png");
    // The times on notes follow the setting.
    let date = || app.get_cards().row_data(0).unwrap().date;
    assert!(!date().ends_with('M'));
    settings.set_twelve_hour(true).unwrap();
    app.invoke_open_notes();
    assert!(date().ends_with(" AM") || date().ends_with(" PM"));
    draw(&window, UPRIGHT, "board-12.png");
    settings.set_twelve_hour(false).unwrap();
    app.invoke_open_notes();
    let (width, height) = finger.size();
    finger.tap(width / 2.0 + 120.0, height - 50.0); // More
    assert_eq!((app.get_page(), app.get_cards().row_count()), (1, 2));
    draw(&window, UPRIGHT, "board-page-2.png");
    board.sleep();
    assert_eq!(app.get_page(), 0);
    draw(&window, UPRIGHT, "board-asleep.png");
    board.wake();
    turn(HEIGHT, WIDTH);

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
}
