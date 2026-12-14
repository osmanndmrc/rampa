//! One tile of the grid, an app or a folder: its picture and label.

use std::cell::RefCell;

use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::{NSColor, NSFont, NSFontWeightMedium};
use objc2_core_foundation::{CFType, CGAffineTransform};
use objc2_foundation::{NSPoint, NSRect, NSString};
use objc2_quartz_core::{
    CALayer, CATextLayer, kCAAlignmentCenter, kCAGravityResizeAspect, kCATruncationEnd,
};

use super::metrics::{self, Metrics};
use super::without_animation;
use crate::catalog::{App, Icon};
use crate::i18n::Text;
use crate::layout::Folder;
use crate::search::Haystack;

const LABEL_FONT_SIZE: f64 = 13.0;
/// Apps shown on the picture of a folder.
pub const PREVIEWS: usize = 9;

pub enum Content {
    App { app: App, haystack: Haystack },
    Folder(Folder),
}

pub struct IconLayer {
    content: Content,
    root: Retained<CALayer>,
    /// Rounded square behind folder previews, and behind an app that is about
    /// to become a folder.
    plate: Retained<CALayer>,
    icon: Retained<CALayer>,
    /// Small app icons on the plate; only folders have them.
    previews: Vec<Retained<CALayer>>,
    label: Retained<CATextLayer>,
    image: RefCell<Option<Icon>>,
}

impl IconLayer {
    pub fn app(app: App, mtm: MainThreadMarker) -> Self {
        let haystack = Haystack::new(&app);
        Self::new(Content::App { app, haystack }, mtm)
    }

    pub fn folder(folder: Folder, mtm: MainThreadMarker) -> Self {
        Self::new(Content::Folder(folder), mtm)
    }

    fn new(content: Content, _mtm: MainThreadMarker) -> Self {
        let root = CALayer::new();
        // Until the tile is placed for the first time.
        root.setHidden(true);
        let plate = CALayer::new();
        let color = NSColor::colorWithWhite_alpha(1.0, 0.22);
        plate.setBackgroundColor(Some(&color.CGColor()));
        let is_folder = matches!(content, Content::Folder(_));
        plate.setOpacity(if is_folder { 1.0 } else { 0.0 });
        let previews: Vec<_> = (0..if is_folder { PREVIEWS } else { 0 })
            .map(|_| picture_layer())
            .collect();
        for preview in &previews {
            plate.addSublayer(preview);
        }
        let icon = picture_layer();

        let label = CATextLayer::new();
        // SAFETY: constant strings that QuartzCore exports on all systems.
        unsafe {
            label.setAlignmentMode(kCAAlignmentCenter);
            label.setTruncationMode(kCATruncationEnd);
        }
        // A plain string with a separate font: CATextLayer draws attributed
        // strings blank when it has to truncate them.
        set_label_font(&label);
        label.setForegroundColor(Some(&NSColor::whiteColor().CGColor()));

        root.addSublayer(&plate);
        root.addSublayer(&icon);
        root.addSublayer(&label);
        let this = Self {
            content,
            root,
            plate,
            icon,
            previews,
            label,
            image: RefCell::new(None),
        };
        this.update_label();
        this
    }

    pub fn as_app(&self) -> Option<&App> {
        match &self.content {
            Content::App { app, .. } => Some(app),
            Content::Folder(_) => None,
        }
    }

    pub fn haystack(&self) -> Option<&Haystack> {
        match &self.content {
            Content::App { haystack, .. } => Some(haystack),
            Content::Folder(_) => None,
        }
    }

    pub fn as_folder(&self) -> Option<&Folder> {
        match &self.content {
            Content::App { .. } => None,
            Content::Folder(folder) => Some(folder),
        }
    }

    pub fn as_folder_mut(&mut self) -> Option<&mut Folder> {
        match &mut self.content {
            Content::App { .. } => None,
            Content::Folder(folder) => Some(folder),
        }
    }

    /// Name to show. Unnamed folders get a generic one.
    pub fn name(&self) -> String {
        match &self.content {
            Content::App { app, .. } => app.name.clone(),
            Content::Folder(folder) if folder.name.trim().is_empty() => {
                Text::Folder.get().to_string()
            }
            Content::Folder(folder) => folder.name.clone(),
        }
    }

    pub fn update_label(&self) {
        // SAFETY: the text layer accepts plain strings.
        unsafe {
            self.label
                .setString(Some(&NSString::from_str(&self.name())));
        }
    }

    pub fn layer(&self) -> &CALayer {
        &self.root
    }

    /// Uses the current transaction, but a tile that was hidden appears in its
    /// place right away instead of moving there from an old one.
    pub fn place(&self, cell: NSRect, metrics: &Metrics, scale: f64) {
        if self.root.isHidden() {
            without_animation(|| self.set_place(cell, metrics, scale));
        } else {
            self.set_place(cell, metrics, scale);
        }
    }

    /// Works for scaled tiles as well, unlike setting the frame.
    fn set_place(&self, cell: NSRect, metrics: &Metrics, scale: f64) {
        self.root.setHidden(false);
        self.root
            .setBounds(NSRect::new(NSPoint::new(0.0, 0.0), cell.size));
        self.root.setPosition(metrics::centre(cell));
        let icon = metrics.icon();
        self.icon.setFrame(icon);
        self.label.setFrame(metrics.label());
        self.label.setContentsScale(scale);

        let plate = metrics::artwork(icon);
        self.plate.setFrame(plate);
        self.plate.setCornerRadius(plate.size.width * 0.225);
        for (index, preview) in self.previews.iter().enumerate() {
            preview.setFrame(metrics::preview(plate.size, index));
        }
    }

    pub fn hide(&self) {
        self.root.setHidden(true);
    }

    pub fn image(&self) -> Option<Icon> {
        self.image.borrow().clone()
    }

    pub fn set_icon(&self, icon: &Icon) {
        set_picture(&self.icon, Some(icon));
        self.image.replace(Some(icon.clone()));
    }

    pub fn set_previews(&self, icons: &[Option<Icon>]) {
        for (index, preview) in self.previews.iter().enumerate() {
            set_picture(preview, icons.get(index).and_then(Option::as_ref));
        }
    }

    /// A lifted tile follows the pointer during a drag.
    pub fn set_lifted(&self, lifted: bool) {
        self.set_scale(if lifted { 1.12 } else { 1.0 });
        self.root.setOpacity(if lifted { 0.9 } else { 1.0 });
        // The name would cover the one of the tile below.
        self.label.setOpacity(if lifted { 0.0 } else { 1.0 });
    }

    /// Marks the tile that a dragged app would be dropped into.
    pub fn set_targeted(&self, targeted: bool) {
        self.set_scale(if targeted { 1.15 } else { 1.0 });
        let plate = targeted || self.as_folder().is_some();
        self.plate.setOpacity(if plate { 1.0 } else { 0.0 });
        // Shrinks an app onto the plate, as if it already was in a folder.
        let icon = if targeted { 0.7 } else { 1.0 };
        self.icon.setAffineTransform(scaling(icon));
    }

    pub fn set_pressed(&self, pressed: bool) {
        let opacity = if pressed { 0.55 } else { 1.0 };
        self.icon.setOpacity(opacity);
        for preview in &self.previews {
            preview.setOpacity(opacity);
        }
    }

    fn set_scale(&self, scale: f64) {
        self.root.setAffineTransform(scaling(scale));
    }
}

fn scaling(scale: f64) -> CGAffineTransform {
    CGAffineTransform {
        a: scale,
        b: 0.0,
        c: 0.0,
        d: scale,
        tx: 0.0,
        ty: 0.0,
    }
}

fn picture_layer() -> Retained<CALayer> {
    let layer = CALayer::new();
    // SAFETY: a constant string that QuartzCore exports on all systems.
    layer.setContentsGravity(unsafe { kCAGravityResizeAspect });
    layer
}

fn set_picture(layer: &CALayer, icon: Option<&Icon>) {
    let contents: Option<&AnyObject> = icon.map(|icon| (**icon).as_ref());
    // SAFETY: a CGImage is a valid value for layer contents.
    unsafe { layer.setContents(contents) };
}

fn set_label_font(label: &CATextLayer) {
    // SAFETY: a constant that AppKit exports on all supported systems.
    let weight = unsafe { NSFontWeightMedium };
    let font = NSFont::systemFontOfSize_weight(LABEL_FONT_SIZE, weight);
    let font: *const NSFont = &*font;
    // SAFETY: NSFont is toll-free bridged to CTFont, a CFType, and the layer
    // retains it before `font` is released.
    unsafe { label.setFont(Some(&*font.cast::<CFType>())) };
    // The size of the font object itself is ignored.
    label.setFontSize(LABEL_FONT_SIZE);
}
