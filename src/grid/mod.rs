//! The paged icon grid.

mod edit_mode;
mod icon_layer;
mod metrics;
mod paging;
mod slots;

use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{NSColor, NSEvent, NSEventPhase, NSView};
use objc2_foundation::{NSNumber, NSPoint, NSRect, NSSize, ns_string};
use objc2_quartz_core::{
    CABasicAnimation, CALayer, CAMediaTiming, CAMediaTimingFunction, CATextLayer, CATransaction,
    kCAAlignmentCenter, kCAMediaTimingFunctionEaseOut,
};

use crate::catalog::{App, Icon};
use crate::i18n::Text;
use crate::launch;
use crate::layout::{self, Layout};
use crate::search::Searcher;
use crate::settings::Settings;
use crate::window::OverlayWindow;
use edit_mode::Edit;
use icon_layer::IconLayer;
pub use metrics::Direction;
use metrics::Metrics;
use paging::Pager;
use slots::Slots;

const NO_RESULTS_FONT_SIZE: f64 = 28.0;
const TURN_SECONDS: f64 = 0.35;
/// A notched wheel sends bursts; one burst should turn one page.
const WHEEL_PAUSE: Duration = Duration::from_millis(250);

pub struct Ivars {
    /// Contains all other layers, so that they can zoom together.
    stage: Retained<CALayer>,
    /// Holds every page side by side and moves as a whole.
    pages: Retained<CALayer>,
    dots: Retained<CALayer>,
    selection: Retained<CALayer>,
    no_results: Retained<CATextLayer>,
    state: RefCell<State>,
}

struct State {
    items: Vec<IconLayer>,
    /// Identify `items` in the saved layout.
    keys: Vec<String>,
    layout: Layout,
    /// The layout as indices into `items`.
    sections: Vec<Vec<usize>>,
    /// What is on screen: the layout, a drag preview or search results.
    slots: Slots,
    edit: Edit,
    query: String,
    searcher: Searcher,
    settings: Settings,
    /// Both refer to a slot.
    selected: Option<usize>,
    pressed: Option<usize>,
    metrics: Metrics,
    pager: Pager,
    last_wheel_turn: Option<Instant>,
}

define_class!(
    // SAFETY: the overrides keep NSView's contracts and GridView does not
    // implement Drop.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "RampaGridView"]
    #[ivars = Ivars]
    pub struct GridView;

    impl GridView {
        #[unsafe(method(setFrameSize:))]
        fn set_frame_size(&self, size: NSSize) {
            // SAFETY: forwards the original argument to NSView.
            let () = unsafe { msg_send![super(self), setFrameSize: size] };
            self.relayout();
        }

        #[unsafe(method(viewDidChangeBackingProperties))]
        fn backing_changed(&self) {
            // SAFETY: NSView implements this method without arguments.
            let () = unsafe { msg_send![super(self), viewDidChangeBackingProperties] };
            self.relayout();
        }

        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, event: &NSEvent) {
            self.scroll(event);
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            self.press(self.location(event));
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            self.edit_dragged(self.location(event));
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, event: &NSEvent) {
            self.release(self.location(event));
        }
    }
);

impl GridView {
    pub fn new(mtm: MainThreadMarker, frame: NSRect, settings: Settings) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Ivars {
            stage: CALayer::new(),
            pages: CALayer::new(),
            dots: CALayer::new(),
            selection: selection_layer(),
            no_results: no_results_layer(),
            state: RefCell::new(State {
                items: Vec::new(),
                keys: Vec::new(),
                layout: Layout::load(),
                sections: Vec::new(),
                slots: Slots::default(),
                edit: Edit::default(),
                query: String::new(),
                searcher: Searcher::new(),
                metrics: Metrics::new(frame.size, &settings),
                settings,
                selected: None,
                pager: Pager::new(),
                pressed: None,
                last_wheel_turn: None,
            }),
        });
        // SAFETY: NSView's designated initializer with a matching type.
        let this: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };

        let root = CALayer::new();
        let ivars = this.ivars();
        root.addSublayer(&ivars.stage);
        ivars.stage.addSublayer(&ivars.pages);
        ivars.stage.addSublayer(&ivars.dots);
        ivars.stage.addSublayer(&ivars.no_results);
        ivars.pages.addSublayer(&ivars.selection);
        // Setting the layer first makes this a layer-hosting view.
        this.setLayer(Some(&root));
        this.setWantsLayer(true);
        this
    }

    pub fn set_apps(&self, apps: Vec<App>) {
        self.stop_editing();
        let mtm = self.mtm();
        let keys = layout_keys(&apps);
        let items: Vec<_> = apps
            .into_iter()
            .map(|app| IconLayer::new(app, mtm))
            .collect();
        without_animation(|| {
            let mut state = self.ivars().state.borrow_mut();
            for old in &state.items {
                old.layer().removeFromSuperlayer();
            }
            for item in &items {
                self.ivars().pages.addSublayer(item.layer());
            }
            state.items = items;
            state.sections = state.layout.arrange(&keys).sections;
            state.keys = keys;
            state.pressed = None;
        });
        self.relayout();
    }

    /// Plays a zoom around the centre. The icons end up at their normal size.
    pub fn zoom(&self, from: f64, to: f64, seconds: f64) {
        let zoom = CABasicAnimation::animationWithKeyPath(Some(ns_string!("transform.scale")));
        // SAFETY: the scale is animated with numbers.
        unsafe {
            zoom.setFromValue(Some(&NSNumber::new_f64(from)));
            zoom.setToValue(Some(&NSNumber::new_f64(to)));
        }
        zoom.setDuration(seconds);
        self.ivars()
            .stage
            .addAnimation_forKey(&zoom, Some(ns_string!("zoom")));
    }

    pub fn set_settings(&self, settings: Settings) {
        self.ivars().state.borrow_mut().settings = settings;
        self.relayout();
    }

    /// Forgets the user's arrangement and sorts the apps by name.
    pub fn reset_layout(&self) {
        self.stop_editing();
        {
            let mut state = self.ivars().state.borrow_mut();
            state.layout = Layout::default();
            state.layout.save();
            state.sections = state.layout.arrange(&state.keys).sections;
        }
        self.relayout();
    }

    /// Replaces the user's arrangement.
    pub fn set_layout(&self, layout: Layout) {
        self.stop_editing();
        {
            let mut state = self.ivars().state.borrow_mut();
            state.layout = layout;
            state.layout.save();
            state.sections = state.layout.arrange(&state.keys).sections;
        }
        self.relayout();
    }

    /// Shows only matching apps. An empty query shows all of them.
    pub fn set_query(&self, query: &str) {
        let query = query.trim();
        if self.ivars().state.borrow().query == query {
            return;
        }
        self.stop_editing();
        {
            let mut state = self.ivars().state.borrow_mut();
            state.clear_pressed();
            state.query = query.to_owned();
            // Return opens the best match right away.
            state.selected = (!query.is_empty()).then_some(0);
            state.pager.go_to(0);
        }
        self.relayout();
    }

    pub fn move_selection(&self, direction: Direction) {
        let page = {
            let mut state = self.ivars().state.borrow_mut();
            if state.slots.is_empty() || state.edit.active {
                return;
            }
            let next = match state.selected {
                Some(from) => state.slots.step(from, direction),
                None => state.pager.page() * state.metrics.per_page(),
            };
            state.selected = Some(next);
            without_animation(|| self.show_selection(&state));
            state.metrics.page_of(next)
        };
        self.change_page(|pager| pager.go_to(page));
    }

    pub fn change_page_by(&self, pages: isize) {
        self.change_page(|pager| pager.turn(pages));
    }

    pub fn open_selected(&self) {
        let path = {
            let state = self.ivars().state.borrow();
            state.selected.and_then(|index| state.path(index))
        };
        if let Some(path) = path {
            self.open(&path);
        }
    }

    pub fn set_icon(&self, path: &Path, icon: &Icon) {
        let state = self.ivars().state.borrow();
        if let Some(item) = state.items.iter().find(|item| item.app.path == path) {
            item.set_icon(icon);
        }
    }

    fn relayout(&self) {
        without_animation(|| {
            let mut state = self.ivars().state.borrow_mut();
            state.metrics = Metrics::new(self.bounds().size, &state.settings);
            self.ivars().stage.setFrame(self.bounds());
            self.arrange(&mut state);
        });
    }

    /// Puts every icon where it belongs, using the current transaction.
    fn arrange(&self, state: &mut State) {
        let scale = self
            .window()
            .map_or(2.0, |window| window.backingScaleFactor());
        state.fill_slots();
        let pages = match &state.edit.drag {
            Some(drag) => drag.page_count().max(state.slots.pages()),
            None => state.slots.pages(),
        };
        state.pager.resize(pages, state.metrics.size.width);

        let dragged = state.edit.drag.as_ref().map(|drag| drag.item);
        let mut hidden = vec![true; state.items.len()];
        for (slot, index) in state.slots.iter() {
            let Some(item) = state.items.get(index) else {
                continue;
            };
            hidden[index] = false;
            if Some(index) != dragged {
                item.place(state.metrics.cell(slot), &state.metrics, scale);
            }
        }
        for (item, _) in state.items.iter().zip(hidden).filter(|(_, hidden)| *hidden) {
            item.hide();
        }
        without_animation(|| {
            self.show_selection(state);
            self.show_no_results(state, scale);
            self.rebuild_dots(state);
        });
        self.show_position(state);
    }

    fn show_selection(&self, state: &State) {
        let layer = &self.ivars().selection;
        let selected = state
            .selected
            .filter(|slot| state.slots.get(*slot).is_some());
        layer.setHidden(selected.is_none());
        if let Some(index) = selected {
            let cell = state.metrics.cell(index);
            let mut frame = state.metrics.selection();
            frame.origin.x += cell.origin.x;
            frame.origin.y += cell.origin.y;
            layer.setFrame(frame);
            layer.setCornerRadius(frame.size.width * 0.22);
        }
    }

    fn show_no_results(&self, state: &State, scale: f64) {
        let size = state.metrics.size;
        let layer = &self.ivars().no_results;
        layer.setHidden(state.query.is_empty() || !state.slots.is_empty());
        layer.setContentsScale(scale);
        layer.setFrame(NSRect::new(
            NSPoint::new(0.0, (size.height / 2.0).round()),
            NSSize::new(size.width, NO_RESULTS_FONT_SIZE * 1.4),
        ));
    }

    fn rebuild_dots(&self, state: &State) {
        let dots = &self.ivars().dots;
        let pages = state.pager.pages();
        // SAFETY: the layer tree is only touched from the main thread.
        unsafe { dots.setSublayers(None) };
        if pages < 2 {
            return;
        }
        let white = NSColor::whiteColor().CGColor();
        for page in 0..pages {
            let frame = state.metrics.dot(page, pages);
            let dot = CALayer::new();
            dot.setFrame(frame);
            dot.setCornerRadius(frame.size.width / 2.0);
            dot.setBackgroundColor(Some(&white));
            dots.addSublayer(&dot);
        }
    }

    /// Moves the layers to the pager's position, using the current transaction.
    fn show_position(&self, state: &State) {
        self.ivars()
            .pages
            .setPosition(NSPoint::new(-state.pager.offset(), 0.0));
        // SAFETY: the array is read right away and only on the main thread.
        if let Some(dots) = unsafe { self.ivars().dots.sublayers() } {
            for (page, dot) in dots.iter().enumerate() {
                dot.setOpacity(if page == state.pager.page() {
                    1.0
                } else {
                    0.35
                });
            }
        }
    }

    fn change_page(&self, change: impl FnOnce(&mut Pager)) {
        let mut state = self.ivars().state.borrow_mut();
        change(&mut state.pager);
        animated(TURN_SECONDS, || self.show_position(&state));
    }

    fn scroll(&self, event: &NSEvent) {
        if !event.hasPreciseScrollingDeltas() {
            self.scroll_notched(event);
            return;
        }
        // Momentum events have no phase, so they fall through: the page turn
        // animation already covers that movement.
        let phase = event.phase();
        if phase.contains(NSEventPhase::Began) {
            self.ivars().state.borrow_mut().pager.begin();
        }
        if phase.intersects(NSEventPhase::Began | NSEventPhase::Changed) {
            without_animation(|| {
                let mut state = self.ivars().state.borrow_mut();
                state.pager.drag_by(-event.scrollingDeltaX());
                self.show_position(&state);
            });
        } else if phase.intersects(NSEventPhase::Ended | NSEventPhase::Cancelled) {
            self.change_page(Pager::end);
        }
    }

    fn scroll_notched(&self, event: &NSEvent) {
        let (x, y) = (event.scrollingDeltaX(), event.scrollingDeltaY());
        let delta = if x.abs() > y.abs() { x } else { y };
        if delta == 0.0 {
            return;
        }
        let now = Instant::now();
        {
            let mut state = self.ivars().state.borrow_mut();
            if state
                .last_wheel_turn
                .is_some_and(|last| now.duration_since(last) < WHEEL_PAUSE)
            {
                return;
            }
            state.last_wheel_turn = Some(now);
        }
        self.change_page(|pager| pager.turn(if delta < 0.0 { 1 } else { -1 }));
    }

    fn location(&self, event: &NSEvent) -> NSPoint {
        self.convertPoint_fromView(event.locationInWindow(), None)
    }

    fn press(&self, point: NSPoint) {
        {
            let mut state = self.ivars().state.borrow_mut();
            state.pressed = state.slot_at(point);
            if let Some(item) = state.pressed.and_then(|slot| state.item(slot)) {
                without_animation(|| item.set_pressed(true));
            }
        }
        self.edit_pressed(point);
    }

    fn release(&self, point: NSPoint) {
        if self.edit_released() {
            return;
        }
        let mut state = self.ivars().state.borrow_mut();
        let pressed = state.clear_pressed();
        let released = state.slot_at(point);
        let dot = state.metrics.dot_at(point, state.pager.pages());
        let editing = state.edit.active;
        let path = released
            .filter(|_| released == pressed && !editing)
            .and_then(|slot| state.path(slot));
        // Everything below can call back into this view.
        drop(state);

        if let Some(path) = path {
            self.open(&path);
        } else if pressed.is_some() || released.is_some() {
            // Not a click, or one that only starts or continues editing.
        } else if let Some(page) = dot {
            self.change_page(|pager| pager.go_to(page));
        } else if !self.cancel_edit() {
            self.dismiss_overlay();
        }
    }

    fn open(&self, path: &Path) {
        self.dismiss_overlay();
        launch::open(path);
    }

    fn dismiss_overlay(&self) {
        if let Some(window) = self.window()
            && let Ok(overlay) = window.downcast::<OverlayWindow>()
        {
            overlay.dismiss();
        }
    }
}

impl State {
    fn slot_at(&self, point: NSPoint) -> Option<usize> {
        self.metrics
            .item_at(point, self.pager.page(), self.slots.len())
            .filter(|slot| self.slots.get(*slot).is_some())
    }

    fn item(&self, slot: usize) -> Option<&IconLayer> {
        self.items.get(self.slots.get(slot)?)
    }

    fn path(&self, slot: usize) -> Option<PathBuf> {
        self.item(slot).map(|item| item.app.path.clone())
    }

    /// Ends a press and returns the slot that was pressed.
    fn clear_pressed(&mut self) -> Option<usize> {
        let pressed = self.pressed.take()?;
        if let Some(item) = self.item(pressed) {
            item.set_pressed(false);
        }
        Some(pressed)
    }

    fn fill_slots(&mut self) {
        let capacity = self.metrics.per_page();
        let pages = if !self.query.is_empty() {
            let names = self.items.iter().map(|item| &item.haystack);
            layout::to_pages(&[self.searcher.search(&self.query, names)], capacity)
        } else if let Some(drag) = &self.edit.drag {
            drag.preview(capacity)
        } else {
            layout::to_pages(&self.sections, capacity)
        };
        self.slots = Slots::new(&pages, self.metrics.columns(), capacity);
    }
}

/// Bundle identifiers, or paths for further copies of the same app.
fn layout_keys(apps: &[App]) -> Vec<String> {
    let mut seen = HashSet::new();
    apps.iter()
        .map(|app| {
            if seen.insert(&app.bundle_id) {
                app.bundle_id.clone()
            } else {
                app.path.to_string_lossy().into_owned()
            }
        })
        .collect()
}

fn selection_layer() -> Retained<CALayer> {
    let layer = CALayer::new();
    let color = NSColor::colorWithWhite_alpha(1.0, 0.2);
    layer.setBackgroundColor(Some(&color.CGColor()));
    layer.setHidden(true);
    layer
}

fn no_results_layer() -> Retained<CATextLayer> {
    let layer = CATextLayer::new();
    let color = NSColor::colorWithWhite_alpha(1.0, 0.6);
    layer.setForegroundColor(Some(&color.CGColor()));
    layer.setFontSize(NO_RESULTS_FONT_SIZE);
    // SAFETY: a constant that QuartzCore exports, and a plain string, which
    // the text layer accepts.
    unsafe {
        layer.setAlignmentMode(kCAAlignmentCenter);
        layer.setString(Some(&Text::NoResults.get()));
    }
    layer.setHidden(true);
    layer
}

fn without_animation(change: impl FnOnce()) {
    CATransaction::begin();
    CATransaction::setDisableActions(true);
    change();
    CATransaction::commit();
}

fn animated(seconds: f64, change: impl FnOnce()) {
    CATransaction::begin();
    CATransaction::setAnimationDuration(seconds);
    // SAFETY: a constant that QuartzCore exports on all systems.
    let ease_out = unsafe { kCAMediaTimingFunctionEaseOut };
    CATransaction::setAnimationTimingFunction(Some(&CAMediaTimingFunction::functionWithName(
        ease_out,
    )));
    change();
    CATransaction::commit();
}
