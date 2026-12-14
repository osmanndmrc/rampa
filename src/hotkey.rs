//! The global shortcut that shows and hides Rampa.

use std::cell::Cell;

use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use objc2_app_kit::{NSEvent, NSEventModifierFlags, NSEventType};
use objc2_foundation::{NSPoint, NSString, ns_string};

use crate::i18n::Text;

/// Keys that can be part of a shortcut, with their macOS virtual key codes.
const KEYS: &[(u16, Code)] = &[
    (0x00, Code::KeyA),
    (0x01, Code::KeyS),
    (0x02, Code::KeyD),
    (0x03, Code::KeyF),
    (0x04, Code::KeyH),
    (0x05, Code::KeyG),
    (0x06, Code::KeyZ),
    (0x07, Code::KeyX),
    (0x08, Code::KeyC),
    (0x09, Code::KeyV),
    (0x0b, Code::KeyB),
    (0x0c, Code::KeyQ),
    (0x0d, Code::KeyW),
    (0x0e, Code::KeyE),
    (0x0f, Code::KeyR),
    (0x10, Code::KeyY),
    (0x11, Code::KeyT),
    (0x12, Code::Digit1),
    (0x13, Code::Digit2),
    (0x14, Code::Digit3),
    (0x15, Code::Digit4),
    (0x16, Code::Digit6),
    (0x17, Code::Digit5),
    (0x18, Code::Equal),
    (0x19, Code::Digit9),
    (0x1a, Code::Digit7),
    (0x1b, Code::Minus),
    (0x1c, Code::Digit8),
    (0x1d, Code::Digit0),
    (0x1e, Code::BracketRight),
    (0x1f, Code::KeyO),
    (0x20, Code::KeyU),
    (0x21, Code::BracketLeft),
    (0x22, Code::KeyI),
    (0x23, Code::KeyP),
    (0x25, Code::KeyL),
    (0x26, Code::KeyJ),
    (0x27, Code::Quote),
    (0x28, Code::KeyK),
    (0x29, Code::Semicolon),
    (0x2a, Code::Backslash),
    (0x2b, Code::Comma),
    (0x2c, Code::Slash),
    (0x2d, Code::KeyN),
    (0x2e, Code::KeyM),
    (0x2f, Code::Period),
    (0x31, Code::Space),
    (0x40, Code::F17),
    (0x4f, Code::F18),
    (0x50, Code::F19),
    (0x5a, Code::F20),
    (0x60, Code::F5),
    (0x61, Code::F6),
    (0x62, Code::F7),
    (0x63, Code::F3),
    (0x64, Code::F8),
    (0x65, Code::F9),
    (0x67, Code::F11),
    (0x69, Code::F13),
    (0x6a, Code::F16),
    (0x6b, Code::F14),
    (0x6d, Code::F10),
    (0x6f, Code::F12),
    (0x71, Code::F15),
    (0x76, Code::F4),
    (0x78, Code::F2),
    (0x7a, Code::F1),
    (0x7b, Code::ArrowLeft),
    (0x7c, Code::ArrowRight),
    (0x7d, Code::ArrowDown),
    (0x7e, Code::ArrowUp),
];

pub fn default_hotkey() -> HotKey {
    HotKey::new(Some(Modifiers::CONTROL | Modifiers::ALT), Code::KeyL)
}

/// Owns the system-wide registration.
pub struct Registration {
    /// `None` when the system refused to install the event handler.
    manager: Option<GlobalHotKeyManager>,
    active: Cell<Option<HotKey>>,
}

impl Registration {
    /// Must be created on the main thread. `on_press` runs there too.
    pub fn new(on_press: impl Fn() + Send + Sync + 'static) -> Self {
        let manager = GlobalHotKeyManager::new()
            .inspect_err(|err| log::error!("global shortcuts are unavailable: {err}"))
            .ok();
        GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
            if event.state() == HotKeyState::Pressed {
                on_press();
            }
        }));
        Self {
            manager,
            active: Cell::new(None),
        }
    }

    /// Replaces the active shortcut; `None` turns it off.
    pub fn set(&self, hotkey: Option<HotKey>) {
        let Some(manager) = &self.manager else { return };
        if self.active.get() == hotkey {
            return;
        }
        if let Some(old) = self.active.take()
            && let Err(err) = manager.unregister(old)
        {
            log::warn!("cannot release {old}: {err}");
        }
        if let Some(new) = hotkey {
            match manager.register(new) {
                Ok(()) => self.active.set(Some(new)),
                Err(err) => log::error!("cannot register {new}: {err}"),
            }
        }
    }
}

/// The shortcut pressed in a key event, if it is suitable as a global one.
pub fn from_event(event: &NSEvent) -> Option<HotKey> {
    let flags = event.modifierFlags();
    let mut mods = Modifiers::empty();
    for (flag, modifier) in [
        (NSEventModifierFlags::Control, Modifiers::CONTROL),
        (NSEventModifierFlags::Option, Modifiers::ALT),
        (NSEventModifierFlags::Shift, Modifiers::SHIFT),
        (NSEventModifierFlags::Command, Modifiers::META),
    ] {
        mods.set(modifier, flags.contains(flag));
    }
    let key = KEYS
        .iter()
        .find(|(code, _)| *code == event.keyCode())
        .map(|(_, key)| *key)?;
    is_suitable(mods, key).then(|| HotKey::new(Some(mods), key))
}

/// Rejects shortcuts that would break typing or common commands in every app,
/// such as Cmd+C, or Option+Q, which types "@" on Turkish keyboards.
fn is_suitable(mods: Modifiers, key: Code) -> bool {
    if is_function_key(key) {
        return true;
    }
    let strong = [Modifiers::CONTROL, Modifiers::ALT, Modifiers::META]
        .into_iter()
        .filter(|modifier| mods.contains(*modifier))
        .count();
    match strong {
        0 => false,
        1 => {
            key == Code::Space
                || (mods.contains(Modifiers::SHIFT) && !mods.contains(Modifiers::ALT))
        }
        _ => true,
    }
}

fn is_function_key(key: Code) -> bool {
    key.to_string()
        .strip_prefix('F')
        .is_some_and(|number| number.parse::<u8>().is_ok())
}

/// For example `⌃⌥L`, using the letters of the current keyboard layout.
pub fn describe(hotkey: HotKey) -> String {
    let mut text = String::new();
    for (modifier, symbol) in [
        (Modifiers::CONTROL, '⌃'),
        (Modifiers::ALT, '⌥'),
        (Modifiers::SHIFT, '⇧'),
        (Modifiers::META, '⌘'),
    ] {
        if hotkey.mods.contains(modifier) {
            text.push(symbol);
        }
    }
    text + &key_name(hotkey.key)
}

fn key_name(key: Code) -> String {
    match key {
        Code::Space => Text::Space.get().to_string(),
        Code::ArrowLeft => "←".into(),
        Code::ArrowRight => "→".into(),
        Code::ArrowUp => "↑".into(),
        Code::ArrowDown => "↓".into(),
        _ if is_function_key(key) => key.to_string(),
        _ => character(key).unwrap_or_else(|| key.to_string()),
    }
}

/// What the key types on the current layout.
fn character(key: Code) -> Option<String> {
    let (code, _) = KEYS.iter().find(|(_, candidate)| *candidate == key)?;
    let event = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
        NSEventType::KeyDown,
        NSPoint::new(0.0, 0.0),
        NSEventModifierFlags::empty(),
        0.0,
        0,
        None,
        ns_string!(""),
        ns_string!(""),
        false,
        *code,
    )?;
    let typed: objc2::rc::Retained<NSString> =
        event.charactersByApplyingModifiers(NSEventModifierFlags::empty())?;
    let name = typed.localizedUppercaseString().to_string();
    (!name.trim().is_empty()).then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_shortcuts_that_do_not_disturb_other_apps() {
        use Modifiers as M;
        assert!(is_suitable(M::CONTROL | M::ALT, Code::KeyL));
        assert!(is_suitable(M::META | M::SHIFT, Code::KeyL));
        assert!(is_suitable(M::ALT, Code::Space));
        assert!(is_suitable(M::empty(), Code::F4));

        assert!(!is_suitable(M::empty(), Code::KeyL));
        assert!(!is_suitable(M::SHIFT, Code::KeyL));
        assert!(!is_suitable(M::META, Code::KeyC));
        assert!(!is_suitable(M::ALT, Code::KeyQ));
        assert!(!is_suitable(M::ALT | M::SHIFT, Code::KeyQ));
        assert!(!is_suitable(M::empty(), Code::Space));
    }

    #[test]
    fn default_is_suitable() {
        let hotkey = default_hotkey();
        assert!(is_suitable(hotkey.mods, hotkey.key));
    }

    #[test]
    fn function_keys_are_not_confused_with_letters() {
        assert!(is_function_key(Code::F12));
        assert!(!is_function_key(Code::KeyF));
    }
}
