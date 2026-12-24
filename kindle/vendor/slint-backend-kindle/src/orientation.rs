//! Which way up the Kindle is held.
//!
//! Touch and pen positions are fixed to the glass, so they have to be turned
//! whenever the Kindle is held another way up. The picture is different: the
//! Kindle's own interface has already turned the screen before the app starts,
//! and only turns after that are left to us. A log from a Scribe held upside
//! down confirmed this: the picture was upright without any turn by the app.
//!
//! Added for the Scribe test app; not part of upstream slint-backend-kindle.

use std::time::Duration;

use crate::ink::Rect;
use crate::pen::{RawEvent, evio_read};

/// Set by the launcher to what `lipc-get-prop com.lab126.winmgr accelerometer`
/// says. The app can't ask by itself, since the window manager that answers is
/// paused by then.
const HELD_VARIABLE: &str = "KINDLE_HELD";

const EV_ABS: u16 = 3;
const ABS_X: u32 = 0x00;
const ABS_Z: u32 = 0x02;
const ABS_PRESSURE: u32 = 0x18;
const ABS_MT_POSITION_X: u32 = 0x35;

/// Which edge is on top, compared with the panel's own portrait.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Held {
    Up,
    Down,
    /// Turned a quarter clockwise from `Up`.
    Clockwise,
    /// Turned a quarter counterclockwise from `Up`.
    CounterClockwise,
}

impl Held {
    fn from_window_manager(code: &str) -> Option<Self> {
        match code.trim() {
            "U" => Some(Self::Up),
            "D" => Some(Self::Down),
            "R" => Some(Self::Clockwise),
            "L" => Some(Self::CounterClockwise),
            _ => None,
        }
    }

    /// The motion sensor reports these as "pressure". Lying flat gives `None`,
    /// which keeps the picture as it is.
    fn from_sensor(value: i32) -> Option<Self> {
        match value {
            15 => Some(Self::Up),
            16 => Some(Self::Down),
            17 => Some(Self::Clockwise),
            18 => Some(Self::CounterClockwise),
            _ => None,
        }
    }

    /// Clockwise turn that puts the picture upright on the panel.
    fn degrees(self) -> u32 {
        match self {
            Self::Up => 0,
            Self::CounterClockwise => 90,
            Self::Down => 180,
            Self::Clockwise => 270,
        }
    }

    /// The Scribe's home screen stays in portrait when it is held sideways.
    /// This is the way up it uses then.
    fn home_screen(self) -> Self {
        match self {
            Self::Up | Self::CounterClockwise => Self::Up,
            Self::Down | Self::Clockwise => Self::Down,
        }
    }
}

/// How far the picture and the input are turned, in degrees clockwise.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Turns {
    /// Turn applied to the picture before it goes to the framebuffer.
    pub picture: u32,
    /// Turn to undo on touch and pen positions.
    pub input: u32,
}

pub(crate) struct Orientation {
    now: Held,
    /// Way up the Kindle had already turned the screen to at launch.
    screen: Held,
}

impl Orientation {
    pub(crate) fn at_launch(sensor: Option<&TurnSensor>) -> Self {
        let code = std::env::var(HELD_VARIABLE).unwrap_or_default();
        let sensor_value = sensor.and_then(|s| s.current());
        let held = Held::from_window_manager(&code).or(sensor_value.and_then(Held::from_sensor));
        log::info!(
            "held: window manager {code:?}, sensor {sensor_value:?}, using {held:?}"
        );
        Self::new(held.unwrap_or(Held::Up))
    }

    fn new(launched: Held) -> Self {
        Self {
            now: launched,
            screen: launched.home_screen(),
        }
    }

    /// Returns whether this is a change.
    pub(crate) fn turn_to(&mut self, held: Held) -> bool {
        std::mem::replace(&mut self.now, held) != held
    }

    /// `app` is the rotation the app asked for. `flip_input` turns touch and pen
    /// by hand, in case the launch orientation was wrong.
    pub(crate) fn turns(&self, app: u32, flip_input: bool) -> Turns {
        let flip = if flip_input { 180 } else { 0 };
        let since_launch = self.now.degrees() + 360 - self.screen.degrees();
        Turns {
            picture: (app + since_launch) % 360,
            input: (app + self.now.degrees() + flip) % 360,
        }
    }
}

/// Converts between panel pixels and the app's own, for one rotation.
#[derive(Clone, Copy, Debug)]
pub(crate) struct View {
    pub width: u32,
    pub height: u32,
    pub rotation: u32,
}

impl View {
    pub(crate) fn to_app(self, x: f32, y: f32) -> (f32, f32) {
        let (right, bottom) = (self.width as f32 - 1.0, self.height as f32 - 1.0);
        match self.rotation {
            90 => (y, right - x),
            180 => (right - x, bottom - y),
            270 => (bottom - y, x),
            _ => (x, y),
        }
    }

    fn to_panel(self, x: usize, y: usize) -> (usize, usize) {
        let (right, bottom) = (self.width as usize - 1, self.height as usize - 1);
        match self.rotation {
            90 => (right - y, x),
            180 => (right - x, bottom - y),
            270 => (y, bottom - x),
            _ => (x, y),
        }
    }

    /// `rect` must not be empty and must lie on the screen.
    pub(crate) fn rect_to_panel(self, rect: Rect) -> Rect {
        let (ax, ay) = self.to_panel(rect.x0, rect.y0);
        let (bx, by) = self.to_panel(rect.x1 - 1, rect.y1 - 1);
        Rect {
            x0: ax.min(bx),
            y0: ay.min(by),
            x1: ax.max(bx) + 1,
            y1: ay.max(by) + 1,
        }
    }

    /// Size of the app's window.
    pub(crate) fn app_size(self) -> (u32, u32) {
        if self.rotation.is_multiple_of(180) {
            (self.width, self.height)
        } else {
            (self.height, self.width)
        }
    }
}

/// The Kindle's motion sensor, which reports when it is turned over.
pub(crate) struct TurnSensor {
    fd: libc::c_int,
    /// Last reading, to log changes only.
    last: Option<i32>,
}

impl TurnSensor {
    /// How often to look at the current reading, which stays available even if
    /// another program claims the events for itself.
    pub(crate) const CHECK_INTERVAL: Duration = Duration::from_millis(500);

    /// Returns `None` when there is no such sensor.
    pub(crate) fn open() -> Option<Self> {
        for n in 0..32 {
            let path = std::ffi::CString::new(format!("/dev/input/event{n}")).unwrap();
            // SAFETY: `path` is a valid C string.
            let fd = unsafe { libc::open(path.as_ptr(), libc::O_RDONLY | libc::O_NONBLOCK) };
            if fd < 0 {
                continue;
            }
            let mut sensor = Self { fd, last: None };
            let mut axes = [0u8; 8];
            // SAFETY: the request size matches the buffer.
            let ok = unsafe {
                libc::ioctl(fd, evio_read(0x20 + EV_ABS as u32, 8) as _, axes.as_mut_ptr())
            } >= 0;
            if ok && is_turn_sensor(u64::from_le_bytes(axes)) {
                sensor.last = sensor.current();
                log::info!("turn sensor: event{n}, reading {:?}", sensor.last);
                return Some(sensor);
            }
        }
        log::info!("turn sensor: none found");
        None
    }

    pub(crate) fn fd(&self) -> libc::c_int {
        self.fd
    }

    fn current(&self) -> Option<i32> {
        let mut info = [0i32; 6];
        // SAFETY: the request size matches struct input_absinfo, six i32s.
        let ret =
            unsafe { libc::ioctl(self.fd, evio_read(0x40 + ABS_PRESSURE, 24) as _, info.as_mut_ptr()) };
        (ret >= 0).then_some(info[0])
    }

    /// The latest way up, if there is a new reading.
    pub(crate) fn read(&mut self) -> Option<Held> {
        let mut latest = None;
        let mut event = RawEvent::default();
        let size = std::mem::size_of::<RawEvent>();
        // SAFETY: `event` is plain data of exactly `size` bytes.
        while unsafe { libc::read(self.fd, (&mut event as *mut RawEvent).cast(), size) }
            == size as isize
        {
            if (event.kind, event.code as u32) == (EV_ABS, ABS_PRESSURE) {
                latest = self.note(event.value, "event").or(latest);
            }
        }
        if let Some(value) = self.current() {
            latest = self.note(value, "current").or(latest);
        }
        latest
    }

    fn note(&mut self, value: i32, source: &str) -> Option<Held> {
        if self.last.replace(value) == Some(value) {
            return None;
        }
        let held = Held::from_sensor(value);
        log::info!("turn sensor: {source} {value}, {held:?}");
        held
    }
}

impl Drop for TurnSensor {
    fn drop(&mut self) {
        // SAFETY: `fd` is owned by this value.
        unsafe { libc::close(self.fd) };
    }
}

/// The motion sensor has "pressure" like touch and pen do. It reports either no
/// position or a 3D one, while a pen reports a flat one.
fn is_turn_sensor(axes: u64) -> bool {
    let has = |axis: u32| axes & (1 << axis) != 0;
    has(ABS_PRESSURE) && has(ABS_X) == has(ABS_Z) && !has(ABS_MT_POSITION_X)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Held; 4] = [Held::Up, Held::CounterClockwise, Held::Down, Held::Clockwise];

    #[test]
    fn opened_in_portrait_only_input_is_turned() {
        let up = Orientation::new(Held::Up);
        assert_eq!(up.turns(0, false), Turns { picture: 0, input: 0 });
        let down = Orientation::new(Held::Down);
        assert_eq!(down.turns(0, false), Turns { picture: 0, input: 180 });
    }

    #[test]
    fn opened_sideways_starts_in_landscape() {
        let left = Orientation::new(Held::CounterClockwise);
        assert_eq!(left.turns(0, false), Turns { picture: 90, input: 90 });
        // The home screen was already upside down, so a quarter turn is left.
        let right = Orientation::new(Held::Clockwise);
        assert_eq!(right.turns(0, false), Turns { picture: 90, input: 270 });
    }

    #[test]
    fn picture_and_input_stay_together_through_every_turn() {
        for launched in ALL {
            let mut orientation = Orientation::new(launched);
            let screen = launched.home_screen().degrees();
            for held in ALL {
                let changed = orientation.now != held;
                assert_eq!(orientation.turn_to(held), changed);
                let turns = orientation.turns(0, false);
                assert_eq!(turns.input, held.degrees());
                assert_eq!((turns.picture + screen) % 360, turns.input);
            }
        }
    }

    #[test]
    fn view_round_trips() {
        for rotation in [0, 90, 180, 270] {
            let view = View { width: 1860, height: 2480, rotation };
            let (x, y) = view.to_panel(100, 300);
            assert_eq!(view.to_app(x as f32, y as f32), (100.0, 300.0));
            let rect = Rect { x0: 10, y0: 20, x1: 110, y1: 220 };
            let panel = view.rect_to_panel(rect);
            let (w, h) = (panel.x1 - panel.x0, panel.y1 - panel.y0);
            assert_eq!((w, h), if rotation % 180 == 0 { (100, 200) } else { (200, 100) });
            let (width, height) = view.app_size();
            let (x, y) = view.to_panel(width as usize - 1, height as usize - 1);
            assert!(x < 1860 && y < 2480);
        }
    }

    #[test]
    fn flipping_by_hand_leaves_the_picture_alone() {
        let down = Orientation::new(Held::Down);
        assert_eq!(down.turns(0, true), Turns { picture: 0, input: 0 });
    }

    #[test]
    fn reads_orientation_codes() {
        assert_eq!(Held::from_window_manager("U\n"), Some(Held::Up));
        assert_eq!(Held::from_window_manager("L"), Some(Held::CounterClockwise));
        assert_eq!(Held::from_window_manager("D"), Some(Held::Down));
        assert_eq!(Held::from_window_manager("R"), Some(Held::Clockwise));
        assert_eq!(Held::from_window_manager(""), None);
        assert_eq!(Held::from_sensor(15), Some(Held::Up));
        assert_eq!(Held::from_sensor(16), Some(Held::Down));
        assert_eq!(Held::from_sensor(17), Some(Held::Clockwise));
        assert_eq!(Held::from_sensor(18), Some(Held::CounterClockwise));
        assert_eq!(Held::from_sensor(20), None);
    }

    #[test]
    fn tells_the_turn_sensor_from_touch_and_pen() {
        assert!(is_turn_sensor(0x100_0007), "kx132-accel, 2022 Scribe");
        assert!(is_turn_sensor(0x100_0000), "bma4xy_feature");
        assert!(!is_turn_sensor(0xf00_0003), "WacomDigitizer");
        assert!(!is_turn_sensor(1 << 0x18 | 1 << 0x35), "touch");
        assert!(!is_turn_sensor(0b111), "motion without a way up");
    }
}
