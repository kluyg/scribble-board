//! Pen ink kept as a layer on top of what Slint draws.
//!
//! Strokes go straight to the screen without a Slint redraw in between. The
//! layer also remembers them, so a later Slint redraw doesn't wipe them out.
//!
//! Positions are in the app's pixels. The drawing is a square of fixed size that
//! the app places somewhere in its window, so turning the screen only moves it.
//!
//! Added for Scribble Board; not part of upstream slint-backend-kindle.

use std::time::{Duration, Instant};

/// A rectangle in pixels. `x1` and `y1` are exclusive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Rect {
    pub x0: usize,
    pub y0: usize,
    pub x1: usize,
    pub y1: usize,
}

impl Rect {
    pub(crate) fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x0 as f32 && x < self.x1 as f32 && y >= self.y0 as f32 && y < self.y1 as f32
    }

    pub(crate) fn union(self, other: Rect) -> Rect {
        Rect {
            x0: self.x0.min(other.x0),
            y0: self.y0.min(other.y0),
            x1: self.x1.max(other.x1),
            y1: self.y1.max(other.y1),
        }
    }
}

/// Shortest time between two ink updates of the screen. The pen reports about 360
/// times a second. Asking for an update each time queues them faster than the
/// screen can show them, and the line falls further and further behind.
const UPDATE_INTERVAL: Duration = Duration::from_millis(20);

/// Collects the parts of the screen that ink has changed, and says when to ask
/// for the next update.
#[derive(Default)]
pub(crate) struct UpdatePacer {
    pending: Option<Rect>,
    last: Option<Instant>,
}

impl UpdatePacer {
    pub(crate) fn add(&mut self, rect: Rect) {
        self.pending = Some(self.pending.map_or(rect, |pending| pending.union(rect)));
    }

    pub(crate) fn cancel(&mut self) {
        self.pending = None;
    }

    /// How long until [`take_due`](Self::take_due) has something to show.
    pub(crate) fn wait(&self, now: Instant) -> Option<Duration> {
        self.pending?;
        let since = self.last.map_or(UPDATE_INTERVAL, |last| now - last);
        Some(UPDATE_INTERVAL.saturating_sub(since))
    }

    /// What to update now, if anything. `lifted` skips the wait, so that the end
    /// of a stroke shows at once.
    pub(crate) fn take_due(&mut self, now: Instant, lifted: bool) -> Option<Rect> {
        if !lifted && self.wait(now) != Some(Duration::ZERO) {
            return None;
        }
        let rect = self.pending.take()?;
        self.last = Some(now);
        Some(rect)
    }
}

/// A square black-and-white picture, one bit per pixel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drawing {
    side: usize,
    /// Rows from top to bottom, each padded to whole bytes. The leftmost pixel is
    /// the highest bit, and 1 is ink.
    bits: Vec<u8>,
}

impl Drawing {
    pub fn new(side: usize) -> Self {
        Self {
            side,
            bits: vec![0; side.div_ceil(8) * side],
        }
    }

    /// Returns `None` if `bits` isn't the right length for this size.
    pub fn from_bits(side: usize, bits: Vec<u8>) -> Option<Self> {
        (bits.len() == side.div_ceil(8) * side).then_some(Self { side, bits })
    }

    pub fn side(&self) -> usize {
        self.side
    }

    pub fn bits(&self) -> &[u8] {
        &self.bits
    }

    pub fn is_blank(&self) -> bool {
        self.bits.iter().all(|&byte| byte == 0)
    }

    /// Panics outside the picture.
    pub fn is_inked(&self, x: usize, y: usize) -> bool {
        assert!(x < self.side);
        self.bits[y * self.side.div_ceil(8) + x / 8] & (0x80 >> (x % 8)) != 0
    }

    pub fn set(&mut self, x: usize, y: usize, ink: bool) {
        assert!(x < self.side);
        let byte = &mut self.bits[y * self.side.div_ceil(8) + x / 8];
        if ink {
            *byte |= 0x80 >> (x % 8);
        } else {
            *byte &= !(0x80 >> (x % 8));
        }
    }
}

/// What the pen's tip does. The eraser end always erases.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PenTool {
    #[default]
    Pen,
    Marker,
    Eraser,
}

impl PenTool {
    fn radius(self, pressure: f32) -> f32 {
        match self {
            Self::Pen => 1.5 + 3.0 * pressure,
            Self::Marker => 8.0 + 8.0 * pressure,
            Self::Eraser => 24.0,
        }
    }
}

/// How many strokes can be undone.
const UNDO_STEPS: usize = 20;

pub(crate) struct InkLayer {
    drawing: Drawing,
    /// Earlier versions of the drawing, latest last.
    undo: Vec<Drawing>,
    tool: PenTool,
    /// Where the drawing is in the app's window, while it is open.
    area: Option<Rect>,
    last: Option<(f32, f32, f32)>,
}

impl InkLayer {
    pub(crate) fn new() -> Self {
        Self {
            drawing: Drawing::new(0),
            undo: Vec::new(),
            tool: PenTool::default(),
            area: None,
            last: None,
        }
    }

    pub(crate) fn load(&mut self, drawing: Drawing) {
        self.drawing = drawing;
        self.undo.clear();
        self.last = None;
    }

    pub(crate) fn drawing(&self) -> &Drawing {
        &self.drawing
    }

    pub(crate) fn set_tool(&mut self, tool: PenTool) {
        self.tool = tool;
    }

    pub(crate) fn area(&self) -> Option<Rect> {
        self.area
    }

    /// Put the drawing's top left corner here, or hide it.
    pub(crate) fn place(&mut self, corner: Option<(usize, usize)>) {
        self.last = None;
        self.area = corner.filter(|_| self.drawing.side > 0).map(|(x, y)| Rect {
            x0: x,
            y0: y,
            x1: x + self.drawing.side,
            y1: y + self.drawing.side,
        });
    }

    pub(crate) fn is_inked(&self, x: usize, y: usize) -> bool {
        self.area.is_some_and(|a| {
            (a.x0..a.x1).contains(&x)
                && (a.y0..a.y1).contains(&y)
                && self.drawing.is_inked(x - a.x0, y - a.y0)
        })
    }

    fn remember(&mut self) {
        if self.undo.len() == UNDO_STEPS {
            self.undo.remove(0);
        }
        self.undo.push(self.drawing.clone());
    }

    /// Returns whether there was anything to undo.
    pub(crate) fn undo(&mut self) -> bool {
        self.last = None;
        let Some(drawing) = self.undo.pop() else {
            return false;
        };
        self.drawing = drawing;
        true
    }

    pub(crate) fn clear(&mut self) {
        self.last = None;
        if !self.drawing.is_blank() {
            self.remember();
            self.drawing = Drawing::new(self.drawing.side);
        }
    }

    pub(crate) fn lift(&mut self) {
        self.last = None;
    }

    /// Continue the current stroke to this point, or start one. Returns the
    /// part of the screen that changed.
    pub(crate) fn stroke_to(
        &mut self,
        x: f32,
        y: f32,
        pressure: f32,
        eraser_end: bool,
    ) -> Option<Rect> {
        if self.last.is_none() {
            self.remember();
        }
        let tool = if eraser_end { PenTool::Eraser } else { self.tool };
        let radius = tool.radius(pressure);
        let (from_x, from_y, from_radius) = self.last.unwrap_or((x, y, radius));
        self.last = Some((x, y, radius));

        let steps = (x - from_x).hypot(y - from_y).ceil().max(1.0) as usize;
        let mut changed: Option<Rect> = None;
        for step in 0..=steps {
            let t = step as f32 / steps as f32;
            let dot = self.stamp(
                from_x + (x - from_x) * t,
                from_y + (y - from_y) * t,
                from_radius + (radius - from_radius) * t,
                tool != PenTool::Eraser,
            );
            changed = match (changed, dot) {
                (Some(a), Some(b)) => Some(a.union(b)),
                (a, b) => a.or(b),
            };
        }
        changed
    }

    fn stamp(&mut self, x: f32, y: f32, radius: f32, ink: bool) -> Option<Rect> {
        let area = self.area?;
        let rect = Rect {
            x0: ((x - radius).floor().max(0.0) as usize).max(area.x0),
            y0: ((y - radius).floor().max(0.0) as usize).max(area.y0),
            x1: ((x + radius).ceil().max(0.0) as usize + 1).min(area.x1),
            y1: ((y + radius).ceil().max(0.0) as usize + 1).min(area.y1),
        };
        if rect.x0 >= rect.x1 || rect.y0 >= rect.y1 {
            return None;
        }
        for py in rect.y0..rect.y1 {
            for px in rect.x0..rect.x1 {
                let (dx, dy) = (px as f32 - x, py as f32 - y);
                if dx * dx + dy * dy <= radius * radius {
                    self.drawing.set(px - area.x0, py - area.y0, ink);
                }
            }
        }
        Some(rect)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layer() -> InkLayer {
        let mut ink = InkLayer::new();
        ink.load(Drawing::new(100));
        ink.place(Some((50, 50)));
        ink
    }

    #[test]
    fn joins_distant_samples_into_an_unbroken_line() {
        let mut ink = layer();
        ink.stroke_to(60.0, 60.0, 0.5, false);
        ink.stroke_to(140.0, 100.0, 0.5, false);
        for x in 60..=140 {
            assert!(ink.is_inked(x, 60 + (x - 60) / 2), "gap at x={x}");
        }
    }

    #[test]
    fn lifting_separates_strokes() {
        let mut ink = layer();
        ink.stroke_to(60.0, 60.0, 0.5, false);
        ink.lift();
        ink.stroke_to(140.0, 60.0, 0.5, false);
        assert!(!ink.is_inked(100, 60));
    }

    #[test]
    fn never_draws_outside_the_area() {
        let mut ink = layer();
        ink.stroke_to(100.0, 100.0, 1.0, false);
        let changed = ink.stroke_to(400.0, 100.0, 1.0, false).unwrap();
        assert!(changed.x1 <= 150);
        assert!(ink.is_inked(149, 100) && !ink.is_inked(150, 100));
        ink.lift();
        assert_eq!(ink.stroke_to(10.0, 10.0, 1.0, false), None);
    }

    #[test]
    fn ink_moves_with_the_drawing() {
        let mut ink = layer();
        ink.stroke_to(60.0, 60.0, 0.5, false);
        ink.place(Some((100, 20)));
        assert!(ink.is_inked(110, 30) && !ink.is_inked(60, 60));
        ink.place(None);
        assert!(!ink.is_inked(110, 30));
        assert!(ink.drawing().is_inked(10, 10));
    }

    #[test]
    fn undoes_strokes_and_clearing_one_at_a_time() {
        let mut ink = layer();
        ink.stroke_to(60.0, 60.0, 0.5, false);
        ink.stroke_to(70.0, 60.0, 0.5, false);
        ink.lift();
        ink.stroke_to(100.0, 100.0, 0.5, false);
        ink.lift();
        ink.clear();
        assert!(ink.drawing().is_blank());
        assert!(ink.undo());
        assert!(ink.is_inked(60, 60) && ink.is_inked(100, 100));
        assert!(ink.undo());
        assert!(ink.is_inked(70, 60) && !ink.is_inked(100, 100));
        assert!(ink.undo());
        assert!(ink.drawing().is_blank());
        assert!(!ink.undo());
    }

    #[test]
    fn tools_differ_in_width_and_the_eraser_tool_erases() {
        let mut ink = layer();
        ink.stroke_to(100.0, 100.0, 0.0, false);
        ink.lift();
        assert!(!ink.is_inked(106, 100));
        ink.set_tool(PenTool::Marker);
        ink.stroke_to(100.0, 100.0, 0.0, false);
        ink.lift();
        assert!(ink.is_inked(106, 100));
        ink.set_tool(PenTool::Eraser);
        ink.stroke_to(100.0, 100.0, 0.0, false);
        assert!(ink.drawing().is_blank());
    }

    #[test]
    fn checks_the_length_of_stored_bits() {
        assert!(Drawing::from_bits(10, vec![0; 20]).is_some());
        assert!(Drawing::from_bits(10, vec![0; 19]).is_none());
    }

    #[test]
    fn groups_updates_without_losing_any() {
        let mut pacer = UpdatePacer::default();
        let start = Instant::now();
        let dot = |x: usize| Rect { x0: x, y0: 0, x1: x + 1, y1: 1 };
        // One second of drawing at the pen's own rate.
        let (mut updates, mut shown_to) = (0, 0);
        for sample in 0..360 {
            pacer.add(dot(sample));
            let now = start + Duration::from_micros(sample as u64 * 2778);
            if let Some(rect) = pacer.take_due(now, false) {
                assert_eq!(rect.x0, shown_to, "a gap in the line");
                shown_to = rect.x1;
                updates += 1;
            }
        }
        assert!((40..=50).contains(&updates), "{updates} updates");
        let end = start + Duration::from_secs(1);
        assert!(pacer.wait(end).is_some());
        assert_eq!(pacer.take_due(end, true).unwrap().x1, 360);
        assert_eq!(pacer.wait(end), None);
    }

    #[test]
    fn erases_and_clears() {
        let mut ink = layer();
        ink.stroke_to(60.0, 100.0, 0.5, false);
        ink.stroke_to(140.0, 100.0, 0.5, false);
        ink.lift();
        ink.stroke_to(100.0, 100.0, 0.5, true);
        assert!(!ink.is_inked(100, 100) && ink.is_inked(60, 100));
        ink.clear();
        assert!(!ink.is_inked(60, 100));
    }
}
