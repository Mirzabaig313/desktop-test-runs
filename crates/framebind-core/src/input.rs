//! Pointer and back events from the platform.

/// The kind of device a pointer belongs to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PointerKind {
    /// A finger.
    #[default]
    Touch,
    /// A mouse or touchpad.
    Mouse,
    /// A stylus.
    Pen,
}

/// The button of a mouse or a pen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PointerButton {
    /// The main button, usually the left one. A finger and a pen's tip count as this one. No other
    /// button taps or drags.
    #[default]
    Primary,
    /// The button for a context menu, usually the right one. Its click goes to
    /// [`BuildCx::on_secondary_click_at`](crate::BuildCx::on_secondary_click_at).
    Secondary,
    /// The wheel's button. It does nothing.
    Middle,
    /// The back button. Its click is an [`App::back`](crate::App::back) with
    /// [`BackEvent::Invoked`].
    Back,
    /// The forward button. It does nothing.
    Forward,
}

/// The phase of a pointer's gesture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PointerPhase {
    /// The pointer touched down, or a button was pressed.
    Down,
    /// The pointer moved while it was down.
    Move,
    /// The pointer lifted, or a button was released.
    Up,
    /// The platform took this pointer's gesture away. Its press ends without a tap. To cancel every
    /// pointer, use [`PointerEvent::cancel`].
    Cancel,
}

/// A pointer event from the platform, in physical px.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct PointerEvent {
    /// The platform's pointer id, the same from `Down` to `Up`.
    pub id: u32,
    /// The kind of device.
    pub kind: PointerKind,
    /// The phase of the gesture.
    pub phase: PointerPhase,
    /// Distance from the surface's left, in physical px.
    pub x: f32,
    /// Distance from the surface's top, in physical px.
    pub y: f32,
    /// When the event happened, in ns on the monotonic clock that frame times use.
    pub time_ns: i64,
    /// The button that a `Down` pressed or an `Up` released. Other phases ignore it.
    pub button: PointerButton,
    /// Made by [`PointerEvent::cancel`] only, so no platform pointer id can be mistaken for it.
    pub(crate) every_pointer: bool,
}

impl PointerEvent {
    /// A touch event of pointer `id` at (`x`, `y`) in physical px, at `time_ns` on the monotonic
    /// clock.
    pub fn touch(phase: PointerPhase, id: u32, x: f32, y: f32, time_ns: i64) -> PointerEvent {
        PointerEvent {
            id,
            kind: PointerKind::Touch,
            phase,
            x,
            y,
            time_ns,
            button: PointerButton::Primary,
            every_pointer: false,
        }
    }

    /// Cancels the gesture in progress, whatever its pointer. For an app that pauses or loses its
    /// surface, and for Android's `ACTION_CANCEL`.
    pub fn cancel(time_ns: i64) -> PointerEvent {
        PointerEvent {
            every_pointer: true,
            ..PointerEvent::touch(PointerPhase::Cancel, 0, 0.0, 0.0, time_ns)
        }
    }

    /// The same event from another kind of device.
    #[must_use]
    pub fn with_kind(self, kind: PointerKind) -> PointerEvent {
        PointerEvent { kind, ..self }
    }

    /// The same event for another button. A mouse has one pointer id for all its buttons: each
    /// press is a `Down` and each release an `Up` with that id.
    #[must_use]
    pub fn with_button(self, button: PointerButton) -> PointerEvent {
        PointerEvent { button, ..self }
    }
}

/// A press that moves further than this, in dp, is no tap and can become a pan.
pub(crate) const SLOP_DP: f32 = 8.0;

/// A back event from the platform, delivered with [`App::back`](crate::App::back).
///
/// A predictive back gesture (Android 14 and later) sends `Started`, then `Progress`, then
/// `Invoked` or `Cancelled`. A button sends `Invoked` alone.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum BackEvent {
    /// A back gesture started.
    Started {
        /// The screen edge it came from.
        edge: BackEdge,
    },
    /// The gesture moved.
    Progress {
        /// How far the gesture has come, from 0 to 1.
        fraction: f32,
    },
    /// The gesture was abandoned.
    Cancelled,
    /// Go back now.
    Invoked,
}

/// Where a back gesture started.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum BackEdge {
    /// The left edge.
    Left,
    /// The right edge.
    Right,
    /// No edge, or one the platform did not name. Predictive back from 3-button navigation (Android
    /// 16) has none.
    None,
}
