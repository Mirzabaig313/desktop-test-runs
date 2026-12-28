//! The arena: one gesture of the first pointer, and which recognizer wins it.
//!
//! It only decides. The [`App`](crate::App) runs the returned [`Action`]s, so no user code runs
//! while the arena is borrowed.

use crate::element::ElementId;
use crate::gesture::recognizers::{
    DOUBLE_TAP_NS, DOUBLE_TAP_SLOP_DP, LONG_PRESS_MS, PRESS_DELAY_MS, Participants, beyond, near,
    pan_claims,
};
use crate::gesture::velocity::VelocityTracker;
use crate::gesture::{Axis, PanEvent, PanPhase};
use crate::input::{PointerEvent, PointerPhase};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TimerKind {
    PressDelay,
    LongPress,
}

/// What the app runs for the arena, in order. Positions are absolute dp. The app makes them local
/// to the element.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Action {
    Press(ElementId, bool),
    Tap(ElementId, (f32, f32)),
    /// The second tap of a double tap, in place of its [`Action::Tap`].
    DoubleTap(ElementId, (f32, f32)),
    LongPress(ElementId, (f32, f32)),
    /// The pointer moved, lifted or was cancelled after the long press won.
    LongPressDrag(ElementId, PanEvent),
    Pan(ElementId, PanEvent),
    /// The touch this element's `on_down` swallowed ended without its own pan taking it.
    DownEnd(ElementId),
    /// Starts an [`after`](crate::after) timer that passes `(kind, gesture)` to [`Arena::timer`].
    StartTimer {
        kind: TimerKind,
        gesture: u64,
        delay_ms: u32,
    },
    CancelTimers,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Open,
    Panning(ElementId),
    Dragging(ElementId),
    /// Decided with nothing left to call.
    Closed,
}

/// The first pointer from its `Down` to its `Up` or `Cancel`. Positions are physical px.
struct Gesture {
    pointer: u32,
    /// Tells this gesture's timers from an earlier one's.
    serial: u64,
    start: (f32, f32),
    start_dp: (f32, f32),
    last: (f32, f32),
    /// `None` once rejected or removed.
    press: Option<ElementId>,
    /// Whether `on_press_change(true)` was called.
    press_shown: bool,
    double_tap: bool,
    /// Whether a tap now would be the second of a double tap.
    second_tap: bool,
    long_press: Option<ElementId>,
    long_press_drag: bool,
    pans: Vec<(ElementId, Axis)>,
    /// The elements whose `on_down` swallowed the touch and that have not heard its end, innermost
    /// first.
    swallowers: Vec<ElementId>,
    phase: Phase,
    /// Whether timers were started and not cancelled.
    timers: bool,
    /// Whether the pointer moved since the last frame.
    moved: bool,
}

impl Gesture {
    fn pan_event(&self, phase: PanPhase, scale: f32, velocity: (f32, f32)) -> PanEvent {
        PanEvent {
            phase,
            dx: dp(self.last.0 - self.start.0, scale),
            dy: dp(self.last.1 - self.start.1, scale),
            vx: dp(velocity.0, scale),
            vy: dp(velocity.1, scale),
            x: dp(self.last.0, scale),
            y: dp(self.last.1, scale),
            zoom: 1.0,
        }
    }

    /// The step of the pan or long-press drag that won, or `None` when neither has.
    fn drag_step(&self, phase: PanPhase, scale: f32, velocity: (f32, f32)) -> Option<Action> {
        let event = self.pan_event(phase, scale, velocity);
        match self.phase {
            Phase::Panning(e) => Some(Action::Pan(e, event)),
            Phase::Dragging(e) => Some(Action::LongPressDrag(e, event)),
            Phase::Open | Phase::Closed => None,
        }
    }

    fn cancel_timers(&mut self, out: &mut Vec<Action>) {
        if std::mem::take(&mut self.timers) {
            out.push(Action::CancelTimers);
        }
    }

    /// Tells the swallowers other than `claimant` that the touch ended or was claimed.
    fn end_swallowed(&mut self, claimant: Option<ElementId>, out: &mut Vec<Action>) {
        for e in self.swallowers.drain(..) {
            if Some(e) != claimant {
                out.push(Action::DownEnd(e));
            }
        }
    }

    /// Ends the press without a tap and calls off the long press. Pans may still claim.
    fn reject_press(&mut self, out: &mut Vec<Action>) {
        self.cancel_timers(out);
        self.long_press = None;
        if let Some(t) = self.press.take()
            && std::mem::take(&mut self.press_shown)
        {
            out.push(Action::Press(t, false));
        }
    }
}

/// The last gesture's tap, kept if its element has a double-tap handler.
#[derive(Clone, Copy)]
struct LastTap {
    element: ElementId,
    /// Physical px.
    down: (f32, f32),
    up_ns: i64,
}

/// Tracks the first pointer only. An event for a pointer that is not down is ignored.
#[derive(Default)]
pub(crate) struct Arena {
    gesture: Option<Gesture>,
    velocity: VelocityTracker,
    next_serial: u64,
    /// Taken by the next `Down`, so anything but a tap in between breaks the pair.
    last_tap: Option<LastTap>,
}

impl Arena {
    /// Drops the participants that were removed, without calling them. Closes the gesture when the
    /// winner was removed.
    pub fn forget_dead(&mut self, alive: impl Fn(ElementId) -> bool) {
        let Some(g) = self.gesture.as_mut() else {
            return;
        };
        if g.press.is_some_and(|t| !alive(t)) {
            g.press = None;
            g.press_shown = false;
        }
        if g.long_press.is_some_and(|t| !alive(t)) {
            g.long_press = None;
        }
        g.pans.retain(|&(e, _)| alive(e));
        if let Phase::Panning(e) | Phase::Dragging(e) = g.phase
            && !alive(e)
        {
            g.phase = Phase::Closed;
        }
    }

    /// Whether a `Down` of `pointer` would start a gesture. The same pointer may start again, since
    /// its `Up` can be lost.
    pub fn accepts_down(&self, pointer: u32) -> bool {
        self.gesture.as_ref().is_none_or(|g| g.pointer == pointer)
    }

    /// Whether a gesture is in progress.
    pub fn is_running(&self) -> bool {
        self.gesture.is_some()
    }

    /// Makes the next tap a first one, after a press of another button.
    pub fn forget_tap(&mut self) {
        self.last_tap = None;
    }

    /// Whether the gesture wants a frame: the pointer moved since the last one during a shown
    /// press, a won pan or a long-press drag. A press that still waits to show wants none, since
    /// its timer wakes the host.
    pub fn active(&self, alive: impl Fn(ElementId) -> bool) -> bool {
        self.gesture.as_ref().is_some_and(|g| {
            let pressed = g.press_shown && g.press.is_some_and(&alive);
            g.moved
                && (pressed
                    || matches!(g.phase, Phase::Panning(e) | Phase::Dragging(e) if alive(e)))
        })
    }

    /// Notes that a frame was drawn.
    pub fn drew(&mut self) {
        if let Some(g) = self.gesture.as_mut() {
            g.moved = false;
        }
    }

    /// Updates the gesture for `e` (physical px) and appends what to run to `out`, which must be
    /// empty. `scale` is px per dp, `slop_px` is the touch slop, and `hit` gives the recognizers
    /// under a `Down`.
    pub fn handle(
        &mut self,
        e: PointerEvent,
        scale: f32,
        slop_px: f32,
        out: &mut Vec<Action>,
        hit: impl FnOnce(f32, f32) -> Participants,
    ) {
        debug_assert!(out.is_empty(), "the arena's action list comes in empty");
        let PointerEvent { id, x, y, .. } = e;
        let finite = x.is_finite() && y.is_finite();
        match e.phase {
            PointerPhase::Down => {
                if !finite {
                    return;
                }
                if let Some(g) = &self.gesture {
                    if g.pointer != id {
                        return;
                    }
                    // The `Up` or `Cancel` was lost. End the old gesture, so one lost event does
                    // not block input for good.
                    self.end(scale, out);
                }
                self.down(e, hit(x, y), scale, out);
            }
            PointerPhase::Move => {
                let Some(g) = self.gesture.as_mut().filter(|g| g.pointer == id) else {
                    return;
                };
                if !finite {
                    return;
                }
                self.velocity.add(e.time_ns, x, y);
                // A resting finger's samples show nothing new.
                g.moved |= g.last != (x, y);
                g.last = (x, y);
                match g.phase {
                    Phase::Panning(_) | Phase::Dragging(_) => {
                        out.extend(g.drag_step(PanPhase::Update, scale, (0.0, 0.0)));
                    }
                    Phase::Closed => {}
                    Phase::Open => {
                        if beyond(g.start, (x, y), slop_px) {
                            g.reject_press(out);
                        }
                        let (dx, dy) = (x - g.start.0, y - g.start.1);
                        let claimed = g
                            .pans
                            .iter()
                            .find(|&&(_, axis)| pan_claims(axis, dx, dy, slop_px))
                            .map(|&(p, _)| p);
                        if let Some(p) = claimed {
                            g.pans.clear();
                            g.end_swallowed(Some(p), out);
                            g.phase = Phase::Panning(p);
                            out.push(Action::Pan(
                                p,
                                g.pan_event(PanPhase::Start, scale, (0.0, 0.0)),
                            ));
                        }
                    }
                }
            }
            PointerPhase::Up => self.up(e, finite, scale, slop_px, out),
            PointerPhase::Cancel => {
                // Only `PointerEvent::cancel` ends another pointer's gesture.
                if e.every_pointer || self.gesture.as_ref().is_some_and(|g| g.pointer == id) {
                    self.end(scale, out);
                }
            }
        }
    }

    /// Handles a fired timer. Ignored unless it belongs to the gesture in progress and nothing has
    /// won.
    pub fn timer(&mut self, kind: TimerKind, serial: u64) -> Vec<Action> {
        let mut out = Vec::new();
        let Some(g) = self
            .gesture
            .as_mut()
            .filter(|g| g.serial == serial && g.phase == Phase::Open)
        else {
            return out;
        };
        match kind {
            TimerKind::PressDelay => {
                if let Some(t) = g.press
                    && !g.press_shown
                {
                    g.press_shown = true;
                    out.push(Action::Press(t, true));
                }
            }
            TimerKind::LongPress => {
                if let Some(lp) = g.long_press {
                    g.reject_press(&mut out);
                    g.pans.clear();
                    g.phase = if g.long_press_drag {
                        Phase::Dragging(lp)
                    } else {
                        Phase::Closed
                    };
                    out.push(Action::LongPress(lp, g.start_dp));
                }
            }
        }
        out
    }

    fn down(&mut self, e: PointerEvent, p: Participants, scale: f32, out: &mut Vec<Action>) {
        let second_tap = self.last_tap.take().is_some_and(|last| {
            let gap = e.time_ns.saturating_sub(last.up_ns);
            p.double_tap
                && p.press == Some(last.element)
                && (0..=DOUBLE_TAP_NS).contains(&gap)
                && near(last.down, (e.x, e.y), DOUBLE_TAP_SLOP_DP * scale)
        });
        let serial = self.next_serial;
        self.next_serial = self.next_serial.wrapping_add(1);
        let delayed = p.scrollable && p.press.is_some();
        let timer = |kind, delay_ms| Action::StartTimer {
            kind,
            gesture: serial,
            delay_ms,
        };
        // Timers first: a press handler that panics leaves the gesture complete.
        if delayed {
            out.push(timer(TimerKind::PressDelay, PRESS_DELAY_MS));
        }
        if p.long_press.is_some() {
            out.push(timer(TimerKind::LongPress, LONG_PRESS_MS));
        }
        if let Some(t) = p.press.filter(|_| !delayed) {
            out.push(Action::Press(t, true));
        }
        self.velocity.clear();
        self.velocity.add(e.time_ns, e.x, e.y);
        self.gesture = Some(Gesture {
            pointer: e.id,
            serial,
            start: (e.x, e.y),
            start_dp: (dp(e.x, scale), dp(e.y, scale)),
            last: (e.x, e.y),
            press: p.press,
            double_tap: p.double_tap,
            second_tap,
            press_shown: !delayed && p.press.is_some(),
            long_press: p.long_press,
            long_press_drag: p.long_press_drag,
            pans: p.pans,
            swallowers: p.swallowers,
            phase: Phase::Open,
            timers: delayed || p.long_press.is_some(),
            moved: false,
        });
    }

    /// Ends the gesture in progress without a tap.
    fn end(&mut self, scale: f32, out: &mut Vec<Action>) {
        let Some(mut g) = self.gesture.take() else {
            return;
        };
        g.cancel_timers(out);
        match g.phase {
            Phase::Panning(_) | Phase::Dragging(_) => {
                out.extend(g.drag_step(PanPhase::Cancel, scale, (0.0, 0.0)));
            }
            Phase::Closed => {}
            Phase::Open => {
                g.reject_press(out);
                g.end_swallowed(None, out);
            }
        }
    }

    /// Ends the gesture at its pointer's `Up`. A press that nothing won may tap.
    fn up(
        &mut self,
        e: PointerEvent,
        finite: bool,
        scale: f32,
        slop_px: f32,
        out: &mut Vec<Action>,
    ) {
        let PointerEvent { id, x, y, .. } = e;
        let Some(mut g) = self.gesture.take_if(|g| g.pointer == id) else {
            return;
        };
        g.cancel_timers(out);
        match g.phase {
            Phase::Panning(_) | Phase::Dragging(_) => {
                // The position of the `Up` ends the drag, but only the moves give its velocity.
                if finite {
                    g.last = (x, y);
                }
                let v = self.velocity.release_velocity(e.time_ns);
                out.extend(g.drag_step(PanPhase::End, scale, v));
            }
            Phase::Closed => {}
            Phase::Open => {
                if let Some(t) = g.press {
                    self.release_press(&g, t, e, slop_px, out);
                }
                g.end_swallowed(None, out);
            }
        }
    }

    /// Ends the press of `t` that nothing won. It is a tap when the pointer went up within the
    /// slop.
    fn release_press(
        &mut self,
        g: &Gesture,
        t: ElementId,
        e: PointerEvent,
        slop_px: f32,
        out: &mut Vec<Action>,
    ) {
        let finite = e.x.is_finite() && e.y.is_finite();
        if finite && !beyond(g.start, (e.x, e.y), slop_px) {
            // A quick tap inside a scrollable shows its press now.
            if !g.press_shown {
                out.push(Action::Press(t, true));
            }
            out.push(Action::Press(t, false));
            if g.second_tap {
                out.push(Action::DoubleTap(t, g.start_dp));
            } else {
                out.push(Action::Tap(t, g.start_dp));
                if g.double_tap {
                    self.last_tap = Some(LastTap {
                        element: t,
                        down: g.start,
                        up_ns: e.time_ns,
                    });
                }
            }
        } else if g.press_shown {
            out.push(Action::Press(t, false));
        }
    }
}

/// A px length or speed in dp, clamped to ±`f32::MAX`. NaN becomes 0.
fn dp(px: f32, scale: f32) -> f32 {
    let v = px / scale;
    if v.is_nan() {
        0.0
    } else {
        v.clamp(-f32::MAX, f32::MAX)
    }
}
