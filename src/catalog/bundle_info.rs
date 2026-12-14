//! Reads the metadata Rampa needs from one application bundle.

use std::path::Path;
use std::time::UNIX_EPOCH;

use anyhow::Context;
use objc2_foundation::{NSBundle, NSFileManager, NSString};

use super::App;

pub fn read(path: &Path) -> anyhow::Result<App> {
    let ns_path = NSString::from_str(path.to_str().context("path is not valid UTF-8")?);
    let bundle = NSBundle::bundleWithPath(&ns_path).context("not a bundle")?;
    let bundle_id = bundle
        .bundleIdentifier()
        .context("no bundle identifier")?
        .to_string();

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
