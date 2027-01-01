//! Lists, on the real interface at Scribe size, without a Kindle.

mod common;

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use common::{FakePanel, HEIGHT, TestPlatform, WIDTH, draw};
use scribble_board::board::Board;
use scribble_board::notes::{Content, Item, Store};
use scribble_board::settings::Settings;
use scribble_board::testing::TempDir;
use scribble_board::{AppWindow, Screen, connect_keyboard};
use slint::platform::software_renderer::{
    MinimalSoftwareWindow, RenderingRotation, RepaintBufferType,
};
use slint::platform::{PointerEventButton, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, Model, PhysicalSize};

const UPRIGHT: RenderingRotation = RenderingRotation::NoRotation;
const SIDEWAYS: RenderingRotation = RenderingRotation::Rotate90;

/// One test, because Slint allows one platform per process.
#[test]
fn using_lists() {
    let font = concat!(env!("CARGO_MANIFEST_DIR"), "/fonts/LiberationSans-Regular.ttf");
    // SAFETY: this is the only test in this binary; no other thread reads it.
    unsafe {
        std::env::set_var("SLINT_DEFAULT_FONT", font);
        std::env::set_var("TZ", "UTC0");
    }
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform {
        window: window.clone(),
        now: Rc::new(Cell::new(Duration::ZERO)),
    }))
    .unwrap();
    let app = AppWindow::new().unwrap();
    connect_keyboard(&app);
    let (dir, settings_dir) = (TempDir::new(), TempDir::new());
    let panel = Rc::new(FakePanel::new());
    let settings = Rc::new(Settings::open(&settings_dir.0.join("settings.json")));
    let mut store = Store::open(&dir.0).unwrap();
    store.add_typed("Call the plumber about the kitchen tap").unwrap();
    store.add_typed("Dentist Tuesday 15:30").unwrap();
    let board = Board::new(&app, panel.clone(), store, settings);
    app.show().unwrap();
    let turn = |width, height| {
        window.set_size(PhysicalSize::new(width, height));
        slint::platform::update_timers_and_animations();
    };
    turn(WIDTH, HEIGHT);
    window.dispatch_event(WindowEvent::WindowActiveChanged(true));
    app.set_battery(43);
    app.set_clock_time("9:41".into());
    app.set_clock_weekday("Thursday".into());
    app.set_clock_date("24 December".into());

    // In the interface's units of 2 pixels.
    let size = || (window.size().width as f32 / 2.0, window.size().height as f32 / 2.0);
    let tap = |x: f32, y: f32| {
        let position = LogicalPosition::new(x * 2.0, y * 2.0);
        let button = PointerEventButton::Left;
        window.dispatch_event(WindowEvent::PointerPressed { position, button });
        window.dispatch_event(WindowEvent::PointerReleased { position, button });
        slint::platform::update_timers_and_animations();
    };
    let wide = || size().0 > size().1;
    let home = || app.get_screen() == Screen::Home;
    // The top and the bottom of the big note.
    let big = || match (wide(), home()) {
        (true, _) => (24.0, size().1 - 24.0),
        (false, true) => (24.0 + 190.0 + 12.0, size().1 - 24.0 - 52.0 - 24.0 - 240.0),
        (false, false) => (24.0, size().1 * 2.0 / 3.0),
    };
    let row = |index: usize, height: f32| tap(400.0, big().0 + 12.0 + height * (index as f32 + 0.5));
    let add = || tap(24.0 + 215.0, big().1 - 38.0);
    let clear = || tap(24.0 + 409.0, big().1 - 38.0);
    let up = || tap(24.0 + app_big_width(size()) / 2.0 - 125.0, big().1 - 76.0 - 26.0);
    let down = || tap(24.0 + app_big_width(size()) / 2.0 + 125.0, big().1 - 76.0 - 26.0);
    let done = || tap(size().0 - 100.0, 50.0);
    let key = |column: usize, row: usize| {
        let keyboard = if wide() { 290.0 } else { 330.0 };
        tap(
            24.0 + (size().0 - 42.0) / 10.0 * (column as f32 + 0.5),
            size().1 - 24.0 - keyboard + (keyboard + 6.0) / 4.0 * (row as f32 + 0.5),
        );
    };
    let enter = || tap(size().0 * 0.95, size().1 - 54.0);
    // What a restart would find, with a + for checked.
    let saved = |id: &str| -> Vec<String> {
        match &Store::open(&dir.0).unwrap().get(id).unwrap().content {
            Content::List { items } => items
                .iter()
                .map(|item| format!("{}{}", if item.done { "+" } else { "" }, item.text))
                .collect(),
            other => panic!("{other:?}"),
        }
    };

    // An empty list leaves nothing behind.
    let count = Store::open(&dir.0).unwrap().notes().len();
    tap(size().0 - 167.0, size().1 - 50.0); // List
    assert_eq!(app.get_screen(), Screen::Typing);
    draw(&window, UPRIGHT, "list-typing-new.png");
    done();
    assert_eq!((home(), Store::open(&dir.0).unwrap().notes().len()), (true, count));

    // Every item starts with a capital.
    tap(size().0 - 167.0, size().1 - 50.0);
    for column in [6, 7, 8] {
        key(column, 0);
        key(column, 0);
        enter();
    }
    assert_eq!(app.get_draft(), "Uu\nIi\nOo\n");
    done();
    assert!(home() && app.get_big_card().list);
    let id = app.get_big_card().id;
    assert_eq!(saved(&id), ["Uu", "Ii", "Oo"]);

    // A tap checks an item off, on the home screen too, and draws only its row again.
    // The first one also brings up the button to clear it.
    row(1, 84.0);
    // How many rows of pixels are drawn, when the rest is still there.
    let redrawn = || {
        let drawn = Cell::new(0);
        let mut pixels = vec![slint::Rgb8Pixel::default(); (WIDTH * HEIGHT) as usize];
        window.draw_if_needed(|renderer| {
            renderer.set_repaint_buffer_type(RepaintBufferType::ReusedBuffer);
            let region = renderer.render(&mut pixels, WIDTH as usize);
            drawn.set(region.bounding_box_size().height);
        });
        drawn.get()
    };
    redrawn();
    for _ in 0..2 {
        row(2, 84.0);
        let drawn = redrawn();
        assert!((1..=84 * 2 + 2).contains(&drawn), "{drawn} rows of pixels");
    }
    window.request_redraw();
    window.draw_if_needed(|renderer| {
        renderer.set_repaint_buffer_type(RepaintBufferType::NewBuffer);
    });
    assert_eq!(saved(&id), ["Uu", "+Ii", "Oo"]);
    assert!(home() && !app.get_big_card().done);

    // Below the items a tap opens the note, and there it edits it.
    tap(400.0, big().0 + 12.0 + 84.0 * 4.0);
    assert_eq!(app.get_screen(), Screen::Board);
    row(0, 84.0);
    assert_eq!(saved(&id), ["+Uu", "+Ii", "Oo"]);
    tap(400.0, big().0 + 12.0 + 84.0 * 4.0);
    assert_eq!((app.get_screen(), app.get_draft().as_str()), (Screen::Typing, "Uu\nIi\nOo"));
    done();
    assert_eq!(saved(&id), ["+Uu", "+Ii", "Oo"]);

    // Add goes on below the last item, and what is checked stays so.
    add();
    assert_eq!(app.get_draft(), "Uu\nIi\nOo\n");
    key(9, 0);
    done();
    assert_eq!(saved(&id), ["+Uu", "+Ii", "Oo", "P"]);
    // Going to sleep saves it too.
    add();
    key(9, 0);
    app.invoke_put_away();
    assert_eq!((home(), saved(&id).len(), app.get_list_page()), (true, 5, 0));

    // Clearing takes off only what is checked.
    clear();
    assert_eq!(saved(&id), ["Oo", "P", "P"]);
    // Without anything checked there is no button.
    clear();
    assert!(!app.get_any_checked() && home());
    for index in 0..3 {
        row(index, 84.0);
    }
    clear();
    assert!(saved(&id).is_empty() && app.get_big_card().list);
    draw(&window, UPRIGHT, "list-empty.png");
    // The empty list stays, for the next time.
    add();
    assert_eq!(app.get_draft(), "");
    done();
    assert!(saved(&id).is_empty());
    add();
    key(0, 0);
    done();
    assert_eq!(saved(&id), ["Q"]);

    // A failed save changes nothing, and says so.
    let hidden = dir.0.with_extension("away");
    std::fs::rename(&dir.0, &hidden).unwrap();
    row(0, 84.0);
    std::fs::rename(&hidden, &dir.0).unwrap();
    assert!(app.get_problem().starts_with("Couldn't save") && !app.get_any_checked());
    assert!(!app.get_big_items().row_data(0).unwrap().done);
    app.set_problem("".into());

    // Tapping the note's own box still checks off the whole note.
    tap(60.0, big().1 - 38.0);
    assert!(app.get_big_card().done);
    draw(&window, UPRIGHT, "list-done.png");
    tap(60.0, big().1 - 38.0);

    // On a small note each item has one line, also one that is wider than the note in
    // the largest size.
    for (items, lines) in [
        ("Plums\nCucumber\nStrawberries\nBlueberries", 4),
        ("Milk\nLight bulbs for the hallway and for the lamp next to the sofa\nEggs", 3),
    ] {
        let mut store = Store::open(&dir.0).unwrap();
        let other = store.notes().iter().find(|note| note.id != id.as_str()).unwrap().id.clone();
        let items = items.lines().map(|text| Item { text: text.into(), done: false }).collect();
        store.set_items(&id, items).unwrap();
        store.set_last_opened(&other).unwrap();
        let settings = Settings::open(&settings_dir.0.join("x"));
        let _board = Board::new(&app, panel.clone(), store, Rc::new(settings));
        app.invoke_open_notes();
        assert_eq!(app.get_cards().row_data(0).unwrap().id, id);
        let pixels = draw(&window, UPRIGHT, &format!("list-small-lines-{lines}.png"));
        // Inside the first small note, above its box.
        let (left, top) = (24 * 2 + 8, HEIGHT as usize * 2 / 3 + 12 * 2 + 8);
        let inked = |y: usize| {
            pixels[y * WIDTH as usize + left..][..380].iter().any(|pixel| pixel.r < 128)
        };
        let starts = (top..top + 480).filter(|&y| inked(y) && !inked(y - 1)).count();
        assert_eq!(starts, lines);
    }

    // All sizes, in all places.
    let names = "Milk\nEggs\nBread\nOat milk\nCat food\nDishwasher tablets\nLight bulbs for the \
                 hallway, the small screw-in kind, and two for the lamp next to the sofa\nFoil\n\
                 Stamps\nBin bags\nSponges\nBirthday candles\nWrapping paper\nTape\nBatteries\n\
                 Printer paper\nCoffee\nApples\nRice\nSoap";
    for count in [5, 9, 20] {
        let items: Vec<Item> = names
            .lines()
            .take(count)
            .enumerate()
            .map(|(n, text)| Item { text: text.into(), done: n % 4 == 1 })
            .collect();
        let mut store = Store::open(&dir.0).unwrap();
        let other = store.notes().iter().find(|note| note.id != id.as_str()).unwrap().id.clone();
        store.set_items(&id, items.clone()).unwrap();
        store.set_last_opened(&id).unwrap();
        let board = Board::new(&app, panel.clone(), store, Rc::new(Settings::open(&settings_dir.0.join("x"))));
        for (width, height, rotation, end) in
            [(HEIGHT, WIDTH, SIDEWAYS, "-landscape.png"), (WIDTH, HEIGHT, UPRIGHT, ".png")]
        {
            turn(width, height);
            app.invoke_go_home();
            draw(&window, rotation, &format!("list-home-{count}{end}"));
            if count == 20 {
                // Turn to the end, past which there is nothing, and check off the last one.
                down();
                down();
                down();
                assert!(home());
                let page = draw(&window, rotation, &format!("list-home-end{end}"));
                app.set_list_page(99);
                assert!(page == draw(&window, rotation, "list-home-end-again.png"));
                // Resting goes back to the first page, without buttons.
                app.invoke_put_away();
                assert_eq!(app.get_list_page(), 0);
                app.set_clock_resting(true);
                draw(&window, rotation, &format!("list-resting{end}"));
                app.set_clock_resting(false);
            }
            app.invoke_open_notes();
            draw(&window, rotation, &format!("list-board-{count}{end}"));
            if count == 20 {
                down();
                // The first row of the second page.
                let per_page = ((big().1 - big().0 - 76.0 - 12.0 - 60.0) / 56.0).floor() as usize;
                let before = app.get_big_items().row_data(per_page).unwrap().done;
                row(0, 56.0);
                assert_eq!(app.get_big_items().row_data(per_page).unwrap().done, !before);
                row(0, 56.0);
                up();
                row(0, 56.0);
                assert!(app.get_big_items().row_data(0).unwrap().done);
                row(0, 56.0);
                // After adding, the new item is in view.
                add();
                draw(&window, rotation, &format!("list-typing{end}"));
                done();
                assert!(app.get_list_page() > 0);
            }
            // As a small note it says what is left.
            app.invoke_show_big(other.as_str().into());
            assert!(!app.get_big_card().list && app.get_list_page() == 0);
            let small = app.get_cards().iter().find(|card| card.id == id).unwrap();
            assert!(small.text.starts_with("\u{2022} Milk\n\u{2022} Bread"), "{}", small.text);
            draw(&window, rotation, &format!("list-small-{count}{end}"));
            app.invoke_show_big(id.clone());
        }
        drop(board);
    }
    drop(board);
}

fn app_big_width((width, height): (f32, f32)) -> f32 {
    if width > height { width * 2.0 / 3.0 - 24.0 } else { width - 48.0 }
}
