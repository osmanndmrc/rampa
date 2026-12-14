//! One application in the grid: an icon layer and its label.

use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::{NSColor, NSFont, NSFontWeightMedium};
use objc2_core_foundation::{CFType, CGAffineTransform};
use objc2_foundation::{NSRect, NSString};
use objc2_quartz_core::{
    CALayer, CATextLayer, kCAAlignmentCenter, kCAGravityResizeAspect, kCATruncationEnd,
};

use super::metrics::Metrics;
use crate::catalog::{App, Icon};
use crate::search::Haystack;

const LABEL_FONT_SIZE: f64 = 13.0;

pub struct IconLayer {
    pub app: App,
    pub haystack: Haystack,
    root: Retained<CALayer>,
    icon: Retained<CALayer>,
    label: Retained<CATextLayer>,
}

impl IconLayer {
    pub fn new(app: App, _mtm: MainThreadMarker) -> Self {
        let root = CALayer::new();
        let icon = CALayer::new();
        // SAFETY: constant strings that QuartzCore exports on all systems.
        icon.setContentsGravity(unsafe { kCAGravityResizeAspect });

        let label = CATextLayer::new();
        // SAFETY: as above.
        unsafe {
            label.setAlignmentMode(kCAAlignmentCenter);
            label.setTruncationMode(kCATruncationEnd);
        }
        // A plain string with a separate font: CATextLayer draws attributed
        // strings blank when it has to truncate them.
        set_label_font(&label);
        label.setForegroundColor(Some(&NSColor::whiteColor().CGColor()));
        // SAFETY: the text layer accepts plain strings.
        unsafe { label.setString(Some(&NSString::from_str(&app.name))) };

        root.addSublayer(&icon);
        root.addSublayer(&label);
        Self {
            haystack: Haystack::new(&app),
            app,
            root,
            icon,
            label,
        }
    }

    pub fn layer(&self) -> &CALayer {
        &self.root
    }

    pub fn place(&self, cell: NSRect, metrics: &Metrics, scale: f64) {
        self.root.setHidden(false);
        self.root.setFrame(cell);
        self.icon.setFrame(metrics.icon());
        self.label.setFrame(metrics.label());
        self.label.setContentsScale(scale);
    }

    pub fn hide(&self) {
        self.root.setHidden(true);
    }

    pub fn set_icon(&self, icon: &Icon) {
        let contents: &AnyObject = (**icon).as_ref();
        // SAFETY: a CGImage is a valid value for layer contents.
        unsafe { self.icon.setContents(Some(contents)) };
    }

    /// A lifted icon follows the pointer during a drag.
    pub fn set_lifted(&self, lifted: bool) {
        let scale = if lifted { 1.12 } else { 1.0 };
        self.root.setAffineTransform(CGAffineTransform {
            a: scale,
            b: 0.0,
            c: 0.0,
            d: scale,
            tx: 0.0,
            ty: 0.0,
        });
        self.root.setOpacity(if lifted { 0.9 } else { 1.0 });
    }

    pub fn set_pressed(&self, pressed: bool) {
        self.icon.setOpacity(if pressed { 0.55 } else { 1.0 });
    }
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
