//! Application lifecycle: creates the overlay and decides when it is visible.

use std::cell::OnceCell;
use std::sync::Arc;

use dispatch2::{DispatchQueue, MainThreadBound};
use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{NSApplication, NSApplicationDelegate};
use objc2_foundation::NSNotification;

use crate::catalog;
use crate::settings::Settings;
use crate::settings_window::SettingsWindow;
use crate::window::OverlayWindow;

pub struct Ivars {
    window: OnceCell<Retained<OverlayWindow>>,
    settings_window: OnceCell<Retained<SettingsWindow>>,
    /// Settings as they were at launch; windows track later changes.
    settings: Settings,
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
            self.window().present();
            self.load_catalog();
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
            settings: Settings::load(),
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
            let grid = self.window().grid().cloned();
            SettingsWindow::new(self.mtm(), self.ivars().settings, move |settings| {
                if let Some(grid) = &grid {
                    grid.set_settings(settings);
                }
                settings.save();
            })
        })
    }

    fn window(&self) -> &OverlayWindow {
        self.ivars()
            .window
            .get_or_init(|| OverlayWindow::new(self.mtm(), self.ivars().settings))
    }
}

fn on_main(work: impl FnOnce(MainThreadMarker) + Send + 'static) {
    DispatchQueue::main().exec_async(move || {
        if let Some(mtm) = MainThreadMarker::new() {
            work(mtm);
        }
    });
}
