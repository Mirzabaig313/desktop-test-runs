//! What the decoders of the pointer and of touch share: the steps they make for the app
//! ([`InputStep`]), what they know of the window ([`Moment`]), the time of an event on the frame
//! clock ([`EventClock`]), and a list of a fixed length ([`Batch`]).
//!
//! A compositor's numbers are hostile input (guideline 38): a position is checked once it is in
//! physical pixels ([`Moment::position`]), and each decoder drops a code or an id it does not
//! know. Nothing here is logged.

use framebind_core::{PointerButton, ScrollInput};
use framebind_host::host::viewport::Viewport;

/// The host's pointer id of the mouse. Touches have the ids after it, so a mouse press and a
/// touch never share one.
pub(crate) const MOUSE_POINTER: i32 = 0;

/// How far behind the newest event an event may be and keep its own time: the events a busy UI
/// thread reads together keep their distances. One further behind counts from its receipt.
pub(crate) const MAX_EVENT_LAG_NS: i64 = 250_000_000;

const NS_PER_MS: i64 = 1_000_000;

/// One call into the app's core, in the order the decoders make them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum InputStep {
    /// `HostCore::mouse_button`: a press, its moves and its release.
    Touch {
        /// A host's `ACTION_*`.
        action: i32,
        /// The button that changed; a touch is the primary one. Not read for a move.
        button: PointerButton,
        pointer: i32,
        /// A host's `TOOL_TYPE_*`.
        tool_type: i32,
        x_px: f32,
        y_px: f32,
        time_ns: i64,
    },
    /// `HostCore::cancel_pointer`: this pointer's press ends with no tap.
    Cancel { pointer: i32, time_ns: i64 },
    /// `HostCore::hover`.
    Hover { x_px: f32, y_px: f32, time_ns: i64 },
    /// `HostCore::hover_end`.
    HoverEnd,
    /// `HostCore::scroll_input`.
    Scroll(ScrollInput),
}

/// What a decoder knows of the window when an event comes.
#[derive(Clone, Copy)]
pub(crate) struct Moment {
    /// The window's size and scale.
    pub(crate) viewport: Viewport,
    /// When the event was received, on the frame clock.
    pub(crate) now_ns: i64,
    /// The other kind of device holds a press: a touch for the mouse, the mouse for a touch.
    pub(crate) others_pressed: bool,
}

impl Moment {
    /// A position of the surface in physical pixels, or `None` when it is not finite there.
    pub(crate) fn position(&self, x: f64, y: f64) -> Option<(f32, f32)> {
        Some((self.to_px(x)?, self.to_px(y)?))
    }

    /// A length of the surface in physical pixels, or `None` when it is not finite there.
    pub(crate) fn to_px(self, length: f64) -> Option<f32> {
        let px = (length * f64::from(self.viewport.scale)) as f32;
        px.is_finite().then_some(px)
    }

    /// Whether a position is inside the window: a pressed mouse can be released outside it.
    pub(crate) fn is_inside(&self, (x_px, y_px): (f32, f32)) -> bool {
        let Viewport {
            width_px,
            height_px,
            ..
        } = self.viewport;
        (0.0..width_px as f32).contains(&x_px) && (0.0..height_px as f32).contains(&y_px)
    }
}

/// Turns a device's event times into times on the frame clock. The protocol gives milliseconds
/// with an undefined base that wrap after 49 days, so the first event is taken to happen at its
/// receipt, and the later ones keep their distance from it. An event that would lie in the
/// future, or more than [`MAX_EVENT_LAG_NS`] back, is taken at its receipt and the later ones
/// count from it.
#[derive(Default)]
pub(crate) struct EventClock {
    /// An event's time and the same moment on the frame clock.
    anchor: Option<(u32, i64)>,
}

impl EventClock {
    /// The time of an event at `event_ms`, received at `now_ns`: never after `now_ns`.
    pub(crate) fn time_ns(&mut self, event_ms: u32, now_ns: i64) -> i64 {
        if let Some((anchor_ms, anchor_ns)) = self.anchor {
            let since_ms = event_ms.wrapping_sub(anchor_ms).cast_signed();
            let at_ns = anchor_ns.saturating_add(i64::from(since_ms) * NS_PER_MS);
            if (now_ns.saturating_sub(MAX_EVENT_LAG_NS)..=now_ns).contains(&at_ns) {
                return at_ns;
            }
        }
        self.anchor = Some((event_ms, now_ns));
        now_ns
    }
}

/// A short list in the order its items came, at most `N`. No heap.
pub(crate) struct Batch<T, const N: usize> {
    items: [Option<T>; N],
    len: usize,
}

impl<T: Copy, const N: usize> Default for Batch<T, N> {
    fn default() -> Batch<T, N> {
        Batch {
            items: [None; N],
            len: 0,
        }
    }
}

impl<T: Copy, const N: usize> Batch<T, N> {
    /// Adds an item; false, with nothing added, when the list is full.
    pub(crate) fn push(&mut self, item: T) -> bool {
        let Some(place) = self.items.get_mut(self.len) else {
            return false;
        };
        *place = Some(item);
        self.len += 1;
        true
    }

    /// Takes out the first item equal to `item`; false when there is none.
    pub(crate) fn remove(&mut self, item: &T) -> bool
    where
        T: PartialEq,
    {
        let items = &mut self.items[..self.len];
        let Some(place) = items.iter().position(|held| held.as_ref() == Some(item)) else {
            return false;
        };
        items[place..].rotate_left(1);
        self.len -= 1;
        self.items[self.len] = None;
        true
    }

    /// The items, oldest first.
    pub(crate) fn iter(&self) -> impl Iterator<Item = T> {
        self.items.iter().copied().flatten()
    }
}

#[cfg(test)]
mod tests;
