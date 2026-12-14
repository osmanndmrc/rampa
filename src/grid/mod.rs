//! The paged icon grid.

mod icon_layer;
mod metrics;
mod paging;

use std::cell::RefCell;
use std::path::Path;
use std::time::{Duration, Instant};

use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{NSColor, NSEvent, NSEventPhase, NSView};
use objc2_foundation::{NSPoint, NSRect, NSSize};
use objc2_quartz_core::{
    CALayer, CAMediaTimingFunction, CATransaction, kCAMediaTimingFunctionEaseOut,
};

use crate::catalog::{App, Icon};
use crate::launch;
use crate::window::OverlayWindow;
use icon_layer::IconLayer;
use metrics::Metrics;
use paging::Pager;

const LEFT_ARROW: u16 = 123;
const RIGHT_ARROW: u16 = 124;
const TURN_SECONDS: f64 = 0.35;
/// A notched wheel sends bursts; one burst should turn one page.
const WHEEL_PAUSE: Duration = Duration::from_millis(250);

pub struct Ivars {
    /// Holds every page side by side and moves as a whole.
    pages: Retained<CALayer>,
    dots: Retained<CALayer>,
    state: RefCell<State>,
}

struct State {
    items: Vec<IconLayer>,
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
        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            true
        }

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

        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            match event.keyCode() {
                LEFT_ARROW => self.change_page(|pager| pager.turn(-1)),
                RIGHT_ARROW => self.change_page(|pager| pager.turn(1)),
                // SAFETY: forwards the original event to NSView, which passes
                // it on to the window.
                _ => unsafe { msg_send![super(self), keyDown: event] },
            }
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
    pub fn new(mtm: MainThreadMarker, frame: NSRect) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Ivars {
            pages: CALayer::new(),
            dots: CALayer::new(),
            state: RefCell::new(State {
                items: Vec::new(),
                metrics: Metrics::new(frame.size),
                pager: Pager::new(),
                pressed: None,
                last_wheel_turn: None,
            }),
        });
        // SAFETY: NSView's designated initializer with a matching type.
        let this: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };

        let root = CALayer::new();
        root.addSublayer(&this.ivars().pages);
        root.addSublayer(&this.ivars().dots);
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
            state.pressed = None;
        });
        self.relayout();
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
            state.metrics = Metrics::new(self.bounds().size);
            let pages = Metrics::page_count(state.items.len());
            state.pager.resize(pages, state.metrics.size.width);
            for (index, item) in state.items.iter().enumerate() {
                item.place(state.metrics.cell(index), &state.metrics, scale);
            }
            self.rebuild_dots(state);
            self.show_position(state);
        });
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
        if let Some(item) = state.pressed.and_then(|index| state.items.get(index)) {
            without_animation(|| item.set_pressed(true));
        }
    }

    fn release(&self, point: NSPoint) {
        let mut state = self.ivars().state.borrow_mut();
        let pressed = state.pressed.take();
        if let Some(item) = pressed.and_then(|index| state.items.get(index)) {
            item.set_pressed(false);
        }
        let released = state.item_at(point);
        let dot = state.metrics.dot_at(point, state.pager.pages());
        let path = released
            .filter(|_| released == pressed)
            .and_then(|index| state.items.get(index))
            .map(|item| item.app.path.clone());
        // Everything below can call back into this view.
        drop(state);

        if let Some(path) = path {
            self.dismiss_overlay();
            launch::open(&path);
        } else if pressed.is_some() || released.is_some() {
            // Dragged off or onto an icon: not a click.
        } else if let Some(page) = dot {
            self.change_page(|pager| pager.go_to(page));
        } else {
            self.dismiss_overlay();
        }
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
            .item_at(point, self.pager.page(), self.items.len())
    }
}

fn without_animation(change: impl FnOnce()) {
    CATransaction::begin();
    CATransaction::setDisableActions(true);
    change();
    CATransaction::commit();
}
