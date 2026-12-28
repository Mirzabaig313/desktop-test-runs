//! Pointer, wheel and touchpad messages for the app.
//!
//! Every press and hover is ended, also when the window loses the input: on a lost focus, a modal
//! loop of Windows, a minimise or the close ([`Pointers::end`]).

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

/// Most samples of one pointer message that are read. A move carries all samples since the last
/// message. If there are more, the oldest are left out and the app sees a coarser path.
pub(crate) const MAX_POINTER_SAMPLES: usize = 16;

/// The core then keeps the last time it was given.
const NO_TIME: i64 = 0;

#[derive(Debug)]
pub(super) struct Pointers {
    table: PointerTable,
    /// The other mouse buttons that the app knows are down.
    told: OtherButtons,
    /// The host's pointer id they were pressed with.
    buttons_pointer: i32,
    /// The mouse's id in Windows, and its buttons in its last message. This is kept apart from what
    /// the app was told: a button held through [`Pointers::end`] must not press again when the
    /// pointer comes back.
    mouse: Option<u16>,
    reported_first: bool,
    reported: OtherButtons,
}

impl Pointers {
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

    /// Cancels every press, then ends the hover. True when a frame is wanted.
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

    /// Turns a move into a hover when the first button was held through [`Pointers::end`], so its
    /// press is over for the app.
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

    fn report_first(&mut self, message: PointerMessage, input: PointerInput) {
        if input.pointer_type == PT_MOUSE && is_report(message.step) {
            self.mouse = Some(message.id);
            self.reported_first = message.first_button;
        }
    }

    /// Makes the app calls for one sample.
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

    /// Tells the app which of the other buttons changed since the mouse's last message. A cancel
    /// ends them without a release.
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

    /// A press is dropped when no pointer id is free, and then so is its release.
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

pub(crate) trait PointerEvents {
    /// A pointer message with its samples, oldest first. A move or a hover uses the newest
    /// [`MAX_POINTER_SAMPLES`], any other step only the last. `None` when the app gets nothing.
    fn pointer(
        &mut self,
        message: PointerMessage,
        samples: &[PointerInput],
        now_ns: i64,
    ) -> Option<NextWake>;

    /// A wheel message. `origin` is the client area's corner on the screen. `None` when nothing
    /// scrolls.
    fn wheel(
        &mut self,
        wheel: WheelMessage,
        settings: WheelSettings,
        origin: ScreenPoint,
        now_ns: i64,
    ) -> Option<NextWake>;

    /// One phase of a touchpad's scroll. `None` when the window takes no input.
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

/// Whether the message reports the buttons. A leave and a cancel do not.
fn is_report(step: PointerStep) -> bool {
    !matches!(step, PointerStep::Leave | PointerStep::Cancel)
}

/// False before the window has a size and after it is closed.
pub(super) fn takes_input<W: SurfaceWindow, A: AccessibilitySync>(
    driver: &Driver<W, WindowsInput, A>,
) -> bool {
    !driver.is_closed() && driver.viewport().is_some()
}
