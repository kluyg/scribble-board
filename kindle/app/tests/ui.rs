//! Draws the real interface at Scribe size and types on its keyboard, using
//! Slint's software renderer without a Kindle.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use scribble_board::board::{Board, Panel};
use scribble_board::notes::{Content, DRAWING_SIDE, Store};
use scribble_board::testing::TempDir;
use scribble_board::{AppWindow, Confirm, Screen, connect_keyboard};
use slint::platform::software_renderer::{
    MinimalSoftwareWindow, RenderingRotation, RepaintBufferType,
};
use slint::platform::{Platform, PlatformError, PointerEventButton, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, Model, PhysicalSize, Rgb8Pixel};
use slint_backend_kindle::{Drawing, PenTool};

/// The panel is portrait. Landscape is drawn turned, as on the Kindle.
const WIDTH: u32 = 1860;
const HEIGHT: u32 = 2480;

struct TestPlatform(Rc<MinimalSoftwareWindow>);

impl Platform for TestPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.0.clone())
    }
    fn cursor_flash_cycle(&self) -> Duration {
        Duration::ZERO
    }
}

/// Draw to the panel with this rotation and return the picture as the app sees
/// it, `width` pixels wide.
fn draw(window: &MinimalSoftwareWindow, rotation: RenderingRotation, name: &str) -> Vec<Rgb8Pixel> {
    let (panel_width, panel_height) = (WIDTH as usize, HEIGHT as usize);
    let mut panel = vec![Rgb8Pixel::default(); panel_width * panel_height];
    window.request_redraw();
    window.draw_if_needed(|renderer| {
        renderer.set_rendering_rotation(rotation);
        renderer.render(&mut panel, panel_width);
    });
    let size = window.size();
    let (width, height) = (size.width as usize, size.height as usize);
    let mut pixels = Vec::with_capacity(panel.len());
    for y in 0..height {
        for x in 0..width {
            // Where the Kindle backend expects each of the app's pixels.
            let (px, py) = match rotation {
                RenderingRotation::Rotate90 => (panel_width - 1 - y, x),
                RenderingRotation::Rotate180 => (panel_width - 1 - x, panel_height - 1 - y),
                RenderingRotation::Rotate270 => (y, panel_height - 1 - x),
                _ => (x, y),
            };
            pixels.push(panel[py * panel_width + px]);
        }
    }
    let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let file = std::fs::File::create(path).unwrap();
    let mut encoder = png::Encoder::new(file, size.width, size.height);
    encoder.set_color(png::ColorType::Rgb);
    let bytes: Vec<u8> = pixels.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
    encoder.write_header().unwrap().write_image_data(&bytes).unwrap();
    pixels
}

/// Stands in for the Kindle's pen and screen.
struct FakePanel {
    drawing: RefCell<Drawing>,
    corner: Cell<Option<(f32, f32)>>,
    tool: Cell<PenTool>,
    undone: Cell<u32>,
    refreshes: Cell<u32>,
    asleep: Cell<bool>,
}

impl Panel for FakePanel {
    fn load(&self, drawing: Drawing) {
        *self.drawing.borrow_mut() = drawing;
    }
    fn drawing(&self) -> Drawing {
        self.drawing.borrow().clone()
    }
    fn place(&self, corner: Option<(f32, f32)>) {
        self.corner.set(corner);
    }
    fn set_tool(&self, tool: PenTool) {
        self.tool.set(tool);
    }
    fn undo(&self) {
        self.undone.set(self.undone.get() + 1);
    }
    fn clear(&self) {
        *self.drawing.borrow_mut() = Drawing::new(DRAWING_SIDE);
    }
    fn refresh(&self) {
        self.refreshes.set(self.refreshes.get() + 1);
    }
    fn set_asleep(&self, asleep: bool) {
        self.asleep.set(asleep);
    }
}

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
    slint::platform::set_platform(Box::new(TestPlatform(window.clone()))).unwrap();
    let app = AppWindow::new().unwrap();
    connect_keyboard(&app);
    let dir = TempDir::new();
    let panel = Rc::new(FakePanel {
        drawing: RefCell::new(Drawing::new(0)),
        corner: Cell::new(None),
        tool: Cell::new(PenTool::Pen),
        undone: Cell::new(0),
        refreshes: Cell::new(0),
        asleep: Cell::new(false),
    });
    let board = Board::new(&app, panel.clone(), Store::open(&dir.0).unwrap());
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
    let board = Board::new(&app, panel.clone(), store);
    assert_eq!((app.get_pages(), app.get_cards().row_count()), (2, 6));
    draw(&window, UPRIGHT, "board.png");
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
