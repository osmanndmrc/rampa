//! The full-screen, borderless, blurred overlay window.

use std::cell::{Cell, OnceCell};
use std::ptr::{self, NonNull};

use block2::{DynBlock, RcBlock};

use objc2::rc::Retained;
use objc2::runtime::{NSObjectProtocol, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAnimatablePropertyContainer, NSAnimationContext, NSAppearance, NSAppearanceCustomization,
    NSAppearanceNameDarkAqua, NSApplication, NSAutoresizingMaskOptions, NSBackingStoreType,
    NSButton, NSColor, NSControl, NSControlSize, NSControlTextEditingDelegate, NSEvent,
    NSFocusRingType, NSFont, NSFontWeightSemibold, NSImage, NSPopUpMenuWindowLevel, NSScreen,
    NSSearchField, NSSearchFieldDelegate, NSTextAlignment, NSTextField, NSTextFieldDelegate,
    NSTextView, NSVisualEffectBlendingMode, NSVisualEffectMaterial, NSVisualEffectState,
    NSVisualEffectView, NSWindow, NSWindowCollectionBehavior, NSWindowStyleMask, NSWorkspace,
};
use objc2_foundation::{NSNotification, NSPoint, NSRect, NSSize, NSString, ns_string};
use objc2_quartz_core::CALayer;

use crate::grid::{Direction, GridView};
use crate::i18n::Text;
use crate::settings::Settings;

const ESCAPE_KEY_CODE: u16 = 53;
const SEARCH_SIZE: NSSize = NSSize::new(280.0, 30.0);
/// Clears the camera housing on notched displays.
const SEARCH_TOP: f64 = 42.0;
const FADE_IN: f64 = 0.18;
const FADE_OUT: f64 = 0.14;
/// Scale at which the icons start to appear and finish disappearing.
const ZOOMED: f64 = 1.08;
const BUTTON_SIDE: f64 = 30.0;
const BUTTON_RIGHT: f64 = 42.0;
const BADGE_SIDE: f64 = 9.0;

pub struct Ivars {
    content: OnceCell<Content>,
    /// Set while the overlay fades out.
    closing: Cell<bool>,
}

struct Content {
    grid: Retained<GridView>,
    search: Retained<NSSearchField>,
    /// Editable name of the open folder.
    title: Retained<NSTextField>,
    /// On the settings button; visible while there is an update.
    badge: Retained<CALayer>,
}

define_class!(
    // SAFETY: the overrides below keep NSWindow's contracts and OverlayWindow
    // does not implement Drop.
    #[unsafe(super(NSWindow))]
    #[thread_kind = MainThreadOnly]
    #[name = "RampaOverlayWindow"]
    #[ivars = Ivars]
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
        fn text_did_change(&self, notification: &NSNotification) {
            let Some(Content { grid, title, .. }) = self.content() else {
                return;
            };
            let changed = notification.object();
            if changed.is_some_and(|field| ptr::addr_eq(&*field, Retained::as_ptr(title))) {
                grid.rename_folder(&title.stringValue().to_string());
            } else {
                self.sync_query();
            }
        }

        #[unsafe(method(control:textView:doCommandBySelector:))]
        fn do_command(&self, control: &NSControl, _text: &NSTextView, command: Sel) -> bool {
            let is_title = self
                .content()
                .is_some_and(|content| ptr::addr_eq(control, Retained::as_ptr(&content.title)));
            if is_title {
                let done = command == sel!(insertNewline:) || command == sel!(cancelOperation:);
                if done {
                    self.focus_search();
                }
                done
            } else {
                self.handle_command(command)
            }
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
                super(Self::alloc(mtm).set_ivars(Ivars { content: OnceCell::new(), closing: Cell::new(false) })),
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
        let title = title_field(mtm);
        // SAFETY: as above.
        unsafe { title.setDelegate(Some(ProtocolObject::from_ref(&*window))) };
        blur.addSubview(&title);
        let badge = badge();
        if let Some(button) = settings_button(mtm, frame.size) {
            button.setWantsLayer(true);
            if let Some(layer) = button.layer() {
                layer.addSublayer(&badge);
            }
            blur.addSubview(&button);
        }
        window.ivars().content.get_or_init(|| Content {
            grid,
            search,
            title,
            badge,
        });
        window
    }

    pub fn grid(&self) -> Option<&Retained<GridView>> {
        self.content().map(|content| &content.grid)
    }

    pub fn show_badge(&self, visible: bool) {
        if let Some(content) = self.content() {
            content.badge.setHidden(!visible);
        }
    }

    fn content(&self) -> Option<&Content> {
        self.ivars().content.get()
    }

    /// Passes the text of the search field to the grid.
    fn sync_query(&self) {
        if let Some(Content { grid, search, .. }) = self.content() {
            grid.set_query(&search.stringValue().to_string());
        }
    }

    fn clear_search(&self) {
        if let Some(Content { search, .. }) = self.content() {
            search.setStringValue(ns_string!(""));
            self.sync_query();
        }
    }

    fn focus_search(&self) {
        if let Some(Content { search, .. }) = self.content() {
            self.makeFirstResponder(Some(search));
        }
    }

    /// Shows the name of the folder that was just opened.
    pub fn show_title(&self, name: &str, frame: NSRect, edit: bool) {
        let Some(Content { title, .. }) = self.content() else {
            return;
        };
        title.setStringValue(&NSString::from_str(name));
        title.setFrame(frame);
        title.setHidden(false);
        if edit {
            // SAFETY: no sender is needed.
            unsafe { title.selectText(None) };
        }
    }

    pub fn hide_title(&self) {
        let Some(Content { title, .. }) = self.content() else {
            return;
        };
        // Also ends editing. Typing then goes to the search again.
        if title.currentEditor().is_some() {
            self.focus_search();
        }
        title.setHidden(true);
    }

    /// Keys typed into the search field also drive the grid. Returns whether
    /// the key was used.
    fn handle_command(&self, command: Sel) -> bool {
        let Some(Content { grid, search, .. }) = self.content() else {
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
            if grid.cancel_edit() || grid.close_folder() {
                // Esc first ends a drag or the edit mode, then closes a folder.
            } else if search.stringValue().is_empty() {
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
        let appearing = !self.isVisible();
        self.ivars().closing.set(false);
        self.setFrame_display(screen.frame(), true);
        if appearing {
            self.setAlphaValue(0.0);
        }
        self.makeKeyAndOrderFront(None);
        self.focus_search();
        self.fade(1.0, FADE_IN, None);
        if appearing {
            self.zoom(ZOOMED, 1.0, FADE_IN);
        }
        // `activate()` needs macOS 14 and Rampa supports 13.
        #[allow(deprecated)]
        NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
    }

    pub fn is_presented(&self) -> bool {
        self.isVisible() && !self.ivars().closing.get()
    }

    /// Fades the overlay out and gives focus back to the previous app.
    pub fn dismiss(&self) {
        if !self.is_presented() {
            return;
        }
        self.ivars().closing.set(true);
        if let Some(grid) = self.grid() {
            grid.stop_editing();
        }
        // The settings window would otherwise come back with the overlay.
        for window in NSApplication::sharedApplication(self.mtm()).windows() {
            if *window != **self {
                window.orderOut(None);
            }
        }
        let this = self.retain();
        let finished = RcBlock::new(move || {
            // The overlay may have been shown again during the fade.
            if this.ivars().closing.replace(false) {
                this.orderOut(None);
                NSApplication::sharedApplication(this.mtm()).hide(None);
                this.clear_search();
                if let Some(grid) = this.grid() {
                    grid.close_folder();
                }
            }
        });
        self.fade(0.0, FADE_OUT, Some(&finished));
        self.zoom(1.0, ZOOMED, FADE_OUT);
    }

    fn fade(&self, alpha: f64, seconds: f64, finished: Option<&DynBlock<dyn Fn()>>) {
        let changes = RcBlock::new(|context: NonNull<NSAnimationContext>| {
            // SAFETY: AppKit passes a valid context for the block's duration.
            unsafe { context.as_ref() }.setDuration(seconds);
            self.animator().setAlphaValue(alpha);
        });
        NSAnimationContext::runAnimationGroup_completionHandler(&changes, finished);
    }

    /// Skipped when the user asked the system for less motion.
    fn zoom(&self, from: f64, to: f64, seconds: f64) {
        let workspace = NSWorkspace::sharedWorkspace();
        if let Some(grid) = self.grid()
            && !workspace.accessibilityDisplayShouldReduceMotion()
        {
            grid.zoom(from, to, seconds);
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

fn title_field(mtm: MainThreadMarker) -> Retained<NSTextField> {
    let field = NSTextField::initWithFrame(
        NSTextField::alloc(mtm),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(100.0, 40.0)),
    );
    field.setBezeled(false);
    field.setDrawsBackground(false);
    field.setFocusRingType(NSFocusRingType::None);
    field.setAlignment(NSTextAlignment::Center);
    // SAFETY: a constant that AppKit exports on all supported systems.
    let weight = unsafe { NSFontWeightSemibold };
    field.setFont(Some(&NSFont::systemFontOfSize_weight(28.0, weight)));
    field.setTextColor(Some(&NSColor::whiteColor()));
    field.setHidden(true);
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

fn badge() -> Retained<CALayer> {
    let layer = CALayer::new();
    layer.setFrame(NSRect::new(
        NSPoint::new(BUTTON_SIDE - BADGE_SIDE, 0.0),
        NSSize::new(BADGE_SIDE, BADGE_SIDE),
    ));
    layer.setCornerRadius(BADGE_SIDE / 2.0);
    layer.setBackgroundColor(Some(&NSColor::systemOrangeColor().CGColor()));
    // Above the button's own image.
    layer.setZPosition(1.0);
    layer.setHidden(true);
    layer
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
