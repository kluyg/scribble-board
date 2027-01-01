use crate::orientation::View;
use slint::LogicalPosition;
use slint::platform::software_renderer::MinimalSoftwareWindow;
use slint::platform::{PointerEventButton, WindowEvent};

// Touchscreen driver event. Layout has to match exactly what the kernel writes.
#[repr(C)]
struct TouchInputEvent {
    timestamp_seconds: u32,
    timestamp_microseconds: u32,
    kind: u16,
    code: u16,
    value: i32,
}

// Kernel-defined IDs we match against the `kind` and `code` fields of each event.
const EVENT_SYNC: u16 = 0;
const EVENT_ABSOLUTE_AXIS: u16 = 3;
const SYNC_REPORT: u16 = 0;
const TOUCH_SLOT: u16 = 0x2f;
const TOUCH_POSITION_X: u16 = 0x35;
const TOUCH_POSITION_Y: u16 = 0x36;
const TOUCH_TRACKING_ID: u16 = 0x39;

// The following constants/functions replicate Linux kernel C macros from <linux/input.h>
// that aren't exposed by the `libc` crate. The formulas expand the _IOW/_IOR macro:
//   _IOC(dir, type, nr, size) = (dir << 30) | (size << 16) | (type << 8) | nr

// EVIOCGRAB: exclusively grabs an input device so no other process receives
// its events. This is essential on Kindle Touch because the zforce touch controller
// is initialized by the framework/X — if we stop the framework, zforce disconnects
// and becomes unusable. Instead, we keep the framework running and grab the device.
// C macro: #define EVIOCGRAB _IOW('E', 0x90, int)
const EVIOCGRAB: libc::c_ulong = 0x40044590;

// C macro: #define EVIOCGABS(abs) _IOR('E', 0x40 + (abs), struct input_absinfo)
// struct input_absinfo is 6 × i32 = 24 bytes
fn eviocgabs(axis: u8) -> libc::c_ulong {
    (2 << 30) | (24 << 16) | ((b'E' as libc::c_ulong) << 8) | (0x40 + axis as libc::c_ulong)
}

/// Kernel struct returned by EVIOCGABS.
#[repr(C)]
#[derive(Default)]
struct InputAbsinfo {
    value: i32,
    minimum: i32,
    maximum: i32,
    fuzz: i32,
    flat: i32,
    resolution: i32,
}

pub(crate) struct TouchInput {
    file_descriptor: libc::c_int,
    // Protocol-B slot that the incoming ABS_MT_* events currently describe. The
    // driver only emits ABS_MT_SLOT once a second finger appears, so the first
    // contact is implicitly slot 0.
    active_slot: i32,
    // The slot we treat as "the pointer". Slint has no concept of more than one
    // pointer, so we lock onto the first finger down and ignore the others until
    // it lifts. Without this, a second finger's coordinates land in the same
    // x/y and the pointer jitters back and forth between the two fingers.
    tracked_slot: Option<i32>,
    x: f32,
    y: f32,
    pressed: bool,
    /// The current contact is a palm: it began or continued while the pen was near.
    ignored: bool,
    /// Turns panel positions into the app's, handed over on each poll. The
    /// panel's own positions never turn, so this isn't always the rotation the
    /// picture is drawn with.
    view: View,
    /// Maximum raw X value reported by the touch controller (from EVIOCGABS).
    max_x: f32,
    /// Maximum raw Y value reported by the touch controller (from EVIOCGABS).
    max_y: f32,
}

impl TouchInput {
    pub(crate) fn open(screen_width: u32, screen_height: u32) -> std::io::Result<Self> {
        let path = Self::find_touch_device().ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "no touch input device found (looked for ABS_MT_POSITION_X in /dev/input/event*)",
            )
        })?;
        let c_path = std::ffi::CString::new(path).unwrap();
        let fd = unsafe { libc::open(c_path.as_ptr(), libc::O_RDONLY | libc::O_NONBLOCK | libc::O_CLOEXEC) };
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }

        // Exclusively grab the device so X/framework doesn't consume our events.
        let ret = unsafe { libc::ioctl(fd, EVIOCGRAB as _, 1 as libc::c_int) };
        if ret < 0 {
            let err = std::io::Error::last_os_error();
            unsafe { libc::close(fd) };
            return Err(err);
        }

        // Query the axis ranges from the device so we scale correctly. On
        // failure we fall back to a common 12-bit max, but log it: a wrong range
        // silently maps touches to the wrong coordinates, which is otherwise
        // baffling to diagnose.
        let max_x = Self::query_axis_max(fd, TOUCH_POSITION_X as u8).unwrap_or_else(|| {
            log::warn!(
                "could not read touch X axis range; assuming max 4095, touch may be miscalibrated"
            );
            4095
        }) as f32;
        let max_y = Self::query_axis_max(fd, TOUCH_POSITION_Y as u8).unwrap_or_else(|| {
            log::warn!(
                "could not read touch Y axis range; assuming max 4095, touch may be miscalibrated"
            );
            4095
        }) as f32;

        Ok(Self {
            file_descriptor: fd,
            active_slot: 0,
            tracked_slot: None,
            x: 0.0,
            y: 0.0,
            pressed: false,
            ignored: false,
            view: View {
                width: screen_width,
                height: screen_height,
                rotation: 0,
            },
            max_x,
            max_y,
        })
    }

    /// Query the maximum value for an absolute axis via EVIOCGABS.
    fn query_axis_max(fd: libc::c_int, axis: u8) -> Option<i32> {
        let mut info = InputAbsinfo::default();
        let ret = unsafe { libc::ioctl(fd, eviocgabs(axis) as _, &mut info as *mut InputAbsinfo) };
        // A non-positive maximum would make the scale factor divide by zero
        // (producing inf/NaN coordinates), so treat it as "unknown" and let the
        // caller fall back to a sane default.
        if ret < 0 || info.maximum <= 0 {
            None
        } else {
            Some(info.maximum)
        }
    }

    /// Scan /dev/input/event* for a device that reports ABS_MT_POSITION_X (0x35).
    fn find_touch_device() -> Option<String> {
        for n in 0..10 {
            let path = format!("/dev/input/event{n}");
            let c_path = std::ffi::CString::new(path.as_str()).unwrap();
            let fd = unsafe { libc::open(c_path.as_ptr(), libc::O_RDONLY | libc::O_NONBLOCK | libc::O_CLOEXEC) };
            if fd < 0 {
                continue;
            }
            // EVIOCGBIT(EV_ABS, size) = _IOC(_IOC_READ, 'E', 0x20 + EV_ABS, size)
            // For ABS (0x03): ioctl number is 0x80404520 + 0x03 = we compute it manually.
            // We need at least 8 bytes to cover bit 0x35 (byte index 6, bit 5).
            let mut abs_bits = [0u8; 8];
            // EVIOCGBIT(EV_ABS=3, 8) on 32-bit: _IOC(2, 'E', 0x23, 8)
            let request: libc::c_ulong = 2 << 30 | 8 << 16 | (b'E' as libc::c_ulong) << 8 | 0x23;
            let ret = unsafe { libc::ioctl(fd, request as _, abs_bits.as_mut_ptr()) };
            unsafe { libc::close(fd) };
            if ret < 0 {
                continue;
            }
            // Check bit 0x35 (ABS_MT_POSITION_X): byte 0x35/8 = 6, bit 0x35%8 = 5
            if abs_bits[6] & (1 << 5) != 0 {
                return Some(path);
            }
        }
        None
    }

    /// Raw fd of the touch device, for use with `poll(2)` in the event loop.
    pub(crate) fn fd(&self) -> libc::c_int {
        self.file_descriptor
    }

    /// Read any waiting touch events and forward them to the window as pointer events.
    pub(crate) fn poll(&mut self, window: &MinimalSoftwareWindow, view: View, pen_near: bool) {
        self.view = view;
        if pen_near && self.pressed {
            // Also if the finger lifts next without moving first.
            self.ignore(window);
        }
        while let Some(event) = self.read_event() {
            match (event.kind, event.code) {
                (EVENT_ABSOLUTE_AXIS, TOUCH_SLOT) => {
                    self.active_slot = event.value;
                }
                (EVENT_ABSOLUTE_AXIS, TOUCH_POSITION_X) if self.is_tracked_slot() => {
                    self.x = (event.value as f32) * self.view.width as f32 / self.max_x;
                }
                (EVENT_ABSOLUTE_AXIS, TOUCH_POSITION_Y) if self.is_tracked_slot() => {
                    self.y = (event.value as f32) * self.view.height as f32 / self.max_y;
                }
                (EVENT_ABSOLUTE_AXIS, TOUCH_TRACKING_ID) => {
                    if event.value == -1 {
                        // The finger in the active slot lifted. Only end the
                        // stroke if it was the one we were following; a lifted
                        // secondary finger must not release the pointer.
                        if self.tracked_slot == Some(self.active_slot) {
                            self.tracked_slot = None;
                            self.ignored = false;
                            self.release(window);
                        }
                    } else if self.tracked_slot.is_none() {
                        // First finger down owns the pointer until it lifts.
                        self.tracked_slot = Some(self.active_slot);
                    }
                }
                (EVENT_SYNC, SYNC_REPORT) => self.commit(window, pen_near),
                _ => {}
            }
        }
    }

    fn read_event(&self) -> Option<TouchInputEvent> {
        let mut event = TouchInputEvent {
            timestamp_seconds: 0,
            timestamp_microseconds: 0,
            kind: 0,
            code: 0,
            value: 0,
        };
        let bytes_read = unsafe {
            libc::read(
                self.file_descriptor,
                &mut event as *mut TouchInputEvent as *mut libc::c_void,
                std::mem::size_of::<TouchInputEvent>(),
            )
        };
        (bytes_read > 0).then_some(event)
    }

    fn release(&mut self, window: &MinimalSoftwareWindow) {
        if !self.pressed {
            return;
        }
        self.pressed = false;
        let _ = window.dispatch_event_with_result(WindowEvent::PointerReleased {
            position: self.logical_position(),
            button: PointerEventButton::Left,
        });
    }

    /// Do nothing with the current contact until it ends.
    fn ignore(&mut self, window: &MinimalSoftwareWindow) {
        self.ignored = true;
        if self.pressed {
            // Leave the window first, so that letting go isn't a click.
            self.pressed = false;
            let _ = window.dispatch_event_with_result(WindowEvent::PointerExited);
        }
    }

    /// Whether the slot the driver is currently describing is the one we follow.
    fn is_tracked_slot(&self) -> bool {
        self.tracked_slot == Some(self.active_slot)
    }

    // Called when the driver signals batch of events is finished. Dispatch
    // a press if the finger just touched down, or a move if it was already down.
    fn commit(&mut self, window: &MinimalSoftwareWindow, pen_near: bool) {
        if self.tracked_slot.is_none() {
            return;
        }
        if pen_near && !self.ignored {
            self.ignore(window);
        }
        if self.ignored {
            return;
        }
        let position = self.logical_position();
        let pointer_event = if self.pressed {
            WindowEvent::PointerMoved { position }
        } else {
            self.pressed = true;
            WindowEvent::PointerPressed {
                position,
                button: PointerEventButton::Left,
            }
        };
        let _ = window.dispatch_event_with_result(pointer_event);
    }

    fn logical_position(&self) -> LogicalPosition {
        let (x, y) = self.view.to_app(self.x, self.y);
        LogicalPosition::new(x, y)
    }
}

impl Drop for TouchInput {
    fn drop(&mut self) {
        // Release the exclusive grab before closing
        unsafe { libc::ioctl(self.file_descriptor, EVIOCGRAB as _, 0 as libc::c_int) };
        unsafe { libc::close(self.file_descriptor) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use slint::ComponentHandle;
    use slint::platform::software_renderer::RepaintBufferType;
    use slint::platform::{Platform, PlatformError, WindowAdapter};
    use std::rc::Rc;

    slint::slint! {
        export component Button inherits Window {
            out property <int> clicks;
            TouchArea { clicked => { root.clicks += 1; } }
        }
    }

    struct TestPlatform(Rc<MinimalSoftwareWindow>);

    impl Platform for TestPlatform {
        fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
            Ok(self.0.clone())
        }
    }

    #[test]
    fn a_still_finger_is_let_go_when_the_pen_comes_near() {
        let mut ends = [0; 2];
        // SAFETY: `ends` has room for both.
        unsafe {
            assert_eq!(libc::pipe(ends.as_mut_ptr()), 0);
            libc::fcntl(ends[0], libc::F_SETFL, libc::O_NONBLOCK);
        }
        let send = |kind, code, value| {
            let event = TouchInputEvent {
                timestamp_seconds: 0,
                timestamp_microseconds: 0,
                kind,
                code,
                value,
            };
            let size = std::mem::size_of::<TouchInputEvent>();
            // SAFETY: `event` is plain data of exactly `size` bytes.
            let sent = unsafe { libc::write(ends[1], (&event as *const TouchInputEvent).cast(), size) };
            assert_eq!(sent, size as isize);
        };
        let view = View { width: 100, height: 100, rotation: 0 };
        let mut touch = TouchInput {
            file_descriptor: ends[0],
            active_slot: 0,
            tracked_slot: None,
            x: 0.0,
            y: 0.0,
            pressed: false,
            ignored: false,
            view,
            max_x: 100.0,
            max_y: 100.0,
        };
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        // No other test in this crate needs a platform.
        slint::platform::set_platform(Box::new(TestPlatform(window.clone()))).unwrap();
        let button = Button::new().unwrap();
        button.show().unwrap();
        window.set_size(slint::PhysicalSize::new(100, 100));
        send(EVENT_ABSOLUTE_AXIS, TOUCH_TRACKING_ID, 1);
        send(EVENT_SYNC, SYNC_REPORT, 0);
        touch.poll(&window, view, false);
        assert!(touch.pressed);
        // Nothing new from the finger, so the pen alone has to end the press. Otherwise
        // lifting the finger would be a click.
        touch.poll(&window, view, true);
        assert!(!touch.pressed && touch.ignored);
        // The same contact doesn't start again once the pen is gone.
        send(EVENT_SYNC, SYNC_REPORT, 0);
        touch.poll(&window, view, false);
        assert!(!touch.pressed);
        send(EVENT_ABSOLUTE_AXIS, TOUCH_TRACKING_ID, -1);
        send(EVENT_SYNC, SYNC_REPORT, 0);
        touch.poll(&window, view, false);
        assert_eq!(button.get_clicks(), 0);
        send(EVENT_ABSOLUTE_AXIS, TOUCH_TRACKING_ID, 2);
        send(EVENT_SYNC, SYNC_REPORT, 0);
        touch.poll(&window, view, false);
        send(EVENT_ABSOLUTE_AXIS, TOUCH_TRACKING_ID, -1);
        touch.poll(&window, view, false);
        assert_eq!(button.get_clicks(), 1, "the next finger counts again");
        // SAFETY: this end isn't used any more. `touch` closes the other one.
        unsafe { libc::close(ends[1]) };
    }
}
