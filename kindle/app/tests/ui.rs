//! Draws the real interface at Scribe size and types on its keyboard, using
//! Slint's software renderer without a Kindle.

use std::rc::Rc;
use std::time::Duration;

use scribe_test::{AppWindow, connect_keyboard};
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, PlatformError, PointerEventButton, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, PhysicalSize, Rgb8Pixel};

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

fn draw(window: &MinimalSoftwareWindow, name: &str) -> Vec<Rgb8Pixel> {
    let mut pixels = vec![Rgb8Pixel::default(); (WIDTH * HEIGHT) as usize];
    window.request_redraw();
    window.draw_if_needed(|renderer| {
        renderer.render(&mut pixels, WIDTH as usize);
    });
    let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let file = std::fs::File::create(path).unwrap();
    let mut encoder = png::Encoder::new(file, WIDTH, HEIGHT);
    encoder.set_color(png::ColorType::Rgb);
    let bytes: Vec<u8> = pixels.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
    encoder.write_header().unwrap().write_image_data(&bytes).unwrap();
    pixels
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
    draw(&window, "empty.png");

    // Keyboard geometry, from ui/: 24-unit margins, 290 units tall, 4 rows.
    let (left, top, gap) = (48.0, HEIGHT as f32 - 48.0 - 580.0, 12.0);
    let row_pitch = (580.0 + gap) / 4.0;
    let column_pitch = (WIDTH as f32 - 96.0 + gap) / 10.0;
    let tap = |x: f32, y: f32| {
        let position = LogicalPosition::new(x, y);
        let button = PointerEventButton::Left;
        window.dispatch_event(WindowEvent::PointerPressed { position, button });
        window.dispatch_event(WindowEvent::PointerReleased { position, button });
    };
    let key = |column: usize, row: usize| {
        tap(
            left + column_pitch * (column as f32 + 0.5),
            top + row_pitch * (row as f32 + 0.5),
        )
    };
    let bottom = |x: f32| tap(x, HEIGHT as f32 - 48.0 - 60.0);

    bottom(100.0); // Shift
    key(5, 1); // H
    key(7, 0); // i
    assert_eq!(app.get_typed(), "Hi");
    bottom(900.0); // Space
    key(9, 0); // p
    bottom(1440.0); // Delete
    assert_eq!(app.get_typed(), "Hi ");
    bottom(1760.0); // Enter
    bottom(400.0); // 123
    key(0, 0); // 1
    assert_eq!(app.get_typed(), "Hi \n1");
    draw(&window, "typed.png");

    // The pen area must be large, and clear of the keyboard.
    let (x, y) = (app.get_ink_x(), app.get_ink_y());
    let (w, h) = (app.get_ink_width(), app.get_ink_height());
    println!("ink area: {x},{y} {w}x{h}");
    assert!(x > 0.0 && w > 1700.0 && h > 600.0 && y + h < top);
}
