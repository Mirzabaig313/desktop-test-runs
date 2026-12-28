//! Which items of a Mac's menu bar do something now.
//!
//! While a field has the focus, the items of the Edit menu are the field's. Otherwise each is the
//! app's own [shortcut](framebind_core::BuildCx::on_shortcut) of Control and the item's letter, so
//! an app can give Copy a meaning for a selected row.

use framebind_core::{App, ImeSelection, InputConfig, InputKind, Key, Modifiers};

use crate::codes::{
    MENU_ENABLED_BACK, MENU_ENABLED_COPY, MENU_ENABLED_CUT, MENU_ENABLED_PASTE,
    MENU_ENABLED_SELECT_ALL, MENU_ENABLED_SIDEBAR,
};

#[cfg(test)]
mod tests;

/// Command and a letter reach the app as Control and the letter.
const CONTROL: Modifiers = Modifiers {
    shift: false,
    ctrl: true,
    alt: false,
    meta: false,
};

/// The sidebar's Control-Command-S.
const CONTROL_COMMAND: Modifiers = Modifiers {
    meta: true,
    ..CONTROL
};

const SHORTCUTS: [(u32, char); 4] = [
    (MENU_ENABLED_CUT, 'x'),
    (MENU_ENABLED_COPY, 'c'),
    (MENU_ENABLED_PASTE, 'v'),
    (MENU_ENABLED_SELECT_ALL, 'a'),
];

/// The items as `MENU_ENABLED_*` bits. `secret_copies` says whether a sensitive copy reaches this
/// host's pasteboard. Allocates nothing.
pub(crate) fn enabled_items(app: &App, secret_copies: bool) -> u32 {
    let bound = |key, mods| app.has_shortcut(key, mods);
    let editing = match (app.input_config(), app.ime_selection()) {
        (Some(_), Some((selection, _))) if selection.composing.is_some() => return 0,
        (Some(config), Some((selection, len))) => {
            field_items(&config, &selection, len, secret_copies)
        }
        _ => SHORTCUTS
            .into_iter()
            .filter(|&(_, letter)| bound(Key::Char(letter), CONTROL))
            .fold(0, |items, (item, _)| items | item),
    };
    let sidebar = bound(Key::Char('s'), CONTROL_COMMAND);
    [
        (MENU_ENABLED_SIDEBAR, sidebar),
        (MENU_ENABLED_BACK, app.can_go_back()),
    ]
    .into_iter()
    .filter(|&(_, on)| on)
    .fold(editing, |items, (item, _)| items | item)
}

/// The Edit items that do something in a focused field. None while an input method composes: an
/// edit from a menu would leave it with a text the field no longer has.
fn field_items(
    config: &InputConfig,
    selection: &ImeSelection,
    len: usize,
    secret_copies: bool,
) -> u32 {
    if selection.composing.is_some() {
        return 0;
    }
    let secret = InputKind::holds_secret(config.kind, false);
    let shown = config.kind == InputKind::Secret { revealed: true };
    let copyable = selection.start != selection.end && config.copy_allowed;
    [
        (MENU_ENABLED_CUT, copyable && !secret && !config.read_only),
        (
            MENU_ENABLED_COPY,
            copyable && (!secret || (shown && secret_copies)),
        ),
        (MENU_ENABLED_PASTE, !config.read_only),
        (MENU_ENABLED_SELECT_ALL, len > 0),
    ]
    .into_iter()
    .filter(|&(_, on)| on)
    .fold(0, |items, (item, _)| items | item)
}
