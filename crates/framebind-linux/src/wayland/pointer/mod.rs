//! Decodes `wl_pointer`.
//!
//! The events before a `wl_pointer.frame` are collected and applied together: the position, the
//! buttons in their order, then the scroll. Only the newest hover matters, so it waits until
//! another step has to follow it or [`PointerState::settle`] is called.
//!
//! The secondary button clicks on press, when Linux desktops open a menu. The app gets press and
//! release together.
//!
//! A leave ends an open press. The compositor keeps the pointer on the surface while a button is
//! down, so a leave then means that it took the pointer over and the release will not come.

use framebind_core::PointerButton;
use framebind_host::host::{
    ACTION_DOWN, ACTION_MOVE, ACTION_POINTER_DOWN, ACTION_UP, TOOL_TYPE_MOUSE,
};

use super::cursor::CursorState;
use super::input::{Batch, EventClock, InputStep, MOUSE_POINTER, Moment, NO_TIME};
use scroll::{AxisFrame, AxisTime, FingerScroll};

pub(crate) mod scroll;

/// From `linux/input-event-codes.h`. Mice send either `BTN_SIDE` and `BTN_EXTRA` or `BTN_BACK` and
/// `BTN_FORWARD` for their thumb buttons.
pub(crate) const BTN_LEFT: u32 = 0x110;
const BTN_RIGHT: u32 = 0x111;
const BTN_MIDDLE: u32 = 0x112;
const BTN_SIDE: u32 = 0x113;
const BTN_EXTRA: u32 = 0x114;
const BTN_FORWARD: u32 = 0x115;
const BTN_BACK: u32 = 0x116;

/// Values of `wl_pointer.button_state`.
const BUTTON_RELEASED: u32 = 0;
const BUTTON_PRESSED: u32 = 1;

/// When a frame has more changes, the ones so far are applied early.
pub(crate) const MAX_FRAME_BUTTONS: usize = 8;

/// A `wl_pointer` event. `axis_relative_direction` is left out, because content follows the axis
/// and not the fingers.
#[derive(Clone, Copy)]
pub(crate) enum PointerSignal {
    /// The position is in surface units.
    Enter {
        serial: u32,
        x: f64,
        y: f64,
    },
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
    /// Sent instead of `AxisValue120` by a seat below version 8.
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

/// `None` for a button the app has no use for. The compositor has already swapped the buttons for
/// left-handed users.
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

#[derive(Clone, Copy)]
struct ButtonChange {
    button: PointerButton,
    pressed: bool,
    time_ns: i64,
}

/// A hover the app has not been told about.
#[derive(Clone, Copy)]
struct WaitingHover {
    at: (f32, f32),
    time_ns: i64,
    /// False when a held button keeps the pointer on the surface outside the window.
    inside: bool,
}

/// The events since the last `wl_pointer.frame`.
#[derive(Default)]
struct PointerFrame {
    /// The last position in physical pixels, and its time.
    moved: Option<((f32, f32), i64)>,
    buttons: Batch<ButtonChange, MAX_FRAME_BUTTONS>,
    axes: AxisFrame,
}

/// The buttons the app has a press of.
#[derive(Default)]
struct HeldButtons(Batch<PointerButton, BUTTON_KINDS>);

/// The number of buttons [`button_of`] tells apart.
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

    /// False if `button` was not held.
    fn release(&mut self, button: PointerButton) -> bool {
        self.0.remove(&button)
    }
}

/// The state of the seat's pointer.
#[derive(Default)]
pub(crate) struct PointerState {
    clock: EventClock,
    /// Events that come while the pointer is not over the window are dropped.
    inside: bool,
    /// In physical pixels.
    at: Option<(f32, f32)>,
    held: HeldButtons,
    scroll: FingerScroll,
    waiting: Option<WaitingHover>,
    frame: PointerFrame,
    pub(crate) cursor: CursorState,
}

impl PointerState {
    /// Whether the primary button is down. With only another button down the pointer still hovers.
    pub(crate) fn is_pressed(&self) -> bool {
        self.held.contains(PointerButton::Primary)
    }

    /// Handles one event. Drops values the protocol does not allow.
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

    /// Emits a waiting hover. Called when everything read at once is handled, and before a touch.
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

    /// The pointer left the window or is gone.
    pub(crate) fn leave(&mut self, emit: &mut impl FnMut(InputStep)) {
        self.end(emit);
        self.inside = false;
        self.at = None;
        self.cursor.left();
    }

    /// Ends the press, the scroll and the hover without a tap or a fling. The release of a button
    /// that is still down is then ignored.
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

    /// Replaces a waiting hover.
    fn hover(&mut self, at: (f32, f32), time_ns: i64, moment: &Moment) {
        self.waiting = Some(WaitingHover {
            at,
            time_ns,
            inside: moment.is_inside(at),
        });
    }

    /// Handles a button at the pointer's last position. After the primary button is released the
    /// pointer hovers there.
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
            // `ACTION_DOWN` resets whatever the app had left open.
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
