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
const PANEL_PADDING: f64 = 28.0;
/// Kept free above an open folder's apps for its name and the search field.
const FOLDER_TOP: f64 = 162.0;
const DOT_SIZE: f64 = 8.0;
const DOT_SPACING: f64 = 22.0;

#[derive(Debug, Clone, Copy)]
pub struct Metrics {
    pub size: NSSize,
    /// Where the cells are on each page.
    area: NSRect,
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
        let area = NSRect::new(
            NSPoint::new(size.width * SIDE_MARGIN, size.height * BOTTOM_MARGIN),
            NSSize::new(cell.width * columns as f64, cell.height * rows as f64),
        );
        let names = settings.show_names;
        Self {
            size,
            area,
            icon: icon_size(cell, settings),
            cell,
            columns,
            rows,
            names,
        }
    }

    /// Layout of an open folder: cells as large as in the main grid, but only
    /// as many as needed, in the middle of the screen.
    pub fn folder(size: NSSize, settings: &Settings, apps: usize) -> Self {
        let main = Self::new(size, settings);
        let wanted = (apps as f64 * 1.6).sqrt().ceil() as usize;
        let columns = wanted.max(apps.clamp(1, 3)).min(main.columns);
        let rows = apps.div_ceil(columns).clamp(1, main.rows);
        // Many rows have to move together a little to leave room for the name.
        let bottom = size.height * BOTTOM_MARGIN;
        let room = (size.height - FOLDER_TOP - bottom).max(0.0);
        let cell = NSSize::new(
            main.cell.width,
            main.cell.height.min(room / rows as f64).floor(),
        );
        let area = NSSize::new(cell.width * columns as f64, cell.height * rows as f64);
        let centred = (size.height - area.height) / 2.0;
        Self {
            area: NSRect::new(
                NSPoint::new(
                    ((size.width - area.width) / 2.0).round(),
                    centred.min(size.height - FOLDER_TOP - area.height).round(),
                ),
                area,
            ),
            cell,
            icon: icon_size(cell, settings),
            columns,
            rows,
            ..main
        }
    }

    /// Background of an open folder.
    pub fn panel(&self) -> NSRect {
        inset(self.area, -PANEL_PADDING)
    }

    pub fn per_page(&self) -> usize {
        self.columns * self.rows
    }

    pub fn page_of(&self, index: usize) -> usize {
        index / self.per_page()
    }

    pub fn columns(&self) -> usize {
        self.columns
    }

    /// Cell of the page nearest to `point` (view coordinates), and how far
    /// the point is from its centre.
    pub fn nearest(&self, point: NSPoint) -> (usize, NSPoint) {
        let top = self.area.origin.y + self.area.size.height;
        let column = (point.x - self.area.origin.x) / self.cell.width;
        let row = (top - point.y) / self.cell.height;
        // Casting saturates, so anything left of or above the grid becomes 0.
        let column = (column as usize).min(self.columns - 1);
        let row = (row as usize).min(self.rows - 1);
        let position = row * self.columns + column;
        let centre = centre(self.cell(position));
        (
            position,
            NSPoint::new(point.x - centre.x, point.y - centre.y),
        )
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
                (page * self.size.width + self.area.origin.x + column * self.cell.width).round(),
                (self.area.origin.y + self.area.size.height - (row + 1.0) * self.cell.height)
                    .round(),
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

fn icon_size(cell: NSSize, settings: &Settings) -> f64 {
    let label = if settings.show_names {
        LABEL_HEIGHT + LABEL_GAP
    } else {
        0.0
    };
    let largest = (cell.width * 0.8)
        .min(cell.height - label - 8.0)
        .clamp(0.0, MAX_ICON);
    (largest * f64::from(settings.icon_size) / 100.0).floor()
}

pub fn centre(rect: NSRect) -> NSPoint {
    NSPoint::new(
        rect.origin.x + rect.size.width / 2.0,
        rect.origin.y + rect.size.height / 2.0,
    )
}

pub fn contains(rect: NSRect, point: NSPoint) -> bool {
    (rect.origin.x..=rect.origin.x + rect.size.width).contains(&point.x)
        && (rect.origin.y..=rect.origin.y + rect.size.height).contains(&point.y)
}

fn inset(rect: NSRect, by: f64) -> NSRect {
    NSRect::new(
        NSPoint::new(rect.origin.x + by, rect.origin.y + by),
        NSSize::new(rect.size.width - 2.0 * by, rect.size.height - 2.0 * by),
    )
}

/// The visible part of an app icon, without its transparent margin.
pub fn artwork(icon: NSRect) -> NSRect {
    inset(icon, icon.size.width * 0.0975)
}

/// Position of a small app icon on a folder, in rows of three.
pub fn preview(plate: NSSize, index: usize) -> NSRect {
    let margin = plate.width * 0.1;
    let side = (plate.width - 2.0 * margin) / 3.0;
    let (column, row) = ((index % 3) as f64, (index / 3) as f64);
    NSRect::new(
        NSPoint::new(
            margin + column * side,
            plate.height - margin - (row + 1.0) * side,
        ),
        NSSize::new(side, side),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings;

    fn metrics() -> Metrics {
        Metrics::new(NSSize::new(1440.0, 900.0), &Settings::default())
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
    fn finds_the_nearest_cell() {
        let m = metrics();
        for index in [0, 6, 17, 34] {
            let centre = centre(m.cell(index));
            let (position, offset) = m.nearest(NSPoint::new(centre.x + 5.0, centre.y - 3.0));
            assert_eq!(position, index);
            assert_eq!((offset.x, offset.y), (5.0, -3.0));
        }
        assert_eq!(m.nearest(NSPoint::new(-50.0, 2000.0)).0, 0);
        assert_eq!(m.nearest(NSPoint::new(5000.0, -50.0)).0, 34);
    }

    #[test]
    fn open_folders_are_centred_and_fit() {
        let settings = Settings::default();
        let size = NSSize::new(1440.0, 900.0);
        for apps in [1, 2, 5, 12, 35, 200] {
            let m = Metrics::folder(size, &settings, apps);
            assert!(m.per_page() >= apps.min(35), "{apps}");
            assert!((centre(m.panel()).x - 720.0).abs() <= 1.0, "{apps}");
            assert!(m.panel().origin.y >= 0.0, "{apps}");
            let top = m.panel().origin.y + m.panel().size.height;
            assert!(top <= 900.0 - FOLDER_TOP + PANEL_PADDING, "{apps}");
            assert!(contains(m.panel(), centre(m.cell(0))), "{apps}");
            assert_eq!(m.cell(0).size.width, metrics().cell(0).size.width);
        }
    }

    #[test]
    fn previews_stay_on_the_folder() {
        let plate = NSSize::new(100.0, 100.0);
        let area = NSRect::new(NSPoint::new(0.0, 0.0), plate);
        assert!((0..9).all(|index| contains(area, centre(preview(plate, index)))));
        assert!(preview(plate, 0).origin.y > preview(plate, 3).origin.y);
    }
}
