//! The settings window. It floats above the grid, which previews each change.

use std::cell::Cell;

use objc2::rc::Retained;
use objc2::runtime::NSObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::{
    NSBackingStoreType, NSButton, NSControlStateValueOff, NSControlStateValueOn, NSGridView,
    NSLayoutAttribute, NSPopUpMenuWindowLevel, NSSlider, NSStackView, NSTextField,
    NSUserInterfaceLayoutOrientation, NSView, NSWindow, NSWindowCollectionBehavior,
    NSWindowStyleMask,
};
use objc2_foundation::{NSArray, NSEdgeInsets, NSPoint, NSRect, NSSize, NSString};

use crate::i18n::Text;
use crate::settings::{COLUMNS, ICON_SIZE, ROWS, Settings};

const SLIDER_WIDTH: f64 = 220.0;
const PADDING: f64 = 20.0;
/// Distance from the screen's top right corner.
const SCREEN_MARGIN: f64 = 80.0;

pub struct Ivars {
    window: Retained<NSWindow>,
    columns: Slider,
    rows: Slider,
    icon_size: Slider,
    show_names: Retained<NSButton>,
    current: Cell<Settings>,
    on_change: Box<dyn Fn(Settings)>,
}

struct Slider {
    control: Retained<NSSlider>,
    value: Retained<NSTextField>,
    unit: &'static str,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements and SettingsWindow
    // does not implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "RampaSettingsWindow"]
    #[ivars = Ivars]
    pub struct SettingsWindow;

    impl SettingsWindow {
        #[unsafe(method(changed:))]
        fn changed(&self, _sender: &NSObject) {
            self.update(self.read_controls());
        }

        #[unsafe(method(reset:))]
        fn reset(&self, _sender: &NSObject) {
            self.update(Settings::default());
        }
    }
);

impl SettingsWindow {
    pub fn new(
        mtm: MainThreadMarker,
        settings: Settings,
        on_change: impl Fn(Settings) + 'static,
    ) -> Retained<Self> {
        let window = new_window(mtm);
        let icon_range = usize::from(*ICON_SIZE.start())..=usize::from(*ICON_SIZE.end());
        let columns = Slider::new(mtm, (*COLUMNS.start(), *COLUMNS.end()), 1, "");
        let rows = Slider::new(mtm, (*ROWS.start(), *ROWS.end()), 1, "");
        let icon_size = Slider::new(mtm, (*icon_range.start(), *icon_range.end()), 5, "%");
        // SAFETY: target and action are set together below.
        let show_names = unsafe {
            NSButton::checkboxWithTitle_target_action(&Text::ShowNames.get(), None, None, mtm)
        };
        // SAFETY: as above.
        let reset =
            unsafe { NSButton::buttonWithTitle_target_action(&Text::Reset.get(), None, None, mtm) };

        let grid = NSGridView::gridViewWithViews(
            &NSArray::from_retained_slice(&[
                columns.row(mtm, Text::Columns),
                rows.row(mtm, Text::Rows),
                icon_size.row(mtm, Text::IconSize),
            ]),
            mtm,
        );
        grid.setRowSpacing(12.0);
        grid.setColumnSpacing(12.0);

        let stack = NSStackView::stackViewWithViews(
            &NSArray::from_slice(&[&**grid, as_view(&show_names), as_view(&reset)]),
            mtm,
        );
        stack.setOrientation(NSUserInterfaceLayoutOrientation::Vertical);
        stack.setAlignment(NSLayoutAttribute::Leading);
        stack.setSpacing(16.0);
        stack.setEdgeInsets(NSEdgeInsets {
            top: PADDING,
            left: PADDING,
            bottom: PADDING,
            right: PADDING,
        });
        window.setContentView(Some(&stack));
        window.setContentSize(stack.fittingSize());

        let this = Self::alloc(mtm).set_ivars(Ivars {
            window,
            columns,
            rows,
            icon_size,
            show_names,
            current: Cell::new(settings),
            on_change: Box::new(on_change),
        });
        // SAFETY: NSObject's `init` has this signature.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };

        let ivars = this.ivars();
        for control in [
            &**ivars.columns.control,
            &**ivars.rows.control,
            &**ivars.icon_size.control,
            &**ivars.show_names,
        ] {
            // SAFETY: `changed:` takes one object. Controls do not retain their
            // target, and both live as long as this object does.
            unsafe {
                control.setTarget(Some(&this));
                control.setAction(Some(sel!(changed:)));
            }
        }
        // SAFETY: as above, for `reset:`.
        unsafe {
            reset.setTarget(Some(&this));
            reset.setAction(Some(sel!(reset:)));
        }
        this.show_values(settings);
        this
    }

    /// Opens the window in the top right corner of `screen`.
    pub fn present(&self, screen: NSRect) {
        let window = &self.ivars().window;
        if !window.isVisible() {
            window.setFrameTopLeftPoint(NSPoint::new(
                screen.origin.x + screen.size.width - window.frame().size.width - SCREEN_MARGIN,
                screen.origin.y + screen.size.height - SCREEN_MARGIN,
            ));
        }
        window.makeKeyAndOrderFront(None);
    }

    fn update(&self, settings: Settings) {
        self.show_values(settings);
        if self.ivars().current.replace(settings) != settings {
            (self.ivars().on_change)(settings);
        }
    }

    fn read_controls(&self) -> Settings {
        let ivars = self.ivars();
        Settings {
            columns: ivars.columns.get(),
            rows: ivars.rows.get(),
            icon_size: u8::try_from(ivars.icon_size.get()).unwrap_or(*ICON_SIZE.end()),
            show_names: ivars.show_names.state() == NSControlStateValueOn,
        }
    }

    fn show_values(&self, settings: Settings) {
        let ivars = self.ivars();
        ivars.columns.set(settings.columns);
        ivars.rows.set(settings.rows);
        ivars.icon_size.set(usize::from(settings.icon_size));
        ivars.show_names.setState(if settings.show_names {
            NSControlStateValueOn
        } else {
            NSControlStateValueOff
        });
    }
}

impl Slider {
    fn new(
        mtm: MainThreadMarker,
        (min, max): (usize, usize),
        step: usize,
        unit: &'static str,
    ) -> Self {
        // SAFETY: target and action are set by the settings window.
        let control = unsafe {
            NSSlider::sliderWithValue_minValue_maxValue_target_action(
                min as f64, min as f64, max as f64, None, None, mtm,
            )
        };
        control.setNumberOfTickMarks(((max - min) / step + 1) as isize);
        control.setAllowsTickMarkValuesOnly(true);
        control
            .widthAnchor()
            .constraintEqualToConstant(SLIDER_WIDTH)
            .setActive(true);

        // The widest value reserves the space, so the window never resizes.
        let value = NSTextField::labelWithString(&NSString::from_str(&format!("{max}{unit}")), mtm);
        let width = value.fittingSize().width.ceil() + 4.0;
        value
            .widthAnchor()
            .constraintEqualToConstant(width)
            .setActive(true);
        Self {
            control,
            value,
            unit,
        }
    }

    fn row(&self, mtm: MainThreadMarker, title: Text) -> Retained<NSArray<NSView>> {
        let title = NSTextField::labelWithString(&title.get(), mtm);
        NSArray::from_slice(&[
            as_view(&title),
            as_view(&self.control),
            as_view(&self.value),
        ])
    }

    fn get(&self) -> usize {
        self.control.doubleValue().round() as usize
    }

    fn set(&self, value: usize) {
        self.control.setDoubleValue(value as f64);
        let text = format!("{value}{}", self.unit);
        self.value.setStringValue(&NSString::from_str(&text));
    }
}

fn as_view<T: Message + AsRef<NSView>>(view: &Retained<T>) -> &NSView {
    (**view).as_ref()
}

fn new_window(mtm: MainThreadMarker) -> Retained<NSWindow> {
    // SAFETY: plain initializer; the window is kept in a `Retained` and told
    // not to release itself below.
    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(400.0, 200.0)),
            NSWindowStyleMask::Titled | NSWindowStyleMask::Closable,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    // SAFETY: `Retained` owns the window, so AppKit must not release it too.
    unsafe { window.setReleasedWhenClosed(false) };
    window.setTitle(&Text::Settings.get());
    window.setLevel(NSPopUpMenuWindowLevel + 1);
    window.setCollectionBehavior(
        NSWindowCollectionBehavior::MoveToActiveSpace
            | NSWindowCollectionBehavior::FullScreenAuxiliary,
    );
    window
}
