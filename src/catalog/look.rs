//! Recognises how the system currently draws app icons.

use std::{fmt, iter};

use objc2_foundation::{NSProcessInfo, NSString, NSUserDefaults};

/// Posted on the workspace's notification center once this process draws icons
/// in the new style. AppKit exports the name since macOS 26 but does not
/// document it; on other systems it just never arrives.
pub const CHANGED_NOTIFICATION: &str =
    "NSWorkspaceIconAppearanceConfigurationDidChangeNotification";

/// The global settings that icons depend on: default, dark, clear or tinted,
/// the tint colour, and what "automatic" stands for.
const SETTINGS: [&str; 5] = [
    "AppleIconAppearanceTheme",
    "AppleIconAppearanceTintColor",
    "AppleIconAppearanceCustomTintColor",
    "AppleInterfaceStyle",
    "AppleAccentColor",
];

/// Short stand-in for all the settings, made for file names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Look(u64);

impl Look {
    pub fn current() -> Self {
        let defaults = NSUserDefaults::standardUserDefaults();
        let settings = SETTINGS.iter().map(|key| {
            let value = defaults.stringForKey(&NSString::from_str(key));
            value.map_or_else(String::new, |value| value.to_string())
        });
        // Updates of macOS bring new system icons without touching the
        // modification time of the apps. The text contains the build.
        let system = NSProcessInfo::processInfo().operatingSystemVersionString();
        let parts: Vec<_> = iter::once(system.to_string()).chain(settings).collect();
        Self::of(&parts)
    }

    /// FNV-1a. The hashers in `std` may change between Rust releases, which
    /// would make every cached icon useless.
    pub fn of(parts: &[impl AsRef<str>]) -> Self {
        let mut hash = 0xcbf2_9ce4_8422_2325_u64;
        for part in parts {
            // 0xFF never occurs in UTF-8, so it separates the parts.
            for byte in part.as_ref().bytes().chain([0xFF]) {
                hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
            }
        }
        Self(hash)
    }
}

impl fmt::Display for Look {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:016x}", self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moving_text_between_settings_changes_the_look() {
        assert_eq!(Look::of(&["ab", ""]), Look::of(&["ab", ""]));
        assert_ne!(Look::of(&["ab", ""]), Look::of(&["a", "b"]));
        assert_ne!(Look::of(&["ab", ""]), Look::of(&["", "ab"]));
    }

    #[test]
    fn names_stay_the_same_between_releases() {
        // The published FNV-1a test vector for "a", followed by the separator.
        let expected = (0xaf63_dc4c_8601_ec8c_u64 ^ 0xFF).wrapping_mul(0x0100_0000_01b3);
        assert_eq!(Look::of(&["a"]).to_string(), format!("{expected:016x}"));
    }
}
