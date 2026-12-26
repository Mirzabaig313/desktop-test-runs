//! What an `xdg_toplevel.configure` says beyond the size (the driver's `window_size` takes the
//! two sides): whether the window is suspended. Also the window's id ([`WindowId`]), by which an
//! event finds the state of the window it is for ([`OnlyWindow`]), and its title and app id
//! ([`window_names`]).

use std::path::Path;

use framebind_host::app_config::WindowIdentity;

/// The longest program file name the host takes as the window's title and app id, in bytes,
/// when the app named no [`WindowIdentity`].
const MAX_APP_NAME_BYTES: usize = 64;

/// The title and app id of a program with no usable file name.
const FALLBACK_APP_NAME: &str = "framebind-app";

/// `xdg_toplevel`'s state `suspended` (since version 6): the compositor does not repaint the
/// window, because it is covered, minimised or on an output that is off.
const STATE_SUSPENDED: u32 = 9;

/// A window of this process: the user data of the window's Wayland objects, so an event says
/// which window it is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WindowId(u32);

impl WindowId {
    /// The id of the one window the process opens.
    pub(crate) const FIRST: WindowId = WindowId(1);

    /// An id no window of the process has.
    #[cfg(test)]
    pub(crate) const OTHER: WindowId = WindowId(2);
}

/// The process's one window: its state `W` under its id.
///
/// Before a second window: two Vulkan backends alive at once can crash in the Vulkan loader before
/// 1.4.345, so `framebind-render` needs a lock around the loader first.
pub(crate) struct OnlyWindow<W> {
    id: WindowId,
    state: W,
}

impl<W> OnlyWindow<W> {
    /// The window `id` with its `state`.
    pub(crate) const fn new(id: WindowId, state: W) -> OnlyWindow<W> {
        OnlyWindow { id, state }
    }

    /// The state of the window an event for `id` is for, or `None` when the process has no such
    /// window: the event is dropped then. No heap operation.
    pub(crate) fn find(&mut self, id: WindowId) -> Option<&mut W> {
        (self.id == id).then_some(&mut self.state)
    }

    /// The window's id.
    pub(crate) const fn id(&self) -> WindowId {
        self.id
    }

    /// The window's state, for what carries no window's id: the loop's own steps.
    pub(crate) const fn get(&self) -> &W {
        &self.state
    }

    /// The window's state, as [`OnlyWindow::get`], to change it.
    pub(crate) const fn get_mut(&mut self) -> &mut W {
        &mut self.state
    }
}

/// Whether an `xdg_toplevel.configure`'s `states`, an array of `u32` in the machine's byte
/// order, hold [`STATE_SUSPENDED`]. Unknown states and bytes past the last whole one count for
/// nothing. No heap operation.
pub(crate) fn is_suspended(states: &[u8]) -> bool {
    let (states, _) = states.as_chunks::<4>();
    states
        .iter()
        .any(|state| u32::from_ne_bytes(*state) == STATE_SUSPENDED)
}

/// The window's title and app id: the file name of the program at `program`, when it is 1 to
/// [`MAX_APP_NAME_BYTES`] bytes of ASCII letters, digits, `.`, `_` and `-`, and
/// [`FALLBACK_APP_NAME`] otherwise: the name of a window whose app named no
/// [`WindowIdentity`]. The app id then matches the binary's name, as a desktop entry's
/// `StartupWMClass` does by default.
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

/// The toplevel's title and app id: the app's `identity` when it named one that passes its
/// checks (the host refused a bad one at start, so one is never sent), else the program's file
/// name at `program` for both ([`app_name`]).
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
