//! The Windows shell's input over the window, beside the driver ([`ShellInput`]).
//!
//! It holds the pressed pointers and the mouse's other buttons (`pointer`), the key route
//! ([`KeyRoute`]), whose kept half of a character must not join what is typed into another field,
//! and the element that had the focus after the last call into the app. The window hands their
//! messages to the driver through [`pointer::PointerEvents`] and [`keyboard::KeyboardEvents`].
//!
//! **The app's platform requests** are taken after every call into it. The text input's go to
//! the text store's bookkeeping ([`TextStore`]), the clipboard's are kept ([`ClipRequests`]), and
//! the window carries both out after its client returned (`crate::tsf`,
//! `crate::clipboard::service`); every other is let go (`drop_request`). A request is never
//! carried out inside a call of the trait, since the core is borrowed there and some of Windows'
//! calls send the window a message at once (`EmptyClipboard`, the text services).

use framebind_core::{ElementId, FieldKeyRules};
use framebind_host::driver::{ShellInput, drop_request};
use framebind_host::host::HostCore;

use crate::clipboard::requests::ClipRequests;
use crate::keys::route::KeyRoute;
use crate::tsf::store::TextStore;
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
    /// The clipboard's requests, until the window takes them.
    pub(crate) clipboard: ClipRequests,
    /// The text store's bookkeeping (`crate::tsf`).
    pub(crate) store: TextStore,
}

impl WindowsInput {
    /// No key and no focus.
    pub(crate) fn new() -> WindowsInput {
        WindowsInput {
            pointers: Pointers::new(),
            keys: KeyRoute::new(),
            focused: None,
            clipboard: ClipRequests::default(),
            store: TextStore::new(),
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

    /// Tells the key route when the focus moved since the last call, hands the text input's
    /// requests to the text store and keeps the clipboard's, lets the others go, and notes a
    /// change of the field's text. No heap operation.
    fn after_app_call(&mut self, core: &mut HostCore) -> bool {
        let focused = core.focused_element();
        if focused != self.focused {
            self.focused = focused;
            self.keys.field_changed();
        }
        while let Some((request, _)) = core.next_request() {
            let Some(request) = self.store.request(request) else {
                continue;
            };
            if let Some(other) = self.clipboard.take(request, focused) {
                drop_request(other);
            }
        }
        self.store.after_app_call(core.app());
        false
    }

    /// Windows repeats a held key itself (`WM_KEYDOWN` with the repeat flag), so no timer of the
    /// host's runs.
    fn is_repeating(&self) -> bool {
        false
    }
}
