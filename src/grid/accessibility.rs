//! Describes the grid to VoiceOver. Tiles are plain layers, so each one on the
//! visible page gets an accessibility element of its own.

use objc2::rc::{Retained, Weak};
use objc2::runtime::AnyObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send};
use objc2_app_kit::{
    NSAccessibility, NSAccessibilityAnnouncementKey,
    NSAccessibilityAnnouncementRequestedNotification, NSAccessibilityButtonRole,
    NSAccessibilityElement, NSAccessibilityLayoutChangedNotification,
    NSAccessibilityPostNotification, NSAccessibilityPostNotificationWithUserInfo, NSView,
    NSWorkspace,
};
use objc2_foundation::{NSArray, NSDictionary, NSPoint, NSRect, NSString};

use super::{GridView, State};
use crate::i18n::Text;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Target {
    /// Index into the items of the grid.
    Item(usize),
    Page(usize),
}

pub struct Ivars {
    grid: Weak<GridView>,
    target: Target,
}

define_class!(
    // SAFETY: the overrides keep NSAccessibilityElement's contracts and
    // Element does not implement Drop.
    #[unsafe(super(NSAccessibilityElement))]
    #[thread_kind = MainThreadOnly]
    #[name = "RampaGridElement"]
    #[ivars = Ivars]
    pub struct Element;

    impl Element {
        /// Computed on demand, so that it is right after a page turn.
        #[unsafe(method(accessibilityFrame))]
        fn frame(&self) -> NSRect {
            let grid = self.ivars().grid.load();
            grid.and_then(|grid| grid.frame_on_screen(self.ivars().target))
                .unwrap_or(NSRect::ZERO)
        }

        #[unsafe(method(accessibilityPerformPress))]
        fn perform_press(&self) -> bool {
            let grid = self.ivars().grid.load();
            if let Some(grid) = &grid {
                match self.ivars().target {
                    Target::Item(index) => grid.activate(index),
                    Target::Page(page) => grid.change_page(|pager| pager.go_to(page)),
                }
            }
            grid.is_some()
        }
    }
);

impl Element {
    fn create(grid: &GridView, target: Target, mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Ivars {
            grid: Weak::from(grid),
            target,
        });
        // SAFETY: NSObject's designated initializer.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        // SAFETY: a constant that AppKit exports on all systems, and a view as
        // the parent, which AppKit accepts and does not retain.
        unsafe {
            this.setAccessibilityRole(Some(NSAccessibilityButtonRole));
            this.setAccessibilityParent(Some(grid));
        }
        this
    }
}

impl GridView {
    /// Elements of the visible page. They are reused, because VoiceOver would
    /// otherwise lose its place.
    pub(super) fn accessible_children(&self) -> Retained<NSArray> {
        let Ok(mut guard) = self.ivars().state.try_borrow_mut() else {
            return NSArray::new();
        };
        let state = &mut *guard;
        let elements: Vec<_> = state
            .accessible_targets()
            .into_iter()
            .map(|(target, label)| {
                let known = state.elements.iter().find(|e| e.ivars().target == target);
                let element = known
                    .cloned()
                    .unwrap_or_else(|| Element::create(self, target, self.mtm()));
                element.setAccessibilityLabel(Some(&NSString::from_str(&label)));
                element
            })
            .collect();
        state.elements.clone_from(&elements);
        let elements: Vec<Retained<AnyObject>> = elements
            .into_iter()
            .map(|element| element.into_super().into_super().into())
            .collect();
        NSArray::from_retained_slice(&elements)
    }

    pub(super) fn accessible_label(&self) -> Retained<NSString> {
        let state = self.ivars().state.try_borrow().ok();
        let folder = state.and_then(|state| Some(state.items.get(state.open?)?.name()));
        folder.map_or_else(
            || Text::Applications.get(),
            |name| NSString::from_str(&name),
        )
    }

    fn frame_on_screen(&self, target: Target) -> Option<NSRect> {
        let state = self.ivars().state.try_borrow().ok()?;
        let frame = match target {
            Target::Item(item) => {
                let (slot, _) = state.slots.iter().find(|(_, index)| *index == item)?;
                let cell = state.metrics.cell(slot);
                let x = cell.origin.x - state.pager.offset();
                NSRect::new(NSPoint::new(x, cell.origin.y), cell.size)
            }
            Target::Page(page) => state.metrics.dot(page, state.pager.pages()),
        };
        let view: &NSView = self;
        let window = view.window()?;
        Some(window.convertRectToScreen(view.convertRect_toView(frame, None)))
    }

    /// Tells VoiceOver that other tiles are visible now.
    pub(super) fn layout_changed(&self) {
        // SAFETY: a constant that AppKit exports on all supported systems, and
        // a view, which is an accessibility element.
        unsafe {
            NSAccessibilityPostNotification(self, NSAccessibilityLayoutChangedNotification);
        }
    }

    /// Speaks the selected tile. The keyboard focus stays in the search field,
    /// so VoiceOver would not notice the selection otherwise.
    pub(super) fn announce_selection(&self) {
        if !NSWorkspace::sharedWorkspace().isVoiceOverEnabled() {
            return;
        }
        let name = {
            let state = self.ivars().state.borrow();
            let item = state.selected.and_then(|slot| state.slots.get(slot));
            item.and_then(|index| state.accessible_name(index))
        };
        let (Some(name), Some(window)) = (name, self.window()) else {
            return;
        };
        let name: Retained<AnyObject> = NSString::from_str(&name).into();
        // SAFETY: constants that AppKit exports on all supported systems, and
        // a string for the announcement key, as documented.
        unsafe {
            let info =
                NSDictionary::from_retained_objects(&[NSAccessibilityAnnouncementKey], &[name]);
            NSAccessibilityPostNotificationWithUserInfo(
                &window.retain(),
                NSAccessibilityAnnouncementRequestedNotification,
                Some(&info),
            );
        }
    }
}

impl State {
    fn accessible_name(&self, index: usize) -> Option<String> {
        let item = self.items.get(index)?;
        let name = item.name();
        let kind = Text::Folder.get().to_string();
        Some(if item.as_folder().is_some() && name != kind {
            format!("{name}, {kind}")
        } else {
            name
        })
    }

    fn accessible_targets(&self) -> Vec<(Target, String)> {
        let page = self.pager.page();
        let items = self.slots.iter().filter_map(|(slot, index)| {
            (self.metrics.page_of(slot) == page)
                .then(|| Some((Target::Item(index), self.accessible_name(index)?)))?
        });
        let count = self.pager.pages();
        let pages = (0..if count > 1 { count } else { 0 }).map(|page| {
            let label = format!("{} {}/{count}", Text::Page.get(), page + 1);
            (Target::Page(page), label)
        });
        items.chain(pages).collect()
    }
}
