//! Finding and installing new versions of Rampa.
//!
//! Each release on GitHub comes with a small feed file and an archive of the
//! app. The archive is only used if it was signed with the project's own key.

mod download;
mod install;
mod signature;

pub use install::relaunch;

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, bail};
use objc2::AnyThread;
use objc2_foundation::{
    NSBundle, NSData, NSDataBase64DecodingOptions, NSOperatingSystemVersion, NSProcessInfo,
    NSString,
};
use serde::{Deserialize, Serialize};

use crate::storage;

pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
/// For updates that have to be installed by hand.
pub const DOWNLOAD_PAGE: &str = "https://github.com/osmanndmrc/rampa/releases/latest";
const FEED: &str = "https://github.com/osmanndmrc/rampa/releases/latest/download/latest.json";
const ARCHIVES: &str = "https://github.com/osmanndmrc/rampa/releases/download";

const FILE: &str = "updates.json";
const INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);

/// What the user sees of the updater.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    Unknown,
    Checking,
    Latest,
    Available(String),
    Installing,
}

/// The feed file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Release {
    version: String,
    /// Oldest macOS that the version runs on.
    minimum_system: String,
    /// Signature of the archive in base64.
    signature: String,
}

/// Remembered between launches, so that they do not all ask the server.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct History {
    /// Seconds since 1970.
    checked: u64,
    newer: Option<Release>,
}

impl History {
    pub fn load() -> Self {
        let mut history: Self = storage::load(FILE);
        // That version may be the one that is running by now.
        history.newer = history.newer.filter(Release::is_wanted);
        history
    }

    pub fn record(&mut self, newer: Option<Release>) {
        self.checked = now();
        self.newer = newer;
        storage::save(FILE, self);
    }

    pub fn newer(&self) -> Option<&Release> {
        self.newer.as_ref()
    }

    pub fn is_due(&self) -> bool {
        is_due(self.checked, now())
    }
}

impl Release {
    pub fn version(&self) -> &str {
        &self.version
    }

    fn is_wanted(&self) -> bool {
        is_newer(&self.version, CURRENT) && runs_here(&self.minimum_system)
    }
}

/// Only a bundled app can be replaced, not a bare `cargo run` binary.
pub fn is_available() -> bool {
    NSBundle::mainBundle().bundleIdentifier().is_some()
}

/// Asks for the latest release and returns it if it is newer than this one.
/// Blocks until the answer arrives.
pub fn check() -> anyhow::Result<Option<Release>> {
    let release: Release =
        serde_json::from_slice(&download::get(FEED)?).context("the feed is damaged")?;
    log::info!("the latest release is {}", release.version);
    Ok(Some(release).filter(Release::is_wanted))
}

/// Replaces the app on disk. Blocks until that is done. The running process
/// stays the old version until `relaunch`.
pub fn install(release: &Release) -> anyhow::Result<()> {
    let version = &release.version;
    // The version becomes a part of the address.
    if parse(version).is_none() {
        bail!("{version:?} is not a version");
    }
    let archive = download::get(&format!("{ARCHIVES}/v{version}/Rampa-{version}.zip"))?;
    let signature = decode_base64(&release.signature).context("the signature is damaged")?;
    signature::verify(signature::PUBLIC_KEY, &archive, &signature)?;
    install::replace_app(&archive, version)?;
    log::info!("installed version {version}");
    Ok(())
}

/// Sorts a pre-release before the version that it leads to.
fn parse(version: &str) -> Option<([u32; 3], bool)> {
    let (numbers, is_final) = match version.split_once('-') {
        Some((numbers, suffix)) => {
            let plain = |c: char| c.is_ascii_alphanumeric() || c == '.';
            if suffix.is_empty() || !suffix.chars().all(plain) {
                return None;
            }
            (numbers, false)
        }
        None => (version, true),
    };
    let mut parts = numbers.split('.').map(|part| part.parse().ok());
    let parsed = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some((parsed, is_final))
}

fn is_newer(version: &str, than: &str) -> bool {
    matches!((parse(version), parse(than)), (Some(new), Some(old)) if new > old)
}

fn runs_here(minimum: &str) -> bool {
    let mut parts = minimum.split('.').map(|part| part.parse().unwrap_or(0));
    let mut next = || parts.next().unwrap_or(0);
    let version = NSOperatingSystemVersion {
        majorVersion: next(),
        minorVersion: next(),
        patchVersion: next(),
    };
    NSProcessInfo::processInfo().isOperatingSystemAtLeastVersion(version)
}

/// A clock that was set back must not turn the checks off.
fn is_due(checked: u64, now: u64) -> bool {
    now < checked || now - checked >= INTERVAL.as_secs()
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs())
}

fn decode_base64(text: &str) -> Option<Vec<u8>> {
    let data = NSData::initWithBase64EncodedString_options(
        NSData::alloc(),
        &NSString::from_str(text),
        NSDataBase64DecodingOptions::empty(),
    )?;
    Some(data.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions_by_number() {
        assert!(is_newer("0.10.0", "0.9.9"));
        assert!(is_newer("1.0.0", "0.10.0"));
        assert!(!is_newer("0.1.1", "0.1.1"));
        assert!(!is_newer("0.1.0", "0.1.1"));
    }

    #[test]
    fn pre_releases_come_before_the_version() {
        assert!(is_newer("0.2.0", "0.2.0-beta.1"));
        assert!(!is_newer("0.2.0-beta.1", "0.2.0"));
        assert!(is_newer("0.2.0-beta.1", "0.1.9"));
    }

    #[test]
    fn rejects_what_is_not_a_version() {
        for text in ["", "1", "1.2", "1.2.3.4", "1.2.x", "1.2.3-", "1.2.3-a/../b"] {
            assert!(parse(text).is_none(), "{text}");
        }
    }

    #[test]
    fn checks_once_a_day() {
        let day = INTERVAL.as_secs();
        assert!(is_due(0, day * 365));
        assert!(!is_due(1000, 1000 + day - 1));
        assert!(is_due(1000, 1000 + day));
        assert!(is_due(1000, 999));
    }

    #[test]
    fn knows_which_system_is_needed() {
        assert!(runs_here("13.0"));
        assert!(!runs_here("999.0"));
    }
}
