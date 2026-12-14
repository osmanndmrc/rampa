//! Starting Rampa when the user logs in.

use objc2_foundation::{NSAppleEventManager, NSBundle};
use objc2_service_management::{SMAppService, SMAppServiceStatus};

/// `keyAEPropData` and `keyAELaunchedAsLogInItem` from the Apple event headers.
const PROPERTY_DATA: u32 = u32::from_be_bytes(*b"prdt");
const LAUNCHED_AS_LOGIN_ITEM: u32 = u32::from_be_bytes(*b"lgit");

/// Only a bundled app can be a login item, not a bare `cargo run` binary.
pub fn is_available() -> bool {
    NSBundle::mainBundle().bundleIdentifier().is_some()
}

pub fn is_enabled() -> bool {
    // SAFETY: plain property reads on the shared service object.
    is_available()
        && unsafe { SMAppService::mainAppService().status() } == SMAppServiceStatus::Enabled
}

pub fn set_enabled(enabled: bool) {
    // SAFETY: the main app service exists for the lifetime of the process and
    // these calls have no other requirements.
    let (result, status) = unsafe {
        let service = SMAppService::mainAppService();
        let result = if enabled {
            service.registerAndReturnError()
        } else {
            service.unregisterAndReturnError()
        };
        (result, service.status())
    };
    if let Err(err) = result {
        log::error!(
            "cannot change the login item: {}",
            err.localizedDescription()
        );
    }
    if enabled && status == SMAppServiceStatus::RequiresApproval {
        // SAFETY: only opens System Settings.
        unsafe { SMAppService::openSystemSettingsLoginItems() };
    }
}

/// Whether the system, not the user, started this process. Only valid while
/// the app finishes launching.
pub fn launched_at_login() -> bool {
    NSAppleEventManager::sharedAppleEventManager()
        .currentAppleEvent()
        .and_then(|event| event.paramDescriptorForKeyword(PROPERTY_DATA))
        .is_some_and(|data| data.enumCodeValue() == LAUNCHED_AS_LOGIN_ITEM)
}
