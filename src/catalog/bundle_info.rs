//! Reads the metadata Rampa needs from one application bundle.

use std::path::Path;
use std::time::UNIX_EPOCH;

use anyhow::Context;
use objc2_core_foundation::{
    CFBundle, CFDictionary, CFRetained, CFString, CFType, CFURL, CFURLPathStyle,
};
use objc2_foundation::{NSBundle, NSFileManager, NSString};

use super::App;

pub fn read(path: &Path) -> anyhow::Result<App> {
    let ns_path = NSString::from_str(path.to_str().context("path is not valid UTF-8")?);
    let bundle_id = uncached_identifier(&ns_path)
        .or_else(|| {
            // Knows more bundle layouts, for example those of iPad apps.
            let bundle = NSBundle::bundleWithPath(&ns_path)?;
            Some(bundle.bundleIdentifier()?.to_string())
        })
        .context("no bundle identifier")?;

    let display_name = NSFileManager::defaultManager()
        .displayNameAtPath(&ns_path)
        .to_string();
    // The extension is kept when Finder is set to show all extensions.
    let name = display_name.strip_suffix(".app").unwrap_or(&display_name);

    let modified = path
        .metadata()?
        .modified()?
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());

    Ok(App {
        bundle_id,
        name: name.to_owned(),
        path: path.to_owned(),
        modified,
    })
}

/// `NSBundle` remembers what it read for as long as Rampa runs. An app that
/// was still being copied at that time would never show up.
fn uncached_identifier(path: &NSString) -> Option<String> {
    let path = CFString::from_str(&path.to_string());
    let url =
        CFURL::with_file_system_path(None, Some(&path), CFURLPathStyle::CFURLPOSIXPathStyle, true);
    let info = CFBundle::info_dictionary_in_directory(url.as_deref())?;
    // SAFETY: the keys of an information property list are strings.
    let info: CFRetained<CFDictionary<CFString, CFType>> =
        unsafe { CFRetained::cast_unchecked(info) };
    let id = info.get(&CFString::from_static_str("CFBundleIdentifier"))?;
    Some(id.downcast_ref::<CFString>()?.to_string())
}
