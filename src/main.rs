//! Rampa: a native replacement for the classic macOS Launchpad.

mod app_delegate;
mod catalog;
mod gesture;
mod grid;
mod hotkey;
mod i18n;
mod launch;
mod layout;
mod login_item;
mod menu;
mod migrate;
mod search;
mod settings;
mod settings_window;
mod storage;
mod update;
mod window;

use anyhow::Context;
use objc2::MainThreadMarker;
use objc2::runtime::ProtocolObject;
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};

use crate::app_delegate::AppDelegate;

const BUNDLE_ID: &str = "dev.papership.rampa";

fn main() -> anyhow::Result<()> {
    if let Err(err) = oslog::OsLogger::new(BUNDLE_ID)
        .level_filter(log::LevelFilter::Info)
        .init()
    {
        eprintln!("logging is unavailable: {err}");
    }

    let mtm = MainThreadMarker::new().context("main() must run on the main thread")?;
    let app = NSApplication::sharedApplication(mtm);
    // Matches LSUIElement, so `cargo run` behaves like the bundled app.
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);

    app.setMainMenu(Some(&menu::main_menu(mtm)));

    // NSApplication holds its delegate weakly; this binding keeps it alive.
    let delegate = AppDelegate::new(mtm);
    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    app.run();
    Ok(())
}
