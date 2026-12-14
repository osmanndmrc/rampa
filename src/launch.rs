//! Opens applications.

use std::path::Path;

use block2::RcBlock;
use objc2_app_kit::{NSRunningApplication, NSWorkspace, NSWorkspaceOpenConfiguration};
use objc2_foundation::{NSError, NSString, NSURL};

pub fn open(path: &Path) {
    let Some(utf8_path) = path.to_str() else {
        log::error!("cannot open {}: path is not valid UTF-8", path.display());
        return;
    };
    let url = NSURL::fileURLWithPath(&NSString::from_str(utf8_path));
    let shown = utf8_path.to_owned();
    let done = RcBlock::new(
        move |_app: *mut NSRunningApplication, error: *mut NSError| {
            // SAFETY: AppKit passes either null or a valid error for this call.
            if let Some(error) = unsafe { error.as_ref() } {
                log::error!("cannot open {shown}: {}", error.localizedDescription());
            }
        },
    );
    NSWorkspace::sharedWorkspace().openApplicationAtURL_configuration_completionHandler(
        &url,
        &NSWorkspaceOpenConfiguration::configuration(),
        Some(&done),
    );
}
