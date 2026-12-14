//! Pure layout arithmetic. Coordinates have their origin at the bottom left,
//! like the unflipped view and layers that use them.

use objc2_foundation::{NSPoint, NSRect, NSSize};

pub const COLUMNS: usize = 7;
pub const ROWS: usize = 5;
pub const PER_PAGE: usize = COLUMNS * ROWS;

const MAX_ICON: f64 = 128.0;
const LABEL_HEIGHT: f64 = 18.0;
const LABEL_GAP: f64 = 6.0;
/// Room for the search field.
const TOP_MARGIN: f64 = 0.10;
/// Room for the page dots.
const BOTTOM_MARGIN: f64 = 0.10;
const SIDE_MARGIN: f64 = 0.08;
const DOT_SIZE: f64 = 8.0;
const DOT_SPACING: f64 = 22.0;

#[derive(Debug, Clone, Copy)]
pub struct Metrics {
    pub size: NSSize,
    icon: f64,
    cell: NSSize,
}

impl Metrics {
    pub fn new(size: NSSize) -> Self {
        let cell = NSSize::new(
            size.width * (1.0 - 2.0 * SIDE_MARGIN) / COLUMNS as f64,
            size.height * (1.0 - TOP_MARGIN - BOTTOM_MARGIN) / ROWS as f64,
        );
        let icon = (cell.width * 0.6)
            .min((cell.height - LABEL_HEIGHT - LABEL_GAP) * 0.85)
            .clamp(0.0, MAX_ICON)
            .floor();
        Self { size, icon, cell }
    }

    pub fn page_count(items: usize) -> usize {
        items.div_ceil(PER_PAGE).max(1)
    }

    /// Cell of an item, relative to the first page.
    pub fn cell(&self, index: usize) -> NSRect {
        let page = (index / PER_PAGE) as f64;
        let column = (index % COLUMNS) as f64;
        let row = (index % PER_PAGE / COLUMNS) as f64;
        NSRect::new(
            NSPoint::new(
                (page * self.size.width + self.size.width * SIDE_MARGIN + column * self.cell.width)
                    .round(),
                (self.size.height * (1.0 - TOP_MARGIN) - (row + 1.0) * self.cell.height).round(),
            ),
            self.cell,
        )
    }

    /// Icon frame inside a cell.
    pub fn icon(&self) -> NSRect {
        let content = self.icon + LABEL_GAP + LABEL_HEIGHT;
        let bottom = (self.cell.height - content) / 2.0;
        NSRect::new(
            NSPoint::new(
                ((self.cell.width - self.icon) / 2.0).round(),
                (bottom + LABEL_HEIGHT + LABEL_GAP).round(),
            ),
            NSSize::new(self.icon, self.icon),
        )
    }

    /// Label frame inside a cell.
    pub fn label(&self) -> NSRect {
        NSRect::new(
            NSPoint::new(4.0, self.icon().origin.y - LABEL_GAP - LABEL_HEIGHT),
            NSSize::new((self.cell.width - 8.0).max(0.0), LABEL_HEIGHT),
        )
    }

    pub fn dot(&self, page: usize, pages: usize) -> NSRect {
        let first = (self.size.width - (pages - 1) as f64 * DOT_SPACING - DOT_SIZE) / 2.0;
        NSRect::new(
            NSPoint::new(
                (first + page as f64 * DOT_SPACING).round(),
                (self.size.height * BOTTOM_MARGIN / 2.0).round(),
            ),
            NSSize::new(DOT_SIZE, DOT_SIZE),
        )
    }

    /// Item whose icon or label is under `point` (view coordinates).
    pub fn item_at(&self, point: NSPoint, page: usize, items: usize) -> Option<usize> {
        let first = page * PER_PAGE;
        (first..items.min(first + PER_PAGE)).find(|&index| {
            let cell = self.cell(index);
            let icon = self.icon();
            let label = self.label();
            let x = point.x + page as f64 * self.size.width - cell.origin.x - icon.origin.x;
            let y = point.y - cell.origin.y;
            (0.0..=icon.size.width).contains(&x)
                && (label.origin.y..=icon.origin.y + icon.size.height).contains(&y)
        })
    }

    pub fn dot_at(&self, point: NSPoint, pages: usize) -> Option<usize> {
        // The dots are tiny, so the whole gap between them counts as a hit.
        let reach = DOT_SPACING / 2.0;
        (0..pages).find(|&page| {
            let dot = self.dot(page, pages);
            let x = point.x - dot.origin.x - DOT_SIZE / 2.0;
            let y = point.y - dot.origin.y - DOT_SIZE / 2.0;
            (-reach..reach).contains(&x) && y.abs() <= reach
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn metrics() -> Metrics {
        Metrics::new(NSSize::new(1440.0, 900.0))
    }

    #[test]
    fn counts_pages() {
        assert_eq!(Metrics::page_count(0), 1);
        assert_eq!(Metrics::page_count(PER_PAGE), 1);
        assert_eq!(Metrics::page_count(PER_PAGE + 1), 2);
    }

    #[test]
    fn fills_rows_from_the_top_left() {
        let m = metrics();
        assert!(m.cell(1).origin.x > m.cell(0).origin.x);
        assert!(m.cell(COLUMNS).origin.y < m.cell(0).origin.y);
        assert_eq!(m.cell(PER_PAGE).origin.x, m.cell(0).origin.x + 1440.0);
    }

    #[test]
    fn content_fits_common_screens() {
        for (w, h) in [
            (1280.0, 800.0),
            (1440.0, 900.0),
            (3840.0, 1600.0),
            (1080.0, 1920.0),
        ] {
            let m = Metrics::new(NSSize::new(w, h));
            assert!(m.label().origin.y >= 0.0, "{w}x{h}");
            assert!(
                m.icon().origin.y + m.icon().size.height <= m.cell.height,
                "{w}x{h}"
            );
            assert!(m.icon >= 48.0, "{w}x{h}");
        }
    }

    #[test]
    fn hit_testing_finds_items_on_the_visible_page() {
        let m = metrics();
        let centre = |index: usize, page: f64| {
            let (cell, icon) = (m.cell(index), m.icon());
            NSPoint::new(
                cell.origin.x + icon.origin.x + icon.size.width / 2.0 - page * 1440.0,
                cell.origin.y + icon.origin.y + icon.size.height / 2.0,
            )
        };
        assert_eq!(m.item_at(centre(8, 0.0), 0, 40), Some(8));
        assert_eq!(m.item_at(centre(36, 1.0), 1, 40), Some(36));
        assert_eq!(m.item_at(centre(39, 1.0), 1, 39), None);
        assert_eq!(m.item_at(NSPoint::new(1.0, 1.0), 0, 40), None);
    }

    #[test]
    fn hit_testing_finds_dots() {
        let m = metrics();
        let dot = m.dot(2, 3);
        assert_eq!(m.dot_at(dot.origin, 3), Some(2));
        assert_eq!(m.dot_at(NSPoint::new(0.0, 0.0), 3), None);
    }
}
