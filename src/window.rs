//! The full-screen, borderless, blurred overlay window.

use std::cell::OnceCell;

use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization, NSAppearanceNameDarkAqua, NSApplication,
    NSAutoresizingMaskOptions, NSBackingStoreType, NSColor, NSEvent, NSPopUpMenuWindowLevel,
    NSScreen, NSVisualEffectBlendingMode, NSVisualEffectMaterial, NSVisualEffectState,
    NSVisualEffectView, NSWindow, NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_foundation::{NSPoint, NSRect, NSSize};

use crate::grid::GridView;

const ESCAPE_KEY_CODE: u16 = 53;

define_class!(
    // SAFETY: the overrides below keep NSWindow's contracts and OverlayWindow
    // does not implement Drop.
    #[unsafe(super(NSWindow))]
    #[thread_kind = MainThreadOnly]
    #[name = "RampaOverlayWindow"]
    #[ivars = OnceCell<Retained<GridView>>]
    pub struct OverlayWindow;

    impl OverlayWindow {
        // Borderless windows refuse key status by default.
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key_window(&self) -> bool {
            true
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            // Other keys are swallowed so they do not trigger the system beep.
            if event.keyCode() == ESCAPE_KEY_CODE {
                self.dismiss();
            }
        }
    }
);

impl OverlayWindow {
    pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(800.0, 600.0));
        // SAFETY: this is NSWindow's designated initializer with matching types.
        let window: Retained<Self> = unsafe {
            msg_send![
                super(Self::alloc(mtm).set_ivars(OnceCell::new())),
                initWithContentRect: frame,
                styleMask: NSWindowStyleMask::Borderless,
                backing: NSBackingStoreType::Buffered,
                defer: false,
            ]
        };
        // SAFETY: `Retained` owns the window, so AppKit must not release it too.
        unsafe { window.setReleasedWhenClosed(false) };

        window.setOpaque(false);
        window.setBackgroundColor(Some(&NSColor::clearColor()));
        window.setHasShadow(false);
        // Above both the Dock and the menu bar.
        window.setLevel(NSPopUpMenuWindowLevel);
        window.setCollectionBehavior(
            NSWindowCollectionBehavior::MoveToActiveSpace
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::IgnoresCycle,
        );

        let blur = NSVisualEffectView::initWithFrame(NSVisualEffectView::alloc(mtm), frame);
        blur.setMaterial(NSVisualEffectMaterial::FullScreenUI);
        blur.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
        blur.setState(NSVisualEffectState::Active);
        blur.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        // The blur is always dark so that the white labels stay readable.
        // SAFETY: a constant that AppKit exports on all supported systems.
        window.setAppearance(
            NSAppearance::appearanceNamed(unsafe { NSAppearanceNameDarkAqua }).as_deref(),
        );
        window.setContentView(Some(&blur));

        let grid = GridView::new(mtm, frame);
        grid.setAutoresizingMask(blur.autoresizingMask());
        blur.addSubview(&grid);
        window.makeFirstResponder(Some(&grid));
        window.ivars().get_or_init(|| grid);
        window
    }

    pub fn grid(&self) -> Option<&Retained<GridView>> {
        self.ivars().get()
    }

    /// Covers the screen under the mouse pointer and takes keyboard focus.
    pub fn present(&self) {
        let mtm = self.mtm();
        let Some(screen) = screen_under_mouse(mtm) else {
            log::warn!("no screen available, not showing the overlay");
            return;
        };
        self.setFrame_display(screen.frame(), true);
        self.makeKeyAndOrderFront(None);
        // `activate()` needs macOS 14 and Rampa supports 13.
        #[allow(deprecated)]
        NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
    }

    /// Hides the overlay and gives focus back to the previous app.
    pub fn dismiss(&self) {
        if self.isVisible() {
            self.orderOut(None);
            NSApplication::sharedApplication(self.mtm()).hide(None);
        }
    }
}

fn screen_under_mouse(mtm: MainThreadMarker) -> Option<Retained<NSScreen>> {
    let mouse = NSEvent::mouseLocation();
    NSScreen::screens(mtm)
        .into_iter()
        .find(|screen| contains(screen.frame(), mouse))
        .or_else(|| NSScreen::mainScreen(mtm))
}

fn contains(rect: NSRect, point: NSPoint) -> bool {
    (rect.origin.x..rect.origin.x + rect.size.width).contains(&point.x)
        // Cocoa reports y = maxY when the pointer touches the top edge.
        && point.y > rect.origin.y
        && point.y <= rect.origin.y + rect.size.height
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adjacent_screens_do_not_both_contain_the_shared_edge() {
        let size = NSSize::new(100.0, 50.0);
        let left = NSRect::new(NSPoint::new(-100.0, 0.0), size);
        let main = NSRect::new(NSPoint::new(0.0, 0.0), size);
        let edge = NSPoint::new(0.0, 25.0);
        assert!(!contains(left, edge));
        assert!(contains(main, edge));
    }

    #[test]
    fn top_edge_belongs_to_the_screen() {
        let main = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(100.0, 50.0));
        assert!(contains(main, NSPoint::new(10.0, 50.0)));
        assert!(!contains(main, NSPoint::new(10.0, 0.0)));
    }
}
