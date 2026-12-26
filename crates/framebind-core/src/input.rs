//! Pointer input from the platform. The gesture arena decides what it
//! means.

/// What kind of device a pointer is.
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

/// Which button of a mouse or a pen a press or a release is of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PointerButton {
    /// The main button (the left one for most users), a finger, and a pen's tip: the only one
    /// that presses, taps and drags.
    #[default]
    Primary,
    /// The button that asks for a context menu (the right one for most users): its click goes
    /// to [`BuildCx::on_secondary_click_at`](crate::BuildCx::on_secondary_click_at).
    Secondary,
    /// The wheel's button. The app does nothing with it.
    Middle,
    /// The button that goes back a screen: its click is an
    /// [`App::back`](crate::App::back) with [`BackEvent::Invoked`].
    Back,
    /// The button that goes forward a screen. The app does nothing with it.
    Forward,
}

/// Where a pointer is in its gesture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PointerPhase {
    /// The pointer touched down (or a button was pressed).
    Down,
    /// The pointer moved while down.
    Move,
    /// The pointer lifted.
    Up,
    /// The platform took this pointer's gesture away: its press ends without a tap. Only the
    /// pointer with this `id` is cancelled, so a second finger's cancel leaves the first
    /// finger's gesture running. [`PointerEvent::cancel`] ends the gesture whatever its pointer.
    Cancel,
}

/// A pointer event from the platform, in physical px. Build it with [`PointerEvent::touch`] or
/// [`PointerEvent::cancel`]; more fields may come.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct PointerEvent {
    /// The platform's pointer id, stable from its `Down` to its `Up`.
    pub id: u32,
    /// What kind of device it is.
    pub kind: PointerKind,
    /// Where the pointer is in its gesture.
    pub phase: PointerPhase,
    /// Horizontal position in physical px from the surface's left.
    pub x: f32,
    /// Vertical position in physical px from the surface's top.
    pub y: f32,
    /// When the event happened, in ns on the host's monotonic clock (the clock frame times
    /// use).
    pub time_ns: i64,
    /// The button a `Down` pressed or an `Up` released; not read on the other phases. See
    /// [`PointerEvent::with_button`].
    pub button: PointerButton,
    /// A [`PointerEvent::cancel`]: it ends the gesture whatever its pointer. Private, so only
    /// that constructor makes one and no platform pointer id can be mistaken for it.
    pub(crate) every_pointer: bool,
}

impl PointerEvent {
    /// A touch pointer event ([`PointerKind::Touch`]) of pointer `id` at (`x`, `y`) in
    /// physical px from the surface's top-left, at `time_ns` on the host's monotonic clock.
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

    /// Cancels the gesture in progress, if any, whatever its pointer: for the app pausing,
    /// losing focus or its surface, the system taking every touch (Android's `ACTION_CANCEL`),
    /// or a new gesture starting over one whose end was lost.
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

    /// The same event for another button; without this call it is
    /// [`PointerButton::Primary`]'s. A mouse keeps one pointer id for all its buttons, so each
    /// press and each release of a button is a `Down` or an `Up` with that id and the button
    /// that changed. What each button does is in [`App::pointer`](crate::App::pointer).
    #[must_use]
    pub fn with_button(self, button: PointerButton) -> PointerEvent {
        PointerEvent { button, ..self }
    }
}

/// The touch slop in dp: a press that moves further than this is not a tap, and a pan claims
/// only past it.
pub(crate) const SLOP_DP: f32 = 8.0;

/// A back event from the platform: a back button or gesture. A predictive back gesture (Android
/// 14 and later) sends `Started`, then `Progress` as the finger moves, then `Invoked` when it
/// is released to go back or `Cancelled` when it is not; a button, or an older platform, sends
/// `Invoked` alone. Delivered with [`App::back`](crate::App::back); more kinds may come.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum BackEvent {
    /// A back gesture started, at `edge` of the screen.
    Started {
        /// The screen edge the gesture came from.
        edge: BackEdge,
    },
    /// The gesture moved: `fraction` of the way, 0..=1.
    Progress {
        /// How far the gesture has come, 0..=1.
        fraction: f32,
    },
    /// The gesture was abandoned: nothing goes back.
    Cancelled,
    /// Go back now.
    Invoked,
}

/// Where a back gesture started.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum BackEdge {
    /// A swipe in from the left edge.
    Left,
    /// A swipe in from the right edge.
    Right,
    /// No edge: a gesture with no side, such as predictive back from 3-button navigation
    /// (Android 16), or one the platform did not say.
    None,
}
