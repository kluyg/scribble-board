//! Draws the real interface at Scribe size and types on its keyboard, using
//! Slint's software renderer without a Kindle.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use scribe_test::{AppWindow, connect_keyboard};
use slint::platform::software_renderer::{
    MinimalSoftwareWindow, RenderingRotation, RepaintBufferType,
};
use slint::platform::{Platform, PlatformError, PointerEventButton, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, PhysicalSize, Rgb8Pixel};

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

/// Taps keys by position. Keyboard geometry is from ui/: 24-unit margins, 4 rows.
struct Keys<'a> {
    window: &'a MinimalSoftwareWindow,
    width: f32,
    height: f32,
    keyboard: f32,
}

impl Keys<'_> {
    fn tap(&self, x: f32, y: f32) {
        let position = LogicalPosition::new(x, y);
        let button = PointerEventButton::Left;
        self.window.dispatch_event(WindowEvent::PointerPressed { position, button });
        self.window.dispatch_event(WindowEvent::PointerReleased { position, button });
    }
    fn top(&self) -> f32 {
        self.height - 48.0 - self.keyboard
    }
    fn key(&self, column: usize, row: usize) {
        let (row_pitch, column_pitch) = ((self.keyboard + 12.0) / 4.0, (self.width - 84.0) / 10.0);
        self.tap(
            48.0 + column_pitch * (column as f32 + 0.5),
            self.top() + row_pitch * (row as f32 + 0.5),
        )
    }
    /// A key in the bottom row, `x` being a fraction of the screen's width.
    fn bottom(&self, x: f32) {
        self.tap(self.width * x, self.height - 48.0 - 60.0)
    }
}

#[test]
fn typing_with_taps_and_ink_area() {
    let font = concat!(env!("CARGO_MANIFEST_DIR"), "/fonts/LiberationSans-Regular.ttf");
    // SAFETY: this is the only test in this binary; no other thread reads it.
    unsafe { std::env::set_var("SLINT_DEFAULT_FONT", font) };
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform(window.clone()))).unwrap();
    let app = AppWindow::new().unwrap();
    connect_keyboard(&app);
    app.show().unwrap();
    window.set_size(PhysicalSize::new(WIDTH, HEIGHT));
    window.dispatch_event(WindowEvent::WindowActiveChanged(true));
    let layouts = Rc::new(Cell::new(0));
    app.on_layout_changed({
        let layouts = layouts.clone();
        move || layouts.set(layouts.get() + 1)
    });
    draw(&window, RenderingRotation::NoRotation, "empty.png");

    let keys = Keys { window: &window, width: 1860.0, height: 2480.0, keyboard: 580.0 };
    keys.bottom(0.05); // Shift
    keys.key(5, 1); // H
    keys.key(7, 0); // i
    assert_eq!(app.get_typed(), "Hi");
    keys.bottom(0.5); // Space
    keys.key(9, 0); // p
    keys.bottom(0.77); // Delete
    assert_eq!(app.get_typed(), "Hi ");
    keys.bottom(0.95); // Enter
    keys.bottom(0.21); // 123
    keys.key(0, 0); // 1
    assert_eq!(app.get_typed(), "Hi \n1");
    draw(&window, RenderingRotation::NoRotation, "typed.png");

    // The pen area must be large, and clear of the keyboard.
    let ink = |app: &AppWindow| {
        let (x, y) = (app.get_ink_x(), app.get_ink_y());
        let (w, h) = (app.get_ink_width(), app.get_ink_height());
        println!("ink area: {x},{y} {w}x{h}");
        (x, y, w, h)
    };
    let (x, y, w, h) = ink(&app);
    assert!(x > 0.0 && w > 1700.0 && h > 600.0 && y + h < keys.top());

    // Landscape: the text stays, the keyboard still works and the app hears
    // about the new drawing area.
    slint::platform::update_timers_and_animations();
    let before = layouts.get();
    window.set_size(PhysicalSize::new(HEIGHT, WIDTH));
    slint::platform::update_timers_and_animations();
    assert!(layouts.get() > before);
    let keys = Keys { window: &window, width: 2480.0, height: 1860.0, keyboard: 500.0 };
    keys.key(1, 0); // 2
    assert_eq!(app.get_typed(), "Hi \n12");
    let (x, y, w, h) = ink(&app);
    assert!(x > 0.0 && w > 1200.0 && h > 700.0 && x + w < 2480.0 && y + h < keys.top());

    // Slint must turn the picture the way the Kindle backend expects.
    let upright = draw(&window, RenderingRotation::Rotate90, "landscape.png");
    let other_side = draw(&window, RenderingRotation::Rotate270, "landscape-270.png");
    let differing = upright.iter().zip(&other_side).filter(|(a, b)| a != b).count();
    println!("pixels that differ between the two landscapes: {differing}");
    assert!(differing < upright.len() / 100);
}
