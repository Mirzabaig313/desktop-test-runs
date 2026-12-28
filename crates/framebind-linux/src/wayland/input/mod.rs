//! What the pointer and touch decoders share.
//!
//! The compositor's numbers are not trusted: positions are checked after scaling, and unknown codes
//! and ids are dropped.

use framebind_core::{PointerButton, ScrollInput};
use framebind_host::host::viewport::Viewport;

/// The mouse's pointer id. Touches use the ids after it.
pub(crate) const MOUSE_POINTER: i32 = 0;

/// An event further behind than this means that the compositor's clock jumped. A busy UI thread can
/// read events late, but not by this much.
pub(crate) const MAX_EVENT_LAG_NS: i64 = 10_000_000_000;

/// How far behind an event may be for its time to count as one of the frame clock. Only checked for
/// the first event and after a jump.
pub(crate) const MAX_FIRST_LAG_MS: u32 = 2_000;

/// Events with unknown distance that are read this close together get the same time. Otherwise a
/// burst read at once would look thousands of times faster than it was.
pub(crate) const MIN_UNKNOWN_STEP_NS: i64 = 5_000_000;

/// For steps without a time of their own, such as a leave. The host then keeps the last time. The
/// time of reading would be later than events still to come.
pub(crate) const NO_TIME: i64 = 0;

const NS_PER_MS: i64 = 1_000_000;

/// One call on the app.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum InputStep {
    /// `HostCore::mouse_button`.
    Touch {
        /// One of the host's `ACTION_*`.
        action: i32,
        /// The button that changed, primary for a touch. Ignored for a move.
        button: PointerButton,
        pointer: i32,
        /// One of the host's `TOOL_TYPE_*`.
        tool_type: i32,
        x_px: f32,
        y_px: f32,
        time_ns: i64,
    },
    /// `HostCore::cancel_pointer`: ends the press without a tap.
    Cancel {
        pointer: i32,
        time_ns: i64,
    },
    Hover {
        x_px: f32,
        y_px: f32,
        time_ns: i64,
    },
    HoverEnd,
    Scroll(ScrollInput),
}

/// The state of the window when an event is handled.
#[derive(Clone, Copy)]
pub(crate) struct Moment {
    pub(crate) viewport: Viewport,
    /// When the event was received, on the frame clock.
    pub(crate) now_ns: i64,
    /// Whether the other kind of device (touch or mouse) has a press open.
    pub(crate) others_pressed: bool,
}

impl Moment {
    /// Converts a surface position to physical pixels. `None` if it is not finite.
    pub(crate) fn position(&self, x: f64, y: f64) -> Option<(f32, f32)> {
        Some((self.to_px(x)?, self.to_px(y)?))
    }

    /// Converts a surface length to physical pixels. `None` if it is not finite.
    pub(crate) fn to_px(self, length: f64) -> Option<f32> {
        let px = (length * f64::from(self.viewport.scale)) as f32;
        px.is_finite().then_some(px)
    }

    /// A button can be released outside the window.
    pub(crate) fn is_inside(&self, (x_px, y_px): (f32, f32)) -> bool {
        let Viewport {
            width_px,
            height_px,
            ..
        } = self.viewport;
        (0.0..width_px as f32).contains(&x_px) && (0.0..height_px as f32).contains(&y_px)
    }
}

/// Converts event times to the frame clock. The protocol gives milliseconds with an undefined base,
/// which wrap after 49 days.
///
/// A time is measured from an earlier event (the anchor), so a stalled UI thread does not change
/// speeds. The first event sets the anchor, and so does one that would lie in the future or more
/// than [`MAX_EVENT_LAG_NS`] back:
///
/// - If its time fits the frame clock's own milliseconds within [`MAX_FIRST_LAG_MS`], it is used as
///   is. Compositors use that clock in practice.
/// - Otherwise it gets the time of its receipt, or that of the event before it if both were read
///   within [`MIN_UNKNOWN_STEP_NS`].
#[derive(Default)]
pub(crate) struct EventClock {
    /// An event's time and the same moment on the frame clock.
    anchor: Option<(u32, i64)>,
    last_ns: Option<i64>,
}

impl EventClock {
    /// Never later than `now_ns`.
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

    /// Makes this event the anchor and returns its time.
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

/// Reads `event_ms` as milliseconds of the frame clock. `None` if that is more than
/// [`MAX_FIRST_LAG_MS`] before `now_ns`.
fn on_frame_clock(event_ms: u32, now_ns: i64) -> Option<i64> {
    let now_ms = now_ns / NS_PER_MS;
    // Event times are the low 32 bits of the clock's milliseconds.
    let lag_ms = (now_ms as u32).wrapping_sub(event_ms);
    let at_ns = (now_ms - i64::from(lag_ms)).saturating_mul(NS_PER_MS);
    (lag_ms <= MAX_FIRST_LAG_MS && at_ns > 0).then_some(at_ns)
}

/// A list of at most `N` items in order, without the heap.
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
    /// False if the list is full.
    pub(crate) fn push(&mut self, item: T) -> bool {
        let Some(place) = self.items.get_mut(self.len) else {
            return false;
        };
        *place = Some(item);
        self.len += 1;
        true
    }

    /// Removes the first item equal to `item`. False if there is none.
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

    pub(crate) fn iter(&self) -> impl Iterator<Item = T> {
        self.items.iter().copied().flatten()
    }
}

#[cfg(test)]
mod tests;
