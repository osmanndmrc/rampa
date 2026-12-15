//! Application lifecycle: creates the overlay and decides when it is visible.

use std::cell::{Cell, OnceCell, RefCell};
use std::ptr::NonNull;
use std::sync::Arc;
use std::thread;
use std::time::Instant;

use block2::RcBlock;
use dispatch2::{DispatchQueue, MainThreadBound};
use objc2::rc::{Retained, Weak};
use objc2::runtime::{NSObject, NSObjectProtocol};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSApplicationDelegate, NSWorkspace, NSWorkspaceDidWakeNotification,
};
use objc2_foundation::{NSNotification, NSTimer};
use objc2_quartz_core::CATransaction;

use crate::catalog::{Catalog, Update};
use crate::gesture::{self, Pinch, PinchMonitor};
use crate::hotkey::Registration;
use crate::i18n::Text;
use crate::layout::Layout;
use crate::login_item;
use crate::migrate;
use crate::settings::Settings;
use crate::settings_window::{Event, SettingsWindow};
use crate::update::{self, History, Status};
use crate::window::OverlayWindow;

/// How often to see whether the daily update check is due.
const UPDATE_TIMER_SECONDS: f64 = 60.0 * 60.0;

pub struct Ivars {
    window: OnceCell<Retained<OverlayWindow>>,
    settings_window: OnceCell<Retained<SettingsWindow>>,
    hotkey: OnceCell<Registration>,
    pinch: OnceCell<PinchMonitor>,
    catalog: OnceCell<Catalog>,
    /// Not shown in the grid yet.
    updates: RefCell<Vec<Update>>,
    settings: Cell<Settings>,
    history: RefCell<History>,
    update_status: RefCell<Status>,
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
        #[unsafe(method(didWake:))]
        fn did_wake(&self, _notification: &NSNotification) {
            self.watch_pinches();
        }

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
            // The grid loads its layout as soon as the window is created.
            import_on_first_launch();
            // Started in the background, Rampa only waits for its shortcut.
            if !login_item::launched_at_login() {
                self.present();
            }
            self.load_catalog();
            self.hotkey().set(Some(self.ivars().settings.get().hotkey));
            self.watch_pinches();
            self.restart_pinches_after_sleep();
            self.watch_trackpads();
            self.schedule_update_checks();
            log::info!("launched");
        }

        #[unsafe(method(applicationDidResignActive:))]
        fn did_resign_active(&self, _notification: &NSNotification) {
            self.window().dismiss();
        }

        // Opening the app again while it runs brings the overlay back.
        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn should_handle_reopen(&self, _app: &NSApplication, _has_visible: bool) -> bool {
            self.present();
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
            pinch: OnceCell::new(),
            catalog: OnceCell::new(),
            updates: RefCell::default(),
            settings: Cell::new(Settings::load()),
            history: RefCell::new(History::load()),
            update_status: RefCell::new(Status::Unknown),
        });
        // SAFETY: NSObject's `init` has this signature.
        unsafe { msg_send![super(this), init] }
    }

    fn load_catalog(&self) {
        let mtm = self.mtm();
        // Lets background threads carry the delegate without using it.
        let this = Arc::new(MainThreadBound::new(Weak::from(self), mtm));
        self.ivars().catalog.get_or_init(|| {
            Catalog::start(move |update| {
                let this = Arc::clone(&this);
                on_main(move |mtm| {
                    if let Some(this) = this.get(mtm).load() {
                        this.ivars().updates.borrow_mut().push(update);
                        this.apply_updates();
                    }
                });
            })
        });
    }

    /// Updates rebuild the grid, so they wait while the user is rearranging it
    /// or looks into a folder. They are applied with the next update or the
    /// next time the overlay is shown.
    fn apply_updates(&self) {
        let Some(grid) = self.window().grid() else {
            return;
        };
        if grid.is_busy() {
            return;
        }
        for update in self.ivars().updates.take() {
            match update {
                Update::Apps(apps, icons) => {
                    // One transaction, so that the grid is never on screen
                    // without the icons it had before.
                    CATransaction::begin();
                    CATransaction::setDisableActions(true);
                    grid.set_apps(apps);
                    for (path, icon) in &icons {
                        grid.set_icon(path, icon);
                    }
                    CATransaction::commit();
                }
                Update::Icon(path, icon) => grid.set_icon(&path, &icon),
            }
        }
    }

    fn present(&self) {
        self.apply_updates();
        self.window().present();
        if let Some(catalog) = self.ivars().catalog.get() {
            catalog.presented();
        }
    }

    fn settings_window(&self) -> &SettingsWindow {
        self.ivars().settings_window.get_or_init(|| {
            let this = Weak::from(self);
            let settings = self.ivars().settings.get();
            let window = SettingsWindow::new(self.mtm(), settings, move |event| {
                if let Some(this) = this.load() {
                    this.settings_event(event);
                }
            });
            window.show_update(&self.ivars().update_status.borrow());
            window
        })
    }

    fn settings_event(&self, event: Event) {
        match event {
            Event::Changed(settings) => {
                let old = self.ivars().settings.replace(settings);
                if old.pinch != settings.pinch {
                    self.watch_pinches();
                }
                if let Some(grid) = self.window().grid() {
                    grid.set_settings(settings);
                }
                self.hotkey().set(Some(settings.hotkey));
                settings.save();
                if settings.check_updates && !old.check_updates {
                    self.check_for_updates_if_due();
                }
            }
            Event::SortByName => {
                if let Some(grid) = self.window().grid() {
                    grid.reset_layout();
                }
            }
            Event::ImportLaunchpad => self.import_launchpad(),
            Event::Update if self.ivars().history.borrow().newer().is_some() => {
                self.install_update();
            }
            Event::Update => self.check_for_updates(true),
            // Otherwise pressing the current shortcut would close the window
            // instead of being recorded.
            Event::RecordingStarted => self.hotkey().set(None),
            Event::RecordingStopped => {
                self.hotkey().set(Some(self.ivars().settings.get().hotkey));
            }
        }
    }

    fn import_launchpad(&self) {
        match migrate::import() {
            Ok(Some(layout)) => {
                if let Some(grid) = self.window().grid() {
                    grid.set_layout(layout);
                }
            }
            Ok(None) => self.settings_window().show_notice(Text::ImportEmpty),
            Err(err) => {
                log::error!("cannot import from Launchpad: {err:#}");
                self.settings_window().show_notice(Text::ImportFailed);
            }
        }
    }

    fn schedule_update_checks(&self) {
        if !update::is_available() {
            return;
        }
        self.show_update_status(self.idle_status());
        self.check_for_updates_if_due();
        let this = Weak::from(self);
        let tick = RcBlock::new(move |_timer: NonNull<NSTimer>| {
            if let Some(this) = this.load() {
                this.check_for_updates_if_due();
            }
        });
        // SAFETY: the timer is created and fires on the main thread, the only
        // one the delegate is used on.
        let timer = unsafe {
            NSTimer::scheduledTimerWithTimeInterval_repeats_block(UPDATE_TIMER_SECONDS, true, &tick)
        };
        // Lets the system wake up for several timers at once.
        timer.setTolerance(UPDATE_TIMER_SECONDS / 4.0);
    }

    fn check_for_updates_if_due(&self) {
        let ivars = self.ivars();
        if update::is_available()
            && ivars.settings.get().check_updates
            && ivars.history.borrow().is_due()
        {
            self.check_for_updates(false);
        }
    }

    /// `asked` tells whether the user waits for the result.
    fn check_for_updates(&self, asked: bool) {
        if self.is_updating() {
            return;
        }
        self.show_update_status(Status::Checking);
        self.in_background(update::check, move |this, result| match result {
            Ok(newer) => {
                this.ivars().history.borrow_mut().record(newer);
                this.show_update_status(match this.idle_status() {
                    Status::Unknown => Status::Latest,
                    available => available,
                });
            }
            Err(err) => {
                log::warn!("cannot check for updates: {err:#}");
                this.show_update_status(this.idle_status());
                if asked {
                    this.settings_window().show_notice(Text::CheckFailed);
                }
            }
        });
    }

    fn install_update(&self) {
        let Some(release) = self.ivars().history.borrow().newer().cloned() else {
            return;
        };
        if self.is_updating() {
            return;
        }
        self.show_update_status(Status::Installing);
        let install = move || update::install(&release).and_then(|()| update::relaunch());
        self.in_background(install, |this, result| match result {
            Ok(()) => NSApplication::sharedApplication(this.mtm()).terminate(None),
            Err(err) => {
                log::error!("cannot install the update: {err:#}");
                this.show_update_status(this.idle_status());
                this.settings_window().show_update_failed();
            }
        });
    }

    fn is_updating(&self) -> bool {
        matches!(
            *self.ivars().update_status.borrow(),
            Status::Checking | Status::Installing
        )
    }

    fn idle_status(&self) -> Status {
        let history = self.ivars().history.borrow();
        history.newer().map_or(Status::Unknown, |release| {
            Status::Available(release.version().to_owned())
        })
    }

    fn show_update_status(&self, status: Status) {
        self.window()
            .show_badge(matches!(status, Status::Available(_)));
        if let Some(window) = self.ivars().settings_window.get() {
            window.show_update(&status);
        }
        self.ivars().update_status.replace(status);
    }

    /// Runs `work` on its own thread and then `done` on the main thread.
    fn in_background<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> T + Send + 'static,
        done: impl FnOnce(&Self, T) + Send + 'static,
    ) {
        let this = MainThreadBound::new(Weak::from(self), self.mtm());
        thread::spawn(move || {
            let result = work();
            on_main(move |mtm| {
                if let Some(this) = this.get(mtm).load() {
                    done(&this, result);
                }
            });
        });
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

    fn watch_pinches(&self) {
        let monitor = self.ivars().pinch.get_or_init(|| {
            let this = Arc::new(MainThreadBound::new(Weak::from(self), self.mtm()));
            PinchMonitor::new(move |pinch| {
                let this = Arc::clone(&this);
                on_main(move |mtm| {
                    if let Some(this) = this.get(mtm).load() {
                        this.pinched(pinch);
                    }
                });
            })
        });
        if self.ivars().settings.get().pinch {
            monitor.start();
        } else {
            monitor.stop();
        }
    }

    /// Listens to trackpads that are connected later on.
    fn watch_trackpads(&self) {
        let this = Weak::from(self);
        gesture::watch_devices(move || {
            if let Some(this) = this.load()
                && this.ivars().settings.get().pinch
                && let Some(monitor) = this.ivars().pinch.get()
            {
                monitor.refresh();
            }
        });
    }

    /// Trackpads can stop reporting touches when the Mac sleeps.
    fn restart_pinches_after_sleep(&self) {
        let center = NSWorkspace::sharedWorkspace().notificationCenter();
        // SAFETY: `didWake:` takes one notification, and the delegate lives
        // as long as the process.
        unsafe {
            center.addObserver_selector_name_object(
                self,
                sel!(didWake:),
                Some(NSWorkspaceDidWakeNotification),
                None,
            );
        }
    }

    fn pinched(&self, pinch: Pinch) {
        // The setting may have changed while this was on its way.
        if !self.ivars().settings.get().pinch {
            return;
        }
        log::info!("pinch: {pinch:?}");
        let window = self.window();
        match pinch {
            Pinch::In if !window.is_presented() => self.present(),
            Pinch::In => {}
            Pinch::Out => window.dismiss(),
        }
    }

    fn toggle(&self, pressed: Instant) {
        let window = self.window();
        if window.is_presented() {
            window.dismiss();
        } else {
            self.present();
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

/// Nobody asked for this import, so problems are only logged. The settings
/// window offers it again.
fn import_on_first_launch() {
    if Layout::is_saved() {
        return;
    }
    match migrate::import() {
        Ok(Some(layout)) => layout.save(),
        Ok(None) => {}
        Err(err) => log::warn!("cannot import from Launchpad: {err:#}"),
    }
}

fn on_main(work: impl FnOnce(MainThreadMarker) + Send + 'static) {
    DispatchQueue::main().exec_async(move || {
        if let Some(mtm) = MainThreadMarker::new() {
            work(mtm);
        }
    });
}
