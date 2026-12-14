//! Renders application icons once and keeps them as PNG files on disk.

use std::collections::HashSet;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::ptr;

use anyhow::Context;
use objc2::AnyThread;
use objc2::rc::Retained;
use objc2_app_kit::{
    NSBitmapImageFileType, NSBitmapImageRep, NSDeviceRGBColorSpace, NSGraphicsContext, NSWorkspace,
};
use objc2_core_graphics::CGImage;
use objc2_foundation::{NSData, NSDictionary, NSPoint, NSRect, NSSize, NSString};

use super::App;
use super::look::Look;

/// Enough for 128 pt icons on Retina displays.
const ICON_PIXELS: u32 = 256;

/// An immutable, already decoded icon that can cross threads.
pub type Icon = Retained<CGImage>;

pub struct IconCache {
    /// `None` when the folder is unavailable; icons are then rendered each time.
    dir: Option<PathBuf>,
    /// How the system draws icons at the moment.
    look: Look,
}

impl IconCache {
    pub fn open(dir: Option<PathBuf>, look: Look) -> Self {
        let dir = dir.filter(|dir| {
            fs::create_dir_all(dir)
                .inspect_err(|err| log::warn!("cannot create {}: {err}", dir.display()))
                .is_ok()
        });
        Self { dir, look }
    }

    pub fn look(&self) -> Look {
        self.look
    }

    pub fn set_look(&mut self, look: Look) {
        self.look = look;
    }

    /// `redraw` replaces an icon that may be cached with the wrong look.
    pub fn load(&self, app: &App, redraw: bool) -> anyhow::Result<Icon> {
        let file = self
            .dir
            .as_ref()
            .map(|dir| dir.join(file_name(app, self.look)));
        if !redraw && let Some(icon) = file.as_deref().and_then(read_png) {
            return Ok(icon);
        }
        let bitmap = render(app)?;
        if let Some(file) = file
            && let Err(err) = write_png(&bitmap, &file)
        {
            log::warn!("cannot cache {}: {err:#}", file.display());
        }
        bitmap.CGImage().context("bitmap has no image")
    }

    /// Deletes icons of removed or updated apps and those with another look.
    pub fn prune(&self, apps: &[App]) {
        let Some(dir) = &self.dir else { return };
        let keep: HashSet<OsString> = apps
            .iter()
            .map(|app| file_name(app, self.look).into())
            .collect();
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            if !keep.contains(&entry.file_name())
                && let Err(err) = fs::remove_file(entry.path())
            {
                log::warn!("cannot remove {}: {err}", entry.path().display());
            }
        }
    }
}

pub fn default_dir() -> Option<PathBuf> {
    let home = std::env::home_dir();
    if home.is_none() {
        log::warn!("no home directory, icons will not be cached");
    }
    Some(home?.join("Library/Caches/Rampa/icons"))
}

fn file_name(app: &App, look: Look) -> String {
    // Bundle identifiers come from third parties; never let one escape the folder.
    let id = app.bundle_id.replace(['/', '\0'], "_");
    format!("{id}-{}-{look}.png", app.modified)
}

fn read_png(file: &Path) -> Option<Icon> {
    let bytes = fs::read(file).ok()?;
    let bitmap = NSBitmapImageRep::imageRepWithData(&NSData::with_bytes(&bytes))?;
    // Decodes here rather than lazily on the main thread at first display.
    if bitmap.bitmapData().is_null() {
        return None;
    }
    bitmap.CGImage()
}

fn write_png(bitmap: &NSBitmapImageRep, file: &Path) -> anyhow::Result<()> {
    // SAFETY: an empty dictionary is valid for any property type.
    let png = unsafe {
        bitmap.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
    }
    .context("PNG encoding failed")?;
    // Renaming keeps a half-written file from ever being read.
    let partial = file.with_added_extension("partial");
    fs::write(&partial, png.to_vec())?;
    fs::rename(&partial, file)?;
    Ok(())
}

fn render(app: &App) -> anyhow::Result<Retained<NSBitmapImageRep>> {
    // Links, such as the one to Safari, would get the arrow of an alias.
    let path = fs::canonicalize(&app.path).unwrap_or_else(|_| app.path.clone());
    let path = NSString::from_str(path.to_str().context("path is not valid UTF-8")?);
    let image = NSWorkspace::sharedWorkspace().iconForFile(&path);
    let pixels = ICON_PIXELS as isize;
    // SAFETY: null planes make AppKit allocate the buffer, and the remaining
    // arguments describe a standard 8-bit RGBA layout.
    let bitmap = unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(),
            ptr::null_mut(),
            pixels,
            pixels,
            8,
            4,
            true,
            false,
            NSDeviceRGBColorSpace,
            0,
            0,
        )
    }
    .context("cannot allocate the icon bitmap")?;
    let context = NSGraphicsContext::graphicsContextWithBitmapImageRep(&bitmap)
        .context("cannot draw into the icon bitmap")?;

    // The current context is per thread, so parallel renders do not clash.
    NSGraphicsContext::setCurrentContext(Some(&context));
    let side = f64::from(ICON_PIXELS);
    image.drawInRect(NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(side, side)));
    context.flushGraphics();
    NSGraphicsContext::setCurrentContext(None);
    Ok(bitmap)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(bundle_id: &str, modified: u64) -> App {
        App {
            bundle_id: bundle_id.into(),
            name: String::new(),
            path: PathBuf::new(),
            modified,
        }
    }

    #[test]
    fn cache_files_stay_inside_the_folder() {
        let name = file_name(&app("../../evil", 7), Look::of(&["light"]));
        assert!(name.starts_with(".._.._evil-7-"), "{name}");
        assert_eq!(Path::new(&name).components().count(), 1);
    }

    #[test]
    fn cache_files_depend_on_version_and_look() {
        let (light, dark) = (Look::of(&["light"]), Look::of(&["dark"]));
        let name = file_name(&app("a", 1), light);
        assert_eq!(name, file_name(&app("a", 1), light));
        assert_ne!(name, file_name(&app("a", 2), light));
        assert_ne!(name, file_name(&app("a", 1), dark));
    }

    #[test]
    fn pruning_keeps_only_what_is_in_use() {
        let dir = std::env::temp_dir().join(format!("rampa-prune-{}", std::process::id()));
        let (light, dark) = (Look::of(&["light"]), Look::of(&["dark"]));
        let cache = IconCache::open(Some(dir.clone()), dark);
        let kept = file_name(&app("kept", 2), dark);
        for name in [
            kept.clone(),
            file_name(&app("kept", 2), light),
            file_name(&app("kept", 1), dark),
            file_name(&app("removed", 1), dark),
            format!("{kept}.partial"),
            // Written by earlier versions of Rampa.
            "kept-2.png".into(),
        ] {
            fs::write(dir.join(name), "").unwrap();
        }
        cache.prune(&[app("kept", 2)]);
        let left: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(left, [OsString::from(kept)]);
    }
}
