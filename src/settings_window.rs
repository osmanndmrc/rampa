//! The settings window. It floats above the grid, which previews each change.

use std::cell::{Cell, RefCell};
use std::ptr::{self, NonNull};

use block2::RcBlock;

use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSBackingStoreType, NSBeep, NSButton, NSControlStateValue,
    NSControlStateValueOff, NSControlStateValueOn, NSEvent, NSEventMask, NSGridView,
    NSLayoutAttribute, NSModalResponse, NSPopUpMenuWindowLevel, NSSlider, NSStackView, NSTextField,
    NSUserInterfaceLayoutOrientation, NSView, NSWindow, NSWindowCollectionBehavior,
    NSWindowDelegate, NSWindowStyleMask, NSWorkspace,
};
use objc2_foundation::{
    NSArray, NSEdgeInsets, NSNotification, NSPoint, NSRect, NSSize, NSString, NSURL, ns_string,
};

use crate::i18n::Text;
use crate::settings::{COLUMNS, ICON_SIZE, ROWS, Settings};
use crate::update::{self, Status};
use crate::{hotkey, login_item, migrate};

const TRACKPAD_SETTINGS: &str = "x-apple.systempreferences:com.apple.Trackpad-Settings.extension";
const ESCAPE_KEY_CODE: u16 = 53;
const SHORTCUT_WIDTH: f64 = 150.0;
const SLIDER_WIDTH: f64 = 220.0;
const PADDING: f64 = 20.0;
/// Distance from the screen's top right corner.
const SCREEN_MARGIN: f64 = 80.0;

pub struct Ivars {
    window: Retained<NSWindow>,
    columns: Slider,
    rows: Slider,
    icon_size: Slider,
    show_names: Retained<NSButton>,
    shortcut: Retained<NSButton>,
    open_at_login: Retained<NSButton>,
    pinch: Retained<NSButton>,
    check_updates: Retained<NSButton>,
    /// Looks for an update or installs the one that was found.
    update: Retained<NSButton>,
    update_status: Retained<NSTextField>,
    current: Cell<Settings>,
    /// Present while the next key press becomes the shortcut.
    recorder: RefCell<Option<Retained<AnyObject>>>,
    on_event: Box<dyn Fn(Event)>,
}

#[derive(Clone, Copy)]
pub enum Event {
    Changed(Settings),
    RecordingStarted,
    RecordingStopped,
    SortByName,
    ImportLaunchpad,
    /// Look for an update, or install the one that was found.
    Update,
}

struct Slider {
    control: Retained<NSSlider>,
    value: Retained<NSTextField>,
    unit: &'static str,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements and SettingsWindow
    // does not implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "RampaSettingsWindow"]
    #[ivars = Ivars]
    pub struct SettingsWindow;

    impl SettingsWindow {
        #[unsafe(method(changed:))]
        fn changed(&self, _sender: &NSObject) {
            self.update(self.read_controls());
        }

        #[unsafe(method(reset:))]
        fn reset(&self, _sender: &NSObject) {
            self.stop_recording();
            self.update(Settings::default());
        }

        #[unsafe(method(record:))]
        fn record(&self, _sender: &NSObject) {
            if self.ivars().recorder.borrow().is_some() {
                self.stop_recording();
            } else {
                self.start_recording();
            }
        }

        // The system's own pinch gesture has to be turned off there.
        #[unsafe(method(openTrackpadSettings:))]
        fn open_trackpad_settings(&self, _sender: &NSObject) {
            open_address(TRACKPAD_SETTINGS);
        }

        #[unsafe(method(sortByName:))]
        fn sort_by_name(&self, _sender: &NSObject) {
            self.confirm(Text::SortQuestion, Text::Sort, Event::SortByName);
        }

        #[unsafe(method(importLaunchpad:))]
        fn import_launchpad(&self, _sender: &NSObject) {
            self.confirm(Text::ImportQuestion, Text::Import, Event::ImportLaunchpad);
        }

        #[unsafe(method(update:))]
        fn update_clicked(&self, _sender: &NSObject) {
            (self.ivars().on_event)(Event::Update);
        }

        #[unsafe(method(openAtLogin:))]
        fn open_at_login(&self, _sender: &NSObject) {
            let wanted = self.ivars().open_at_login.state() == NSControlStateValueOn;
            login_item::set_enabled(wanted);
            self.show_login_item();
        }
    }

    // SAFETY: NSObjectProtocol has no safety requirements.
    unsafe impl NSObjectProtocol for SettingsWindow {}

    // SAFETY: the method signatures match NSWindowDelegate.
    unsafe impl NSWindowDelegate for SettingsWindow {
        #[unsafe(method(windowDidResignKey:))]
        fn did_resign_key(&self, _notification: &NSNotification) {
            self.stop_recording();
        }

        // The login item can also be changed in System Settings.
        #[unsafe(method(windowDidBecomeKey:))]
        fn did_become_key(&self, _notification: &NSNotification) {
            self.show_login_item();
        }
    }
);

impl SettingsWindow {
    pub fn new(
        mtm: MainThreadMarker,
        settings: Settings,
        on_event: impl Fn(Event) + 'static,
    ) -> Retained<Self> {
        let window = new_window(mtm);
        let icon_range = usize::from(*ICON_SIZE.start())..=usize::from(*ICON_SIZE.end());
        let columns = Slider::new(mtm, (*COLUMNS.start(), *COLUMNS.end()), 1, "");
        let rows = Slider::new(mtm, (*ROWS.start(), *ROWS.end()), 1, "");
        let icon_size = Slider::new(mtm, (*icon_range.start(), *icon_range.end()), 5, "%");
        // SAFETY: target and action are set together below.
        let show_names = unsafe {
            NSButton::checkboxWithTitle_target_action(&Text::ShowNames.get(), None, None, mtm)
        };
        // SAFETY: as above.
        let open_at_login = unsafe {
            NSButton::checkboxWithTitle_target_action(&Text::OpenAtLogin.get(), None, None, mtm)
        };
        // SAFETY: as above.
        let (pinch, trackpad, sort, import) = unsafe {
            (
                NSButton::checkboxWithTitle_target_action(&Text::Pinch.get(), None, None, mtm),
                NSButton::buttonWithTitle_target_action(
                    &Text::TrackpadSettings.get(),
                    None,
                    None,
                    mtm,
                ),
                NSButton::buttonWithTitle_target_action(&Text::SortByName.get(), None, None, mtm),
                NSButton::buttonWithTitle_target_action(
                    &Text::ImportLaunchpad.get(),
                    None,
                    None,
                    mtm,
                ),
            )
        };
        // SAFETY: as above.
        let (check_updates, update) = unsafe {
            (
                NSButton::checkboxWithTitle_target_action(
                    &Text::CheckUpdates.get(),
                    None,
                    None,
                    mtm,
                ),
                NSButton::buttonWithTitle_target_action(&Text::CheckNow.get(), None, None, mtm),
            )
        };
        check_updates.setEnabled(update::is_available());
        let update_status = NSTextField::labelWithString(ns_string!(""), mtm);
        let update_row = NSStackView::stackViewWithViews(
            &NSArray::from_slice(&[as_view(&update), as_view(&update_status)]),
            mtm,
        );
        import.setEnabled(migrate::is_available());
        open_at_login.setEnabled(login_item::is_available());
        // SAFETY: as above.
        let (shortcut, reset) = unsafe {
            (
                NSButton::buttonWithTitle_target_action(ns_string!(""), None, None, mtm),
                NSButton::buttonWithTitle_target_action(&Text::Reset.get(), None, None, mtm),
            )
        };
        // A fixed width keeps the window still while recording.
        shortcut
            .widthAnchor()
            .constraintEqualToConstant(SHORTCUT_WIDTH)
            .setActive(true);
        let shortcut_title = NSTextField::labelWithString(&Text::Shortcut.get(), mtm);

        let grid = NSGridView::gridViewWithViews(
            &NSArray::from_retained_slice(&[
                columns.row(mtm, Text::Columns),
                rows.row(mtm, Text::Rows),
                icon_size.row(mtm, Text::IconSize),
                NSArray::from_slice(&[as_view(&shortcut_title), as_view(&shortcut)]),
            ]),
            mtm,
        );
        grid.setRowSpacing(12.0);
        grid.setColumnSpacing(12.0);

        let stack = NSStackView::stackViewWithViews(
            &NSArray::from_slice(&[
                &**grid,
                as_view(&show_names),
                as_view(&open_at_login),
                as_view(&pinch),
                as_view(&trackpad),
                as_view(&sort),
                as_view(&import),
                as_view(&check_updates),
                as_view(&update_row),
                as_view(&reset),
            ]),
            mtm,
        );
        stack.setOrientation(NSUserInterfaceLayoutOrientation::Vertical);
        stack.setAlignment(NSLayoutAttribute::Leading);
        stack.setSpacing(16.0);
        stack.setEdgeInsets(NSEdgeInsets {
            top: PADDING,
            left: PADDING,
            bottom: PADDING,
            right: PADDING,
        });
        window.setContentView(Some(&stack));
        window.setContentSize(stack.fittingSize());

        let this = Self::alloc(mtm).set_ivars(Ivars {
            window,
            columns,
            rows,
            icon_size,
            show_names,
            shortcut,
            open_at_login,
            pinch,
            check_updates,
            update,
            update_status,
            current: Cell::new(settings),
            recorder: RefCell::new(None),
            on_event: Box::new(on_event),
        });
        // SAFETY: NSObject's `init` has this signature.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };

        let ivars = this.ivars();
        for control in [
            &**ivars.columns.control,
            &**ivars.rows.control,
            &**ivars.icon_size.control,
            &**ivars.show_names,
            &**ivars.pinch,
            &**ivars.check_updates,
        ] {
            // SAFETY: `changed:` takes one object. Controls do not retain their
            // target, and both live as long as this object does.
            unsafe {
                control.setTarget(Some(&this));
                control.setAction(Some(sel!(changed:)));
            }
        }
        for (button, action) in [
            (&reset, sel!(reset:)),
            (&sort, sel!(sortByName:)),
            (&import, sel!(importLaunchpad:)),
            (&trackpad, sel!(openTrackpadSettings:)),
            (&ivars.shortcut, sel!(record:)),
            (&ivars.open_at_login, sel!(openAtLogin:)),
            (&ivars.update, sel!(update:)),
        ] {
            // SAFETY: as above, for these actions.
            unsafe {
                button.setTarget(Some(&this));
                button.setAction(Some(action));
            }
        }
        ivars
            .window
            .setDelegate(Some(ProtocolObject::from_ref(&*this)));
        this.show_login_item();
        this.show_values(settings);
        this
    }

    /// Opens the window in the top right corner of `screen`.
    pub fn present(&self, screen: NSRect) {
        let window = &self.ivars().window;
        if !window.isVisible() {
            window.setFrameTopLeftPoint(NSPoint::new(
                screen.origin.x + screen.size.width - window.frame().size.width - SCREEN_MARGIN,
                screen.origin.y + screen.size.height - SCREEN_MARGIN,
            ));
        }
        window.makeKeyAndOrderFront(None);
    }

    pub fn show_update(&self, status: &Status) {
        let current = update::CURRENT;
        let (text, action, enabled) = match status {
            Status::Unknown => (format!("Rampa {current}"), Text::CheckNow, true),
            Status::Checking => (Text::Checking.get().to_string(), Text::CheckNow, false),
            Status::Latest => (
                format!("Rampa {current} {}", Text::UpToDate.get()),
                Text::CheckNow,
                true,
            ),
            Status::Available(version) => (
                format!("Rampa {version} {}", Text::UpdateAvailable.get()),
                Text::Update,
                true,
            ),
            Status::Installing => (Text::Updating.get().to_string(), Text::Update, false),
        };
        let ivars = self.ivars();
        ivars
            .update_status
            .setStringValue(&NSString::from_str(&text));
        ivars.update.setTitle(&action.get());
        ivars.update.setEnabled(enabled && update::is_available());
    }

    /// Offers to install the update by hand.
    pub fn show_update_failed(&self) {
        let alert = NSAlert::new(self.mtm());
        alert.setMessageText(&Text::UpdateFailed.get());
        alert.setInformativeText(&Text::UpdateByHand.get());
        alert.addButtonWithTitle(&Text::OpenDownloadPage.get());
        alert.addButtonWithTitle(&Text::Cancel.get());
        let answered = RcBlock::new(|answer: NSModalResponse| {
            if answer == NSAlertFirstButtonReturn {
                open_address(update::DOWNLOAD_PAGE);
            }
        });
        alert.beginSheetModalForWindow_completionHandler(&self.ivars().window, Some(&answered));
    }

    /// Tells the user that something did not work out.
    pub fn show_notice(&self, message: Text) {
        let alert = NSAlert::new(self.mtm());
        alert.setMessageText(&message.get());
        alert.addButtonWithTitle(&Text::Ok.get());
        alert.beginSheetModalForWindow_completionHandler(&self.ivars().window, None);
    }

    /// Sends the event if the user agrees to lose the current arrangement.
    fn confirm(&self, question: Text, action: Text, event: Event) {
        let alert = NSAlert::new(self.mtm());
        alert.setMessageText(&question.get());
        alert.setInformativeText(&Text::ArrangementLost.get());
        alert.addButtonWithTitle(&action.get());
        alert.addButtonWithTitle(&Text::Cancel.get());
        let this = Weak::from(self);
        let answered = RcBlock::new(move |answer: NSModalResponse| {
            if answer == NSAlertFirstButtonReturn
                && let Some(this) = this.load()
            {
                (this.ivars().on_event)(event);
            }
        });
        alert.beginSheetModalForWindow_completionHandler(&self.ivars().window, Some(&answered));
    }

    fn start_recording(&self) {
        let this = Weak::from(self);
        let handler = RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
            if let Some(this) = this.load() {
                // SAFETY: AppKit passes a valid event for the block's duration.
                this.recorded(unsafe { event.as_ref() });
            }
            // Nothing else should react to keys pressed while recording.
            ptr::null_mut()
        });
        // SAFETY: returning null is allowed and swallows the event.
        let monitor = unsafe {
            NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::KeyDown, &handler)
        };
        if monitor.is_none() {
            log::error!("cannot watch the keyboard to record a shortcut");
            return;
        }
        self.ivars().recorder.replace(monitor);
        self.ivars().shortcut.setTitle(&Text::PressKeys.get());
        (self.ivars().on_event)(Event::RecordingStarted);
    }

    fn recorded(&self, event: &NSEvent) {
        if let Some(hotkey) = hotkey::from_event(event) {
            self.stop_recording();
            self.update(Settings {
                hotkey,
                ..self.ivars().current.get()
            });
        } else if event.keyCode() == ESCAPE_KEY_CODE {
            self.stop_recording();
        } else {
            // Not usable as a global shortcut; keep waiting for another one.
            NSBeep();
        }
    }

    fn stop_recording(&self) {
        let Some(monitor) = self.ivars().recorder.take() else {
            return;
        };
        // SAFETY: the object came from `addLocalMonitorForEvents…`.
        unsafe { NSEvent::removeMonitor(&monitor) };
        self.show_values(self.ivars().current.get());
        (self.ivars().on_event)(Event::RecordingStopped);
    }

    fn show_login_item(&self) {
        let state = checkbox_state(login_item::is_enabled());
        self.ivars().open_at_login.setState(state);
    }

    fn update(&self, settings: Settings) {
        self.show_values(settings);
        if self.ivars().current.replace(settings) != settings {
            (self.ivars().on_event)(Event::Changed(settings));
        }
    }

    fn read_controls(&self) -> Settings {
        let ivars = self.ivars();
        Settings {
            columns: ivars.columns.get(),
            rows: ivars.rows.get(),
            icon_size: u8::try_from(ivars.icon_size.get()).unwrap_or(*ICON_SIZE.end()),
            show_names: ivars.show_names.state() == NSControlStateValueOn,
            pinch: ivars.pinch.state() == NSControlStateValueOn,
            check_updates: ivars.check_updates.state() == NSControlStateValueOn,
            hotkey: ivars.current.get().hotkey,
        }
    }

    fn show_values(&self, settings: Settings) {
        let ivars = self.ivars();
        ivars.columns.set(settings.columns);
        ivars.rows.set(settings.rows);
        ivars.icon_size.set(usize::from(settings.icon_size));
        ivars
            .show_names
            .setState(checkbox_state(settings.show_names));
        ivars.pinch.setState(checkbox_state(settings.pinch));
        ivars
            .check_updates
            .setState(checkbox_state(settings.check_updates));
        // While recording, the button shows the prompt instead.
        if ivars.recorder.borrow().is_none() {
            let shortcut = hotkey::describe(settings.hotkey);
            ivars.shortcut.setTitle(&NSString::from_str(&shortcut));
        }
    }
}

impl Slider {
    fn new(
        mtm: MainThreadMarker,
        (min, max): (usize, usize),
        step: usize,
        unit: &'static str,
    ) -> Self {
        // SAFETY: target and action are set by the settings window.
        let control = unsafe {
            NSSlider::sliderWithValue_minValue_maxValue_target_action(
                min as f64, min as f64, max as f64, None, None, mtm,
            )
        };
        control.setNumberOfTickMarks(((max - min) / step + 1) as isize);
        control.setAllowsTickMarkValuesOnly(true);
        control
            .widthAnchor()
            .constraintEqualToConstant(SLIDER_WIDTH)
            .setActive(true);

        // The widest value reserves the space, so the window never resizes.
        let value = NSTextField::labelWithString(&NSString::from_str(&format!("{max}{unit}")), mtm);
        let width = value.fittingSize().width.ceil() + 4.0;
        value
            .widthAnchor()
            .constraintEqualToConstant(width)
            .setActive(true);
        Self {
            control,
            value,
            unit,
        }
    }

    fn row(&self, mtm: MainThreadMarker, title: Text) -> Retained<NSArray<NSView>> {
        let title = NSTextField::labelWithString(&title.get(), mtm);
        NSArray::from_slice(&[
            as_view(&title),
            as_view(&self.control),
            as_view(&self.value),
        ])
    }

    fn get(&self) -> usize {
        self.control.doubleValue().round() as usize
    }

    fn set(&self, value: usize) {
        self.control.setDoubleValue(value as f64);
        let text = format!("{value}{}", self.unit);
        self.value.setStringValue(&NSString::from_str(&text));
    }
}

fn open_address(address: &str) {
    if let Some(url) = NSURL::URLWithString(&NSString::from_str(address)) {
        NSWorkspace::sharedWorkspace().openURL(&url);
    }
}

fn checkbox_state(on: bool) -> NSControlStateValue {
    if on {
        NSControlStateValueOn
    } else {
        NSControlStateValueOff
    }
}

fn as_view<T: Message + AsRef<NSView>>(view: &Retained<T>) -> &NSView {
    (**view).as_ref()
}

fn new_window(mtm: MainThreadMarker) -> Retained<NSWindow> {
    // SAFETY: plain initializer; the window is kept in a `Retained` and told
    // not to release itself below.
    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(400.0, 200.0)),
            NSWindowStyleMask::Titled | NSWindowStyleMask::Closable,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    // SAFETY: `Retained` owns the window, so AppKit must not release it too.
    unsafe { window.setReleasedWhenClosed(false) };
    window.setTitle(&Text::Settings.get());
    window.setLevel(NSPopUpMenuWindowLevel + 1);
    window.setCollectionBehavior(
        NSWindowCollectionBehavior::MoveToActiveSpace
            | NSWindowCollectionBehavior::FullScreenAuxiliary,
    );
    window
}
