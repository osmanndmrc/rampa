//! JSON files in `~/Library/Application Support/Rampa`.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use anyhow::Context;
use serde::Serialize;
use serde::de::DeserializeOwned;

/// Falls back to the default when the file is missing or damaged.
pub fn load<T: Default + DeserializeOwned>(name: &str) -> T {
    match path(name).and_then(|path| read(&path)) {
        Ok(value) => value.unwrap_or_default(),
        Err(err) => {
            log::warn!("cannot read {name}, using defaults: {err:#}");
            T::default()
        }
    }
}

/// An unreadable folder counts as existing, so that nothing gets replaced.
pub fn exists(name: &str) -> bool {
    path(name).is_ok_and(|path| path.try_exists().unwrap_or(true))
}

pub fn save(name: &str, value: &impl Serialize) {
    if let Err(err) = path(name).and_then(|path| write(&path, value)) {
        log::error!("cannot save {name}: {err:#}");
    }
}

fn path(name: &str) -> anyhow::Result<PathBuf> {
    let home = std::env::home_dir().context("no home directory")?;
    Ok(home.join("Library/Application Support/Rampa").join(name))
}

fn read<T: DeserializeOwned>(path: &Path) -> anyhow::Result<Option<T>> {
    let bytes = match fs::read(path) {
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
        other => other?,
    };
    match serde_json::from_slice(&bytes) {
        Ok(value) => Ok(Some(value)),
        Err(err) => {
            // Kept for the user, since the next save replaces the file.
            fs::rename(path, path.with_added_extension("damaged"))?;
            Err(err.into())
        }
    }
}

fn write(path: &Path, value: &impl Serialize) -> anyhow::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    // Renaming keeps a half-written file from ever being read.
    let partial = path.with_added_extension("partial");
    fs::write(&partial, serde_json::to_vec_pretty(value)?)?;
    fs::rename(&partial, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("rampa-{name}-{}", std::process::id()))
    }

    #[test]
    fn round_trips_and_creates_the_folder() {
        let dir = dir("round-trip");
        let path = dir.join("a.json");
        write(&path, &vec![1, 2]).unwrap();
        let value: Option<Vec<i32>> = read(&path).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(value, Some(vec![1, 2]));
    }

    #[test]
    fn missing_file_is_not_an_error() {
        assert_eq!(read::<Vec<i32>>(&dir("none").join("a.json")).unwrap(), None);
    }

    #[test]
    fn damaged_file_is_kept_aside() {
        let dir = dir("damaged");
        let path = dir.join("a.json");
        fs::create_dir_all(&dir).unwrap();
        fs::write(&path, "{oops").unwrap();
        let result = read::<Vec<i32>>(&path);
        let kept = fs::read_to_string(dir.join("a.json.damaged")).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        assert!(result.is_err());
        assert_eq!(kept, "{oops");
    }
}
