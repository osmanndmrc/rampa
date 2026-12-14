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

/// Enough for 128 pt icons on Retina displays.
const ICON_PIXELS: u32 = 256;

/// An immutable, already decoded icon that can cross threads.
pub type Icon = Retained<CGImage>;

pub struct IconCache {
    /// `None` when the folder is unavailable; icons are then rendered each time.
    dir: Option<PathBuf>,
}

impl IconCache {
    pub fn open() -> Self {
        let Some(home) = std::env::home_dir() else {
            log::warn!("no home directory, icons will not be cached");
            return Self { dir: None };
        };
        let dir = home.join("Library/Caches/Rampa/icons");
        match fs::create_dir_all(&dir) {
            Ok(()) => Self { dir: Some(dir) },
            Err(err) => {
                log::warn!("cannot create {}: {err}", dir.display());
                Self { dir: None }
            }
        }
    }

    pub fn load(&self, app: &App) -> anyhow::Result<Icon> {
        let file = self.dir.as_ref().map(|dir| dir.join(file_name(app)));
        if let Some(icon) = file.as_deref().and_then(read_png) {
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

    /// Deletes icons of removed or updated apps.
    pub fn prune(&self, apps: &[App]) {
        let Some(dir) = &self.dir else { return };
        let keep: HashSet<OsString> = apps.iter().map(|app| file_name(app).into()).collect();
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

fn file_name(app: &App) -> String {
    // Bundle identifiers come from third parties; never let one escape the folder.
    let id = app.bundle_id.replace(['/', '\0'], "_");
    format!("{id}-{}.png", app.modified)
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
    let path = NSString::from_str(app.path.to_str().context("path is not valid UTF-8")?);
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

    #[test]
    fn cache_files_stay_inside_the_folder() {
        let app = App {
            bundle_id: "../../evil".into(),
            name: String::new(),
            path: PathBuf::new(),
            modified: 7,
        };
        assert_eq!(file_name(&app), ".._.._evil-7.png");
    }
}
