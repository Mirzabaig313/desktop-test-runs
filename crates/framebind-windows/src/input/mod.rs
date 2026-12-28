//! The Windows shell's input state beside the driver ([`ShellInput`]).
//!
//! The app's requests are taken after each call into it, but the window carries them out only once
//! its client has returned. The core is borrowed until then, and some of Windows' calls send the
//! window a message at once.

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

/// Shift+Insert, Ctrl+Insert and Shift+Delete are clipboard keys. A character typed with Alt is a
/// shortcut, since Alt opens the menus.
pub(crate) const FIELD_KEYS: FieldKeyRules = FieldKeyRules::new()
    .with_clipboard_keys(true)
    .with_alt_shortcuts(true);

#[derive(Debug)]
pub(crate) struct WindowsInput {
    pointers: Pointers,
    pub(crate) keys: KeyRoute,
    /// The element that had the focus after the last call into the app.
    focused: Option<ElementId>,
    /// Kept until the window takes them.
    pub(crate) clipboard: ClipRequests,
    pub(crate) store: TextStore,
}

impl WindowsInput {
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
    /// Ends every press and the hover, and forgets the last key and half a surrogate pair.
    fn end(&mut self, core: &mut HostCore) -> bool {
        self.keys.clear();
        let wanted = self.pointers.end(core);
        self.after_app_call(core) | wanted
    }

    /// Keeps the requests for the text store and the clipboard and drops the others.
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

    /// Windows repeats a held key itself, so the host needs no timer.
    fn is_repeating(&self) -> bool {
        false
    }
}
