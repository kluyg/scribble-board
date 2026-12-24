//! Which way up the Kindle is held.
//!
//! Touch and pen positions are fixed to the glass, so they have to be turned
//! whenever the Kindle is held the other way up. The picture is different: the
//! Kindle's own interface may already have turned the screen before the app
//! starts, and only turns after that are left to us.
//!
//! Added for the Scribe test app; not part of upstream slint-backend-kindle.

use crate::pen::{RawEvent, evio_read};

/// Set by the launcher to what `lipc-get-prop com.lab126.winmgr accelerometer`
/// says. The app can't ask by itself, since the window manager that answers is
/// paused by then.
const HELD_VARIABLE: &str = "KINDLE_HELD";

const EV_ABS: u16 = 3;
const ABS_X: u32 = 0x00;
const ABS_PRESSURE: u32 = 0x18;
const ABS_MT_POSITION_X: u32 = 0x35;

// The motion sensor reports these as "pressure".
const PORTRAIT_UP: i32 = 15;
const PORTRAIT_DOWN: i32 = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Held {
    Up,
    Down,
}

impl Held {
    /// On the Scribe, `L` and `R` are reported while the interface is in
    /// portrait, the same way up as `U` and `D`.
    fn from_window_manager(code: &str) -> Option<Self> {
        match code.trim() {
            "U" | "L" => Some(Self::Up),
            "D" | "R" => Some(Self::Down),
            _ => None,
        }
    }

    /// Landscape and flat positions give `None`, which keeps the current side up.
    fn from_sensor(value: i32) -> Option<Self> {
        match value {
            PORTRAIT_UP => Some(Self::Up),
            PORTRAIT_DOWN => Some(Self::Down),
            _ => None,
        }
    }
}

/// How far the picture and the input are turned, in degrees.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Turns {
    /// Turn applied to the picture before it goes to the framebuffer.
    pub picture: u32,
    /// Turn to undo on touch and pen positions.
    pub input: u32,
}

pub(crate) struct Orientation {
    launched: Held,
    now: Held,
    /// Turn the picture needed at launch, on top of what the Kindle did.
    launch_picture: u32,
}

impl Orientation {
    pub(crate) fn at_launch(launch_picture: u32, sensor: Option<&TurnSensor>) -> Self {
        let code = std::env::var(HELD_VARIABLE).unwrap_or_default();
        let sensor_value = sensor.and_then(|s| s.current());
        let held = Held::from_window_manager(&code).or(sensor_value.and_then(Held::from_sensor));
        log::info!(
            "held: window manager {code:?}, sensor {sensor_value:?}, using {held:?}, \
             picture turned {launch_picture}"
        );
        Self::new(held.unwrap_or(Held::Up), launch_picture)
    }

    fn new(launched: Held, launch_picture: u32) -> Self {
        Self {
            launched,
            now: launched,
            launch_picture,
        }
    }

    /// Returns whether this is a change.
    pub(crate) fn turn_to(&mut self, held: Held) -> bool {
        std::mem::replace(&mut self.now, held) != held
    }

    /// `app` is the rotation the app asked for. `flip_input` turns touch and pen
    /// by hand, in case the launch orientation was wrong.
    pub(crate) fn turns(&self, app: u32, flip_input: bool) -> Turns {
        let half = |yes: bool| if yes { 180 } else { 0 };
        Turns {
            picture: (app + self.launch_picture + half(self.now != self.launched)) % 360,
            input: (app + half(self.now == Held::Down) + half(flip_input)) % 360,
        }
    }
}

/// The Kindle's motion sensor, which reports when it is turned over.
pub(crate) struct TurnSensor {
    fd: libc::c_int,
}

impl TurnSensor {
    /// Returns `None` when there is no such sensor.
    pub(crate) fn open() -> Option<Self> {
        for n in 0..16 {
            let path = std::ffi::CString::new(format!("/dev/input/event{n}")).unwrap();
            // SAFETY: `path` is a valid C string.
            let fd = unsafe { libc::open(path.as_ptr(), libc::O_RDONLY | libc::O_NONBLOCK) };
            if fd < 0 {
                continue;
            }
            let sensor = Self { fd };
            let mut axes = [0u8; 8];
            // SAFETY: the request size matches the buffer.
            let ok = unsafe {
                libc::ioctl(fd, evio_read(0x20 + EV_ABS as u32, 8) as _, axes.as_mut_ptr())
            } >= 0;
            if ok && is_turn_sensor(u64::from_le_bytes(axes)) {
                log::info!("turn sensor: event{n}");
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

    /// The latest way up reported since the last call, if any.
    pub(crate) fn read(&self) -> Option<Held> {
        let mut latest = None;
        loop {
            let mut event = RawEvent::default();
            let size = std::mem::size_of::<RawEvent>();
            // SAFETY: `event` is plain data of exactly `size` bytes.
            let read =
                unsafe { libc::read(self.fd, (&mut event as *mut RawEvent).cast(), size) };
            if read != size as isize {
                return latest;
            }
            if (event.kind, event.code as u32) == (EV_ABS, ABS_PRESSURE) {
                latest = Held::from_sensor(event.value).or(latest);
            }
        }
    }
}

impl Drop for TurnSensor {
    fn drop(&mut self) {
        // SAFETY: `fd` is owned by this value.
        unsafe { libc::close(self.fd) };
    }
}

/// Unlike touch and pen, the motion sensor has "pressure" but no position.
fn is_turn_sensor(axes: u64) -> bool {
    let has = |axis: u32| axes & (1 << axis) != 0;
    has(ABS_PRESSURE) && !has(ABS_X) && !has(ABS_MT_POSITION_X)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opened_either_way_up_only_input_is_turned() {
        let up = Orientation::new(Held::Up, 0);
        assert_eq!(up.turns(0, false), Turns { picture: 0, input: 0 });
        let down = Orientation::new(Held::Down, 0);
        assert_eq!(down.turns(0, false), Turns { picture: 0, input: 180 });
    }

    #[test]
    fn input_is_right_when_the_app_had_to_turn_the_picture_itself() {
        let down = Orientation::new(Held::Down, 180);
        assert_eq!(down.turns(0, false), Turns { picture: 180, input: 180 });
    }

    #[test]
    fn turning_over_while_open_turns_picture_and_input() {
        for (launched, other) in [(Held::Up, Held::Down), (Held::Down, Held::Up)] {
            let mut orientation = Orientation::new(launched, 0);
            let before = orientation.turns(0, false);
            assert!(!orientation.turn_to(launched));
            assert!(orientation.turn_to(other));
            let after = orientation.turns(0, false);
            assert_eq!(after.picture, 180);
            assert_eq!(after.input, 180 - before.input);
            assert!(orientation.turn_to(launched));
            assert_eq!(orientation.turns(0, false), before);
        }
    }

    #[test]
    fn flipping_by_hand_leaves_the_picture_alone() {
        let down = Orientation::new(Held::Down, 0);
        assert_eq!(down.turns(0, true), Turns { picture: 0, input: 0 });
    }

    #[test]
    fn reads_orientation_codes() {
        assert_eq!(Held::from_window_manager("U\n"), Some(Held::Up));
        assert_eq!(Held::from_window_manager("L"), Some(Held::Up));
        assert_eq!(Held::from_window_manager("D"), Some(Held::Down));
        assert_eq!(Held::from_window_manager("R"), Some(Held::Down));
        assert_eq!(Held::from_window_manager(""), None);
        assert_eq!(Held::from_sensor(15), Some(Held::Up));
        assert_eq!(Held::from_sensor(16), Some(Held::Down));
        assert_eq!(Held::from_sensor(17), None);
    }

    #[test]
    fn tells_the_turn_sensor_from_touch_and_pen() {
        assert!(is_turn_sensor(1 << 0x18));
        assert!(!is_turn_sensor(1 << 0x18 | 1 << 0x35));
        assert!(!is_turn_sensor(1 << 0x18 | 0b11));
    }
}
