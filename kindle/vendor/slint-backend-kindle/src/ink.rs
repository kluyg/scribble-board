//! Pen ink kept as a layer on top of what Slint draws.
//!
//! Strokes go straight to the screen without a Slint redraw in between. The
//! layer also remembers them, so a later Slint redraw doesn't wipe them out.
//!
//! Added for the Scribe test app; not part of upstream slint-backend-kindle.

/// A rectangle in panel pixels. `x1` and `y1` are exclusive.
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

const ERASER_RADIUS: f32 = 24.0;

pub(crate) fn pen_radius(pressure: f32) -> f32 {
    1.5 + 3.0 * pressure
}

pub(crate) struct InkLayer {
    width: usize,
    height: usize,
    inked: Vec<bool>,
    area: Option<Rect>,
    last: Option<(f32, f32, f32)>,
}

impl InkLayer {
    pub(crate) fn new(width: u32, height: u32) -> Self {
        let (width, height) = (width as usize, height as usize);
        Self {
            width,
            height,
            inked: vec![false; width * height],
            area: None,
            last: None,
        }
    }

    pub(crate) fn area(&self) -> Option<Rect> {
        self.area
    }

    pub(crate) fn set_area(&mut self, area: Rect) {
        let area = Rect {
            x0: area.x0.min(self.width),
            y0: area.y0.min(self.height),
            x1: area.x1.min(self.width),
            y1: area.y1.min(self.height),
        };
        self.area = (area.x0 < area.x1 && area.y0 < area.y1).then_some(area);
    }

    pub(crate) fn is_inked(&self, x: usize, y: usize) -> bool {
        self.inked[y * self.width + x]
    }

    pub(crate) fn clear(&mut self) {
        self.inked.fill(false);
        self.last = None;
    }

    /// Turn the ink and its area by 180 degrees, along with the picture.
    pub(crate) fn turn_over(&mut self) {
        self.inked.reverse();
        self.last = None;
        self.area = self.area.map(|a| Rect {
            x0: self.width - a.x1,
            y0: self.height - a.y1,
            x1: self.width - a.x0,
            y1: self.height - a.y0,
        });
    }

    pub(crate) fn lift(&mut self) {
        self.last = None;
    }

    /// Continue the current stroke to this point, or start one. Returns the
    /// part of the panel that changed.
    pub(crate) fn stroke_to(&mut self, x: f32, y: f32, pressure: f32, erase: bool) -> Option<Rect> {
        let radius = if erase {
            ERASER_RADIUS
        } else {
            pen_radius(pressure)
        };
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
                !erase,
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
                    self.inked[py * self.width + px] = ink;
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
        let mut ink = InkLayer::new(200, 200);
        ink.set_area(Rect { x0: 50, y0: 50, x1: 150, y1: 150 });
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
    fn turns_over_with_the_picture() {
        let mut ink = InkLayer::new(200, 300);
        ink.set_area(Rect { x0: 10, y0: 20, x1: 100, y1: 120 });
        ink.stroke_to(50.0, 60.0, 0.5, false);
        ink.turn_over();
        assert_eq!(ink.area(), Some(Rect { x0: 100, y0: 180, x1: 190, y1: 280 }));
        assert!(ink.is_inked(149, 239) && !ink.is_inked(50, 60));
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
