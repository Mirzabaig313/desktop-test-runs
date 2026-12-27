//! The pointer's and the wheel's messages through the driver to the app: the calls each decoded
//! sample makes on the app's core (`messages::pointer`, `messages::buttons`, `messages::wheel`).
//!
//! Whatever opens a press or a hover ends it too, on every way out: the pointer's own lift,
//! cancel or leave, and the end of the input (`ShellInput::end`: the focus lost, a modal loop of
//! Windows' own, the window minimised, its close). Windows has no dead key of its own (a dead key
//! comes as `WM_DEADCHAR`, and its character as `WM_CHAR`), so a press holds no accent.

use framebind_core::{PointerButton, ScrollInput};
use framebind_host::driver::Driver;
use framebind_host::host::{
    ACTION_CANCEL, ACTION_DOWN, ACTION_UP, AccessibilitySync, HostCore, NoAccent, PointerSample,
    TOOL_TYPE_MOUSE,
};
use framebind_host::surface::SurfaceWindow;
use framebind_host::vsync_arm::NextWake;

use super::WindowsInput;
use crate::messages::ScreenPoint;
use crate::messages::buttons::OtherButtons;
use crate::messages::pointer::{
    HoverCall, PT_MOUSE, PointerInput, PointerMessage, PointerRoute, PointerStep, PointerTable,
    PressCall,
};
use crate::messages::wheel::{WheelMessage, WheelSettings};

#[cfg(test)]
mod tests;

/// The most samples of one pointer message the shell reads (`GetPointerInfoHistory`): the
/// newest, when Windows kept more. A move coalesces the samples since the last message, a few
/// at a frame's pace; more are dropped, oldest first, and the app sees a coarser path.
pub(crate) const MAX_POINTER_SAMPLES: usize = 16;

/// A time that is none: the core keeps the last one it was given.
const NO_TIME: i64 = 0;

/// What the shell keeps of the pointers over the window.
#[derive(Debug)]
pub(super) struct Pointers {
    table: PointerTable,
    /// The mouse's other buttons the app was told are down.
    told: OtherButtons,
    /// The host's id the mouse pressed them with.
    buttons_pointer: i32,
    /// Windows' id of the mouse, and its buttons as its last message reported them, apart from
    /// what the app was told: only a button that goes down after an up presses, so one held
    /// through the end of the input presses nothing when it comes back.
    mouse: Option<u16>,
    reported_first: bool,
    reported: OtherButtons,
}

impl Pointers {
    /// No press and no button down.
    pub(super) fn new() -> Pointers {
        Pointers {
            table: PointerTable::new(),
            told: OtherButtons::NONE,
            buttons_pointer: 0,
            mouse: None,
            reported_first: false,
            reported: OtherButtons::NONE,
        }
    }

    /// Ends every press with one cancel, then the hover. True when a frame is wanted.
    pub(super) fn end(&mut self, core: &mut HostCore) -> bool {
        let mut wanted = false;
        if self.table.is_pressed() || !self.told.is_empty() {
            let cancel = PointerSample::new(ACTION_CANCEL, 0, TOOL_TYPE_MOUSE, 0.0, 0.0, NO_TIME);
            wanted |= core.touch(cancel, &mut NoAccent);
        }
        self.table.clear();
        self.told = OtherButtons::NONE;
        wanted | core.hover_end()
    }

    /// `message` as the table takes it: a mouse's first button that was down at its last message
    /// and holds no press (the end of the input took it) moves with no press, so it hovers.
    fn as_routed(&self, message: PointerMessage, input: PointerInput) -> PointerMessage {
        let held_through = input.pointer_type == PT_MOUSE
            && message.step == PointerStep::Move
            && message.first_button
            && self.reported_first
            && self.mouse == Some(message.id)
            && !self.table.holds(message.id);
        if !held_through {
            return message;
        }
        PointerMessage {
            step: PointerStep::Hover,
            first_button: false,
            ..message
        }
    }

    /// Keeps what a mouse's message reported of its first button.
    fn report_first(&mut self, message: PointerMessage, input: PointerInput) {
        if input.pointer_type == PT_MOUSE && is_report(message.step) {
            self.mouse = Some(message.id);
            self.reported_first = message.first_button;
        }
    }

    /// The calls of one sample, through the table.
    fn route(&mut self, core: &mut HostCore, message: PointerMessage, input: PointerInput) -> bool {
        let PointerRoute { press, hover } = self.table.route(message, input);
        let pressed = match press {
            PressCall::Touch(sample) => core.touch(sample, &mut NoAccent),
            PressCall::Cancel { pointer, time_ns } => core.cancel_pointer(pointer, time_ns),
            PressCall::Nothing => false,
        };
        let hovered = match hover {
            HoverCall::At {
                x_px,
                y_px,
                time_ns,
            } => core.hover(x_px, y_px, time_ns),
            HoverCall::End => core.hover_end(),
            HoverCall::Nothing => false,
        };
        pressed | hovered
    }

    /// The presses and releases of the mouse's other buttons since its last message, at the
    /// sample `input`: a press when a button went down, a release of a button the app was told
    /// of. The mouse's cancel ends them with no release.
    fn buttons(
        &mut self,
        core: &mut HostCore,
        message: PointerMessage,
        input: PointerInput,
    ) -> bool {
        if message.step == PointerStep::Cancel {
            if self.mouse != Some(message.id) {
                return false;
            }
            let held = std::mem::take(&mut self.told);
            return !held.is_empty() && core.cancel_pointer(self.buttons_pointer, input.time_ns);
        }
        if input.pointer_type != PT_MOUSE || !is_report(message.step) {
            return false;
        }
        self.mouse = Some(message.id);
        let reported = std::mem::replace(&mut self.reported, message.other_buttons);
        let mut wanted = false;
        for (button, down) in reported.changes(message.other_buttons) {
            if down || self.told.contains(OtherButtons::of(button)) {
                wanted |= self.button(core, message.id, button, down, input);
            }
        }
        wanted
    }

    /// One button down or up. A press with every id taken is not told, nor is its release.
    fn button(
        &mut self,
        core: &mut HostCore,
        id: u16,
        button: PointerButton,
        down: bool,
        input: PointerInput,
    ) -> bool {
        let bit = OtherButtons::of(button);
        let action = if down {
            let Some(pointer) = self.table.mouse_pointer(id) else {
                return false;
            };
            if self.told.is_empty() {
                self.buttons_pointer = pointer;
            }
            self.told = self.told.with(bit);
            ACTION_DOWN
        } else {
            self.told = self.told.without(bit);
            ACTION_UP
        };
        let sample = PointerSample::new(
            action,
            self.buttons_pointer,
            TOOL_TYPE_MOUSE,
            input.x_px,
            input.y_px,
            input.time_ns,
        );
        core.mouse_button(sample, button, &mut NoAccent)
    }
}

/// The pointer's and the wheel's messages, as the shell hands them to the driver.
pub(crate) trait PointerEvents {
    /// Takes one pointer message with its samples, oldest first, the message's own last. A move
    /// or a hover routes each sample, the newest [`MAX_POINTER_SAMPLES`] at most; any other step
    /// only the last. `None` when nothing reached
    /// the app: no sample, a window with no size yet or closed, or a sample the table drops.
    fn pointer(
        &mut self,
        message: PointerMessage,
        samples: &[PointerInput],
        now_ns: i64,
    ) -> Option<NextWake>;

    /// Takes one wheel message over a client area whose corner is at `origin` on the screen,
    /// with the user's wheel `settings`. `None` when it scrolls nothing.
    fn wheel(
        &mut self,
        wheel: WheelMessage,
        settings: WheelSettings,
        origin: ScreenPoint,
        now_ns: i64,
    ) -> Option<NextWake>;

    /// Takes one scroll phase of a touchpad's manipulation. `None` when the window takes no input.
    fn touchpad(&mut self, scroll: ScrollInput, now_ns: i64) -> Option<NextWake>;
}

impl<W: SurfaceWindow, A: AccessibilitySync> PointerEvents for Driver<W, WindowsInput, A> {
    fn pointer(
        &mut self,
        message: PointerMessage,
        samples: &[PointerInput],
        now_ns: i64,
    ) -> Option<NextWake> {
        let newest = &samples[samples.len().saturating_sub(MAX_POINTER_SAMPLES)..];
        let (&last, earlier) = newest.split_last()?;
        if !takes_input(self) {
            return None;
        }
        let (pointers, core) = (&mut self.shell_input.pointers, &mut self.core);
        let routed = pointers.as_routed(message, last);
        let mut wanted = false;
        if matches!(routed.step, PointerStep::Move | PointerStep::Hover) {
            for &sample in earlier {
                wanted |= pointers.route(core, routed, sample);
            }
        }
        wanted |= pointers.route(core, routed, last);
        wanted |= pointers.buttons(core, message, last);
        pointers.report_first(message, last);
        Some(self.input(wanted, now_ns))
    }

    fn wheel(
        &mut self,
        wheel: WheelMessage,
        settings: WheelSettings,
        origin: ScreenPoint,
        now_ns: i64,
    ) -> Option<NextWake> {
        if !takes_input(self) {
            return None;
        }
        let scroll = wheel.scroll(settings, origin, now_ns)?;
        let wanted = self.core.scroll_input(scroll);
        Some(self.input(wanted, now_ns))
    }

    fn touchpad(&mut self, scroll: ScrollInput, now_ns: i64) -> Option<NextWake> {
        if !takes_input(self) {
            return None;
        }
        let wanted = self.core.scroll_input(scroll);
        Some(self.input(wanted, now_ns))
    }
}

/// Whether a step reports the buttons: a leave and a cancel carry none of their own.
fn is_report(step: PointerStep) -> bool {
    !matches!(step, PointerStep::Leave | PointerStep::Cancel)
}

/// Whether the window takes input: it has a size and is not closed.
pub(super) fn takes_input<W: SurfaceWindow, A: AccessibilitySync>(
    driver: &Driver<W, WindowsInput, A>,
) -> bool {
    !driver.is_closed() && driver.viewport().is_some()
}
