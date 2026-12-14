//! The paged icon grid.

mod accessibility;
mod edit_mode;
mod folder;
mod icon_layer;
mod metrics;
mod paging;
mod slots;

use std::cell::RefCell;
use std::collections::HashSet;
use std::path::Path;
use std::time::{Duration, Instant};

use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send};
use objc2_app_kit::{
    NSAccessibilityGroupRole, NSColor, NSEvent, NSEventPhase, NSView, NSWorkspace,
};
use objc2_foundation::{NSArray, NSNumber, NSPoint, NSRect, NSSize, NSString, NSValue, ns_string};
use objc2_quartz_core::{
    CABasicAnimation, CALayer, CAMediaTiming, CAMediaTimingFunction, CATextLayer, CATransaction,
    kCAAlignmentCenter, kCAMediaTimingFunctionEaseOut,
};

use crate::catalog::{App, Icon};
use crate::i18n::Text;
use crate::launch;
use crate::layout::{self, Folder, Layout};
use crate::search::Searcher;
use crate::settings::Settings;
use crate::window::OverlayWindow;
use accessibility::Element;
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
    /// Background of an open folder.
    panel: Retained<CALayer>,
    selection: Retained<CALayer>,
    no_results: Retained<CATextLayer>,
    state: RefCell<State>,
}

struct State {
    /// All apps, followed by the folders.
    items: Vec<IconLayer>,
    /// Identify the apps in the saved layout.
    keys: Vec<String>,
    layout: Layout,
    /// The layout as indices into `items`.
    sections: Vec<Vec<usize>>,
    /// What is on screen: the layout, a drag preview or search results.
    slots: Slots,
    edit: Edit,
    /// The open folder and the page to return to.
    open: Option<usize>,
    main_page: usize,
    /// Page to show after the next arranging.
    next_page: Option<usize>,
    query: String,
    searcher: Searcher,
    settings: Settings,
    /// Both refer to a slot.
    selected: Option<usize>,
    pressed: Option<usize>,
    metrics: Metrics,
    pager: Pager,
    last_wheel_turn: Option<Instant>,
    /// What VoiceOver sees of the visible page.
    elements: Vec<Retained<Element>>,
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

        #[unsafe(method(isAccessibilityElement))]
        fn is_accessibility_element(&self) -> bool {
            true
        }

        #[unsafe(method_id(accessibilityRole))]
        fn accessibility_role(&self) -> Option<Retained<NSString>> {
            // SAFETY: a constant that AppKit exports on all systems.
            Some(unsafe { NSAccessibilityGroupRole }.retain())
        }

        #[unsafe(method_id(accessibilityLabel))]
        fn accessibility_label(&self) -> Option<Retained<NSString>> {
            Some(self.accessible_label())
        }

        #[unsafe(method_id(accessibilityChildren))]
        fn accessibility_children(&self) -> Option<Retained<NSArray>> {
            Some(self.accessible_children())
        }
    }
);

impl GridView {
    pub fn new(mtm: MainThreadMarker, frame: NSRect, settings: Settings) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Ivars {
            stage: CALayer::new(),
            pages: CALayer::new(),
            dots: CALayer::new(),
            panel: panel_layer(),
            selection: selection_layer(),
            no_results: no_results_layer(),
            state: RefCell::new(State {
                items: Vec::new(),
                keys: Vec::new(),
                layout: Layout::load(),
                sections: Vec::new(),
                slots: Slots::default(),
                edit: Edit::default(),
                open: None,
                main_page: 0,
                next_page: None,
                query: String::new(),
                searcher: Searcher::new(),
                metrics: Metrics::new(frame.size, &settings),
                settings,
                selected: None,
                pager: Pager::new(),
                pressed: None,
                last_wheel_turn: None,
                elements: Vec::new(),
            }),
        });
        // SAFETY: NSView's designated initializer with a matching type.
        let this: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };

        let root = CALayer::new();
        let ivars = this.ivars();
        root.addSublayer(&ivars.stage);
        ivars.stage.addSublayer(&ivars.panel);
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
        self.close_folder();
        let mtm = self.mtm();
        let keys = layout_keys(&apps);
        let items: Vec<_> = apps
            .into_iter()
            .map(|app| IconLayer::app(app, mtm))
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
            state.keys = keys;
            state.pressed = None;
            self.apply_layout(&mut state);
        });
        self.relayout();
    }

    /// Whether new apps would interrupt what the user is doing.
    pub fn is_busy(&self) -> bool {
        let state = self.ivars().state.borrow();
        state.edit.active || state.edit.drag.is_some() || state.open.is_some()
    }

    /// Rebuilds the sections and folders from the saved layout.
    fn apply_layout(&self, state: &mut State) {
        for folder in state.items.drain(state.keys.len()..) {
            folder.layer().removeFromSuperlayer();
        }
        // Indices may mean other items now.
        state.elements.clear();
        let arrangement = state.layout.arrange(&state.keys);
        state.sections = arrangement.sections;
        for folder in arrangement.folders {
            let tile = IconLayer::folder(folder, self.mtm());
            self.ivars().pages.addSublayer(tile.layer());
            state.items.push(tile);
            state.refresh_folder(state.items.len() - 1);
        }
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
        self.set_layout(Layout::default());
    }

    /// Replaces the user's arrangement.
    pub fn set_layout(&self, layout: Layout) {
        self.stop_editing();
        self.close_folder();
        without_animation(|| {
            let mut state = self.ivars().state.borrow_mut();
            state.layout = layout;
            state.layout.save();
            self.apply_layout(&mut state);
        });
        self.relayout();
    }

    /// Shows only matching apps. An empty query shows all of them.
    pub fn set_query(&self, query: &str) {
        let query = query.trim();
        if self.ivars().state.borrow().query == query {
            return;
        }
        self.stop_editing();
        // Searching always covers all apps.
        self.close_folder();
        {
            let mut state = self.ivars().state.borrow_mut();
            state.clear_pressed();
            state.query = query.to_owned();
            // Return opens the best match right away.
            state.selected = (!query.is_empty()).then_some(0);
            state.pager.go_to(0);
        }
        self.relayout();
        self.announce_selection();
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
        self.announce_selection();
    }

    pub fn change_page_by(&self, pages: isize) {
        self.change_page(|pager| pager.turn(pages));
    }

    pub fn open_selected(&self) {
        let selected = {
            let state = self.ivars().state.borrow();
            state.selected.and_then(|slot| state.slots.get(slot))
        };
        if let Some(index) = selected {
            self.activate(index);
        }
    }

    pub fn set_icon(&self, path: &Path, icon: &Icon) {
        let state = self.ivars().state.borrow();
        let found = state
            .items
            .iter()
            .position(|item| item.as_app().is_some_and(|app| app.path == path));
        let Some(index) = found else { return };
        state.items[index].set_icon(icon);
        for folder in state.app_count()..state.items.len() {
            let contains = |folder: &Folder| folder.apps.contains(&index);
            if state.items[folder].as_folder().is_some_and(contains) {
                state.refresh_folder(folder);
            }
        }
    }

    fn relayout(&self) {
        without_animation(|| {
            let mut state = self.ivars().state.borrow_mut();
            self.ivars().stage.setFrame(self.bounds());
            self.arrange(&mut state);
        });
        self.layout_changed();
    }

    /// Puts every icon where it belongs, using the current transaction.
    fn arrange(&self, state: &mut State) {
        let scale = self
            .window()
            .map_or(2.0, |window| window.backingScaleFactor());
        state.update_metrics(self.bounds().size);
        state.fill_slots();
        let pages = match &state.edit.drag {
            Some(drag) if state.open.is_none() => drag.page_count().max(state.slots.pages()),
            _ => state.slots.pages(),
        };
        state.pager.resize(pages, state.metrics.size.width);
        if let Some(page) = state.next_page.take() {
            state.pager.go_to(page);
        }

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
            self.show_panel(state);
            self.show_selection(state);
            self.show_no_results(state, scale);
            self.rebuild_dots(state);
        });
        self.show_position(state);
    }

    fn show_panel(&self, state: &State) {
        let layer = &self.ivars().panel;
        layer.setHidden(state.open.is_none());
        if state.open.is_some() {
            layer.setFrame(state.metrics.panel());
        }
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
        let turned = {
            let mut state = self.ivars().state.borrow_mut();
            let before = state.pager.page();
            change(&mut state.pager);
            animated(TURN_SECONDS, || self.show_position(&state));
            state.pager.page() != before
        };
        if turned {
            self.layout_changed();
        }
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
        let clicked = released
            .filter(|_| released == pressed)
            .and_then(|slot| state.slots.get(slot))
            // Folders can be opened while editing, to rearrange their apps.
            .filter(|index| !state.edit.active || *index >= state.app_count());
        let on_panel = state.open.is_some() && metrics::contains(state.metrics.panel(), point);
        // Everything below can call back into this view.
        drop(state);

        if let Some(index) = clicked {
            self.activate(index);
        } else if pressed.is_some() || released.is_some() || on_panel {
            // Not a click, or one that only starts or continues editing.
        } else if let Some(page) = dot {
            self.change_page(|pager| pager.go_to(page));
        } else if !self.close_folder() && !self.cancel_edit() {
            self.dismiss_overlay();
        }
    }

    /// Opens an app or a folder.
    fn activate(&self, index: usize) {
        let path = {
            let state = self.ivars().state.borrow();
            let app = state.items.get(index).and_then(IconLayer::as_app);
            app.map(|app| app.path.clone())
        };
        match path {
            Some(path) => {
                self.dismiss_overlay();
                launch::open(&path);
            }
            None => self.open_folder(index, false),
        }
    }

    fn overlay(&self) -> Option<Retained<OverlayWindow>> {
        self.window()?.downcast::<OverlayWindow>().ok()
    }

    fn dismiss_overlay(&self) {
        if let Some(overlay) = self.overlay() {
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

    /// Ends a press and returns the slot that was pressed.
    fn clear_pressed(&mut self) -> Option<usize> {
        let pressed = self.pressed.take()?;
        if let Some(item) = self.item(pressed) {
            item.set_pressed(false);
        }
        Some(pressed)
    }

    fn update_metrics(&mut self, size: NSSize) {
        let open = self.open.and_then(|index| self.items.get(index));
        self.metrics = match open.and_then(IconLayer::as_folder) {
            Some(folder) => Metrics::folder(size, &self.settings, folder.apps.len()),
            None => Metrics::new(size, &self.settings),
        };
    }

    /// Pages of the open folder or else of the main grid.
    fn pages(&self) -> Vec<Vec<usize>> {
        let capacity = self.metrics.per_page();
        let open = self.open.and_then(|index| self.items.get(index));
        match open.and_then(IconLayer::as_folder) {
            Some(folder) => layout::to_pages(std::slice::from_ref(&folder.apps), capacity),
            None => layout::to_pages(&self.sections, capacity),
        }
    }

    fn fill_slots(&mut self) {
        let capacity = self.metrics.per_page();
        let pages = if !self.query.is_empty() {
            let names = self.items.iter().map_while(IconLayer::haystack);
            layout::to_pages(&[self.searcher.search(&self.query, names)], capacity)
        } else if let Some(drag) = &self.edit.drag {
            drag.preview(capacity)
        } else {
            self.pages()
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

fn panel_layer() -> Retained<CALayer> {
    let layer = CALayer::new();
    let color = NSColor::colorWithWhite_alpha(1.0, 0.12);
    layer.setBackgroundColor(Some(&color.CGColor()));
    layer.setCornerRadius(36.0);
    layer.setHidden(true);
    layer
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

fn reduce_motion() -> bool {
    NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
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
    CATransaction::setAnimationTimingFunction(Some(&ease_out()));
    change();
    CATransaction::commit();
}

/// Moves a layer from `origin` to where it is now.
///
/// An implicit animation would start where the layer was last drawn. That is
/// the corner of the screen for a layer that was never shown, even if its
/// position was changed first.
fn fly(layer: &CALayer, origin: NSPoint, seconds: f64) {
    let key = ns_string!("position");
    let flight = CABasicAnimation::animationWithKeyPath(Some(key));
    // SAFETY: the position is animated with points.
    unsafe {
        flight.setFromValue(Some(&NSValue::new(origin)));
        flight.setToValue(Some(&NSValue::new(layer.position())));
    }
    flight.setDuration(seconds);
    flight.setTimingFunction(Some(&ease_out()));
    layer.addAnimation_forKey(&flight, Some(key));
}

fn ease_out() -> Retained<CAMediaTimingFunction> {
    // SAFETY: a constant that QuartzCore exports on all systems.
    CAMediaTimingFunction::functionWithName(unsafe { kCAMediaTimingFunctionEaseOut })
}
