//! Pure layout arithmetic. Coordinates have their origin at the bottom left,
//! like the unflipped view and layers that use them.

use objc2_foundation::{NSPoint, NSRect, NSSize};

use crate::settings::Settings;

/// Size limit at 100 %. The default 80 % then gives the classic 128 pt.
const MAX_ICON: f64 = 160.0;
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
    columns: usize,
    rows: usize,
    names: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

impl Metrics {
    pub fn new(size: NSSize, settings: &Settings) -> Self {
        let (columns, rows) = (settings.columns.max(1), settings.rows.max(1));
        let cell = NSSize::new(
            size.width * (1.0 - 2.0 * SIDE_MARGIN) / columns as f64,
            size.height * (1.0 - TOP_MARGIN - BOTTOM_MARGIN) / rows as f64,
        );
        let names = settings.show_names;
        let label = if names { LABEL_HEIGHT + LABEL_GAP } else { 0.0 };
        let largest = (cell.width * 0.8)
            .min(cell.height - label - 8.0)
            .clamp(0.0, MAX_ICON);
        Self {
            size,
            icon: (largest * f64::from(settings.icon_size) / 100.0).floor(),
            cell,
            columns,
            rows,
            names,
        }
    }

    pub fn per_page(&self) -> usize {
        self.columns * self.rows
    }

    pub fn page_of(&self, index: usize) -> usize {
        index / self.per_page()
    }

    pub fn page_count(&self, items: usize) -> usize {
        items.div_ceil(self.per_page()).max(1)
    }

    /// Where the selection goes when an arrow key is pressed.
    pub fn step(&self, from: usize, direction: Direction, items: usize) -> usize {
        let last = items.saturating_sub(1);
        let row = from % self.per_page() / self.columns;
        match direction {
            Direction::Left => from.saturating_sub(1),
            Direction::Right => (from + 1).min(last),
            Direction::Up if row > 0 => from - self.columns,
            Direction::Down if row + 1 < self.rows => {
                let below = from + self.columns;
                // A shorter row below still takes the selection.
                let has_row_below = last / self.columns > from / self.columns;
                if has_row_below { below.min(last) } else { from }
            }
            Direction::Up | Direction::Down => from,
        }
    }

    /// Highlight behind the selected item, inside its cell.
    pub fn selection(&self) -> NSRect {
        let icon = self.icon();
        // Icons carry their own transparent margin, so little more is needed.
        let pad = 3.0;
        NSRect::new(
            NSPoint::new(icon.origin.x - pad, icon.origin.y - pad),
            NSSize::new(self.icon + 2.0 * pad, self.icon + 2.0 * pad),
        )
    }

    /// Cell of an item, relative to the first page.
    pub fn cell(&self, index: usize) -> NSRect {
        let page = (index / self.per_page()) as f64;
        let column = (index % self.columns) as f64;
        let row = (index % self.per_page() / self.columns) as f64;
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
        let label = if self.names {
            LABEL_GAP + LABEL_HEIGHT
        } else {
            0.0
        };
        let bottom = (self.cell.height - self.icon - label) / 2.0;
        NSRect::new(
            NSPoint::new(
                ((self.cell.width - self.icon) / 2.0).round(),
                (bottom + label).round(),
            ),
            NSSize::new(self.icon, self.icon),
        )
    }

    /// Label frame inside a cell.
    pub fn label(&self) -> NSRect {
        NSRect::new(
            NSPoint::new(
                4.0,
                if self.names {
                    self.icon().origin.y - LABEL_GAP - LABEL_HEIGHT
                } else {
                    self.icon().origin.y
                },
            ),
            NSSize::new(
                (self.cell.width - 8.0).max(0.0),
                if self.names { LABEL_HEIGHT } else { 0.0 },
            ),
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
        let first = page * self.per_page();
        (first..items.min(first + self.per_page())).find(|&index| {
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
    use crate::settings;

    fn metrics() -> Metrics {
        Metrics::new(NSSize::new(1440.0, 900.0), &Settings::default())
    }

    #[test]
    fn counts_pages() {
        let m = metrics();
        assert_eq!(m.page_count(0), 1);
        assert_eq!(m.page_count(35), 1);
        assert_eq!(m.page_count(36), 2);
    }

    #[test]
    fn fills_rows_from_the_top_left() {
        let m = metrics();
        assert!(m.cell(1).origin.x > m.cell(0).origin.x);
        assert!(m.cell(7).origin.y < m.cell(0).origin.y);
        assert_eq!(m.cell(35).origin.x, m.cell(0).origin.x + 1440.0);
    }

    #[test]
    fn content_fits_every_setting_on_common_screens() {
        for (w, h) in [
            (1280.0, 800.0),
            (1440.0, 900.0),
            (3840.0, 1600.0),
            (1080.0, 1920.0),
        ] {
            for (columns, rows) in [(4, 3), (7, 5), (12, 8)] {
                for (icon_size, show_names) in [(50, true), (100, true), (100, false)] {
                    let settings = Settings {
                        columns,
                        rows,
                        icon_size,
                        show_names,
                        ..Settings::default()
                    };
                    assert!(settings::COLUMNS.contains(&columns));
                    let m = Metrics::new(NSSize::new(w, h), &settings);
                    let icon = m.icon();
                    let case = format!("{w}x{h} {settings:?}");
                    assert!(m.label().origin.y >= 0.0, "{case}");
                    assert!(icon.origin.y + icon.size.height <= m.cell.height, "{case}");
                    assert!(icon.origin.x >= 0.0, "{case}");
                    assert!(icon.size.width >= 20.0, "{case}");
                }
            }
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

    #[test]
    fn arrows_move_within_bounds() {
        use Direction::{Down, Left, Right, Up};
        let m = metrics();
        assert_eq!(m.step(0, Left, 40), 0);
        assert_eq!(m.step(34, Right, 40), 35);
        assert_eq!(m.step(39, Right, 40), 39);
        assert_eq!(m.step(3, Up, 40), 3);
        assert_eq!(m.step(10, Up, 40), 3);
        assert_eq!(m.step(3, Down, 40), 10);
        // Last row of a page does not spill onto the next one.
        assert_eq!(m.step(30, Down, 40), 30);
        // Nine items: the second row only has two.
        assert_eq!(m.step(5, Down, 9), 8);
        assert_eq!(m.step(7, Down, 9), 7);
    }
}
