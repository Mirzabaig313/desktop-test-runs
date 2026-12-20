//! The Windows shell's input over the window, beside the driver ([`ShellInput`]).
//!
//! It holds the key route ([`KeyRoute`]), whose kept half of a character must not join what is
//! typed into another field, and the element that had the focus after the last call into the app.
//! The pointer's presses and the keys' messages come with the window's input messages, which this
//! host does not take yet: nothing feeds the route here, so nothing is open between two calls.
//!
//! **The app's platform requests** are let go after every call into it (`drop_requests`): this
//! host has no clipboard or text service yet. A request is never carried out inside a call of the
//! trait, since the core is borrowed there and some of Windows' calls send the window a message at
//! once (`EmptyClipboard`, the text services): a host that serves them keeps them here, their text
//! wiped, and the window carries them out after its client returned.

use framebind_core::{ElementId, FieldKeyRules};
use framebind_host::driver::{ShellInput, drop_requests};
use framebind_host::host::HostCore;

use crate::keys::route::KeyRoute;

#[cfg(test)]
mod tests;

/// What keys do in a field on Windows: Shift+Insert, Ctrl+Insert and Shift+Delete are clipboard
/// keys, and a character with Alt held is a shortcut (Alt opens the menus).
pub(crate) const FIELD_KEYS: FieldKeyRules = FieldKeyRules::new()
    .with_clipboard_keys(true)
    .with_alt_shortcuts(true);

/// What the Windows shell keeps of the window's input (module docs).
#[derive(Debug)]
pub(crate) struct WindowsInput {
    pub(crate) keys: KeyRoute,
    /// The element that had the focus after the last call into the app.
    focused: Option<ElementId>,
}

impl WindowsInput {
    /// No key and no focus.
    pub(crate) fn new() -> WindowsInput {
        WindowsInput {
            keys: KeyRoute::new(),
            focused: None,
        }
    }
}

impl ShellInput for WindowsInput {
    /// Forgets the last key and a kept half of a character, then does what follows a call into
    /// the app.
    fn end(&mut self, core: &mut HostCore) -> bool {
        self.keys.clear();
        self.after_app_call(core)
    }

    /// Tells the key route when the focus moved since the last call, then lets the app's
    /// requests go. No heap operation.
    fn after_app_call(&mut self, core: &mut HostCore) -> bool {
        let focused = core.focused_element();
        if focused != self.focused {
            self.focused = focused;
            self.keys.field_changed();
        }
        drop_requests(core);
        false
    }

    /// Windows repeats a held key itself (`WM_KEYDOWN` with the repeat flag), so no timer of the
    /// host's runs.
    fn is_repeating(&self) -> bool {
        false
    }
}
