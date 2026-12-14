//! The paged icon grid.

mod icon_layer;
mod metrics;
mod paging;

use std::cell::RefCell;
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
use crate::search::Searcher;
use crate::settings::Settings;
use crate::window::OverlayWindow;
use icon_layer::IconLayer;
pub use metrics::Direction;
use metrics::Metrics;
use paging::Pager;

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
    /// Indices into `items`, in display order.
    shown: Vec<usize>,
    query: String,
    searcher: Searcher,
    settings: Settings,
    /// Positions below index into `shown`.
    selected: Option<usize>,
    metrics: Metrics,
    pager: Pager,
    pressed: Option<usize>,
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
                shown: Vec::new(),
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
        let mtm = self.mtm();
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
            state.filter();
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

    /// Shows only matching apps. An empty query shows all of them.
    pub fn set_query(&self, query: &str) {
        {
            let mut state = self.ivars().state.borrow_mut();
            let query = query.trim();
            if state.query == query {
                return;
            }
            state.query = query.to_owned();
            state.filter();
            state.pager.go_to(0);
        }
        self.relayout();
    }

    pub fn move_selection(&self, direction: Direction) {
        let page = {
            let mut state = self.ivars().state.borrow_mut();
            let count = state.shown.len();
            if count == 0 {
                return;
            }
            let next = match state.selected {
                Some(from) => state.metrics.step(from, direction, count),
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
        let scale = self
            .window()
            .map_or(2.0, |window| window.backingScaleFactor());
        without_animation(|| {
            let mut guard = self.ivars().state.borrow_mut();
            let state = &mut *guard;
            state.metrics = Metrics::new(self.bounds().size, &state.settings);
            self.ivars().stage.setFrame(self.bounds());
            let pages = state.metrics.page_count(state.shown.len());
            state.pager.resize(pages, state.metrics.size.width);
            for item in &state.items {
                item.hide();
            }
            for (position, &index) in state.shown.iter().enumerate() {
                if let Some(item) = state.items.get(index) {
                    item.place(state.metrics.cell(position), &state.metrics, scale);
                }
            }
            self.show_selection(state);
            self.show_no_results(state, scale);
            self.rebuild_dots(state);
            self.show_position(state);
        });
    }

    fn show_selection(&self, state: &State) {
        let layer = &self.ivars().selection;
        layer.setHidden(state.selected.is_none());
        if let Some(index) = state.selected {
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
        layer.setHidden(state.query.is_empty() || !state.shown.is_empty());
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
        CATransaction::begin();
        CATransaction::setAnimationDuration(TURN_SECONDS);
        // SAFETY: a constant that QuartzCore exports on all systems.
        let ease_out = unsafe { kCAMediaTimingFunctionEaseOut };
        CATransaction::setAnimationTimingFunction(Some(&CAMediaTimingFunction::functionWithName(
            ease_out,
        )));
        self.show_position(&state);
        CATransaction::commit();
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
        let mut state = self.ivars().state.borrow_mut();
        state.pressed = state.item_at(point);
        if let Some(item) = state.pressed.and_then(|index| state.item(index)) {
            without_animation(|| item.set_pressed(true));
        }
    }

    fn release(&self, point: NSPoint) {
        let mut state = self.ivars().state.borrow_mut();
        let pressed = state.pressed.take();
        if let Some(item) = pressed.and_then(|index| state.item(index)) {
            item.set_pressed(false);
        }
        let released = state.item_at(point);
        let dot = state.metrics.dot_at(point, state.pager.pages());
        let path = released
            .filter(|_| released == pressed)
            .and_then(|index| state.path(index));
        // Everything below can call back into this view.
        drop(state);

        if let Some(path) = path {
            self.open(&path);
        } else if pressed.is_some() || released.is_some() {
            // Dragged off or onto an icon: not a click.
        } else if let Some(page) = dot {
            self.change_page(|pager| pager.go_to(page));
        } else {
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
    fn item_at(&self, point: NSPoint) -> Option<usize> {
        self.metrics
            .item_at(point, self.pager.page(), self.shown.len())
    }

    fn item(&self, position: usize) -> Option<&IconLayer> {
        self.items.get(*self.shown.get(position)?)
    }

    fn path(&self, position: usize) -> Option<PathBuf> {
        self.item(position).map(|item| item.app.path.clone())
    }

    /// Recomputes what is shown after the items or the query changed.
    fn filter(&mut self) {
        self.pressed = None;
        if self.query.is_empty() {
            self.shown = (0..self.items.len()).collect();
            self.selected = None;
        } else {
            let names = self.items.iter().map(|item| &item.haystack);
            self.shown = self.searcher.search(&self.query, names);
            // Return opens the best match right away.
            self.selected = (!self.shown.is_empty()).then_some(0);
        }
    }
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
