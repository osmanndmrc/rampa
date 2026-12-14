//! Which item sits in which cell, across all pages.

use super::metrics::Direction;

/// Cells are numbered page by page, row by row. Pages can have free cells at
/// the end.
#[derive(Debug, Default)]
pub struct Slots {
    cells: Vec<Option<usize>>,
    columns: usize,
    per_page: usize,
}

impl Slots {
    pub fn new(pages: &[Vec<usize>], columns: usize, per_page: usize) -> Self {
        let mut cells = Vec::with_capacity(pages.len() * per_page);
        for (page, items) in pages.iter().enumerate() {
            cells.resize(page * per_page, None);
            cells.extend(items.iter().copied().map(Some));
        }
        Self {
            cells,
            columns: columns.max(1),
            per_page: per_page.max(1),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    pub fn len(&self) -> usize {
        self.cells.len()
    }

    pub fn pages(&self) -> usize {
        self.cells.len().div_ceil(self.per_page).max(1)
    }

    pub fn get(&self, slot: usize) -> Option<usize> {
        self.cells.get(slot).copied().flatten()
    }

    /// Pairs of slot and item.
    pub fn iter(&self) -> impl Iterator<Item = (usize, usize)> {
        let cells = self.cells.iter().enumerate();
        cells.filter_map(|(slot, item)| item.map(|item| (slot, item)))
    }

    /// Where the selection goes when an arrow key is pressed.
    pub fn step(&self, from: usize, direction: Direction) -> usize {
        let page = from / self.per_page * self.per_page;
        let row = (from - page) / self.columns;
        let used = |slot: &usize| self.get(*slot).is_some();
        let target = match direction {
            Direction::Left => (0..from).rev().find(used),
            Direction::Right => (from + 1..self.len()).find(used),
            Direction::Up => (row > 0).then(|| from - self.columns),
            Direction::Down => {
                // A shorter row below still takes the selection.
                let next_row = page + (row + 1) * self.columns;
                let below = from + self.columns;
                let end = (page + self.per_page).min(below + 1);
                (next_row..end).rev().find(used)
            }
        };
        target.unwrap_or(from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Direction::{Down, Left, Right, Up};

    /// Two pages of 2 rows and 3 columns: five items, then two.
    fn slots() -> Slots {
        Slots::new(&[vec![0, 1, 2, 3, 4], vec![5, 6]], 3, 6)
    }

    #[test]
    fn pads_short_pages() {
        let s = slots();
        assert_eq!((s.get(4), s.get(5), s.get(6)), (Some(4), None, Some(5)));
        assert_eq!((s.len(), s.pages()), (8, 2));
        assert_eq!(s.iter().last(), Some((7, 6)));
    }

    #[test]
    fn sideways_steps_skip_free_cells() {
        let s = slots();
        assert_eq!(s.step(4, Right), 6);
        assert_eq!(s.step(6, Left), 4);
        assert_eq!(s.step(0, Left), 0);
        assert_eq!(s.step(7, Right), 7);
    }

    #[test]
    fn vertical_steps_stay_on_the_page() {
        let s = slots();
        assert_eq!(s.step(1, Down), 4);
        assert_eq!(s.step(2, Down), 4);
        assert_eq!(s.step(4, Down), 4);
        assert_eq!(s.step(4, Up), 1);
        assert_eq!(s.step(1, Up), 1);
        assert_eq!(s.step(6, Down), 6);
    }

    #[test]
    fn empty_grid_has_one_page() {
        assert_eq!(Slots::default().len(), 0);
        assert_eq!(Slots::new(&[], 3, 6).pages(), 1);
    }
}
