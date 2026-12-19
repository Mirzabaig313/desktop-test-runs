//! The checked step from an `xdg_toplevel.configure` to the window's size and visibility: the
//! two sides the compositor sends, each 0 when it leaves that side to the app, become the
//! viewport through `framebind_host::host::viewport::viewport_from_window`, which refuses a
//! negative side, a side past `MAX_SURFACE_SIDE_PX` and a bad scale (guideline 38), and its
//! states say whether the window is suspended. Also the window's id ([`WindowId`]), by which an
//! event finds the state of the window it is for ([`OnlyWindow`]).

use std::path::Path;

use framebind_host::host::viewport::{Viewport, viewport_from_window};

/// The width a window opens at when the compositor leaves it to the app (desktop spec §12).
pub(crate) const DEFAULT_WIDTH_DP: i32 = 1024;

/// The height a window opens at when the compositor leaves it to the app.
pub(crate) const DEFAULT_HEIGHT_DP: i32 = 720;

/// The longest window title and app id the host sets, in bytes.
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

/// What one `xdg_toplevel.configure` asks for, as the driver takes it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Configure {
    /// The width in surface pixels, 0 when the compositor leaves it to the app.
    pub(crate) width: i32,
    /// The height, as the width.
    pub(crate) height: i32,
    /// The window is suspended: nothing repaints it, so it draws nothing and asks for no tick.
    pub(crate) suspended: bool,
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

/// What a configure did to the window's size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Configured {
    /// The size the window has: nothing to change.
    Same,
    /// A new size, checked.
    Resized(Viewport),
    /// A side or the scale is out of range: the window keeps its size.
    Refused,
}

/// The window's last accepted size.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct WindowSize {
    last: Option<Viewport>,
}

impl WindowSize {
    /// The last size accepted, `None` before any.
    pub(crate) fn last(&self) -> Option<Viewport> {
        self.last
    }

    /// The size for a configure of `width` by `height` surface pixels at `scale` physical
    /// pixels per dp. A side of 0 keeps that side of the last size, or takes the default's
    /// before any. No heap operation.
    pub(crate) fn configure(&mut self, width: i32, height: i32, scale: f32) -> Configured {
        let side = |given: i32, last: Option<u32>, default_dp: i32| {
            if given != 0 {
                return given;
            }
            last.and_then(|px| i32::try_from(px).ok())
                .unwrap_or_else(|| default_px(default_dp, scale))
        };
        let width = side(width, self.last.map(|v| v.width_px), DEFAULT_WIDTH_DP);
        let height = side(height, self.last.map(|v| v.height_px), DEFAULT_HEIGHT_DP);
        let Some(viewport) = viewport_from_window(width, height, scale) else {
            return Configured::Refused;
        };
        if self.last == Some(viewport) {
            return Configured::Same;
        }
        self.last = Some(viewport);
        Configured::Resized(viewport)
    }
}

/// `dp` at `scale`, in whole pixels; a scale that is not a number gives a size the viewport
/// step refuses.
fn default_px(dp: i32, scale: f32) -> i32 {
    // `as` saturates, and NaN becomes 0, which the viewport step refuses.
    (dp as f32 * scale).round() as i32
}

/// The window's title and app id: the file name of the program at `program`, when it is 1 to
/// [`MAX_APP_NAME_BYTES`] bytes of ASCII letters, digits, `.`, `_` and `-`, and
/// [`FALLBACK_APP_NAME`] otherwise. An app names no title of its own today, and the app id
/// matches the binary's name, as a desktop entry's `StartupWMClass` does by default.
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

#[cfg(test)]
mod tests;
