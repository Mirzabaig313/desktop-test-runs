//! The window's id, its title and app id, and its suspended state.

use std::path::Path;

use framebind_host::app_config::WindowIdentity;

/// In bytes.
const MAX_APP_NAME_BYTES: usize = 64;

const FALLBACK_APP_NAME: &str = "framebind-app";

/// `xdg_toplevel`'s `suspended` state: the window is not repainted.
const STATE_SUSPENDED: u32 = 9;

/// A window's id, stored as user data in its Wayland objects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WindowId(u32);

impl WindowId {
    /// The id of the process's window.
    pub(crate) const FIRST: WindowId = WindowId(1);

    #[cfg(test)]
    pub(crate) const OTHER: WindowId = WindowId(2);
}

/// The process's one window.
///
/// Before adding a second one: two Vulkan backends at once can crash in the Vulkan loader before
/// 1.4.345, so `framebind-render` first needs a lock around the loader.
pub(crate) struct OnlyWindow<W> {
    id: WindowId,
    state: W,
}

impl<W> OnlyWindow<W> {
    pub(crate) const fn new(id: WindowId, state: W) -> OnlyWindow<W> {
        OnlyWindow { id, state }
    }

    /// `None` if the process has no window `id`.
    pub(crate) fn find(&mut self, id: WindowId) -> Option<&mut W> {
        (self.id == id).then_some(&mut self.state)
    }

    pub(crate) const fn id(&self) -> WindowId {
        self.id
    }

    pub(crate) const fn get(&self) -> &W {
        &self.state
    }

    pub(crate) const fn get_mut(&mut self) -> &mut W {
        &mut self.state
    }
}

/// Whether a configure's `states`, an array of `u32` in native byte order, contains
/// [`STATE_SUSPENDED`].
pub(crate) fn is_suspended(states: &[u8]) -> bool {
    let (states, _) = states.as_chunks::<4>();
    states
        .iter()
        .any(|state| u32::from_ne_bytes(*state) == STATE_SUSPENDED)
}

/// The file name of `program`, or [`FALLBACK_APP_NAME`] if it is too long or has characters other
/// than ASCII letters, digits, `.`, `_` and `-`. Desktop entries use the binary's name as
/// `StartupWMClass` by default.
pub(crate) fn app_name(program: Option<&Path>) -> String {
    let name = program
        .and_then(Path::file_name)
        .and_then(|name| name.to_str())
        .filter(|name| {
            (1..=MAX_APP_NAME_BYTES).contains(&name.len())
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        })
        .unwrap_or(FALLBACK_APP_NAME);
    name.to_owned()
}

/// The window's title and app id: the app's `identity`, or the program's file name for both.
pub(crate) fn window_names(
    identity: Option<WindowIdentity>,
    program: Option<&Path>,
) -> (String, String) {
    match identity.filter(WindowIdentity::is_valid) {
        Some(identity) => (identity.title().to_owned(), identity.app_id().to_owned()),
        None => {
            let name = app_name(program);
            (name.clone(), name)
        }
    }
}

#[cfg(test)]
mod tests;
