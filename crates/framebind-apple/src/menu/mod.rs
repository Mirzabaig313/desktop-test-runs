//! Which items of a Mac's menu bar do something now, as the bits of
//! `framebind_host_menu_enabled`. The shell asks each time AppKit shows a menu or a key matches an
//! item, and decides nothing itself.
//!
//! An item of the Edit menu is the focused field's while one has the focus. While none has, it is
//! the app's own [shortcut](framebind_core::BuildCx::on_shortcut) of Control and the item's letter,
//! so an app can give Copy a meaning for a selected row.

use framebind_core::{App, ImeSelection, InputConfig, InputKind, Key, Modifiers};

use crate::codes::{
    MENU_ENABLED_BACK, MENU_ENABLED_COPY, MENU_ENABLED_CUT, MENU_ENABLED_PASTE,
    MENU_ENABLED_SELECT_ALL, MENU_ENABLED_SIDEBAR,
};

#[cfg(test)]
mod tests;

/// Command with a letter reaches the app as Control with it (`keys::key_action`).
const CONTROL: Modifiers = Modifiers {
    shift: false,
    ctrl: true,
    alt: false,
    meta: false,
};

/// The sidebar's key as the app gets it.
const CONTROL_COMMAND: Modifiers = Modifiers {
    meta: true,
    ..CONTROL
};

/// Each Edit item and the letter of its key.
const SHORTCUTS: [(u32, char); 4] = [
    (MENU_ENABLED_CUT, 'x'),
    (MENU_ENABLED_COPY, 'c'),
    (MENU_ENABLED_PASTE, 'v'),
    (MENU_ENABLED_SELECT_ALL, 'a'),
];

/// The items that do something in `app` now, as `MENU_ENABLED_*` bits. `secret_copies` is whether
/// a sensitive copy reaches the pasteboard of this host (an iPhone's only). Allocates nothing.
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

/// The Edit items a focused field with `config`, `selection` and a text of `len` UTF-16 units takes:
/// what its own menu action does nothing for is off. None while an input method composes: it owns
/// the keys then, and an edit of a menu would leave it a text the field no longer has.
fn field_items(
    config: &InputConfig,
    selection: &ImeSelection,
    len: usize,
    secret_copies: bool,
) -> u32 {
    if selection.composing.is_some() {
        return 0;
    }
    // The config the host reads says secret for a secret buffer too.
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
