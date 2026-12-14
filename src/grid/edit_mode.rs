//! Rearranging by dragging: moving tiles, and making and filling folders.

use std::ptr::NonNull;

use block2::RcBlock;
use objc2::rc::{Retained, Weak};
use objc2::{DefinedClass, MainThreadOnly};
use objc2_foundation::{NSNumber, NSPoint, NSTimer, ns_string};
use objc2_quartz_core::{CABasicAnimation, CALayer, CAMediaTiming};

use super::icon_layer::IconLayer;
use super::{GridView, State, animated, fly, folder, metrics, reduce_motion, without_animation};
use crate::layout::{self, Folder};

/// Holding an icon this long starts the edit mode.
const HOLD_SECONDS: f64 = 0.5;
/// Movement, in points, that turns a press into a drag.
const DRAG_DISTANCE: f64 = 6.0;
/// Part of the width at either side that turns the page during a drag.
const EDGE: f64 = 0.04;
const SHIFT_SECONDS: f64 = 0.25;
const WIGGLE_RADIANS: f64 = 0.022;
const WIGGLE_SECONDS: f64 = 0.13;

#[derive(Default)]
pub struct Edit {
    /// Whether the icons wiggle. Clicks then do not open apps.
    pub active: bool,
    pub drag: Option<Drag>,
    pressed_at: Option<NSPoint>,
    /// Waits for a long press, or for a drag to rest somewhere.
    timer: Option<Retained<NSTimer>>,
}

pub struct Drag {
    pub item: usize,
    /// All pages without the dragged item.
    pages: Vec<Vec<usize>>,
    /// Page and position where the item would land.
    target: (usize, usize),
    /// Item to drop into instead.
    merge: Option<usize>,
    /// Folder the item was dragged out of.
    from_folder: Option<usize>,
    /// What happens once the drag rests long enough.
    pending: Option<Intent>,
    /// From the pointer to the centre of the icon.
    grab: NSPoint,
    pointer: NSPoint,
}

/// What the position of a dragged icon asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Intent {
    Insert(usize, usize),
    Merge(usize),
    LeaveFolder,
    TurnPage(isize),
}

impl Intent {
    /// Short rests filter out positions the icon only passes on its way.
    fn delay(self) -> f64 {
        match self {
            Self::Merge(_) => 0.0,
            Self::Insert(..) => 0.15,
            Self::LeaveFolder => 0.25,
            Self::TurnPage(_) => 0.6,
        }
    }
}

impl Drag {
    pub fn preview(&self, capacity: usize) -> Vec<Vec<usize>> {
        let mut pages = self.pages.clone();
        layout::insert(&mut pages, self.item, self.target, capacity);
        pages
    }

    /// Includes an empty last page to drop the item on.
    pub fn page_count(&self) -> usize {
        let has_free_page = self.pages.last().is_some_and(Vec::is_empty);
        self.pages.len() + usize::from(!has_free_page)
    }

    fn centre(&self) -> NSPoint {
        NSPoint::new(self.pointer.x + self.grab.x, self.pointer.y + self.grab.y)
    }

    /// Where the item goes when it is over `position` of `page`, left or right
    /// of the centre. The gap kept for it does not count as a position.
    fn insertion(&self, page: usize, position: usize, right: bool, capacity: usize) -> Intent {
        let length = self.pages.get(page).map_or(0, Vec::len);
        let gap_before = self.target.0 == page && self.target.1 < position;
        let position = position - usize::from(gap_before) + usize::from(right);
        Intent::Insert(page, position.min(length).min(capacity - 1))
    }
}

impl GridView {
    /// Called after an icon was pressed.
    pub(super) fn edit_pressed(&self, point: NSPoint) {
        let mut state = self.ivars().state.borrow_mut();
        // Search results have no arrangement of their own.
        if state.pressed.is_none() || !state.query.is_empty() {
            return;
        }
        state.edit.pressed_at = Some(point);
        if !state.edit.active {
            self.start_timer(&mut state, HOLD_SECONDS, |grid| grid.set_editing(true));
        }
    }

    pub(super) fn edit_dragged(&self, point: NSPoint) {
        {
            let mut state = self.ivars().state.borrow_mut();
            if state.edit.drag.is_none() {
                let Some(start) = state.edit.pressed_at else {
                    return;
                };
                if (point.x - start.x).hypot(point.y - start.y) < DRAG_DISTANCE {
                    return;
                }
                stop_timer(&mut state);
                self.lift(&mut state, start);
            }
        }
        self.drag_to(point);
    }

    /// Returns whether a drag ended, so that the release is not a click.
    pub(super) fn edit_released(&self) -> bool {
        let created = {
            let mut state = self.ivars().state.borrow_mut();
            stop_timer(&mut state);
            state.edit.pressed_at = None;
            if state.edit.drag.is_none() {
                return false;
            }
            self.finish_drag(&mut state, true)
        };
        if let Some(folder) = created {
            self.open_folder(folder, true);
        }
        true
    }

    /// Cancels a drag or else leaves the edit mode. Returns whether there was
    /// anything to cancel.
    pub fn cancel_edit(&self) -> bool {
        {
            let mut state = self.ivars().state.borrow_mut();
            stop_timer(&mut state);
            state.edit.pressed_at = None;
            state.clear_pressed();
            if state.edit.drag.is_some() {
                self.finish_drag(&mut state, false);
                return true;
            }
            if !state.edit.active {
                return false;
            }
        }
        self.set_editing(false);
        true
    }

    pub fn stop_editing(&self) {
        while self.cancel_edit() {}
    }

    fn set_editing(&self, active: bool) {
        let mut state = self.ivars().state.borrow_mut();
        if state.edit.active == active {
            return;
        }
        state.edit.active = active;
        if let Some(item) = state.pressed.and_then(|slot| state.item(slot)) {
            item.set_pressed(false);
        }
        for (index, item) in state.items.iter().enumerate() {
            set_wiggling(item.layer(), active, index);
        }
    }

    /// Takes the pressed icon out of its page and puts it under the pointer.
    fn lift(&self, state: &mut State, point: NSPoint) {
        let Some((slot, item)) = state
            .clear_pressed()
            .and_then(|slot| Some((slot, state.slots.get(slot)?)))
        else {
            return;
        };
        let cell = metrics::centre(state.metrics.cell(slot));
        let centre = NSPoint::new(cell.x - state.pager.offset(), cell.y);
        let capacity = state.metrics.per_page();
        let mut pages = state.pages();
        for page in &mut pages {
            page.retain(|other| *other != item);
        }
        state.selected = None;
        state.edit.drag = Some(Drag {
            item,
            pages,
            target: (slot / capacity, slot % capacity),
            merge: None,
            from_folder: None,
            pending: None,
            grab: NSPoint::new(centre.x - point.x, centre.y - point.y),
            pointer: point,
        });

        let Some(icon) = state.items.get(item) else {
            return;
        };
        without_animation(|| {
            self.ivars().stage.addSublayer(icon.layer());
            icon.layer().setPosition(centre);
        });
        animated(SHIFT_SECONDS, || icon.set_lifted(true));
        // Adds the free page at the end.
        without_animation(|| self.arrange(state));
    }

    fn drag_to(&self, point: NSPoint) {
        let ready = {
            let mut guard = self.ivars().state.borrow_mut();
            let state = &mut *guard;
            let Some(drag) = &mut state.edit.drag else {
                return;
            };
            drag.pointer = point;
            let centre = drag.centre();
            if let Some(icon) = state.items.get(drag.item) {
                without_animation(|| icon.layer().setPosition(centre));
            }

            let intent = state.intent();
            let Some(drag) = &mut state.edit.drag else {
                return;
            };
            if let Some(old) = drag.merge
                && intent != Some(Intent::Merge(old))
            {
                drag.merge = None;
                if let Some(tile) = state.items.get(old) {
                    animated(SHIFT_SECONDS, || tile.set_targeted(false));
                }
            }
            if drag.pending == intent {
                return;
            }
            drag.pending = intent;
            match intent {
                None => {
                    stop_timer(state);
                    None
                }
                Some(intent) if intent.delay() == 0.0 => {
                    stop_timer(state);
                    Some(intent)
                }
                Some(intent) => {
                    self.start_timer(state, intent.delay(), Self::drag_rested);
                    None
                }
            }
        };
        if let Some(intent) = ready {
            self.apply(intent);
        }
    }

    fn drag_rested(&self) {
        let intent = {
            let mut state = self.ivars().state.borrow_mut();
            stop_timer(&mut state);
            let drag = state.edit.drag.as_mut();
            drag.and_then(|drag| drag.pending)
        };
        if let Some(intent) = intent {
            self.apply(intent);
        }
    }

    fn apply(&self, intent: Intent) {
        let pointer = {
            let mut guard = self.ivars().state.borrow_mut();
            let state = &mut *guard;
            let Some(drag) = &mut state.edit.drag else {
                return;
            };
            drag.pending = None;
            let pointer = drag.pointer;
            match intent {
                Intent::Merge(item) => {
                    drag.merge = Some(item);
                    if let Some(tile) = state.items.get(item) {
                        animated(SHIFT_SECONDS, || tile.set_targeted(true));
                    }
                    return;
                }
                Intent::Insert(page, position) => {
                    drag.target = (page, position);
                    animated(SHIFT_SECONDS, || self.arrange(state));
                    return;
                }
                Intent::LeaveFolder => {
                    drag.from_folder = state.open;
                    let page = state.main_page;
                    state.leave_folder();
                    state.update_metrics(self.bounds().size);
                    let pages = state.pages();
                    let last = pages.get(page).map_or(0, Vec::len);
                    if let Some(drag) = &mut state.edit.drag {
                        // A full page has no free cell, so the item would be
                        // pushed to the next one; show it in the last cell.
                        drag.target = (page, last.min(state.metrics.per_page() - 1));
                        drag.pages = pages;
                    }
                    without_animation(|| self.arrange(state));
                }
                Intent::TurnPage(_) => {}
            }
            pointer
        };
        match intent {
            Intent::LeaveFolder => self.hide_title(),
            Intent::TurnPage(direction) => self.change_page(|pager| pager.turn(direction)),
            Intent::Insert(..) | Intent::Merge(_) => {}
        }
        // Something else is under the pointer now. At the edge this also
        // starts waiting for the next page turn.
        self.drag_to(pointer);
    }

    /// Returns a newly created folder.
    fn finish_drag(&self, state: &mut State, keep: bool) -> Option<usize> {
        let drag = state.edit.drag.take()?;
        let before = state.arrangement();
        let mut created = None;
        if keep {
            let capacity = state.metrics.per_page();
            if let Some(target) = drag.merge {
                state.sections = layout::to_sections(drag.pages.clone(), capacity);
                // Dropped back on its own folder, the app only moves to the end.
                if drag.from_folder == Some(target) {
                    if let Some(folder) = state.folder_mut(target) {
                        folder.apps.retain(|app| *app != drag.item);
                        folder.apps.push(drag.item);
                    }
                    state.refresh_folder(target);
                } else {
                    if let Some(folder) = drag.from_folder {
                        state.take_from_folder(folder, drag.item);
                    }
                    created = self.drop_into(state, drag.item, target);
                }
            } else if let Some(folder) = state.open {
                let apps = drag.preview(capacity).concat();
                if let Some(folder) = state.folder_mut(folder) {
                    folder.apps = apps;
                }
                state.refresh_folder(folder);
            } else {
                state.sections = layout::to_sections(drag.preview(capacity), capacity);
                if let Some(folder) = drag.from_folder {
                    state.take_from_folder(folder, drag.item);
                }
            }
            if state.arrangement() != before {
                state.save_layout();
            }
        }

        let mut dropped_at = drag.centre();
        dropped_at.x += state.pager.offset();
        if let Some(icon) = state.items.get(drag.item) {
            without_animation(|| {
                self.ivars().pages.addSublayer(icon.layer());
                icon.layer().setPosition(dropped_at);
            });
        }
        animated(SHIFT_SECONDS, || {
            if let Some(icon) = state.items.get(drag.item) {
                icon.set_lifted(false);
            }
            if let Some(tile) = drag.merge.and_then(|target| state.items.get(target)) {
                tile.set_targeted(false);
            }
            self.arrange(state);
        });
        if let Some(icon) = state.items.get(drag.item) {
            fly(icon.layer(), dropped_at, SHIFT_SECONDS);
        }
        created
    }

    /// Drops an app on a folder, or on another app to make a new folder, which
    /// is then returned.
    fn drop_into(&self, state: &mut State, app: usize, target: usize) -> Option<usize> {
        if let Some(folder) = state.folder_mut(target) {
            folder.apps.push(app);
            state.refresh_folder(target);
            return None;
        }
        let folder = Folder {
            name: String::new(),
            apps: vec![target, app],
        };
        let index = state.items.len();
        let tile = IconLayer::folder(folder, self.mtm());
        without_animation(|| self.ivars().pages.addSublayer(tile.layer()));
        set_wiggling(tile.layer(), state.edit.active, index);
        state.items.push(tile);
        folder::replace(&mut state.sections, target, Some(index));
        state.refresh_folder(index);
        Some(index)
    }

    fn start_timer(&self, state: &mut State, seconds: f64, action: fn(&Self)) {
        stop_timer(state);
        let this = Weak::from(self);
        let block = RcBlock::new(move |_timer: NonNull<NSTimer>| {
            if let Some(this) = this.load() {
                action(&this);
            }
        });
        // SAFETY: the timer is created and fires on the main thread, the only
        // one this view is used on.
        let timer = unsafe {
            NSTimer::scheduledTimerWithTimeInterval_repeats_block(seconds, false, &block)
        };
        state.edit.timer = Some(timer);
    }
}

impl State {
    /// What the drag asks for, or `None` if that is already shown.
    fn intent(&self) -> Option<Intent> {
        let drag = self.edit.drag.as_ref()?;
        let centre = drag.centre();
        if self.open.is_some() {
            if !metrics::contains(self.metrics.panel(), centre) {
                return Some(Intent::LeaveFolder);
            }
        } else if let Some(direction) = self.edge_direction(drag.pointer.x) {
            return Some(Intent::TurnPage(direction));
        }

        let page = self.pager.page();
        let capacity = self.metrics.per_page();
        let (position, offset) = self.metrics.nearest(centre);
        let intent = match self.slots.get(page * capacity + position) {
            // Over its own gap.
            Some(item) if item == drag.item => return None,
            Some(item) => {
                let icon = self.metrics.icon().size.width;
                let centred = offset.x.abs() < icon * 0.3 && offset.y.abs() < icon * 0.4;
                let is_app = drag.item < self.app_count();
                if centred && is_app && self.open.is_none() {
                    if drag.merge == Some(item) {
                        return None;
                    }
                    return Some(Intent::Merge(item));
                }
                drag.insertion(page, position, offset.x > 0.0, capacity)
            }
            None => drag.insertion(page, capacity, false, capacity),
        };
        (intent != Intent::Insert(drag.target.0, drag.target.1)).then_some(intent)
    }

    fn edge_direction(&self, x: f64) -> Option<isize> {
        let width = self.metrics.size.width;
        let last = self.pager.pages() - 1;
        if x < width * EDGE && self.pager.page() > 0 {
            Some(-1)
        } else if x > width * (1.0 - EDGE) && self.pager.page() < last {
            Some(1)
        } else {
            None
        }
    }
}

fn stop_timer(state: &mut State) {
    if let Some(timer) = state.edit.timer.take() {
        timer.invalidate();
    }
}

fn set_wiggling(layer: &CALayer, active: bool, index: usize) {
    let key = ns_string!("wiggle");
    if !active {
        layer.removeAnimationForKey(key);
        return;
    }
    if reduce_motion() {
        return;
    }
    let wiggle = CABasicAnimation::animationWithKeyPath(Some(ns_string!("transform.rotation.z")));
    // SAFETY: the rotation is animated with numbers.
    unsafe {
        wiggle.setFromValue(Some(&NSNumber::new_f64(-WIGGLE_RADIANS)));
        wiggle.setToValue(Some(&NSNumber::new_f64(WIGGLE_RADIANS)));
    }
    wiggle.setDuration(WIGGLE_SECONDS);
    wiggle.setAutoreverses(true);
    wiggle.setRepeatCount(f32::INFINITY);
    // Neighbours should not move in step.
    wiggle.setTimeOffset(WIGGLE_SECONDS * (index * 7 % 10) as f64 / 5.0);
    layer.addAnimation_forKey(&wiggle, Some(key));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drag(pages: Vec<Vec<usize>>, target: (usize, usize)) -> Drag {
        Drag {
            item: 9,
            pages,
            target,
            merge: None,
            from_folder: None,
            pending: None,
            grab: NSPoint::new(0.0, 0.0),
            pointer: NSPoint::new(0.0, 0.0),
        }
    }

    #[test]
    fn offers_exactly_one_free_page() {
        assert_eq!(drag(vec![vec![0], vec![1]], (0, 0)).page_count(), 3);
        // The dragged item was alone on the last page.
        assert_eq!(drag(vec![vec![0], vec![]], (0, 0)).page_count(), 2);
    }

    #[test]
    fn preview_shows_the_item_at_the_target() {
        let drag = drag(vec![vec![0, 1], vec![2]], (0, 1));
        assert_eq!(drag.preview(3), [vec![0, 9, 1], vec![2]]);
    }

    #[test]
    fn insertion_depends_on_the_half_and_skips_the_gap() {
        // Shown as 0, gap, 1, 2.
        let drag = drag(vec![vec![0, 1, 2]], (0, 1));
        let at = |position, right| drag.insertion(0, position, right, 6);
        assert_eq!(at(0, false), Intent::Insert(0, 0));
        // Right of 0 and left of 1 are both where the gap already is.
        assert_eq!(at(0, true), Intent::Insert(0, 1));
        assert_eq!(at(2, false), Intent::Insert(0, 1));
        assert_eq!(at(2, true), Intent::Insert(0, 2));
        assert_eq!(at(3, true), Intent::Insert(0, 3));
    }

    #[test]
    fn insertion_stays_on_a_full_or_missing_page() {
        let drag = drag(vec![vec![0], vec![1, 2]], (0, 0));
        assert_eq!(drag.insertion(1, 1, true, 2), Intent::Insert(1, 1));
        assert_eq!(drag.insertion(2, 2, false, 2), Intent::Insert(2, 0));
    }
}
