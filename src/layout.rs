//! The user's arrangement of apps.
//!
//! The order is stored in sections. A section flows over as many pages as it
//! needs, and the next one starts on a fresh page. This keeps half-empty pages
//! the user made, yet still refills pages when the grid size changes.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::storage;

const FILE: &str = "layout.json";

/// Empty until the user moves something; apps are then sorted by name.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Layout {
    sections: Vec<Vec<String>>,
}

impl Layout {
    pub fn load() -> Self {
        storage::load(FILE)
    }

    pub fn save(&self) {
        storage::save(FILE, self);
    }

    /// `keys` identify the items that `sections` refers to by index.
    pub fn new(sections: &[Vec<usize>], keys: &[String]) -> Self {
        let name = |index: &usize| keys.get(*index).cloned();
        Self {
            sections: sections
                .iter()
                .map(|section| section.iter().filter_map(name).collect())
                .collect(),
        }
    }

    /// Arranges the items with these keys. Unknown ones go to the end, in the
    /// given order, and saved ones that are gone are left out.
    pub fn arrange(&self, keys: &[String]) -> Vec<Vec<usize>> {
        let mut remaining: HashMap<&str, usize> = keys
            .iter()
            .enumerate()
            .map(|(index, key)| (key.as_str(), index))
            .collect();
        let mut sections: Vec<Vec<usize>> = self
            .sections
            .iter()
            .map(|section| {
                let known = section.iter();
                known
                    .filter_map(|key| remaining.remove(key.as_str()))
                    .collect()
            })
            .collect();
        sections.retain(|section| !section.is_empty());

        let mut new: Vec<_> = remaining.into_values().collect();
        new.sort_unstable();
        match sections.last_mut() {
            Some(last) => last.extend(new),
            None => sections.push(new),
        }
        sections
    }
}

pub fn to_pages(sections: &[Vec<usize>], capacity: usize) -> Vec<Vec<usize>> {
    sections
        .iter()
        .flat_map(|section| section.chunks(capacity.max(1)))
        .map(<[usize]>::to_vec)
        .collect()
}

/// Full pages are joined with the page after them.
pub fn to_sections(pages: Vec<Vec<usize>>, capacity: usize) -> Vec<Vec<usize>> {
    let mut sections: Vec<Vec<usize>> = Vec::new();
    let mut open = false;
    for page in pages.into_iter().filter(|page| !page.is_empty()) {
        let full = page.len() >= capacity;
        match sections.last_mut() {
            Some(last) if open => last.extend(page),
            _ => sections.push(page),
        }
        open = full;
    }
    sections
}

/// Inserts an item. A page that gets too long passes its last item on.
pub fn insert(
    pages: &mut Vec<Vec<usize>>,
    item: usize,
    (page, position): (usize, usize),
    capacity: usize,
) {
    let (mut item, mut position) = (item, position);
    let mut page = page.min(pages.len());
    loop {
        let Some(target) = pages.get_mut(page) else {
            pages.push(vec![item]);
            return;
        };
        target.insert(position.min(target.len()), item);
        if target.len() <= capacity {
            return;
        }
        let Some(pushed) = target.pop() else { return };
        (item, position) = (pushed, 0);
        page += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(names: &str) -> Vec<String> {
        names.chars().map(String::from).collect()
    }

    fn layout(sections: &[&str]) -> Layout {
        Layout {
            sections: sections.iter().map(|names| keys(names)).collect(),
        }
    }

    #[test]
    fn untouched_layout_keeps_the_given_order() {
        assert_eq!(Layout::default().arrange(&keys("abc")), [[0, 1, 2]]);
        assert_eq!(Layout::default().arrange(&[]), [Vec::<usize>::new()]);
    }

    #[test]
    fn new_apps_go_last_and_missing_ones_disappear() {
        let arranged = layout(&["cxa", "x", "d"]).arrange(&keys("abcde"));
        assert_eq!(arranged, [vec![2, 0], vec![3, 1, 4]]);
    }

    #[test]
    fn repeated_keys_show_one_item_once() {
        assert_eq!(layout(&["aa", "a"]).arrange(&keys("a")), [[0]]);
    }

    #[test]
    fn survives_a_round_trip() {
        let sections = vec![vec![2, 0], vec![1]];
        let layout = Layout::new(&sections, &keys("abc"));
        let json = serde_json::to_string(&layout).unwrap();
        let read: Layout = serde_json::from_str(&json).unwrap();
        assert_eq!(read.arrange(&keys("abc")), sections);
    }

    #[test]
    fn sections_reflow_when_the_capacity_changes() {
        let sections = [vec![0, 1, 2, 3, 4], vec![5]];
        let pages = to_pages(&sections, 3);
        assert_eq!(pages, [vec![0, 1, 2], vec![3, 4], vec![5]]);
        assert_eq!(to_sections(pages, 3), sections);
        assert_eq!(to_pages(&sections, 9), sections);
    }

    #[test]
    fn inserting_into_a_full_page_pushes_items_on() {
        let mut pages = vec![vec![0, 1], vec![2, 3], vec![4]];
        insert(&mut pages, 9, (0, 1), 2);
        assert_eq!(pages, [vec![0, 9], vec![1, 2], vec![3, 4]]);
        insert(&mut pages, 8, (2, 5), 2);
        assert_eq!(pages, [vec![0, 9], vec![1, 2], vec![3, 4], vec![8]]);
    }

    #[test]
    fn inserting_past_the_end_makes_a_page() {
        let mut pages = vec![vec![0]];
        insert(&mut pages, 1, (7, 3), 2);
        assert_eq!(pages, [vec![0], vec![1]]);
    }

    #[test]
    fn taking_an_item_from_a_full_page_leaves_the_gap_there() {
        // Page one had 0, 1 and 2; the user moved 1 to the last page.
        let sections = to_sections(vec![vec![0, 2], vec![3, 4, 5], vec![6, 1]], 3);
        assert_eq!(
            to_pages(&sections, 3),
            [vec![0, 2], vec![3, 4, 5], vec![6, 1]]
        );
    }
}
