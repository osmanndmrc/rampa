//! Swaps the app bundle on disk and starts the new version.

use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::{fs, io};

use anyhow::{Context, anyhow, bail};
use objc2_foundation::{
    NSBundle, NSFileManager, NSSearchPathDirectory, NSSearchPathDomainMask, NSString, NSURL,
};

use crate::BUNDLE_ID;

/// Waits for the old process, at most 20 seconds, and opens the app again.
const RELAUNCH: &str = r#"
for _ in $(seq 200); do
    kill -0 "$1" 2>/dev/null || break
    sleep 0.1
done
exec open "$2"
"#;

/// Puts the app from a verified archive in the place of the running one.
pub fn replace_app(archive: &[u8], version: &str) -> anyhow::Result<()> {
    let app = app_path()?;
    let staging = Staging::beside(&app)?;
    let zip = staging.0.join("update.zip");
    fs::write(&zip, archive)?;
    let unpacked = staging.0.join("new");
    let output = Command::new("/usr/bin/ditto")
        .args(["-x", "-k"])
        .args([&zip, &unpacked])
        .output()?;
    if !output.status.success() {
        let message = String::from_utf8_lossy(&output.stderr);
        bail!("cannot unpack the update: {}", message.trim());
    }
    let new = unpacked.join("Rampa.app");
    check_app(&new, version)?;
    // The old app ends up in the temporary folder and is deleted with it.
    swap(&app, &new).with_context(|| format!("cannot replace {}", app.display()))
}

/// Opens the app again as soon as this process has ended.
pub fn relaunch() -> anyhow::Result<()> {
    Command::new("/bin/sh")
        .args(["-c", RELAUNCH, "sh", &std::process::id().to_string()])
        .arg(app_path()?)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        // The system may end the rest of the old process's group.
        .process_group(0)
        .spawn()?;
    Ok(())
}

fn app_path() -> anyhow::Result<PathBuf> {
    let path = PathBuf::from(NSBundle::mainBundle().bundlePath().to_string());
    if path.extension().is_none_or(|extension| extension != "app") {
        bail!("{} is not an app", path.display());
    }
    Ok(path)
}

/// The signature covers the whole archive. This catches an older release that
/// is offered under a new version, and an archive of something else.
fn check_app(app: &Path, version: &str) -> anyhow::Result<()> {
    let bundle = NSBundle::bundleWithPath(&NSString::from_str(&app.to_string_lossy()))
        .context("the archive contains no app")?;
    let read = |key: &str| {
        bundle
            .objectForInfoDictionaryKey(&NSString::from_str(key))
            .and_then(|value| value.downcast::<NSString>().ok())
            .map(|value| value.to_string())
    };
    let found = (
        read("CFBundleIdentifier"),
        read("CFBundleShortVersionString"),
    );
    if found != (Some(BUNDLE_ID.to_owned()), Some(version.to_owned())) {
        bail!("expected version {version} of {BUNDLE_ID} but found {found:?}");
    }
    Ok(())
}

/// Exchanges two folders in one step, so that there is always a whole app.
fn swap(one: &Path, other: &Path) -> anyhow::Result<()> {
    let one = CString::new(one.as_os_str().as_bytes())?;
    let other = CString::new(other.as_os_str().as_bytes())?;
    // SAFETY: both paths are valid strings that end with a zero.
    if unsafe { libc::renamex_np(one.as_ptr(), other.as_ptr(), libc::RENAME_SWAP) } != 0 {
        return Err(io::Error::last_os_error().into());
    }
    Ok(())
}

/// A temporary folder that is deleted at the end.
struct Staging(PathBuf);

impl Staging {
    /// On the same volume as the app, so that moving is enough to swap them.
    fn beside(app: &Path) -> anyhow::Result<Self> {
        let url = NSURL::fileURLWithPath(&NSString::from_str(&app.to_string_lossy()));
        let folder = NSFileManager::defaultManager()
            .URLForDirectory_inDomain_appropriateForURL_create_error(
                NSSearchPathDirectory::ItemReplacementDirectory,
                NSSearchPathDomainMask::UserDomainMask,
                Some(&url),
                true,
            )
            .map_err(|err| anyhow!("no temporary folder: {}", err.localizedDescription()))?;
        let path = folder.path().context("the temporary folder has no path")?;
        Ok(Self(PathBuf::from(path.to_string())))
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        if let Err(err) = fs::remove_dir_all(&self.0) {
            log::warn!("cannot delete {}: {err}", self.0.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("rampa-{name}-{}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn swaps_the_app() {
        let dir = folder("swap");
        let (app, new) = (dir.join("A.app"), dir.join("new"));
        fs::create_dir(&app).unwrap();
        fs::create_dir(&new).unwrap();
        fs::write(new.join("fresh"), "").unwrap();
        swap(&app, &new).unwrap();
        let result = (app.join("fresh").exists(), new.join("fresh").exists());
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(result, (true, false));
    }

    #[test]
    fn keeps_the_old_app_when_swapping_fails() {
        let dir = folder("swap-fails");
        let app = dir.join("A.app");
        fs::create_dir(&app).unwrap();
        fs::write(app.join("mine"), "").unwrap();
        let result = swap(&app, &dir.join("missing"));
        let kept = app.join("mine").exists();
        fs::remove_dir_all(&dir).unwrap();
        assert!(result.is_err());
        assert!(kept);
    }

    #[test]
    fn checks_the_version_and_identifier() {
        let dir = folder("check");
        let contents = dir.join("Rampa.app/Contents");
        fs::create_dir_all(&contents).unwrap();
        let plist = format!(
            "<plist version=\"1.0\"><dict><key>CFBundleIdentifier</key><string>{BUNDLE_ID}</string>\
             <key>CFBundleShortVersionString</key><string>1.2.3</string></dict></plist>"
        );
        fs::write(contents.join("Info.plist"), plist).unwrap();
        let app = dir.join("Rampa.app");
        let results = (check_app(&app, "1.2.3"), check_app(&app, "1.2.4"));
        fs::remove_dir_all(&dir).unwrap();
        results.0.unwrap();
        assert!(results.1.is_err());
    }
}
