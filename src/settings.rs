//! User preferences, stored as JSON.

use std::ops::RangeInclusive;

use global_hotkey::hotkey::HotKey;
use serde::{Deserialize, Deserializer, Serialize};

use crate::{hotkey, storage};

const FILE: &str = "settings.json";

pub const COLUMNS: RangeInclusive<usize> = 4..=12;
pub const ROWS: RangeInclusive<usize> = 3..=8;
/// Percent of the largest icon that fits a cell.
pub const ICON_SIZE: RangeInclusive<u8> = 50..=100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub columns: usize,
    pub rows: usize,
    pub icon_size: u8,
    pub show_names: bool,
    /// Open with a pinch of three or more fingers and close with the opposite gesture.
    pub pinch: bool,
    /// Look for a new version once a day.
    pub check_updates: bool,
    #[serde(deserialize_with = "hotkey_or_default")]
    pub hotkey: HotKey,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            columns: 7,
            rows: 5,
            icon_size: 80,
            show_names: true,
            pinch: true,
            check_updates: true,
            hotkey: hotkey::default_hotkey(),
        }
    }
}

impl Settings {
    pub fn load() -> Self {
        storage::load::<Self>(FILE).clamped()
    }

    pub fn save(&self) {
        storage::save(FILE, self);
    }

    /// The file can be edited by hand, so nothing in it is trusted.
    fn clamped(self) -> Self {
        Self {
            columns: self.columns.clamp(*COLUMNS.start(), *COLUMNS.end()),
            rows: self.rows.clamp(*ROWS.start(), *ROWS.end()),
            icon_size: self.icon_size.clamp(*ICON_SIZE.start(), *ICON_SIZE.end()),
            ..self
        }
    }
}

/// A mistyped shortcut must not discard the other settings.
fn hotkey_or_default<'de, D: Deserializer<'de>>(deserializer: D) -> Result<HotKey, D::Error> {
    let text = String::deserialize(deserializer)?;
    Ok(text.parse().unwrap_or_else(|err| {
        log::warn!("ignoring the saved shortcut: {err}");
        hotkey::default_hotkey()
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        let settings = Settings {
            columns: 9,
            hotkey: "alt+Space".parse().unwrap(),
            show_names: false,
            ..Settings::default()
        };
        let json = serde_json::to_string(&settings).unwrap();
        assert_eq!(serde_json::from_str::<Settings>(&json).unwrap(), settings);
    }

    #[test]
    fn partial_and_extreme_values_are_repaired() {
        let parsed: Settings = serde_json::from_str(r#"{"columns": 0, "rows": 99}"#).unwrap();
        let settings = parsed.clamped();
        assert_eq!((settings.columns, settings.rows), (4, 8));
        assert_eq!(settings.icon_size, 80);
    }

    #[test]
    fn bad_shortcut_keeps_the_rest() {
        let json = r#"{"columns": 9, "hotkey": "nonsense+"}"#;
        let settings: Settings = serde_json::from_str(json).unwrap();
        assert_eq!(settings.columns, 9);
        assert_eq!(settings.hotkey, hotkey::default_hotkey());
    }
}
