//! The Windows shell's input over the window, beside the driver ([`ShellInput`]).
//!
//! It holds the pressed pointers and the mouse's other buttons (`pointer`), the key route
//! ([`KeyRoute`]), whose kept half of a character must not join what is typed into another field,
//! and the element that had the focus after the last call into the app. The window hands their
//! messages to the driver through [`pointer::PointerEvents`] and [`keyboard::KeyboardEvents`].
//!
//! **The app's platform requests** are let go after every call into it (`drop_requests`): this
//! host has no clipboard and no text service. A request is never carried out inside a call of the
//! trait, since the core is borrowed there and some of Windows' calls send the window a message at
//! once (`EmptyClipboard`, the text services): a host that serves them keeps them here, their text
//! wiped, and the window carries them out after its client returned.

use framebind_core::{ElementId, FieldKeyRules};
use framebind_host::driver::{ShellInput, drop_requests};
use framebind_host::host::HostCore;

use crate::keys::route::KeyRoute;
use pointer::Pointers;

pub(crate) mod keyboard;
pub(crate) mod pointer;
#[cfg(target_os = "windows")]
#[expect(unsafe_code, reason = "the Win32 reads of the input and the cursor")]
pub(crate) mod win32;

#[cfg(test)]
mod testing;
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
    pointers: Pointers,
    pub(crate) keys: KeyRoute,
    /// The element that had the focus after the last call into the app.
    focused: Option<ElementId>,
}

impl WindowsInput {
    /// No key and no focus.
    pub(crate) fn new() -> WindowsInput {
        WindowsInput {
            pointers: Pointers::new(),
            keys: KeyRoute::new(),
            focused: None,
        }
    }
}

impl ShellInput for WindowsInput {
    /// Forgets the last key and a kept half of a character, cancels every press and ends the
    /// hover, then does what follows a call into the app.
    fn end(&mut self, core: &mut HostCore) -> bool {
        self.keys.clear();
        let wanted = self.pointers.end(core);
        self.after_app_call(core) | wanted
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
