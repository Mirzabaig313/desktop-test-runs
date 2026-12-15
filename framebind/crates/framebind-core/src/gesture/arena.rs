//! The arena: one gesture of the first pointer, and which recognizer wins it.
//!
//! It only decides; it hands back [`Action`]s that the [`App`](crate::App) runs in order
//! (handler calls and timers), so no user code runs while its state is borrowed.

use crate::element::ElementId;
use crate::gesture::recognizers::{
    DOUBLE_TAP_NS, DOUBLE_TAP_SLOP_DP, LONG_PRESS_MS, PRESS_DELAY_MS, Participants, beyond, near,
    pan_claims,
};
use crate::gesture::velocity::VelocityTracker;
use crate::gesture::{Axis, PanEvent, PanPhase};
use crate::input::{PointerEvent, PointerPhase};

/// What an arena timer is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TimerKind {
    /// Shows the delayed press inside a scrollable.
    PressDelay,
    LongPress,
}

/// What the app runs for the arena, in order. Positions are absolute dp (the pointer's `Down`
/// for taps and long presses, and `x`/`y` of a [`PanEvent`]); the app makes them local to the
/// element, since only it knows where elements were painted.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Action {
    Press(ElementId, bool),
    Tap(ElementId, (f32, f32)),
    /// The second tap of a double tap, in place of its [`Action::Tap`].
    DoubleTap(ElementId, (f32, f32)),
    LongPress(ElementId, (f32, f32)),
    /// A move, `Up` or `Cancel` after the long press won, for its drag handler.
    LongPressDrag(ElementId, PanEvent),
    Pan(ElementId, PanEvent),
    /// The touch this element's `on_down` swallowed ended without its own pan taking it (see
    /// `BuildCx::on_down_and_end`).
    DownEnd(ElementId),
    /// Starts an [`after`](crate::after) timer that hands `(kind, gesture)` back to
    /// [`Arena::timer`] from the frame it fires in.
    StartTimer {
        kind: TimerKind,
        gesture: u64,
        delay_ms: f32,
    },
    /// Cancels every timer started so far.
    CancelTimers,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// Nothing has won yet.
    Open,
    /// This pan won.
    Panning(ElementId),
    /// The long press of this element won, and the element follows the pointer.
    Dragging(ElementId),
    /// Decided with nothing left to call: a long press without a drag handler won, or the
    /// winning pan's (or long-press drag's) element went.
    Closed,
}

/// The first pointer, from its `Down` to its `Up` or `Cancel`. Positions are physical px.
struct Gesture {
    pointer: u32,
    /// Tells this gesture's timers from an earlier one's.
    serial: u64,
    start: (f32, f32),
    /// `start` in dp, at the scale of the `Down`.
    start_dp: (f32, f32),
    /// The last finite position.
    last: (f32, f32),
    /// Pressed, and tapped on an `Up` within the slop; `None` once rejected or removed.
    press: Option<ElementId>,
    /// `on_press_change(true)` was called (it waits for a timer inside a scrollable).
    press_shown: bool,
    /// `press` has a double-tap handler.
    double_tap: bool,
    /// A tap now would be the second tap of a double tap.
    second_tap: bool,
    long_press: Option<ElementId>,
    /// `long_press` goes on as a drag once it wins.
    long_press_drag: bool,
    /// The pans that may still claim, innermost first.
    pans: Vec<(ElementId, Axis)>,
    /// The elements whose `on_down` swallowed the touch and that have not heard its end,
    /// innermost first; emptied when a pan claims.
    swallowers: Vec<ElementId>,
    phase: Phase,
    /// Timers were started and not yet cancelled.
    timers: bool,
    /// A `Move` came since the last frame was drawn: a resting finger wants no frames.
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

    fn cancel_timers(&mut self, out: &mut Vec<Action>) {
        if std::mem::take(&mut self.timers) {
            out.push(Action::CancelTimers);
        }
    }

    /// The swallowers other than `claimant` hear the touch end: at its `Up` or `Cancel`, or
    /// (`claimant` the pan that claims it) at a claim. Keeps the list's room.
    fn end_swallowed(&mut self, claimant: Option<ElementId>, out: &mut Vec<Action>) {
        for e in self.swallowers.drain(..) {
            if Some(e) != claimant {
                out.push(Action::DownEnd(e));
            }
        }
    }

    /// The pointer can no longer tap or long-press: the press ends without a tap, and the
    /// long press (and a press still waiting to show) is called off. Pans may still claim.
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

/// The last gesture's tap, kept for a double tap when its element has a double-tap handler.
#[derive(Clone, Copy)]
struct LastTap {
    element: ElementId,
    /// The `Down` position, physical px.
    down: (f32, f32),
    up_ns: i64,
}

/// Tracks the first pointer only: there is no multi-touch. Events in any order are safe: an
/// event for a pointer that is not down is ignored.
#[derive(Default)]
pub(crate) struct Arena {
    gesture: Option<Gesture>,
    velocity: VelocityTracker,
    next_serial: u64,
    /// Taken by the next gesture's `Down`, so anything but a tap in between breaks the pair.
    last_tap: Option<LastTap>,
}

impl Arena {
    /// Drops the participants that were removed, without calling them. A removed winning pan
    /// closes the gesture: its handler went with its element.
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

    /// Whether a `Down` of `pointer` would start a gesture (it is the first pointer down, or
    /// the first pointer again after a lost `Up`).
    pub fn accepts_down(&self, pointer: u32) -> bool {
        self.gesture.as_ref().is_none_or(|g| g.pointer == pointer)
    }

    /// Whether a gesture is in progress: a pointer went down and has not lifted or been
    /// cancelled.
    pub fn is_running(&self) -> bool {
        self.gesture.is_some()
    }

    /// Forgets the last tap: another button was pressed since, so the next tap is a first one.
    pub fn forget_tap(&mut self) {
        self.last_tap = None;
    }

    /// Frames are wanted for the gesture: the pointer moved since the last frame while a shown
    /// press, a won pan or a long-press drag is on a live element. A finger resting on any of
    /// them wants none: nothing moves until the next event. A press inside a scrollable that
    /// still waits to show wants none either, moved or not: nothing of it is drawn yet, and its
    /// timer (with no frame lead) wakes the host at the delay's end, whose one frame shows it.
    /// The long-press timer asks for its own frames (see `App::wants_frame`).
    pub fn active(&self, alive: impl Fn(ElementId) -> bool) -> bool {
        self.gesture.as_ref().is_some_and(|g| {
            let pressed = g.press_shown && g.press.is_some_and(&alive);
            g.moved
                && (pressed
                    || matches!(g.phase, Phase::Panning(e) | Phase::Dragging(e) if alive(e)))
        })
    }

    /// A frame was drawn: the moves so far are on screen.
    pub fn drew(&mut self) {
        if let Some(g) = self.gesture.as_mut() {
            g.moved = false;
        }
    }

    /// Updates the gesture for `e` (physical px) and appends what to run to `out`, a list the
    /// app keeps and drains, so an event touches no heap once the list has room. `scale` is px
    /// per dp, `slop_px` the touch slop in px; `hit` gives the recognizers under a `Down`.
    pub fn handle(
        &mut self,
        e: PointerEvent,
        scale: f32,
        slop_px: f32,
        out: &mut Vec<Action>,
        hit: impl FnOnce(f32, f32) -> Participants,
    ) {
        // Left-over actions would run again with this event's.
        debug_assert!(out.is_empty(), "the arena's action list comes in empty");
        let PointerEvent { id, x, y, .. } = e;
        let finite = x.is_finite() && y.is_finite();
        match e.phase {
            PointerPhase::Down => {
                if !finite {
                    return;
                }
                if let Some(g) = &self.gesture {
                    // A second pointer while the first is down: ignored.
                    if g.pointer != id {
                        return;
                    }
                    // The first pointer down again: its `Up` or `Cancel` was lost. End the old
                    // gesture as cancelled, so one lost event cannot block input for good.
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
                // A sample at the same place (a resting finger's) shows nothing new.
                g.moved |= g.last != (x, y);
                g.last = (x, y);
                match g.phase {
                    Phase::Panning(p) => {
                        out.push(Action::Pan(
                            p,
                            g.pan_event(PanPhase::Update, scale, (0.0, 0.0)),
                        ));
                    }
                    Phase::Dragging(p) => {
                        out.push(Action::LongPressDrag(
                            p,
                            g.pan_event(PanPhase::Update, scale, (0.0, 0.0)),
                        ));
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
                            // Claiming implies moving past the slop, so the press is rejected.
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
                // Only this pointer's gesture ends; the app-level cancel ends any.
                if e.every_pointer || self.gesture.as_ref().is_some_and(|g| g.pointer == id) {
                    self.end(scale, out);
                }
            }
        }
    }

    /// An arena timer fired. Ignored unless it belongs to the gesture in progress and nothing
    /// has won yet.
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
                    // It wins: the press ends without a tap and no pan may claim. With a drag
                    // handler, the moves from now on go to it.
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
        // The second tap must press the same element, go down soon after the first one lifted
        // and near where it went down.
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
            // 500 is exact in `f32`; the timer's delay is an `f32` of ms.
            out.push(timer(TimerKind::LongPress, LONG_PRESS_MS as f32));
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

    /// Ends the gesture in progress without a tap: a won pan gets `Cancel`, a shown press
    /// `on_press_change(false)`, and each swallower no pan claimed hears the end.
    fn end(&mut self, scale: f32, out: &mut Vec<Action>) {
        let Some(mut g) = self.gesture.take() else {
            return;
        };
        g.cancel_timers(out);
        match g.phase {
            Phase::Panning(p) => {
                out.push(Action::Pan(
                    p,
                    g.pan_event(PanPhase::Cancel, scale, (0.0, 0.0)),
                ));
            }
            Phase::Dragging(p) => {
                out.push(Action::LongPressDrag(
                    p,
                    g.pan_event(PanPhase::Cancel, scale, (0.0, 0.0)),
                ));
            }
            Phase::Closed => {}
            Phase::Open => {
                g.reject_press(out);
                g.end_swallowed(None, out);
            }
        }
    }

    /// The gesture's pointer went up: a won pan or long-press drag ends, and a press that
    /// nothing won ends as a tap (`release_press`). The swallowers of a touch nothing won hear
    /// its end.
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
            Phase::Panning(p) => {
                // The Up's position ends the pan, but only the moves give its velocity.
                if finite {
                    g.last = (x, y);
                }
                let v = self.velocity.release_velocity(e.time_ns);
                out.push(Action::Pan(p, g.pan_event(PanPhase::End, scale, v)));
            }
            Phase::Dragging(p) => {
                if finite {
                    g.last = (x, y);
                }
                let v = self.velocity.release_velocity(e.time_ns);
                out.push(Action::LongPressDrag(
                    p,
                    g.pan_event(PanPhase::End, scale, v),
                ));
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

    /// The pointer that presses `t` went up while nothing had won: a tap (or the second tap
    /// of a double tap) when it went up within the slop of its `Down`, else only the shown
    /// press is taken back.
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

/// A px length or speed in dp, finite: a huge one is clamped to ±`f32::MAX`, NaN is 0.
fn dp(px: f32, scale: f32) -> f32 {
    let v = px / scale;
    if v.is_nan() {
        0.0
    } else {
        v.clamp(-f32::MAX, f32::MAX)
    }
}
