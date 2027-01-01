//! A stand-in for the Kindle. Not every test uses all of it.
#![allow(dead_code)]

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime};

use scribble_board::board::Panel;
use scribble_board::clock::Machine;
use scribble_board::notes::DRAWING_SIDE;
use slint::platform::software_renderer::{
    MinimalSoftwareWindow, RenderingRotation,
};
use slint::platform::{Platform, PlatformError, WindowAdapter};
use slint::Rgb8Pixel;
use slint_backend_kindle::{Drawing, PenTool};

/// The panel is portrait. Landscape is drawn turned, as on the Kindle.
pub const WIDTH: u32 = 1860;
pub const HEIGHT: u32 = 2480;

/// `now` is moved by the test.
pub struct TestPlatform {
    pub window: Rc<MinimalSoftwareWindow>,
    pub now: Rc<Cell<Duration>>,
}

impl Platform for TestPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.window.clone())
    }
    fn duration_since_start(&self) -> Duration {
        self.now.get()
    }
    fn cursor_flash_cycle(&self) -> Duration {
        Duration::ZERO
    }
}

/// Draw to the panel with this rotation and return the picture as the app sees
/// it, `width` pixels wide.
pub fn draw(window: &MinimalSoftwareWindow, rotation: RenderingRotation, name: &str) -> Vec<Rgb8Pixel> {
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
pub struct FakePanel {
    pub drawing: RefCell<Drawing>,
    pub corner: Cell<Option<(f32, f32)>>,
    pub tool: Cell<PenTool>,
    pub undone: Cell<u32>,
    pub refreshes: Cell<u32>,
    pub asleep: Cell<bool>,
}

impl FakePanel {
    pub fn new() -> Self {
        Self {
            drawing: RefCell::new(Drawing::new(0)),
            corner: Cell::new(None),
            tool: Cell::new(PenTool::Pen),
            undone: Cell::new(0),
            refreshes: Cell::new(0),
            asleep: Cell::new(false),
        }
    }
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

pub struct FakeMachine {
    /// Time awake, shared with Slint's timers.
    pub awake: Rc<Cell<Duration>>,
    pub start: Instant,
    pub time: Cell<SystemTime>,
    pub touched: Cell<Duration>,
    pub held: Cell<bool>,
    pub can_hold: Cell<bool>,
    pub dimmed: Cell<bool>,
    pub hears: Cell<bool>,
    pub plugged_in: Cell<bool>,
    /// Asked for, but not done yet.
    pub suspend: Cell<Option<Duration>>,
}

impl FakeMachine {
    pub fn new(awake: Rc<Cell<Duration>>, time: SystemTime) -> Self {
        Self {
            awake,
            start: Instant::now(),
            time: Cell::new(time),
            touched: Cell::default(),
            held: Cell::new(false),
            can_hold: Cell::new(true),
            dimmed: Cell::new(false),
            hears: Cell::new(true),
            plugged_in: Cell::new(false),
            suspend: Cell::new(None),
        }
    }
}

impl Machine for FakeMachine {
    fn now(&self) -> SystemTime {
        self.time.get()
    }
    fn uptime(&self) -> Instant {
        self.start + self.awake.get()
    }
    fn idle_time(&self) -> Duration {
        self.awake.get() - self.touched.get()
    }
    fn hold(&self, on: bool) -> bool {
        self.held.set(on && self.can_hold.get());
        self.can_hold.get()
    }
    fn dim(&self, on: bool) {
        self.dimmed.set(on);
    }
    fn suspend(&self, delay: Duration) {
        self.suspend.set(Some(delay));
    }
    fn hears_power_button(&self) -> bool {
        self.hears.get()
    }
    fn battery(&self) -> Option<u8> {
        Some(43)
    }
    fn plugged_in(&self) -> bool {
        self.plugged_in.get()
    }
}
