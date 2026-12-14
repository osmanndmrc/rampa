//! Opening, filling and emptying folders.

use objc2::DefinedClass;
use objc2_foundation::{NSPoint, NSRect, NSSize};

use super::icon_layer::{IconLayer, PREVIEWS};
use super::{GridView, State, animated, metrics, reduce_motion, without_animation};
use crate::layout::{Arrangement, Folder, Layout};

const OPEN_SECONDS: f64 = 0.28;
const TITLE_SIZE: NSSize = NSSize::new(480.0, 40.0);
const TITLE_GAP: f64 = 14.0;

impl GridView {
    pub(super) fn open_folder(&self, folder: usize, rename: bool) {
        let (name, frame) = {
            let mut guard = self.ivars().state.borrow_mut();
            let state = &mut *guard;
            let Some(tile) = state.items.get(folder) else {
                return;
            };
            let Some(apps) = tile.as_folder().map(|folder| folder.apps.clone()) else {
                return;
            };
            let name = tile.name();
            // Folder position on screen, where its apps will fly out from.
            let mut origin = tile.layer().position();
            origin.x -= state.pager.offset();

            state.open = Some(folder);
            state.main_page = state.pager.page();
            state.next_page = Some(0);
            state.selected = None;
            state.clear_pressed();
            without_animation(|| {
                self.arrange(state);
                if !reduce_motion() {
                    for app in apps.iter().filter_map(|app| state.items.get(*app)) {
                        app.layer().setPosition(origin);
                    }
                }
            });
            animated(OPEN_SECONDS, || self.arrange(state));
            (name, title_frame(state.metrics.panel()))
        };
        if let Some(overlay) = self.overlay() {
            overlay.show_title(&name, frame, rename);
        }
        self.layout_changed();
    }

    /// Returns whether a folder was open.
    pub fn close_folder(&self) -> bool {
        {
            let mut state = self.ivars().state.borrow_mut();
            if !state.leave_folder() {
                return false;
            }
            without_animation(|| self.arrange(&mut state));
        }
        self.hide_title();
        self.layout_changed();
        true
    }

    pub(super) fn hide_title(&self) {
        if let Some(overlay) = self.overlay() {
            overlay.hide_title();
        }
    }

    /// Renames the open folder.
    pub fn rename_folder(&self, name: &str) {
        let mut state = self.ivars().state.borrow_mut();
        let Some(tile) = state.open.and_then(|index| state.items.get_mut(index)) else {
            return;
        };
        if let Some(folder) = tile.as_folder_mut()
            && folder.name != name
        {
            name.clone_into(&mut folder.name);
            tile.update_label();
            state.save_layout();
        }
    }
}

impl State {
    /// Number of apps. Larger item indices are folders.
    pub fn app_count(&self) -> usize {
        self.keys.len()
    }

    /// Switches back to the main grid. The caller has to arrange it.
    pub fn leave_folder(&mut self) -> bool {
        if self.open.take().is_none() {
            return false;
        }
        self.next_page = Some(self.main_page);
        self.selected = None;
        self.clear_pressed();
        true
    }

    pub fn arrangement(&self) -> Arrangement {
        let folders = self.items.iter().skip(self.app_count());
        Arrangement {
            sections: self.sections.clone(),
            folders: folders
                .map(|tile| tile.as_folder().cloned().unwrap_or_default())
                .collect(),
        }
    }

    pub fn save_layout(&mut self) {
        self.layout = Layout::new(&self.arrangement(), &self.keys);
        self.layout.save();
    }

    pub fn folder_mut(&mut self, index: usize) -> Option<&mut Folder> {
        self.items.get_mut(index)?.as_folder_mut()
    }

    /// Redraws the small icons on a folder.
    pub fn refresh_folder(&self, index: usize) {
        let Some(tile) = self.items.get(index) else {
            return;
        };
        let Some(folder) = tile.as_folder() else {
            return;
        };
        let apps = folder.apps.iter().take(PREVIEWS);
        let icons: Vec<_> = apps
            .map(|app| self.items.get(*app).and_then(IconLayer::image))
            .collect();
        tile.set_previews(&icons);
    }

    /// Takes an app out of a folder. A folder with a single app left is
    /// replaced by that app.
    pub fn take_from_folder(&mut self, folder: usize, app: usize) {
        let Some(apps) = self.folder_mut(folder).map(|folder| &mut folder.apps) else {
            return;
        };
        apps.retain(|other| *other != app);
        if apps.len() <= 1 {
            let last = apps.pop();
            replace(&mut self.sections, folder, last);
        }
        self.refresh_folder(folder);
    }
}

/// Swaps an item for another one, or removes it.
pub fn replace(pages: &mut [Vec<usize>], old: usize, new: Option<usize>) {
    for page in pages {
        match (page.iter().position(|item| *item == old), new) {
            (Some(position), Some(new)) => page[position] = new,
            (Some(position), None) => {
                page.remove(position);
            }
            (None, _) => {}
        }
    }
}

fn title_frame(panel: NSRect) -> NSRect {
    NSRect::new(
        NSPoint::new(
            metrics::centre(panel).x - TITLE_SIZE.width / 2.0,
            panel.origin.y + panel.size.height + TITLE_GAP,
        ),
        TITLE_SIZE,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_and_removes() {
        let mut pages = vec![vec![1, 2], vec![3]];
        replace(&mut pages, 2, Some(9));
        assert_eq!(pages, [vec![1, 9], vec![3]]);
        replace(&mut pages, 3, None);
        assert_eq!(pages, [vec![1, 9], vec![]]);
    }
}
