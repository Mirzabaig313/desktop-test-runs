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

/// How far behind its receipt an event may be and keep its own time. A busy UI thread reads events
/// late; a time further back is a jump of the compositor's clock.
pub(crate) const MAX_EVENT_LAG_NS: i64 = 10_000_000_000;

/// How far behind its receipt an event may be for its stamp to be taken for the frame clock's own
/// ms. Only a device's first event, or one after a jump, is asked.
pub(crate) const MAX_FIRST_LAG_MS: u32 = 2_000;

/// Events whose distance is not known and that are read within this time of each other have one
/// time: with a time of its own each, a burst read at once would look thousands of times faster
/// than it was.
pub(crate) const MIN_UNKNOWN_STEP_NS: i64 = 5_000_000;

/// The time of a step whose event has none: an enter, a leave and whatever ends the input. The
/// host then keeps the last time (`touch_time`). The time it was read at would be later than the
/// stamps of the events read with it, and would hold them all to itself.
pub(crate) const NO_TIME: i64 = 0;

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
/// with an undefined base that wrap after 49 days.
///
/// An event's time is told by its distance from an earlier one (the anchor), however late it is
/// read, so a stall of the UI thread changes no speed. An event that would lie in the future, or
/// more than [`MAX_EVENT_LAG_NS`] back, starts over, as the first one does:
///
/// - a stamp at most [`MAX_FIRST_LAG_MS`] behind the frame clock's own ms is on that clock, as
///   the compositors' are in practice, and is taken as it is;
/// - any other one is taken at its receipt. What came before it then has no known distance from
///   it, so one read within [`MIN_UNKNOWN_STEP_NS`] of the event before it gets that one's time.
#[derive(Default)]
pub(crate) struct EventClock {
    /// An event's time and the same moment on the frame clock.
    anchor: Option<(u32, i64)>,
    /// The last time given.
    last_ns: Option<i64>,
}

impl EventClock {
    /// The time of an event at `event_ms`, received at `now_ns`: never after `now_ns`.
    pub(crate) fn time_ns(&mut self, event_ms: u32, now_ns: i64) -> i64 {
        let kept_ns = self
            .anchor
            .map(|(anchor_ms, anchor_ns)| {
                let since_ms = event_ms.wrapping_sub(anchor_ms).cast_signed();
                anchor_ns.saturating_add(i64::from(since_ms) * NS_PER_MS)
            })
            .filter(|at_ns| (now_ns.saturating_sub(MAX_EVENT_LAG_NS)..=now_ns).contains(at_ns));
        let time_ns = kept_ns.unwrap_or_else(|| self.start_over(event_ms, now_ns));
        self.last_ns = Some(time_ns);
        time_ns
    }

    /// Makes this event the anchor, and gives its time.
    fn start_over(&mut self, event_ms: u32, now_ns: i64) -> i64 {
        if let Some(at_ns) = on_frame_clock(event_ms, now_ns) {
            self.anchor = Some((event_ms, at_ns));
            return at_ns;
        }
        self.anchor = Some((event_ms, now_ns));
        self.last_ns
            .filter(|last_ns| (0..MIN_UNKNOWN_STEP_NS).contains(&now_ns.saturating_sub(*last_ns)))
            .unwrap_or(now_ns)
    }
}

/// `event_ms` read as the ms of the frame clock, when that puts it at most [`MAX_FIRST_LAG_MS`]
/// before `now_ns`.
fn on_frame_clock(event_ms: u32, now_ns: i64) -> Option<i64> {
    let now_ms = now_ns / NS_PER_MS;
    // The stamp is the clock's ms without their high bits.
    let lag_ms = (now_ms as u32).wrapping_sub(event_ms);
    let at_ns = (now_ms - i64::from(lag_ms)).saturating_mul(NS_PER_MS);
    (lag_ms <= MAX_FIRST_LAG_MS && at_ns > 0).then_some(at_ns)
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
