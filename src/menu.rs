//! The main menu. It is never visible for an accessory app, but AppKit still
//! uses it to route shortcuts such as Cmd+V and Cmd+comma.

use objc2::rc::Retained;
use objc2::runtime::Sel;
use objc2::{MainThreadMarker, MainThreadOnly, sel};
use objc2_app_kit::{NSMenu, NSMenuItem};
use objc2_foundation::{NSString, ns_string};

use crate::i18n::Text;

pub fn main_menu(mtm: MainThreadMarker) -> Retained<NSMenu> {
    let app = [
        item(
            mtm,
            Text::SettingsMenu,
            sel!(showSettings:),
            ns_string!(","),
        ),
        item(mtm, Text::Quit, sel!(terminate:), ns_string!("q")),
    ];
    let edit = [
        item(mtm, Text::Cut, sel!(cut:), ns_string!("x")),
        item(mtm, Text::Copy, sel!(copy:), ns_string!("c")),
        item(mtm, Text::Paste, sel!(paste:), ns_string!("v")),
        item(mtm, Text::SelectAll, sel!(selectAll:), ns_string!("a")),
    ];
    let menu = NSMenu::new(mtm);
    menu.addItem(&submenu(mtm, ns_string!("Rampa"), &app));
    menu.addItem(&submenu(mtm, &Text::Edit.get(), &edit));
    menu
}

fn item(mtm: MainThreadMarker, title: Text, action: Sel, key: &NSString) -> Retained<NSMenuItem> {
    // SAFETY: every action used here takes a single sender argument.
    unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &title.get(),
            Some(action),
            key,
        )
    }
}

fn submenu(
    mtm: MainThreadMarker,
    title: &NSString,
    items: &[Retained<NSMenuItem>],
) -> Retained<NSMenuItem> {
    let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), title);
    for item in items {
        menu.addItem(item);
    }
    let parent = NSMenuItem::new(mtm);
    parent.setSubmenu(Some(&menu));
    parent
}
