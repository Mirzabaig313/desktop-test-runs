//! The hardware keyboard: what a key press from the shell becomes. The shell sends a key code,
//! the key's character, the modifier bits and two flags; [`key_action`] checks them and says
//! whether the app gets a key event, the press is a Back, or the shell passes it on to UIKit.
//!
//! The table is design 5.10 and the route is design 5.15. While a field composes, the input
//! method owns every hardware key. While a field has the focus, a character goes to the text
//! system (`insertText`) and Escape stays with the field; every other key goes to the app first, so
//! a key the app takes stops there and UIKit does not act on it a second time.

use framebind_core::{Key, KeyEvent, Modifiers};

use crate::codes::{
    KEY_BACKSPACE, KEY_CHARACTER, KEY_CONTEXT_MENU, KEY_DELETE, KEY_DOWN, KEY_END, KEY_ENTER,
    KEY_ESCAPE, KEY_HOME, KEY_LEFT, KEY_PAGE_DOWN, KEY_PAGE_UP, KEY_RIGHT, KEY_TAB, KEY_UP,
    MOD_COMMAND, MOD_CONTROL, MOD_OPTION, MOD_SHIFT,
};

/// What a key press does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KeyAction {
    /// The app gets this event. Its answer says whether the press was taken.
    App(KeyEvent),
    /// System Back, when the app can go back.
    Back,
    /// Not the app's: the shell hands the press to UIKit.
    PassOn,
}

/// What the keyboard's target is doing, read from the app when a key arrives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FieldState {
    /// No text field has the focus.
    None,
    /// A field has the focus and holds no marked text, and the text input view holds the
    /// keyboard: the text system types a character through `insertText`.
    Focused,
    /// A field has the focus but the text input view does not hold the keyboard (the user hid
    /// it, or the system took it): nothing would type a character, so the app does. Escape stays
    /// with the field, as with `Focused`.
    FocusedBare,
    /// A field has the focus and holds marked text: an input method is composing.
    Composing,
}

/// The modifier bits the header names, as a set of flags.
#[derive(Clone, Copy)]
struct Mods {
    shift: bool,
    control: bool,
    option: bool,
    command: bool,
}

impl Mods {
    /// The flags for `bits`, or `None` when a bit the header does not name is set (a negative
    /// number has them all).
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

    /// The app's modifiers: Shift as it is, and Control as given. Command is never one of them: a
    /// field takes no character with it, and the table maps its keys.
    fn for_app(self, ctrl: bool) -> Modifiers {
        Modifiers {
            shift: self.shift,
            ctrl,
            alt: false,
            meta: false,
        }
    }
}

/// The key a code names: a character key gives `character`.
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

/// The character the shell sent: only a character key carries one, and it is a Unicode scalar
/// that is not a control character (UIKit gives a control key a code of its own).
fn checked_character(code: i32, character: u32) -> Option<Option<char>> {
    if code != KEY_CHARACTER {
        return (character == 0).then_some(None);
    }
    char::from_u32(character)
        .filter(|c| !c.is_control())
        .map(Some)
}

/// The state the press `key` with `character` and `modifiers` is routed by, given the target's own
/// state `field` and whether the focused field's `menu` takes keys (`App::menu_keys_wanted`). Escape
/// and Space are the menu's then, and go to the app as with no field: in a focused field both are
/// the text system's. Every other key goes the field's way, where the app offers the arrows and
/// Return to the menu first.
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

/// What the key press `key` with `character` and `modifiers` does while the keyboard's target is
/// in state `field`. `None` refuses the call: a key code or modifier bit the header does not
/// name, a character that is not a scalar or is a control character, or a character with a key
/// that has none, and `soft` with anything but Backspace with no modifier (the text system's
/// `deleteBackward` is the one soft key). `repeat` and `soft` go to the event as they are, and a
/// repeat of a Back key is passed on, so a held Escape goes back once.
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
    // The input method owns every hardware key while it composes, Escape and the arrows among
    // them. A soft key is the text system's own call (`deleteBackward`), which the app handles.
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

/// Where a checked key goes: the table of design 5.10.
enum Route {
    App(Key, Modifiers),
    Back,
    PassOn,
}

fn route(named: Key, mods: Mods, field: FieldState) -> Route {
    if mods.command && field == FieldState::Focused && is_paste(named, mods) {
        // UIKit's `paste(_:)` on the text input view reads the pasteboard inside the system's
        // paste action; the app's own paste would read it outside, which brings the system's
        // paste prompt on iOS 16 and later.
        return Route::PassOn;
    }
    if mods.command {
        return command_row(named, mods);
    }
    if mods.control || mods.option {
        return option_row(named, mods);
    }
    if matches!(named, Key::Char(_)) && field == FieldState::Focused {
        // The text system types it through `insertText`; the app would type it a second time.
        return Route::PassOn;
    }
    if named == Key::Escape && matches!(field, FieldState::Focused | FieldState::FocusedBare) {
        // Escape leaves a focused field where it is: it cancels an input method's composition
        // (that case is passed on above) and otherwise does nothing (maintainer, 2026-12-08).
        return Route::PassOn;
    }
    Route::App(named, mods.for_app(false))
}

/// Whether a press with Command held is Paste: Command-V, nothing else held.
fn is_paste(named: Key, mods: Mods) -> bool {
    let plain = !(mods.shift || mods.control || mods.option);
    plain && matches!(named, Key::Char(letter) if letter.eq_ignore_ascii_case(&'v'))
}

/// Whether a press with Command held is the Mac's key for a sidebar: Control-Command-S, nothing
/// else held.
fn is_sidebar(named: Key, mods: Mods) -> bool {
    let chord = mods.control && !(mods.shift || mods.option);
    chord && matches!(named, Key::Char(letter) if letter.eq_ignore_ascii_case(&'s'))
}

/// A key with Command held. Only the rows of the table are the app's; Shift, Control and Option
/// with a row's key make another shortcut, which is the system's, but for Control-Command-S.
fn command_row(named: Key, mods: Mods) -> Route {
    if is_sidebar(named, mods) {
        // The one key the app gets with Command as it is: the sidebar's shortcut.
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

/// A key with Option or Control held, without Command. Option and an arrow moves by word; every
/// other press is the system's: an Option letter is an accent for the text system, and Control
/// shortcuts and Option Backspace are UIKit's own.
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
