//! Application lifecycle: creates the overlay and decides when it is visible.

use std::cell::{Cell, OnceCell};
use std::sync::Arc;
use std::time::Instant;

use dispatch2::{DispatchQueue, MainThreadBound};
use objc2::rc::{Retained, Weak};
use objc2::runtime::{NSObject, NSObjectProtocol};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{NSApplication, NSApplicationDelegate};
use objc2_foundation::NSNotification;
use objc2_quartz_core::CATransaction;

use crate::catalog;
use crate::hotkey::Registration;
use crate::login_item;
use crate::settings::Settings;
use crate::settings_window::{Event, SettingsWindow};
use crate::window::OverlayWindow;

pub struct Ivars {
    window: OnceCell<Retained<OverlayWindow>>,
    settings_window: OnceCell<Retained<SettingsWindow>>,
    hotkey: OnceCell<Registration>,
    settings: Cell<Settings>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements and AppDelegate does
    // not implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "RampaAppDelegate"]
    #[ivars = Ivars]
    pub struct AppDelegate;

    impl AppDelegate {
        // Sent by the menu and by the button on the overlay.
        #[unsafe(method(showSettings:))]
        fn show_settings(&self, _sender: Option<&NSObject>) {
            self.settings_window().present(self.window().frame());
        }
    }

    // SAFETY: NSObjectProtocol has no safety requirements.
    unsafe impl NSObjectProtocol for AppDelegate {}

    // SAFETY: the method signatures match NSApplicationDelegate.
    unsafe impl NSApplicationDelegate for AppDelegate {
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn did_finish_launching(&self, _notification: &NSNotification) {
            // Started in the background, Rampa only waits for its shortcut.
            if !login_item::launched_at_login() {
                self.window().present();
            }
            self.load_catalog();
            self.hotkey().set(Some(self.ivars().settings.get().hotkey));
            log::info!("launched");
        }

        #[unsafe(method(applicationDidResignActive:))]
        fn did_resign_active(&self, _notification: &NSNotification) {
            self.window().dismiss();
        }

        // Opening the app again while it runs brings the overlay back.
        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn should_handle_reopen(&self, _app: &NSApplication, _has_visible: bool) -> bool {
            self.window().present();
            false
        }
    }
);

impl AppDelegate {
    pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Ivars {
            window: OnceCell::new(),
            settings_window: OnceCell::new(),
            hotkey: OnceCell::new(),
            settings: Cell::new(Settings::load()),
        });
        // SAFETY: NSObject's `init` has this signature.
        unsafe { msg_send![super(this), init] }
    }

    fn load_catalog(&self) {
        let mtm = self.mtm();
        let Some(grid) = self.window().grid() else {
            return;
        };
        // Lets background threads carry the view without being able to use it.
        let grid = Arc::new(MainThreadBound::new(grid.clone(), mtm));
        let icon_grid = Arc::clone(&grid);
        catalog::load(
            move |apps| {
                on_main(move |mtm| grid.get(mtm).set_apps(apps));
            },
            move |path, icon| {
                let grid = Arc::clone(&icon_grid);
                on_main(move |mtm| grid.get(mtm).set_icon(&path, &icon));
            },
        );
    }

    fn settings_window(&self) -> &SettingsWindow {
        self.ivars().settings_window.get_or_init(|| {
            let this = Weak::from(self);
            let settings = self.ivars().settings.get();
            SettingsWindow::new(self.mtm(), settings, move |event| {
                if let Some(this) = this.load() {
                    this.settings_event(event);
                }
            })
        })
    }

    fn settings_event(&self, event: Event) {
        match event {
            Event::Changed(settings) => {
                self.ivars().settings.set(settings);
                if let Some(grid) = self.window().grid() {
                    grid.set_settings(settings);
                }
                self.hotkey().set(Some(settings.hotkey));
                settings.save();
            }
            // Otherwise pressing the current shortcut would close the window
            // instead of being recorded.
            Event::RecordingStarted => self.hotkey().set(None),
            Event::RecordingStopped => {
                self.hotkey().set(Some(self.ivars().settings.get().hotkey));
            }
        }
    }

    fn hotkey(&self) -> &Registration {
        self.ivars().hotkey.get_or_init(|| {
            let this = MainThreadBound::new(Weak::from(self), self.mtm());
            Registration::new(move || {
                let pressed = Instant::now();
                let Some(mtm) = MainThreadMarker::new() else {
                    return;
                };
                if let Some(this) = this.get(mtm).load() {
                    this.toggle(pressed);
                }
            })
        })
    }

    fn toggle(&self, pressed: Instant) {
        let window = self.window();
        if window.is_presented() {
            window.dismiss();
        } else {
            window.present();
            // Hands the first frame to the window server before measuring.
            CATransaction::flush();
            log::info!("shown {:?} after the shortcut", pressed.elapsed());
        }
    }

    fn window(&self) -> &OverlayWindow {
        self.ivars()
            .window
            .get_or_init(|| OverlayWindow::new(self.mtm(), self.ivars().settings.get()))
    }
}

fn on_main(work: impl FnOnce(MainThreadMarker) + Send + 'static) {
    DispatchQueue::main().exec_async(move || {
        if let Some(mtm) = MainThreadMarker::new() {
            work(mtm);
        }
    });
}
