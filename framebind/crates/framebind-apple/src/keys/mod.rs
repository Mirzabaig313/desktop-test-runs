//! What a hardware key press becomes: a key event for the app, a Back, or a press the shell passes
//! on to UIKit.
//!
//! While a field composes, the input method owns every hardware key. While a field has the focus, a
//! character goes to the text system (`insertText`) and Escape stays with the field. Every other
//! key goes to the app first, so that UIKit does not act on it a second time.

use framebind_core::{Key, KeyEvent, Modifiers};

use crate::codes::{
    KEY_BACKSPACE, KEY_CHARACTER, KEY_CONTEXT_MENU, KEY_DELETE, KEY_DOWN, KEY_END, KEY_ENTER,
    KEY_ESCAPE, KEY_HOME, KEY_LEFT, KEY_PAGE_DOWN, KEY_PAGE_UP, KEY_RIGHT, KEY_TAB, KEY_UP,
    MOD_COMMAND, MOD_CONTROL, MOD_OPTION, MOD_SHIFT,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KeyAction {
    /// The app's answer says whether it took the press.
    App(KeyEvent),
    /// Go back, when the app can.
    Back,
    /// The shell hands the press to UIKit.
    PassOn,
}

/// What the keyboard's target is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FieldState {
    /// No text field has the focus.
    None,
    /// A field has the focus and the text input view the keyboard, so the text system types.
    Focused,
    /// A field has the focus but the text input view lost the keyboard, for example because the
    /// user hid it. Nothing would type a character, so the app does.
    FocusedBare,
    /// A field has the focus and an input method composes in it.
    Composing,
}

#[derive(Clone, Copy)]
struct Mods {
    shift: bool,
    control: bool,
    option: bool,
    command: bool,
}

impl Mods {
    /// `None` when a bit is set that the header does not name.
    fn from_bits(bits: i32) -> Option<Mods> {
        const KNOWN: i32 = MOD_SHIFT | MOD_CONTROL | MOD_OPTION | MOD_COMMAND;
        if bits & !KNOWN != 0 {
            return None;
        }
        Some(Mods {
            shift: bits & MOD_SHIFT != 0,
            control: bits & MOD_CONTROL != 0,
            option: bits & MOD_OPTION != 0,
            command: bits & MOD_COMMAND != 0,
        })
    }

    /// Never holds Command, which `command_row` translates.
    fn for_app(self, ctrl: bool) -> Modifiers {
        Modifiers {
            shift: self.shift,
            ctrl,
            alt: false,
            meta: false,
        }
    }
}

fn named_key(code: i32, character: Option<char>) -> Option<Key> {
    Some(match code {
        KEY_CHARACTER => Key::Char(character?),
        KEY_BACKSPACE => Key::Backspace,
        KEY_DELETE => Key::Delete,
        KEY_ENTER => Key::Enter,
        KEY_TAB => Key::Tab,
        KEY_ESCAPE => Key::Escape,
        KEY_LEFT => Key::Left,
        KEY_RIGHT => Key::Right,
        KEY_UP => Key::Up,
        KEY_DOWN => Key::Down,
        KEY_HOME => Key::Home,
        KEY_END => Key::End,
        KEY_CONTEXT_MENU => Key::ContextMenu,
        KEY_PAGE_UP => Key::PageUp,
        KEY_PAGE_DOWN => Key::PageDown,
        _ => return None,
    })
}

/// Only a character key carries a character, and it is no control character, since UIKit gives a
/// control key a code of its own.
fn checked_character(code: i32, character: u32) -> Option<Option<char>> {
    if code != KEY_CHARACTER {
        return (character == 0).then_some(None);
    }
    char::from_u32(character)
        .filter(|c| !c.is_control())
        .map(Some)
}

/// The state a press is routed by. In a focused field Escape and Space are the text system's, but
/// while the field's `menu` takes keys they are the menu's and go to the app as with no field. The
/// app offers the arrows and Return to the menu itself.
pub(crate) fn state_for_menu(
    key: i32,
    character: u32,
    modifiers: i32,
    field: FieldState,
    menu: bool,
) -> FieldState {
    let named = key == KEY_ESCAPE || (key == KEY_CHARACTER && character == u32::from(' '));
    let in_field = matches!(field, FieldState::Focused | FieldState::FocusedBare);
    if menu && in_field && named && modifiers == 0 {
        FieldState::None
    } else {
        field
    }
}

/// What a key press does while the keyboard's target is in state `field`. `None` for a code or a
/// bit the header does not name, a bad character, and `soft` with anything but a plain Backspace,
/// the one key the text system makes (`deleteBackward`). A repeat of a Back key is passed on, so a
/// held Escape goes back once.
pub(crate) fn key_action(
    key: i32,
    character: u32,
    modifiers: i32,
    repeat: bool,
    soft: bool,
    field: FieldState,
) -> Option<KeyAction> {
    let mods = Mods::from_bits(modifiers)?;
    let character = checked_character(key, character)?;
    let named = named_key(key, character)?;
    if soft && (key != KEY_BACKSPACE || modifiers != 0) {
        return None;
    }
    // The input method owns the hardware keys, Escape and the arrows too. A soft key comes from the
    // text system, and the app handles it.
    if field == FieldState::Composing && !soft {
        return Some(KeyAction::PassOn);
    }
    Some(match route(named, mods, field) {
        Route::App(key, mods) => {
            KeyAction::App(KeyEvent::new(key, mods).with_repeat(repeat).with_soft(soft))
        }
        Route::Back if !repeat => KeyAction::Back,
        Route::Back => KeyAction::PassOn,
        Route::PassOn => KeyAction::PassOn,
    })
}

enum Route {
    App(Key, Modifiers),
    Back,
    PassOn,
}

fn route(named: Key, mods: Mods, field: FieldState) -> Route {
    if mods.command && field == FieldState::Focused && is_paste(named, mods) {
        // UIKit's `paste(_:)` reads the pasteboard inside the system's paste action. A read by the
        // app would bring up the system's paste prompt.
        return Route::PassOn;
    }
    if mods.command {
        return command_row(named, mods);
    }
    if mods.control || mods.option {
        return option_row(named, mods);
    }
    if matches!(named, Key::Char(_)) && field == FieldState::Focused {
        // The text system types it through `insertText`.
        return Route::PassOn;
    }
    if named == Key::Escape && matches!(field, FieldState::Focused | FieldState::FocusedBare) {
        // Escape only cancels a composition, which was passed on above.
        return Route::PassOn;
    }
    Route::App(named, mods.for_app(false))
}

/// Command-V with nothing else held.
fn is_paste(named: Key, mods: Mods) -> bool {
    let plain = !(mods.shift || mods.control || mods.option);
    plain && matches!(named, Key::Char(letter) if letter.eq_ignore_ascii_case(&'v'))
}

/// Control-Command-S, the Mac's key for a sidebar.
fn is_sidebar(named: Key, mods: Mods) -> bool {
    let chord = mods.control && !(mods.shift || mods.option);
    chord && matches!(named, Key::Char(letter) if letter.eq_ignore_ascii_case(&'s'))
}

/// A key with Command held. Any press that is not in this table is the system's.
fn command_row(named: Key, mods: Mods) -> Route {
    if is_sidebar(named, mods) {
        // The one key the app gets with Command as it is.
        let mods = Modifiers {
            meta: true,
            ..mods.for_app(true)
        };
        return Route::App(Key::Char('s'), mods);
    }
    if mods.control || mods.option {
        return Route::PassOn;
    }
    match named {
        Key::Char('[') if !mods.shift => Route::Back,
        Key::Char(letter) if !mods.shift => match letter.to_ascii_lowercase() {
            menu @ ('a' | 'c' | 'x' | 'v') => Route::App(Key::Char(menu), mods.for_app(true)),
            _ => Route::PassOn,
        },
        Key::Left => Route::App(Key::Home, mods.for_app(false)),
        Key::Right => Route::App(Key::End, mods.for_app(false)),
        Key::Up => Route::App(Key::Home, mods.for_app(true)),
        Key::Down => Route::App(Key::End, mods.for_app(true)),
        _ => Route::PassOn,
    }
}

/// A key with Option or Control held, without Command. Option and an arrow moves by word. The rest
/// is the system's: Option and a letter types an accent, and UIKit has its own Control shortcuts.
fn option_row(named: Key, mods: Mods) -> Route {
    if mods.control || !mods.option {
        return Route::PassOn;
    }
    match named {
        Key::Left | Key::Right => Route::App(named, mods.for_app(true)),
        _ => Route::PassOn,
    }
}

#[cfg(test)]
mod tests;
