//! User preferences, stored as JSON.

use std::fs;
use std::io::ErrorKind;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};

use anyhow::Context;
use global_hotkey::hotkey::HotKey;
use serde::{Deserialize, Deserializer, Serialize};

use crate::hotkey;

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
            hotkey: hotkey::default_hotkey(),
        }
    }
}

impl Settings {
    /// Falls back to the defaults when the file is missing or damaged.
    pub fn load() -> Self {
        let loaded = path().and_then(|path| Self::read(&path));
        loaded.unwrap_or_else(|err| {
            log::warn!("using default settings: {err:#}");
            Self::default()
        })
    }

    pub fn save(&self) {
        if let Err(err) = path().and_then(|path| self.write(&path)) {
            log::error!("cannot save settings: {err:#}");
        }
    }

    fn read(path: &Path) -> anyhow::Result<Self> {
        let bytes = match fs::read(path) {
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            other => other?,
        };
        Ok(serde_json::from_slice::<Self>(&bytes)?.clamped())
    }

    fn write(&self, path: &Path) -> anyhow::Result<()> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        // Renaming keeps a half-written file from ever being read.
        let partial = path.with_added_extension("partial");
        fs::write(&partial, serde_json::to_vec_pretty(self)?)?;
        fs::rename(&partial, path)?;
        Ok(())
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

fn path() -> anyhow::Result<PathBuf> {
    let home = std::env::home_dir().context("no home directory")?;
    Ok(home.join("Library/Application Support/Rampa/settings.json"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("rampa-{name}-{}/s.json", std::process::id()))
    }

    #[test]
    fn round_trips() {
        let path = file("round-trip");
        let settings = Settings {
            columns: 9,
            hotkey: "alt+Space".parse().unwrap(),
            show_names: false,
            ..Settings::default()
        };
        settings.write(&path).unwrap();
        let read = Settings::read(&path).unwrap();
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
        assert_eq!(read, settings);
    }

    #[test]
    fn missing_file_means_defaults() {
        assert_eq!(Settings::read(&file("none")).unwrap(), Settings::default());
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
