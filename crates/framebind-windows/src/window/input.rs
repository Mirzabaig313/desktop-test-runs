//! Decodes the window's input messages for its client.
//!
//! An input message is never held for later, unlike a [`WindowEvent`](super::WindowEvent): Windows
//! waits for the answer to a key, and pointer samples must not be merged. One that comes while the
//! client runs goes to Windows, and the app does not see it.

use std::fmt;

use framebind_core::{Modifiers, ScrollInput};
use framebind_host::host::viewport::Viewport;

use super::Answer;
use crate::input::pointer::MAX_POINTER_SAMPLES;
use crate::messages::ScreenPoint;
use crate::messages::character::{WM_CHAR, WM_DEADCHAR, WM_SYSCHAR, WM_SYSDEADCHAR};
use crate::messages::key::{KeyMessage, key};
use crate::messages::pointer::{PointerInput, PointerMessage, PointerStep, pointer, pointer_wheel};
use crate::messages::wheel::{WheelMessage, WheelSettings, wheel};

/// A decoded input message. `Debug` prints the kind only, since a key or a character says what was
/// typed.
#[derive(Clone, Copy)]
#[expect(
    clippy::large_enum_variant,
    reason = "one message on the stack at a time; a box would be a heap operation per message"
)]
pub(crate) enum InputMessage {
    Pointer {
        message: PointerMessage,
        samples: Samples,
    },
    /// `origin` is the client area's corner on the screen.
    Wheel {
        wheel: WheelMessage,
        settings: WheelSettings,
        origin: ScreenPoint,
    },
    /// `base` is the character the key types with nothing held.
    Key {
        message: KeyMessage,
        mods: Modifiers,
        base: Option<char>,
    },
    /// A key message that a text service took. The app does not hear of it.
    Eaten(KeyMessage),
    /// A message that may carry a character, as Windows sent it.
    Character {
        msg: u32,
        wparam: usize,
        lparam: isize,
        mods: Modifiers,
    },
    /// From the window's DirectManipulation viewport.
    Touchpad(ScrollInput),
}

impl fmt::Debug for InputMessage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            InputMessage::Pointer { .. } => "Pointer",
            InputMessage::Wheel { .. } => "Wheel",
            InputMessage::Key { .. } => "Key",
            InputMessage::Eaten(_) => "Eaten",
            InputMessage::Character { .. } => "Character",
            InputMessage::Touchpad(_) => "Touchpad",
        })
    }
}

/// The samples of one pointer message.
pub(crate) type Samples = Newest<PointerInput>;

/// What Windows reports for one pointer message.
pub(crate) type Readings = Newest<PointerReading>;

/// The newest [`MAX_POINTER_SAMPLES`] values, oldest first. Makes no heap operation.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Newest<T> {
    kept: [T; MAX_POINTER_SAMPLES],
    len: usize,
}

impl<T: Copy + Default> Newest<T> {
    pub(crate) fn new() -> Newest<T> {
        Newest {
            kept: [T::default(); MAX_POINTER_SAMPLES],
            len: 0,
        }
    }

    /// Replaces the oldest value when there is no room.
    pub(crate) fn push(&mut self, value: T) {
        if self.len == MAX_POINTER_SAMPLES {
            self.kept.copy_within(1.., 0);
            self.len -= 1;
        }
        self.kept[self.len] = value;
        self.len += 1;
    }

    pub(crate) fn as_slice(&self) -> &[T] {
        &self.kept[..self.len]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use = "the window answers the message and carries out the answer"]
pub(crate) struct InputAnswer {
    /// The window answers the message with 0. Otherwise it goes to `DefWindowProcW`.
    pub(crate) taken: bool,
    pub(crate) answer: Answer,
}

/// One sample of a pointer, from its `POINTER_INFO`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct PointerReading {
    pub(crate) pointer_type: i32,
    /// The low 16 bits are the flags in the `wparam` of a pointer message.
    pub(crate) flags: u32,
    /// On the screen.
    pub(crate) at: ScreenPoint,
    /// A wheel's delta, 120 per notch.
    pub(crate) input_data: i32,
    /// On the frame clock. 0 when Windows gave no time.
    pub(crate) time_ns: i64,
}

/// What decoding needs from Windows. No call sends the window a message.
pub(crate) trait InputReads {
    /// Reads the samples of the current message of pointer `id`, oldest first: all of them with
    /// `history`, else the newest. Reads none when Windows refuses the id: the pointer is gone, or
    /// another process made the message up.
    fn pointer_readings(&self, id: u16, history: bool, into: &mut Readings);
    /// The client area's corner on the screen.
    fn client_origin(&self) -> Option<ScreenPoint>;
    /// Whether `EnableMouseInPointer` succeeded.
    fn mouse_is_pointer(&self) -> bool;
    /// Where the cursor was when the current message was queued. Windows records it, so a process
    /// that posts a message cannot choose it.
    fn message_position(&self) -> ScreenPoint;
    /// The modifiers held for the current message.
    fn modifiers(&self) -> Modifiers;
    /// The character a key types with nothing held.
    fn base_character(&self, virtual_key: u16) -> Option<char>;
    /// Lines per notch, or characters for a horizontal wheel.
    fn wheel_units(&self, horizontal: bool) -> u32;
}

/// Decodes an input message. `told` is the size the client knows. `None` for any other message, and
/// when Windows refuses to tell about the pointer or the client area.
///
/// Any process can post a message, so a pointer's flags, position, delta and time come from
/// Windows' record of it. The old wheel messages count only while the mouse sends no pointer
/// messages, and their position is Windows' own.
pub(crate) fn decode(
    (msg, wparam, lparam): (u32, usize, isize),
    reads: &impl InputReads,
    told: Option<Viewport>,
    now_ns: i64,
) -> Option<InputMessage> {
    if let Some(message) = pointer(msg, wparam, lparam) {
        return pointer_input(msg, message, reads, told?, now_ns);
    }
    if let Some((id, horizontal)) = pointer_wheel(msg, wparam) {
        let mut readings = Readings::new();
        reads.pointer_readings(id, false, &mut readings);
        let newest = *readings.as_slice().last()?;
        let delta = newest.input_data.clamp(i16::MIN.into(), i16::MAX.into()) as i16;
        return wheel_input(
            WheelMessage::new(horizontal, delta, newest.at),
            reads,
            told?,
        );
    }
    if let Some(old) = wheel(msg, wparam, lparam) {
        if reads.mouse_is_pointer() {
            return None;
        }
        let at = reads.message_position();
        let wheel = WheelMessage::new(old.is_horizontal(), old.delta(), at);
        return wheel_input(wheel, reads, told?);
    }
    if let Some(message) = key(msg, wparam, lparam) {
        return Some(InputMessage::Key {
            message,
            mods: reads.modifiers(),
            base: reads.base_character(message.virtual_key),
        });
    }
    matches!(msg, WM_CHAR | WM_SYSCHAR | WM_DEADCHAR | WM_SYSDEADCHAR).then(|| {
        InputMessage::Character {
            msg,
            wparam,
            lparam,
            mods: reads.modifiers(),
        }
    })
}

fn wheel_input(
    wheel: WheelMessage,
    reads: &impl InputReads,
    told: Viewport,
) -> Option<InputMessage> {
    let horizontal = wheel.is_horizontal();
    let side_px = if horizontal {
        told.width_px
    } else {
        told.height_px
    };
    let settings = WheelSettings {
        units: reads.wheel_units(horizontal),
        page_px: side_px as f32,
        scale: told.scale,
    };
    Some(InputMessage::Wheel {
        wheel,
        settings,
        origin: reads.client_origin()?,
    })
}

/// A pointer that leaves or loses its capture may be gone already. It then gets one sample without
/// a type, so its press still ends.
fn pointer_input(
    msg: u32,
    message: PointerMessage,
    reads: &impl InputReads,
    told: Viewport,
    now_ns: i64,
) -> Option<InputMessage> {
    let mut readings = Readings::new();
    let history = matches!(message.step, PointerStep::Move | PointerStep::Hover);
    reads.pointer_readings(message.id, history, &mut readings);
    let client_px = (told.width_px as f32, told.height_px as f32);
    let mut samples = Samples::new();
    let Some(newest) = readings.as_slice().last() else {
        if !matches!(message.step, PointerStep::Leave | PointerStep::Cancel) {
            return None;
        }
        samples.push(PointerInput {
            client_px,
            time_ns: now_ns,
            ..PointerInput::default()
        });
        return Some(InputMessage::Pointer { message, samples });
    };
    let flags = (newest.flags & 0xFFFF) as usize;
    let message = pointer(msg, usize::from(message.id) | flags << 16, 0)?;
    let origin = reads.client_origin()?;
    for reading in readings.as_slice() {
        let (x_px, y_px) = reading.at.in_client(origin);
        samples.push(PointerInput {
            pointer_type: reading.pointer_type,
            x_px,
            y_px,
            client_px,
            time_ns: if reading.time_ns > 0 {
                reading.time_ns
            } else {
                now_ns
            },
        });
    }
    Some(InputMessage::Pointer { message, samples })
}
