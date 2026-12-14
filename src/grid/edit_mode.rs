//! Rearranging apps by dragging them.

use std::ptr::NonNull;

use block2::RcBlock;
use objc2::DefinedClass;
use objc2::rc::{Retained, Weak};
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSNumber, NSPoint, NSTimer, ns_string};
use objc2_quartz_core::{CABasicAnimation, CAMediaTiming};

use super::{GridView, State, animated, without_animation};
use crate::layout::{self, Arrangement, Layout};

/// Holding an icon this long starts the edit mode.
const HOLD_SECONDS: f64 = 0.5;
/// Movement, in points, that turns a press into a drag.
const DRAG_DISTANCE: f64 = 6.0;
/// Part of the width at either side that turns the page during a drag.
const EDGE: f64 = 0.04;
const EDGE_SECONDS: f64 = 0.6;
const SHIFT_SECONDS: f64 = 0.25;
const WIGGLE_RADIANS: f64 = 0.022;
const WIGGLE_SECONDS: f64 = 0.13;

#[derive(Default)]
pub struct Edit {
    /// Whether the icons wiggle. Clicks then do not open apps.
    pub active: bool,
    pub drag: Option<Drag>,
    pressed_at: Option<NSPoint>,
    /// Waits either for a long press or for a page turn at the edge.
    timer: Option<Retained<NSTimer>>,
}

pub struct Drag {
    pub item: usize,
    /// All pages without the dragged item.
    pages: Vec<Vec<usize>>,
    /// Page and position where the item would land.
    target: (usize, usize),
    /// From the pointer to the centre of the icon.
    grab: NSPoint,
    pointer: NSPoint,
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
        self.drag_to(&mut state, point);
    }

    /// Returns whether a drag ended, so that the release is not a click.
    pub(super) fn edit_released(&self) -> bool {
        let mut state = self.ivars().state.borrow_mut();
        stop_timer(&mut state);
        state.edit.pressed_at = None;
        self.finish_drag(&mut state, true)
    }

    /// Cancels a drag or else leaves the edit mode. Returns whether there was
    /// anything to cancel.
    pub fn cancel_edit(&self) -> bool {
        {
            let mut state = self.ivars().state.borrow_mut();
            stop_timer(&mut state);
            state.edit.pressed_at = None;
            state.clear_pressed();
            if self.finish_drag(&mut state, false) {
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
        let still = NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion();
        for (index, item) in state.items.iter().enumerate() {
            if !active {
                item.layer().removeAnimationForKey(ns_string!("wiggle"));
            } else if !still {
                item.layer()
                    .addAnimation_forKey(&wiggle(index), Some(ns_string!("wiggle")));
            }
        }
    }

    /// Takes the pressed icon out of its page and puts it under the pointer.
    fn lift(&self, state: &mut State, point: NSPoint) {
        let Some((slot, item)) = state
            .pressed
            .take()
            .and_then(|slot| Some((slot, state.slots.get(slot)?)))
        else {
            return;
        };
        let cell = state.metrics.cell(slot);
        let centre = NSPoint::new(
            cell.origin.x + cell.size.width / 2.0 - state.pager.offset(),
            cell.origin.y + cell.size.height / 2.0,
        );
        let capacity = state.metrics.per_page();
        let mut pages = layout::to_pages(&state.sections, capacity);
        for page in &mut pages {
            page.retain(|other| *other != item);
        }
        state.selected = None;
        state.edit.drag = Some(Drag {
            item,
            pages,
            target: (slot / capacity, slot % capacity),
            grab: NSPoint::new(centre.x - point.x, centre.y - point.y),
            pointer: point,
        });

        let Some(icon) = state.items.get(item) else {
            return;
        };
        without_animation(|| {
            self.ivars().stage.addSublayer(icon.layer());
            icon.layer().setPosition(centre);
            icon.set_pressed(false);
        });
        animated(SHIFT_SECONDS, || icon.set_lifted(true));
        // Adds the free page at the end.
        without_animation(|| self.arrange(state));
    }

    fn drag_to(&self, state: &mut State, point: NSPoint) {
        let Some(drag) = &mut state.edit.drag else {
            return;
        };
        drag.pointer = point;
        let centre = drag.centre();
        if let Some(icon) = state.items.get(drag.item) {
            without_animation(|| icon.layer().setPosition(centre));
        }
        if self.edge_direction(state).is_none() {
            stop_timer(state);
        } else if state.edit.timer.is_none() {
            self.start_timer(state, EDGE_SECONDS, Self::turn_at_edge);
        }
        self.retarget(state);
    }

    /// Makes room where the dragged icon would land.
    fn retarget(&self, state: &mut State) {
        let page = state.pager.page();
        let Some(drag) = &mut state.edit.drag else {
            return;
        };
        let length = drag.pages.get(page).map_or(0, Vec::len);
        let capacity = state.metrics.per_page();
        let position = state.metrics.position_at(drag.centre());
        let target = (page, position.min(length).min(capacity - 1));
        if drag.target != target {
            drag.target = target;
            animated(SHIFT_SECONDS, || self.arrange(state));
        }
    }

    fn edge_direction(&self, state: &State) -> Option<isize> {
        let x = state.edit.drag.as_ref()?.pointer.x;
        let width = state.metrics.size.width;
        let last = state.pager.pages() - 1;
        if x < width * EDGE && state.pager.page() > 0 {
            Some(-1)
        } else if x > width * (1.0 - EDGE) && state.pager.page() < last {
            Some(1)
        } else {
            None
        }
    }

    fn turn_at_edge(&self) {
        let direction = {
            let mut state = self.ivars().state.borrow_mut();
            stop_timer(&mut state);
            self.edge_direction(&state)
        };
        let Some(direction) = direction else { return };
        self.change_page(|pager| pager.turn(direction));
        let mut state = self.ivars().state.borrow_mut();
        self.retarget(&mut state);
        // Keeps turning while the pointer stays at the edge.
        if self.edge_direction(&state).is_some() {
            self.start_timer(&mut state, EDGE_SECONDS, Self::turn_at_edge);
        }
    }

    fn finish_drag(&self, state: &mut State, keep: bool) -> bool {
        let Some(drag) = state.edit.drag.take() else {
            return false;
        };
        if keep {
            let capacity = state.metrics.per_page();
            let sections = layout::to_sections(drag.preview(capacity), capacity);
            if sections != state.sections {
                state.sections = sections;
                let arrangement = Arrangement {
                    sections: state.sections.clone(),
                    folders: Vec::new(),
                };
                state.layout = Layout::new(&arrangement, &state.keys);
                state.layout.save();
            }
        }
        if let Some(icon) = state.items.get(drag.item) {
            without_animation(|| {
                self.ivars().pages.addSublayer(icon.layer());
                let centre = drag.centre();
                icon.layer()
                    .setPosition(NSPoint::new(centre.x + state.pager.offset(), centre.y));
            });
        }
        animated(SHIFT_SECONDS, || {
            // Frames can only be set once the icon has its normal scale again.
            if let Some(icon) = state.items.get(drag.item) {
                icon.set_lifted(false);
            }
            self.arrange(state);
        });
        true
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

pub(super) fn stop_timer(state: &mut State) {
    if let Some(timer) = state.edit.timer.take() {
        timer.invalidate();
    }
}

fn wiggle(index: usize) -> Retained<CABasicAnimation> {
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
    wiggle
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drag(pages: Vec<Vec<usize>>, target: (usize, usize)) -> Drag {
        Drag {
            item: 9,
            pages,
            target,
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
}
