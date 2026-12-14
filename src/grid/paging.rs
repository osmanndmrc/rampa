//! Page position and gesture handling, independent of AppKit.

/// Distance, as a fraction of the page, that turns the page on release.
const TURN_DISTANCE: f64 = 0.3;
/// Final per-event movement, in points, that counts as a flick.
const FLICK: f64 = 6.0;
/// Resistance when pulling past the first or last page.
const EDGE_RESISTANCE: f64 = 0.3;

#[derive(Debug)]
pub struct Pager {
    page: usize,
    pages: usize,
    width: f64,
    /// Finger movement since the gesture began; positive goes forward.
    drag: f64,
    last_delta: f64,
}

impl Pager {
    pub fn new() -> Self {
        Self {
            page: 0,
            pages: 1,
            width: 0.0,
            drag: 0.0,
            last_delta: 0.0,
        }
    }

    pub fn page(&self) -> usize {
        self.page
    }

    pub fn pages(&self) -> usize {
        self.pages
    }

    pub fn resize(&mut self, pages: usize, width: f64) {
        self.pages = pages.max(1);
        self.width = width;
        self.page = self.page.min(self.pages - 1);
        self.drag = 0.0;
    }

    /// How far the content is scrolled, in points.
    pub fn offset(&self) -> f64 {
        let raw = self.page as f64 * self.width + self.drag;
        let end = (self.pages - 1) as f64 * self.width;
        if raw < 0.0 {
            raw * EDGE_RESISTANCE
        } else if raw > end {
            end + (raw - end) * EDGE_RESISTANCE
        } else {
            raw
        }
    }

    pub fn begin(&mut self) {
        self.drag = 0.0;
        self.last_delta = 0.0;
    }

    pub fn drag_by(&mut self, delta: f64) {
        // One gesture turns at most one page.
        self.drag = (self.drag + delta).clamp(-self.width, self.width);
        self.last_delta = delta;
    }

    /// Settles on the page the gesture was heading to.
    pub fn end(&mut self) {
        let turn = if self.last_delta.abs() >= FLICK {
            // A flick back towards the start cancels the turn.
            if self.last_delta * self.drag > 0.0 {
                self.drag.signum() as isize
            } else {
                0
            }
        } else if self.drag.abs() > self.width * TURN_DISTANCE {
            self.drag.signum() as isize
        } else {
            0
        };
        self.drag = 0.0;
        self.turn(turn);
    }

    pub fn turn(&mut self, by: isize) {
        self.go_to(self.page.saturating_add_signed(by));
    }

    pub fn go_to(&mut self, page: usize) {
        self.page = page.min(self.pages - 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pager(page: usize) -> Pager {
        let mut pager = Pager::new();
        pager.resize(3, 1000.0);
        pager.go_to(page);
        pager.begin();
        pager
    }

    #[test]
    fn long_slow_drag_turns_the_page() {
        let mut p = pager(0);
        p.drag_by(400.0);
        p.drag_by(1.0);
        assert_eq!(p.offset(), 401.0);
        p.end();
        assert_eq!((p.page(), p.offset()), (1, 1000.0));
    }

    #[test]
    fn short_slow_drag_returns() {
        let mut p = pager(1);
        p.drag_by(-100.0);
        p.drag_by(-1.0);
        p.end();
        assert_eq!(p.page(), 1);
    }

    #[test]
    fn flick_turns_and_reverse_flick_cancels() {
        let mut p = pager(1);
        p.drag_by(-20.0);
        p.end();
        assert_eq!(p.page(), 0);

        let mut p = pager(1);
        p.drag_by(500.0);
        p.drag_by(-20.0);
        p.end();
        assert_eq!(p.page(), 1);
    }

    #[test]
    fn edges_resist_and_hold() {
        let mut p = pager(2);
        p.drag_by(100.0);
        assert_eq!(p.offset(), 2030.0);
        p.end();
        assert_eq!(p.page(), 2);
    }

    #[test]
    fn shrinking_keeps_the_page_valid() {
        let mut p = pager(2);
        p.resize(1, 1000.0);
        assert_eq!(p.page(), 0);
    }
}
