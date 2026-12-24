//! Pen (EMR digitizer) input, read straight from the kernel's evdev device.
//!
//! Added for Scribble Board; not part of upstream slint-backend-kindle.

const EV_SYN: u16 = 0;
const EV_KEY: u16 = 1;
const EV_ABS: u16 = 3;
const SYN_REPORT: u16 = 0;
const SYN_DROPPED: u16 = 3;
const ABS_X: u16 = 0x00;
const ABS_Y: u16 = 0x01;
const ABS_PRESSURE: u16 = 0x18;
const BTN_TOOL_PEN: u16 = 0x140;
const BTN_TOOL_RUBBER: u16 = 0x141;
const BTN_TOUCH: u16 = 0x14a;

pub(crate) const EVIOCGRAB: libc::c_ulong = 0x4004_4590;

/// `_IOR('E', nr, size)`
pub(crate) const fn evio_read(nr: u32, size: u32) -> libc::c_ulong {
    ((2u32 << 30) | (size << 16) | ((b'E' as u32) << 8) | nr) as libc::c_ulong
}

/// Kernel event layout on 32-bit ARM. musl's own `timeval` is 64-bit, so this
/// is spelled out rather than taken from `libc`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct RawEvent {
    seconds: u32,
    microseconds: u32,
    pub kind: u16,
    pub code: u16,
    pub value: i32,
}

/// Position in panel pixels, pressure from 0.0 to 1.0.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct PenSample {
    pub x: f32,
    pub y: f32,
    pub pressure: f32,
    pub touching: bool,
    pub eraser: bool,
    /// The pen is touching the glass or hovering just above it.
    pub near: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PenRange {
    pub max_x: i32,
    pub max_y: i32,
    pub max_pressure: i32,
}

/// Turns raw kernel events into one [`PenSample`] per report.
pub(crate) struct PenDecoder {
    range: PenRange,
    screen: (f32, f32),
    raw_x: i32,
    raw_y: i32,
    raw_pressure: i32,
    pen_near: bool,
    eraser_near: bool,
    touching: bool,
    resyncing: bool,
}

impl PenDecoder {
    pub(crate) fn new(range: PenRange, width: u32, height: u32) -> Self {
        Self {
            range,
            screen: (width as f32, height as f32),
            raw_x: 0,
            raw_y: 0,
            raw_pressure: 0,
            pen_near: false,
            eraser_near: false,
            touching: false,
            resyncing: false,
        }
    }

    pub(crate) fn near(&self) -> bool {
        self.pen_near || self.eraser_near || self.touching
    }

    pub(crate) fn feed(&mut self, kind: u16, code: u16, value: i32) -> Option<PenSample> {
        if self.resyncing {
            // The kernel's buffer overflowed: everything up to the next report
            // is incomplete. Lift the pen instead of drawing a stray line.
            if (kind, code) == (EV_SYN, SYN_REPORT) {
                self.resyncing = false;
                self.touching = false;
                return Some(self.sample());
            }
            return None;
        }
        match (kind, code) {
            (EV_KEY, BTN_TOOL_PEN) => self.pen_near = value != 0,
            (EV_KEY, BTN_TOOL_RUBBER) => self.eraser_near = value != 0,
            (EV_KEY, BTN_TOUCH) => self.touching = value != 0,
            (EV_ABS, ABS_X) => self.raw_x = value,
            (EV_ABS, ABS_Y) => self.raw_y = value,
            (EV_ABS, ABS_PRESSURE) => self.raw_pressure = value,
            (EV_SYN, SYN_DROPPED) => self.resyncing = true,
            (EV_SYN, SYN_REPORT) => return Some(self.sample()),
            _ => {}
        }
        None
    }

    fn sample(&self) -> PenSample {
        let scale = |raw: i32, max: i32, size: f32| {
            (raw as f32 * size / max.max(1) as f32).clamp(0.0, size - 1.0)
        };
        PenSample {
            x: scale(self.raw_x, self.range.max_x, self.screen.0),
            y: scale(self.raw_y, self.range.max_y, self.screen.1),
            pressure: (self.raw_pressure as f32 / self.range.max_pressure.max(1) as f32)
                .clamp(0.0, 1.0),
            touching: self.touching,
            eraser: self.eraser_near,
            near: self.near(),
        }
    }
}

pub(crate) struct PenInput {
    fd: libc::c_int,
    decoder: PenDecoder,
}

impl PenInput {
    /// Returns `None` when there is no pen digitizer (any Kindle but a Scribe).
    pub(crate) fn open(width: u32, height: u32) -> Option<Self> {
        for n in 0..16 {
            let path = std::ffi::CString::new(format!("/dev/input/event{n}")).unwrap();
            let fd = unsafe {
                libc::open(
                    path.as_ptr(),
                    libc::O_RDONLY | libc::O_NONBLOCK | libc::O_CLOEXEC,
                )
            };
            if fd < 0 {
                continue;
            }
            if !has_key(fd, BTN_TOOL_PEN) {
                unsafe { libc::close(fd) };
                continue;
            }
            let axis = |axis: u16, fallback: i32| {
                axis_max(fd, axis).unwrap_or_else(|| {
                    log::warn!("pen: no range for axis {axis:#x}, assuming {fallback}");
                    fallback
                })
            };
            let range = PenRange {
                max_x: axis(ABS_X, width as i32),
                max_y: axis(ABS_Y, height as i32),
                max_pressure: axis(ABS_PRESSURE, 4095),
            };
            // Keep strokes from also reaching the Kindle's own interface.
            if unsafe { libc::ioctl(fd, EVIOCGRAB as _, 1 as libc::c_int) } < 0 {
                log::warn!("pen: grab failed: {}", std::io::Error::last_os_error());
            }
            log::info!("pen: /dev/input/event{n}, {range:?}");
            return Some(Self {
                fd,
                decoder: PenDecoder::new(range, width, height),
            });
        }
        log::warn!("pen: no digitizer found");
        None
    }

    pub(crate) fn fd(&self) -> libc::c_int {
        self.fd
    }

    pub(crate) fn near(&self) -> bool {
        self.decoder.near()
    }

    /// Collect every sample the kernel has queued.
    pub(crate) fn read_samples(&mut self, out: &mut Vec<PenSample>) {
        let mut events = [RawEvent::default(); 64];
        loop {
            let bytes = unsafe {
                libc::read(
                    self.fd,
                    events.as_mut_ptr().cast(),
                    std::mem::size_of_val(&events),
                )
            };
            if bytes <= 0 {
                return;
            }
            let count = bytes as usize / std::mem::size_of::<RawEvent>();
            for event in &events[..count] {
                out.extend(self.decoder.feed(event.kind, event.code, event.value));
            }
        }
    }
}

impl Drop for PenInput {
    fn drop(&mut self) {
        unsafe {
            libc::ioctl(self.fd, EVIOCGRAB as _, 0 as libc::c_int);
            libc::close(self.fd);
        }
    }
}

fn has_key(fd: libc::c_int, key: u16) -> bool {
    let mut bits = [0u8; 96];
    let request = evio_read(0x20 + EV_KEY as u32, bits.len() as u32);
    let result = unsafe { libc::ioctl(fd, request as _, bits.as_mut_ptr()) };
    result >= 0 && bits[key as usize / 8] & (1 << (key % 8)) != 0
}

fn axis_max(fd: libc::c_int, axis: u16) -> Option<i32> {
    // struct input_absinfo: value, minimum, maximum, fuzz, flat, resolution
    let mut info = [0i32; 6];
    let request = evio_read(0x40 + axis as u32, 24);
    let result = unsafe { libc::ioctl(fd, request as _, info.as_mut_ptr()) };
    (result >= 0 && info[2] > 0).then_some(info[2])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decoder() -> PenDecoder {
        let range = PenRange {
            max_x: 15624,
            max_y: 20832,
            max_pressure: 4095,
        };
        PenDecoder::new(range, 1860, 2480)
    }

    fn report(d: &mut PenDecoder, events: &[(u16, u16, i32)]) -> PenSample {
        for &(kind, code, value) in events {
            assert_eq!(d.feed(kind, code, value), None);
        }
        d.feed(EV_SYN, SYN_REPORT, 0).unwrap()
    }

    #[test]
    fn scales_to_the_panel_and_tracks_contact() {
        let mut d = decoder();
        let hover = report(
            &mut d,
            &[(EV_KEY, BTN_TOOL_PEN, 1), (EV_ABS, ABS_X, 7812), (EV_ABS, ABS_Y, 10416)],
        );
        assert_eq!((hover.x, hover.y), (930.0, 1240.0));
        assert!(hover.near && !hover.touching && !hover.eraser);

        let down = report(&mut d, &[(EV_KEY, BTN_TOUCH, 1), (EV_ABS, ABS_PRESSURE, 4095)]);
        assert!(down.touching && down.pressure == 1.0);

        let gone = report(&mut d, &[(EV_KEY, BTN_TOUCH, 0), (EV_KEY, BTN_TOOL_PEN, 0)]);
        assert!(!gone.near && !gone.touching);
    }

    #[test]
    fn far_edge_stays_on_the_panel() {
        let mut d = decoder();
        let s = report(&mut d, &[(EV_ABS, ABS_X, 15624), (EV_ABS, ABS_Y, 20832)]);
        assert_eq!((s.x, s.y), (1859.0, 2479.0));
    }

    #[test]
    fn dropped_events_lift_the_pen() {
        let mut d = decoder();
        report(&mut d, &[(EV_KEY, BTN_TOOL_PEN, 1), (EV_KEY, BTN_TOUCH, 1)]);
        assert_eq!(d.feed(EV_SYN, SYN_DROPPED, 0), None);
        assert_eq!(d.feed(EV_ABS, ABS_X, 9999), None);
        assert!(!d.feed(EV_SYN, SYN_REPORT, 0).unwrap().touching);
    }
}
