use std::ops::Range;
use std::os::fd::AsRawFd;
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use slint::platform::{PointerEventButton, WindowEvent};
use slint::{LogicalPosition, Rgb8Pixel};
use slint::platform::software_renderer::{
    MinimalSoftwareWindow, RenderingRotation, RepaintBufferType,
};
use slint::platform::{EventLoopProxy, Platform, PlatformError, WindowAdapter};

use crate::framebuffer::Framebuffer;
use crate::power::{arm_wakealarm, find_wakealarm, suspend_for, suspend_to_mem};
use crate::touch::TouchInput;
use crate::wakeup::{self, KindleEventLoopProxy, Queue, Wakeup};
use crate::ink::{InkLayer, Rect, UpdatePacer};
use crate::orientation::{Orientation, TurnSensor, View};
use crate::pen::{PenInput, PenSample};
use crate::{OnWakeCallback, PenControl, StrokeInfo, WakeSchedule};

// Animations get redrawn at most ~30 fps. E-ink can't keep up with anything
// faster, so quicker wakes would just waste battery.
const ANIMATION_FRAME: Duration = Duration::from_millis(33);

pub(crate) struct KindlePlatform {
    pub(crate) window: Rc<MinimalSoftwareWindow>,
    start: Instant,
    queue: Queue,
    wakeup: Wakeup,
    quit_flag: Arc<AtomicBool>,
    pub(crate) wake_schedule: Arc<Mutex<Option<WakeSchedule>>>,
    pub(crate) on_wake: OnWakeCallback,
    black_and_white: Arc<AtomicBool>,
    rotation: Arc<AtomicU32>,
    pen: Rc<PenControl>,
}

impl KindlePlatform {
    pub(crate) fn new(
        wake_schedule: Arc<Mutex<Option<WakeSchedule>>>,
        on_wake: OnWakeCallback,
        black_and_white: Arc<AtomicBool>,
        rotation: Arc<AtomicU32>,
        pen: Rc<PenControl>,
    ) -> std::io::Result<Self> {
        let window = MinimalSoftwareWindow::new(RepaintBufferType::ReusedBuffer);
        let wakeup = wakeup::make_wakeup()?;
        Ok(Self {
            window,
            start: Instant::now(),
            queue: Arc::new(Mutex::new(Vec::new())),
            wakeup,
            quit_flag: Arc::new(AtomicBool::new(false)),
            wake_schedule,
            on_wake,
            black_and_white,
            rotation,
            pen,
        })
    }

    /// Suspend the device to RAM once it's been idle for `stay_awake` with no
    /// pending work, then arm the wakealarm to bring it back. Returns `true`
    /// if a suspend cycle ran (the caller should restart the event loop).
    fn suspend_if_idle(
        &self,
        frame_buffer: &Framebuffer,
        wakealarm: Option<&Path>,
        last_interaction: &mut Instant,
    ) -> bool {
        let (Some(schedule), Some(wakealarm_path)) = (
            *self.wake_schedule.lock().expect("wake schedule poisoned"),
            wakealarm,
        ) else {
            return false;
        };

        // Pending Slint timers don't block suspend: they'll just fire on
        // resume (a 1 Hz clock timer would otherwise pin the device awake).
        let nothing_pending = !self.window.has_active_animations()
            && self
                .queue
                .lock()
                .expect("event loop closure queue poisoned")
                .is_empty();
        if last_interaction.elapsed() < schedule.stay_awake || !nothing_pending {
            return false;
        }

        frame_buffer.wait_for_update_complete();

        // If arming fails we still suspend, sleeping to save battery is better than
        // staying awake.
        if let Err(e) = arm_wakealarm(wakealarm_path, schedule.wake_interval) {
            log::error!(
                "failed to arm RTC wakealarm: {e}; device may only wake on user input this cycle"
            );
        }
        if let Err(e) = suspend_to_mem() {
            log::error!("suspend-to-RAM failed: {e}");
        }

        // Start a fresh stay_awake window so the consumer's app
        // gets at least that long to react.
        *last_interaction = Instant::now();
        // Fire the consumer's on-wake callback (if any) before any rendering
        // this cycle, so e.g. an HTTP poll runs before the next draw shows
        // stale data.
        if let Some(callback) = self.on_wake.borrow_mut().as_mut() {
            callback();
        }
        true
    }
}

impl Platform for KindlePlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.window.clone())
    }

    fn duration_since_start(&self) -> Duration {
        self.start.elapsed()
    }

    // A blinking cursor would refresh the panel twice a second.
    fn cursor_flash_cycle(&self) -> Duration {
        Duration::ZERO
    }

    fn new_event_loop_proxy(&self) -> Option<Box<dyn EventLoopProxy>> {
        Some(Box::new(KindleEventLoopProxy {
            queue: self.queue.clone(),
            write_fd: self.wakeup.write.clone(),
            quit_flag: self.quit_flag.clone(),
        }))
    }

    fn run_event_loop(&self) -> Result<(), PlatformError> {
        let mut frame_buffer = Framebuffer::open()
            .map_err(|e| PlatformError::Other(format!("failed to open /dev/fb0: {e}")))?;

        let mut touch_input = TouchInput::open(frame_buffer.width, frame_buffer.height)
            .map_err(|e| PlatformError::Other(format!("failed to open touch input: {e}")))?;

        let mut pen_input = PenInput::open(frame_buffer.width, frame_buffer.height);
        let mut pen_samples: Vec<PenSample> = Vec::new();
        let mut ink_updates = UpdatePacer::default();
        let mut stroke = Stroke::None;

        frame_buffer.fill(0xff);
        frame_buffer.refresh_full();

        let width = frame_buffer.width as usize;
        let mut rgb_buffer = vec![Rgb8Pixel::default(); width * frame_buffer.height as usize];
        let mut gray_buffer = vec![0u8; width];

        let mut turn_sensor = TurnSensor::open();
        let mut orientation = Orientation::at_launch(turn_sensor.as_ref());
        let (panel_width, panel_height) = (frame_buffer.width, frame_buffer.height);
        let view = |rotation: u32| View {
            width: panel_width,
            height: panel_height,
            rotation,
        };
        let window_size = |picture_rotation: u32| {
            let (width, height) = view(picture_rotation).app_size();
            slint::PhysicalSize::new(width, height)
        };
        let mut applied_rotation = orientation
            .turns(self.rotation.load(Ordering::Relaxed))
            .picture;
        self.window.set_size(window_size(applied_rotation));
        let _ = self
            .window
            .dispatch_event_with_result(WindowEvent::WindowActiveChanged(true));

        let wakeup_read_fd = self.wakeup.read.as_raw_fd();

        // Wakealarm path is probed once. If the device doesn't expose one
        // (e.g. running on a dev host), the suspend cycle stays disabled even
        // if a schedule is configured.
        let wakealarm = find_wakealarm().ok();
        let mut last_interaction = Instant::now();
        let mut suspend_error = String::new();
        let mut first_picture = true;

        loop {
            // A suspend cycle restarts the loop with a fresh stay-awake window.
            if self.suspend_if_idle(&frame_buffer, wakealarm.as_deref(), &mut last_interaction) {
                continue;
            }
            if let Some(delay) = self.pen.suspend_for.take() {
                frame_buffer.wait_for_update_complete();
                let result = match wakealarm.as_deref() {
                    Some(wakealarm) => suspend_for(wakealarm, delay),
                    None => Err(std::io::Error::other("no alarm to wake up with")),
                };
                if let Err(error) = &result {
                    // The same one can come back every minute.
                    let text = error.to_string();
                    if suspend_error != text {
                        log::warn!("suspend: {text}");
                        suspend_error = text;
                    }
                }
                if let Some(callback) = self.pen.on_resume.borrow_mut().as_mut() {
                    callback(result.is_ok());
                }
            }

            // Wait for touch event or wakeup from application thread.
            // -1 means "wait forever," which lets the CPU go to sleep.
            let mut timeout_ms: libc::c_int = match (
                self.window.has_active_animations(),
                slint::platform::duration_until_next_timer_update(),
            ) {
                (true, Some(d)) => duration_to_ms(d.min(ANIMATION_FRAME)),
                (true, None) => duration_to_ms(ANIMATION_FRAME),
                (false, Some(d)) => duration_to_ms(d),
                (false, None) => -1,
            };
            let mut wake_within = |wait: Duration| {
                let wait = duration_to_ms(wait);
                timeout_ms = if timeout_ms < 0 { wait } else { timeout_ms.min(wait) };
            };
            if let Some(wait) = ink_updates.wait(Instant::now()) {
                wake_within(wait);
            }
            if turn_sensor.is_some() && !self.pen.asleep.get() {
                wake_within(TurnSensor::CHECK_INTERVAL);
            }

            // [0] - touch events file descriptor
            // [1] - wakeup pipe for userland application threads
            // [2] - pen, [3] - motion sensor, [4] - power button
            let mut file_descriptors = [
                libc::pollfd {
                    fd: touch_input.fd(),
                    events: libc::POLLIN,
                    revents: 0,
                },
                libc::pollfd {
                    fd: wakeup_read_fd,
                    events: libc::POLLIN,
                    revents: 0,
                },
                // poll ignores negative descriptors, so no pen is fine
                libc::pollfd {
                    fd: pen_input.as_ref().map_or(-1, |pen| pen.fd()),
                    events: libc::POLLIN,
                    revents: 0,
                },
                libc::pollfd {
                    fd: turn_sensor.as_ref().map_or(-1, |sensor| sensor.fd()),
                    events: libc::POLLIN,
                    revents: 0,
                },
                libc::pollfd {
                    fd: self.pen.power_key.borrow().as_ref().map_or(-1, |key| key.fd()),
                    events: libc::POLLIN,
                    revents: 0,
                },
            ];

            // Block until an fd has activity or the timeout expires.
            // Retry on EINTR, bail on any other error.
            // SAFETY: fds is a valid 5-element array while poll runs.
            let poll_result = unsafe {
                libc::poll(
                    file_descriptors.as_mut_ptr(),
                    file_descriptors.len() as libc::nfds_t,
                    timeout_ms,
                )
            };
            if poll_result < 0 {
                let err = std::io::Error::last_os_error();
                if err.raw_os_error() == Some(libc::EINTR) {
                    continue;
                }
                return Err(PlatformError::Other(format!("poll failed: {err}")));
            }

            let woke_at = Instant::now();

            // Bail if either file descriptor has died to avoid waiting forever on input
            let err_bits = libc::POLLERR | libc::POLLHUP | libc::POLLNVAL;
            if (file_descriptors[0].revents | file_descriptors[1].revents) & err_bits != 0 {
                return Err(PlatformError::Other(format!(
                    "poll: input fd died (touch revents={:#x}, wakeup revents={:#x})",
                    file_descriptors[0].revents, file_descriptors[1].revents
                )));
            }

            // Empty the pipe before running closures so any new wakeup that arrives
            // while a closure runs still triggers another loop iteration.
            if file_descriptors[1].revents & libc::POLLIN != 0 {
                wakeup::drain(&self.wakeup.read);
                let pending: Vec<_> = self
                    .queue
                    .lock()
                    .expect("event loop closure queue poisoned")
                    .drain(..)
                    .collect();
                for c in pending {
                    c();
                }
            }

            // Check early for quit before doing more work
            if self.quit_flag.load(Ordering::SeqCst) {
                break;
            }

            if file_descriptors[2].revents & err_bits != 0 {
                log::error!("pen: device went away, continuing without it");
                pen_input = None;
            }

            if file_descriptors[3].revents & err_bits != 0 {
                log::error!("turn sensor: device went away, continuing without it");
                turn_sensor = None;
            }

            if file_descriptors[4].revents & err_bits != 0 {
                log::error!("power button: device went away, continuing without it");
                *self.pen.power_key.borrow_mut() = None;
            }
            let power_key = self.pen.power_key.borrow_mut().as_mut().and_then(|key| key.read());
            if let Some(pressed) = power_key
                && let Some(callback) = self.pen.on_power_key.borrow_mut().as_mut()
            {
                callback(pressed);
            }

            // Touch activity counts as user interaction, so it resets the
            // suspend countdown
            if (file_descriptors[0].revents | file_descriptors[2].revents) & libc::POLLIN != 0 {
                last_interaction = Instant::now();
            }

            let asleep = self.pen.asleep.get();
            if let Some(held) = turn_sensor.as_mut().and_then(|sensor| sensor.read())
                && orientation.turn_to(held)
            {
                log::info!("held: turned to {held:?}");
                // Don't carry a stroke or a tap over to somewhere else.
                if matches!(stroke, Stroke::Pointer) {
                    let _ = self
                        .window
                        .dispatch_event_with_result(WindowEvent::PointerExited);
                }
                stroke = Stroke::None;
                self.pen.ink.borrow_mut().lift();
                ink_updates.cancel();
                self.window.request_redraw();
            }
            let turns = orientation.turns(self.rotation.load(Ordering::Relaxed));

            pen_samples.clear();
            if let Some(pen) = pen_input.as_mut() {
                pen.read_samples(&mut pen_samples);
            }
            // The pen also reports while it hovers, such as when it is put away
            // next to the screen. Only contact counts as use.
            let pen_used = pen_samples.iter().any(|sample| sample.touching);
            if asleep {
                pen_samples.clear();
                if matches!(stroke, Stroke::Pointer) {
                    let _ = self
                        .window
                        .dispatch_event_with_result(WindowEvent::PointerExited);
                }
                stroke = Stroke::None;
                self.pen.ink.borrow_mut().lift();
            }
            let batch_start = Instant::now();
            let mut changed: Option<Rect> = None;
            for sample in &pen_samples {
                let (x, y) = view(turns.input).to_app(sample.x, sample.y);
                let position = LogicalPosition::new(x, y);
                let button = PointerEventButton::Left;

                if sample.touching && matches!(stroke, Stroke::None) {
                    stroke = if self.pen.ink.borrow().area().is_some_and(|a| a.contains(x, y)) {
                        Stroke::Ink(Instant::now(), StrokeInfo::default())
                    } else {
                        let _ = self.window.dispatch_event_with_result(
                            WindowEvent::PointerPressed { position, button },
                        );
                        Stroke::Pointer
                    };
                }
                match (&mut stroke, sample.touching) {
                    (Stroke::Ink(_, info), true) => {
                        info.samples += 1;
                        info.max_pressure = info.max_pressure.max(sample.pressure);
                        info.eraser |= sample.eraser;
                        let dirty =
                            self.pen.ink.borrow_mut().stroke_to(
                                x,
                                y,
                                sample.pressure,
                                sample.eraser,
                            );
                        changed = match (changed, dirty) {
                            (Some(a), Some(b)) => Some(a.union(b)),
                            (a, b) => a.or(b),
                        };
                    }
                    (Stroke::Ink(started, info), false) => {
                        info.duration = started.elapsed();
                        let info = *info;
                        stroke = Stroke::None;
                        self.pen.ink.borrow_mut().lift();
                        if let Some(callback) = self.pen.on_stroke.borrow_mut().as_mut() {
                            callback(info);
                        }
                    }
                    (Stroke::Pointer, true) => {
                        let _ = self
                            .window
                            .dispatch_event_with_result(WindowEvent::PointerMoved { position });
                    }
                    (Stroke::Pointer, false) => {
                        stroke = Stroke::None;
                        let _ = self.window.dispatch_event_with_result(
                            WindowEvent::PointerReleased { position, button },
                        );
                    }
                    (Stroke::None, _) => {}
                }
            }
            if let Some(rect) = changed {
                let rect = view(applied_rotation).rect_to_panel(rect);
                let ink = self.pen.ink.borrow();
                draw_ink(&mut frame_buffer, &ink, &rgb_buffer, view(applied_rotation), rect);
                ink_updates.add(rect);
            }
            let drawing = matches!(stroke, Stroke::Ink(..));
            if let Some(rect) = ink_updates.take_due(Instant::now(), !drawing) {
                frame_buffer.refresh_ink(rect);
                if let Stroke::Ink(_, info) = &mut stroke {
                    info.updates += 1;
                    info.slowest_update = info.slowest_update.max(batch_start.elapsed());
                }
            }

            let pen_near = pen_input.as_ref().is_some_and(|pen| pen.near());
            let touched = file_descriptors[0].revents & libc::POLLIN != 0;
            touch_input.poll(&self.window, view(turns.input), pen_near || asleep);
            if touched || pen_used {
                if !asleep {
                    self.pen.last_input.set(Instant::now());
                } else if let Some(callback) = self.pen.on_input_asleep.borrow_mut().as_mut() {
                    callback();
                }
            }

            // Read again, since a callback above may have changed it.
            let picture_rotation = orientation
                .turns(self.rotation.load(Ordering::Relaxed))
                .picture;
            let rotation_changed = picture_rotation != applied_rotation;
            if rotation_changed {
                let size = window_size(picture_rotation);
                if size != window_size(applied_rotation) {
                    // The drawing is placed for the old layout. The app places it
                    // again below. After a half turn the layout is still the same,
                    // so the app wouldn't notice.
                    self.pen.ink.borrow_mut().place(None);
                }
                applied_rotation = picture_rotation;
                self.window.set_size(size);
                self.window.request_redraw();
            }

            // After a turn this also lets the app react to its new size, so that
            // the first picture is already the right one.
            slint::platform::update_timers_and_animations();

            if self.pen.ink_changed.take() {
                ink_updates.cancel();
                let ink = self.pen.ink.borrow();
                if let Some(area) = ink.area() {
                    let area = view(applied_rotation).rect_to_panel(area);
                    draw_ink(&mut frame_buffer, &ink, &rgb_buffer, view(applied_rotation), area);
                    frame_buffer.refresh_region(
                        slint::PhysicalPosition::new(area.x0 as i32, area.y0 as i32),
                        slint::PhysicalSize::new(
                            (area.x1 - area.x0) as u32,
                            (area.y1 - area.y0) as u32,
                        ),
                    );
                }
            }
            let black_and_white = self.black_and_white.load(Ordering::Relaxed);
            let picture_view = view(applied_rotation);
            let ink = self.pen.ink.borrow();
            let full_refresh = self.pen.full_refresh.take() || rotation_changed;
            let ink_on_panel = ink.area().map(|area| picture_view.rect_to_panel(area));
            let drawn = self.window.draw_if_needed(|renderer| {
                renderer.set_rendering_rotation(match applied_rotation {
                    90 => RenderingRotation::Rotate90,
                    180 => RenderingRotation::Rotate180,
                    270 => RenderingRotation::Rotate270,
                    _ => RenderingRotation::NoRotation,
                });
                if full_refresh {
                    renderer.set_repaint_buffer_type(RepaintBufferType::NewBuffer);
                    renderer.set_repaint_buffer_type(RepaintBufferType::ReusedBuffer);
                }
                let dirty = renderer.render(&mut rgb_buffer, width);
                let origin = dirty.bounding_box_origin();
                let size = dirty.bounding_box_size();
                let (x0, y0) = (origin.x as usize, origin.y as usize);
                let (w, h) = (size.width as usize, size.height as usize);

                let gray = &mut gray_buffer[..w];
                for y in y0..y0 + h {
                    let start = y * width + x0;
                    gray_line(&rgb_buffer[start..start + w], gray);
                    if let Some(area) = ink_on_panel.filter(|a| (a.y0..a.y1).contains(&y)) {
                        add_ink(&ink, picture_view, y, x0.max(area.x0)..(x0 + w).min(area.x1), x0, gray);
                    }
                    // Black-and-white mode forces pure black/white based on threshold
                    if black_and_white {
                        for value in gray.iter_mut() {
                            *value = if *value < 128 { 0x00 } else { 0xff };
                        }
                    }
                    frame_buffer.write_line(y, x0..x0 + w, gray);
                }

                // Every pixel was drawn again, so refresh the whole panel. No ghost
                // of the old picture survives.
                if full_refresh {
                    frame_buffer.refresh_full();
                } else {
                    frame_buffer.refresh_region(origin, size);
                }
            });
            // Without the time that the panel itself takes.
            if drawn && first_picture {
                first_picture = false;
                log::info!("picture: first one {} ms after the start", self.start.elapsed().as_millis());
            } else if drawn && rotation_changed {
                log::info!("picture: turned in {} ms", woke_at.elapsed().as_millis());
            }
        }

        frame_buffer.restore();
        Ok(())
    }
}

/// What the pen has been doing since it touched the glass.
enum Stroke {
    None,
    Ink(Instant, StrokeInfo),
    Pointer,
}

/// Only arithmetic, so that the compiler can do several pixels at a time.
fn gray_line(rgb: &[Rgb8Pixel], gray: &mut [u8]) {
    for (gray, p) in gray.iter_mut().zip(rgb) {
        *gray = ((77 * p.r as u16 + 150 * p.g as u16 + 29 * p.b as u16) >> 8) as u8;
    }
}

/// Blacken the inked pixels of these columns in row `y` of the panel. `line` starts at
/// column `start`.
fn add_ink(ink: &InkLayer, view: View, y: usize, columns: Range<usize>, start: usize, line: &mut [u8]) {
    for x in columns {
        let (app_x, app_y) = view.to_app(x as f32, y as f32);
        if ink.is_inked(app_x as usize, app_y as usize) {
            line[x - start] = 0x00;
        }
    }
}

/// Copy part of the ink layer to the screen, over what Slint last drew there.
/// `rect` is in panel pixels.
fn draw_ink(
    frame_buffer: &mut Framebuffer,
    ink: &InkLayer,
    below: &[Rgb8Pixel],
    view: View,
    rect: Rect,
) {
    let width = frame_buffer.width as usize;
    let mut line = vec![0u8; rect.x1 - rect.x0];
    for y in rect.y0..rect.y1 {
        gray_line(&below[y * width + rect.x0..y * width + rect.x1], &mut line);
        add_ink(ink, view, y, rect.x0..rect.x1, rect.x0, &mut line);
        frame_buffer.write_line(y, rect.x0..rect.x1, &line);
    }
}

fn duration_to_ms(d: Duration) -> libc::c_int {
    // Round up to at least 1 ms. A timeout of 0 makes poll skip the wait
    // entirely, which would spin the CPU if a tiny timer kept re-firing.
    d.as_millis().clamp(1, libc::c_int::MAX as u128) as libc::c_int
}
