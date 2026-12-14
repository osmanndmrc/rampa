//! The full-screen, borderless, blurred overlay window.

use std::cell::OnceCell;

use objc2::rc::Retained;
use objc2::runtime::{NSObjectProtocol, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization, NSAppearanceNameDarkAqua, NSApplication,
    NSAutoresizingMaskOptions, NSBackingStoreType, NSButton, NSColor, NSControl, NSControlSize,
    NSControlTextEditingDelegate, NSEvent, NSFocusRingType, NSImage, NSPopUpMenuWindowLevel,
    NSScreen, NSSearchField, NSSearchFieldDelegate, NSTextFieldDelegate, NSTextView,
    NSVisualEffectBlendingMode, NSVisualEffectMaterial, NSVisualEffectState, NSVisualEffectView,
    NSWindow, NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_foundation::{NSNotification, NSPoint, NSRect, NSSize, ns_string};

use crate::grid::{Direction, GridView};
use crate::i18n::Text;
use crate::settings::Settings;

const ESCAPE_KEY_CODE: u16 = 53;
const SEARCH_SIZE: NSSize = NSSize::new(280.0, 30.0);
/// Clears the camera housing on notched displays.
const SEARCH_TOP: f64 = 42.0;
const BUTTON_SIDE: f64 = 30.0;
const BUTTON_RIGHT: f64 = 42.0;

pub struct Ivars {
    grid: Retained<GridView>,
    search: Retained<NSSearchField>,
}

define_class!(
    // SAFETY: the overrides below keep NSWindow's contracts and OverlayWindow
    // does not implement Drop.
    #[unsafe(super(NSWindow))]
    #[thread_kind = MainThreadOnly]
    #[name = "RampaOverlayWindow"]
    #[ivars = OnceCell<Ivars>]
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

    // SAFETY: NSObjectProtocol has no safety requirements.
    unsafe impl NSObjectProtocol for OverlayWindow {}

    // SAFETY: the method signatures match NSControlTextEditingDelegate.
    unsafe impl NSControlTextEditingDelegate for OverlayWindow {
        #[unsafe(method(controlTextDidChange:))]
        fn text_did_change(&self, _notification: &NSNotification) {
            self.sync_query();
        }

        #[unsafe(method(control:textView:doCommandBySelector:))]
        fn do_command(&self, _control: &NSControl, _text: &NSTextView, command: Sel) -> bool {
            self.handle_command(command)
        }
    }

    // SAFETY: no methods are implemented.
    unsafe impl NSTextFieldDelegate for OverlayWindow {}

    // SAFETY: no methods are implemented.
    unsafe impl NSSearchFieldDelegate for OverlayWindow {}
);

impl OverlayWindow {
    pub fn new(mtm: MainThreadMarker, settings: Settings) -> Retained<Self> {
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

        let grid = GridView::new(mtm, frame, settings);
        grid.setAutoresizingMask(blur.autoresizingMask());
        blur.addSubview(&grid);
        let search = search_field(mtm, frame.size);
        // SAFETY: the field is owned by this window, so its weak delegate
        // never outlives it.
        unsafe { search.setDelegate(Some(ProtocolObject::from_ref(&*window))) };
        blur.addSubview(&search);
        if let Some(button) = settings_button(mtm, frame.size) {
            blur.addSubview(&button);
        }
        window.ivars().get_or_init(|| Ivars { grid, search });
        window
    }

    pub fn grid(&self) -> Option<&Retained<GridView>> {
        self.ivars().get().map(|ivars| &ivars.grid)
    }

    /// Passes the text of the search field to the grid.
    fn sync_query(&self) {
        if let Some(Ivars { grid, search }) = self.ivars().get() {
            grid.set_query(&search.stringValue().to_string());
        }
    }

    fn clear_search(&self) {
        if let Some(Ivars { search, .. }) = self.ivars().get() {
            search.setStringValue(ns_string!(""));
            self.sync_query();
        }
    }

    /// Keys typed into the search field also drive the grid. Returns whether
    /// the key was used.
    fn handle_command(&self, command: Sel) -> bool {
        let Some(Ivars { grid, search }) = self.ivars().get() else {
            return false;
        };
        if command == sel!(moveLeft:) {
            grid.move_selection(Direction::Left);
        } else if command == sel!(moveRight:) {
            grid.move_selection(Direction::Right);
        } else if command == sel!(moveUp:) {
            grid.move_selection(Direction::Up);
        } else if command == sel!(moveDown:) {
            grid.move_selection(Direction::Down);
        } else if command == sel!(scrollPageUp:) {
            grid.change_page_by(-1);
        } else if command == sel!(scrollPageDown:) {
            grid.change_page_by(1);
        } else if command == sel!(insertNewline:) {
            grid.open_selected();
        } else if command == sel!(cancelOperation:) {
            if search.stringValue().is_empty() {
                self.dismiss();
            } else {
                self.clear_search();
            }
        } else {
            return false;
        }
        true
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
        if let Some(Ivars { search, .. }) = self.ivars().get() {
            self.makeFirstResponder(Some(search));
        }
        // `activate()` needs macOS 14 and Rampa supports 13.
        #[allow(deprecated)]
        NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
    }

    /// Hides the overlay and gives focus back to the previous app.
    pub fn dismiss(&self) {
        if self.isVisible() {
            let app = NSApplication::sharedApplication(self.mtm());
            // Includes the settings window, which would otherwise come back
            // together with the overlay.
            for window in app.windows() {
                window.orderOut(None);
            }
            app.hide(None);
            self.clear_search();
        }
    }
}

fn search_field(mtm: MainThreadMarker, container: NSSize) -> Retained<NSSearchField> {
    let frame = NSRect::new(
        NSPoint::new(
            (container.width - SEARCH_SIZE.width) / 2.0,
            container.height - SEARCH_TOP - SEARCH_SIZE.height,
        ),
        SEARCH_SIZE,
    );
    let field = NSSearchField::initWithFrame(NSSearchField::alloc(mtm), frame);
    field.setPlaceholderString(Some(&Text::Search.get()));
    field.setFocusRingType(NSFocusRingType::None);
    field.setControlSize(NSControlSize::Large);
    // Keeps the field centred at a fixed distance from the top.
    field.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewMinXMargin
            | NSAutoresizingMaskOptions::ViewMaxXMargin
            | NSAutoresizingMaskOptions::ViewMinYMargin,
    );
    field
}

fn settings_button(mtm: MainThreadMarker, container: NSSize) -> Option<Retained<NSButton>> {
    let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(
        ns_string!("gearshape"),
        Some(&Text::Settings.get()),
    )?;
    // SAFETY: without a target the action travels up to the app delegate,
    // whose `showSettings:` takes one object.
    let button = unsafe {
        NSButton::buttonWithImage_target_action(&image, None, Some(sel!(showSettings:)), mtm)
    };
    button.setBordered(false);
    button.setRefusesFirstResponder(true);
    button.setContentTintColor(Some(&NSColor::colorWithWhite_alpha(1.0, 0.7)));
    button.setFrame(NSRect::new(
        NSPoint::new(
            container.width - BUTTON_RIGHT - BUTTON_SIDE,
            container.height - SEARCH_TOP - BUTTON_SIDE,
        ),
        NSSize::new(BUTTON_SIDE, BUTTON_SIDE),
    ));
    button.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewMinXMargin | NSAutoresizingMaskOptions::ViewMinYMargin,
    );
    Some(button)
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
