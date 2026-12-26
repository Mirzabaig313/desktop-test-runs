//! The pointer of a seat over the window (`wl_pointer`): what its events become for the app.
//!
//! The events between two `wl_pointer.frame`s belong together: they are collected
//! ([`PointerFrame`]) and applied at the frame in one order, the position, the buttons in the
//! order they came, then the scrolling. An enter and a leave first apply what came before them.
//!
//! The primary button presses, and a pointer without it hovers; another button down changes
//! neither (`docs/host-contract.md` §5). A press keeps every move. Of the hovers only the newest
//! counts, so one waits ([`WaitingHover`]) until something else of the pointer has to come after
//! it, or until everything read at once is handled ([`PointerState::settle`]).
//!
//! The secondary button clicks at its press, as Linux desktops open a menu then: the app gets
//! its press and its release together, and the release of the finger goes nowhere. What is open ends in one place, [`PointerState::end`]: a leave,
//! an enter, the window suspended or closed, and the pointer or its seat gone all go through it.
//! A leave ends a press although its button may be down: the compositor keeps the pointer on the
//! surface while a button is down, so a leave then says that it took the button away, and its
//! release never comes here. A press left open would keep every later one from the app.

use framebind_core::PointerButton;
use framebind_host::host::{
    ACTION_DOWN, ACTION_MOVE, ACTION_POINTER_DOWN, ACTION_UP, TOOL_TYPE_MOUSE,
};

use super::cursor::CursorState;
use super::input::{Batch, EventClock, InputStep, MOUSE_POINTER, Moment, NO_TIME};
use scroll::{AxisFrame, AxisTime, FingerScroll};

pub(crate) mod scroll;

/// The evdev codes of a mouse's buttons (`linux/input-event-codes.h`). A mouse's two thumb
/// buttons are `BTN_SIDE` and `BTN_EXTRA` on most, and `BTN_BACK` and `BTN_FORWARD` on some.
pub(crate) const BTN_LEFT: u32 = 0x110;
const BTN_RIGHT: u32 = 0x111;
const BTN_MIDDLE: u32 = 0x112;
const BTN_SIDE: u32 = 0x113;
const BTN_EXTRA: u32 = 0x114;
const BTN_FORWARD: u32 = 0x115;
const BTN_BACK: u32 = 0x116;

/// `wl_pointer.button_state`.
const BUTTON_RELEASED: u32 = 0;
const BUTTON_PRESSED: u32 = 1;

/// The button changes one frame holds. A further one first applies what the frame has so far.
pub(crate) const MAX_FRAME_BUTTONS: usize = 8;

/// One `wl_pointer` event, as plain numbers. `axis_relative_direction` is not here: the content
/// follows the axis, which has the user's natural scrolling in it, not the fingers.
#[derive(Clone, Copy)]
pub(crate) enum PointerSignal {
    /// The pointer is over the window; its position is in the surface's units.
    Enter {
        serial: u32,
        x: f64,
        y: f64,
    },
    /// The pointer is over the window no longer.
    Leave,
    Motion {
        time_ms: u32,
        x: f64,
        y: f64,
    },
    /// `button` is an evdev code, `state` a `wl_pointer.button_state`.
    Button {
        time_ms: u32,
        button: u32,
        state: u32,
    },
    /// `axis` is a `wl_pointer.axis`, here and below.
    Axis {
        time_ms: u32,
        axis: u32,
        value: f64,
    },
    AxisSource(u32),
    AxisValue120 {
        axis: u32,
        value120: i32,
    },
    /// A wheel's whole steps, which a seat under version 8 sends in place of `AxisValue120`.
    AxisDiscrete {
        axis: u32,
        steps: i32,
    },
    AxisStop {
        time_ms: u32,
        axis: u32,
    },
    Frame,
}

/// The button with the evdev code `code`, or `None` for one the app has no use for. The
/// compositor has already swapped the first two for a left-handed user.
pub(crate) fn button_of(code: u32) -> Option<PointerButton> {
    match code {
        BTN_LEFT => Some(PointerButton::Primary),
        BTN_RIGHT => Some(PointerButton::Secondary),
        BTN_MIDDLE => Some(PointerButton::Middle),
        BTN_SIDE | BTN_BACK => Some(PointerButton::Back),
        BTN_EXTRA | BTN_FORWARD => Some(PointerButton::Forward),
        _ => None,
    }
}

/// A button that changed.
#[derive(Clone, Copy)]
struct ButtonChange {
    button: PointerButton,
    pressed: bool,
    time_ns: i64,
}

/// Where the pointer hovers, when the app has not been told yet.
#[derive(Clone, Copy)]
struct WaitingHover {
    at: (f32, f32),
    time_ns: i64,
    /// Inside the window. A button held keeps the pointer on the surface outside it too.
    inside: bool,
}

/// What came since the last `wl_pointer.frame`.
#[derive(Default)]
struct PointerFrame {
    /// The last position, in physical pixels, and its time.
    moved: Option<((f32, f32), i64)>,
    buttons: Batch<ButtonChange, MAX_FRAME_BUTTONS>,
    axes: AxisFrame,
}

/// The buttons the app holds a press of, at most one of each.
#[derive(Default)]
struct HeldButtons(Batch<PointerButton, BUTTON_KINDS>);

/// The kinds of button [`button_of`] gives.
const BUTTON_KINDS: usize = 5;

impl HeldButtons {
    fn is_empty(&self) -> bool {
        self.0.iter().next().is_none()
    }

    fn contains(&self, button: PointerButton) -> bool {
        self.0.iter().any(|held| held == button)
    }

    fn press(&mut self, button: PointerButton) {
        if !self.contains(button) {
            self.0.push(button);
        }
    }

    /// Lets `button` go; false when it was not held.
    fn release(&mut self, button: PointerButton) -> bool {
        self.0.remove(&button)
    }
}

/// The pointer of the seat, as far as this window knows it.
#[derive(Default)]
pub(crate) struct PointerState {
    clock: EventClock,
    /// Whether the pointer is over the window. Events that come while it is not are dropped.
    inside: bool,
    /// The last position, in physical pixels.
    at: Option<(f32, f32)>,
    held: HeldButtons,
    scroll: FingerScroll,
    waiting: Option<WaitingHover>,
    frame: PointerFrame,
    pub(crate) cursor: CursorState,
}

impl PointerState {
    /// Whether the mouse presses in the app: its primary button is down. A pointer with only
    /// another button down goes on to hover (`docs/host-contract.md` §5).
    pub(crate) fn is_pressed(&self) -> bool {
        self.held.contains(PointerButton::Primary)
    }

    /// Takes one event and makes its steps. A position, code or value the protocol does not
    /// allow is dropped. No heap operation.
    pub(crate) fn event(
        &mut self,
        signal: PointerSignal,
        moment: &Moment,
        emit: &mut impl FnMut(InputStep),
    ) {
        match signal {
            PointerSignal::Enter { serial, x, y } => {
                self.apply_frame(moment, emit);
                self.leave(emit);
                self.inside = true;
                self.cursor.entered(serial);
                self.move_to(x, y, NO_TIME, moment);
            }
            PointerSignal::Leave => {
                self.apply_frame(moment, emit);
                self.leave(emit);
            }
            _ if !self.inside => {}
            PointerSignal::Motion { time_ms, x, y } => {
                let time_ns = self.clock.time_ns(time_ms, moment.now_ns);
                self.move_to(x, y, time_ns, moment);
            }
            PointerSignal::Button {
                time_ms,
                button,
                state,
            } => {
                let pressed = match state {
                    BUTTON_PRESSED => true,
                    BUTTON_RELEASED => false,
                    _ => return,
                };
                let Some(button) = button_of(button) else {
                    return;
                };
                let change = ButtonChange {
                    button,
                    pressed,
                    time_ns: self.clock.time_ns(time_ms, moment.now_ns),
                };
                if !self.frame.buttons.push(change) {
                    self.apply_frame(moment, emit);
                    self.frame.buttons.push(change);
                }
            }
            PointerSignal::Axis {
                time_ms,
                axis,
                value,
            } => {
                let time = self.axis_time(time_ms, moment);
                self.frame.axes.add(axis, value, time);
            }
            PointerSignal::AxisSource(source) => self.frame.axes.set_source(source),
            PointerSignal::AxisValue120 { axis, value120 } => {
                self.frame.axes.add_value120(axis, value120);
            }
            PointerSignal::AxisDiscrete { axis, steps } => {
                self.frame.axes.add_discrete(axis, steps);
            }
            PointerSignal::AxisStop { time_ms, axis } => {
                let time = self.axis_time(time_ms, moment);
                self.frame.axes.stop(axis, time);
            }
            PointerSignal::Frame => self.apply_frame(moment, emit),
        }
    }

    /// Tells the app where the pointer hovers, when that waits. The host calls it when everything
    /// read at once is handled, and before a touch.
    pub(crate) fn settle(&mut self, emit: &mut impl FnMut(InputStep)) {
        let Some(hover) = self.waiting.take() else {
            return;
        };
        let (x_px, y_px) = hover.at;
        emit(if hover.inside {
            InputStep::Hover {
                x_px,
                y_px,
                time_ns: hover.time_ns,
            }
        } else {
            InputStep::HoverEnd
        });
    }

    /// The pointer is over the window no longer, or is gone: nothing of it stays.
    pub(crate) fn leave(&mut self, emit: &mut impl FnMut(InputStep)) {
        self.end(emit);
        self.inside = false;
        self.at = None;
        self.cursor.left();
    }

    /// Ends what is open, with no tap and no fling: the press, a finger's scroll and the hover.
    /// What the frame has so far is dropped, and the release of a button that is down goes
    /// nowhere. A pointer still over the window hovers again with its next move.
    pub(crate) fn end(&mut self, emit: &mut impl FnMut(InputStep)) {
        self.frame = PointerFrame::default();
        self.waiting = None;
        self.cancel_press(emit);
        self.scroll.cancel(emit);
        if self.inside {
            emit(InputStep::HoverEnd);
        }
    }

    fn axis_time(&mut self, stamp_ms: u32, moment: &Moment) -> AxisTime {
        AxisTime {
            stamp_ms,
            time_ns: self.clock.time_ns(stamp_ms, moment.now_ns),
        }
    }

    fn move_to(&mut self, x: f64, y: f64, time_ns: i64, moment: &Moment) {
        if let Some(position) = moment.position(x, y) {
            self.frame.moved = Some((position, time_ns));
        }
    }

    /// Applies what came since the last frame.
    fn apply_frame(&mut self, moment: &Moment, emit: &mut impl FnMut(InputStep)) {
        let frame = std::mem::take(&mut self.frame);
        if let Some((position, time_ns)) = frame.moved {
            self.at = Some(position);
            if self.is_pressed() {
                emit(touch(
                    ACTION_MOVE,
                    PointerButton::Primary,
                    position,
                    time_ns,
                ));
            } else {
                self.hover(position, time_ns, moment);
            }
        }
        for change in frame.buttons.iter() {
            self.settle(emit);
            self.button(change, moment, emit);
        }
        if !frame.axes.is_empty() {
            self.settle(emit);
            self.scroll.frame(&frame.axes, self.at, moment, emit);
        }
    }

    /// The pointer hovers at `at`, in place of a hover that waits.
    fn hover(&mut self, at: (f32, f32), time_ns: i64, moment: &Moment) {
        self.waiting = Some(WaitingHover {
            at,
            time_ns,
            inside: moment.is_inside(at),
        });
    }

    /// A button went down or up at the pointer's last position. A press before any position,
    /// and a release of a button the app holds no press of, do nothing. Once the primary button is
    /// up the pointer hovers where it is, or hovers nothing outside the window.
    fn button(&mut self, change: ButtonChange, moment: &Moment, emit: &mut impl FnMut(InputStep)) {
        let ButtonChange {
            button,
            pressed,
            time_ns,
        } = change;
        let Some(at) = self.at else {
            return;
        };
        if button == PointerButton::Secondary {
            if pressed {
                emit(touch(ACTION_DOWN, button, at, time_ns));
                emit(touch(ACTION_UP, button, at, time_ns));
            }
            return;
        }
        if pressed {
            // The first press of a gesture ends whatever the app was left with, so it can never
            // block this one.
            let action = if moment.others_pressed {
                ACTION_POINTER_DOWN
            } else {
                ACTION_DOWN
            };
            self.held.press(button);
            emit(touch(action, button, at, time_ns));
        } else if self.held.release(button) {
            emit(touch(ACTION_UP, button, at, time_ns));
            if button == PointerButton::Primary {
                self.hover(at, time_ns, moment);
            }
        }
    }

    /// Ends the press of every button.
    fn cancel_press(&mut self, emit: &mut impl FnMut(InputStep)) {
        if !std::mem::take(&mut self.held).is_empty() {
            emit(InputStep::Cancel {
                pointer: MOUSE_POINTER,
                time_ns: NO_TIME,
            });
        }
    }
}

fn touch(action: i32, button: PointerButton, (x_px, y_px): (f32, f32), time_ns: i64) -> InputStep {
    InputStep::Touch {
        action,
        button,
        pointer: MOUSE_POINTER,
        tool_type: TOOL_TYPE_MOUSE,
        x_px,
        y_px,
        time_ns,
    }
}

#[cfg(test)]
mod tests;
