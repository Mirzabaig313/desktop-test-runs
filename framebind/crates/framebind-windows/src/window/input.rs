//! The window's input messages for its client: each decoded, with what Windows was asked about
//! it (a pointer's samples, the modifiers held, the user's wheel setting), and the client's
//! answer, which says whether the window answers the message itself or hands it to
//! `DefWindowProcW`.
//!
//! Unlike a [`WindowEvent`](super::WindowEvent), an input message is never held for later: a key
//! needs its answer while Windows waits, and no two pointer samples may merge. One that comes
//! while the client runs goes to Windows, and the app does not see it (`WindowState::input`).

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

/// One input message, decoded.
///
/// Its `Debug` prints the kind only: a key or a character says what was typed.
#[derive(Clone, Copy)]
#[expect(
    clippy::large_enum_variant,
    reason = "one message on the stack at a time; a box would be a heap operation per message"
)]
pub(crate) enum InputMessage {
    /// A pointer message with its samples.
    Pointer {
        message: PointerMessage,
        samples: Samples,
    },
    /// A wheel message, over a client area whose corner is at `origin` on the screen.
    Wheel {
        wheel: WheelMessage,
        settings: WheelSettings,
        origin: ScreenPoint,
    },
    /// A key message, with the modifiers held and the key's own character.
    Key {
        message: KeyMessage,
        mods: Modifiers,
        base: Option<char>,
    },
    /// A key message a text service ate (`crate::tsf::keys`): no app hears of it.
    Eaten(KeyMessage),
    /// A message that may carry a character, as Windows sent it, with the modifiers held.
    Character {
        msg: u32,
        wparam: usize,
        lparam: isize,
        mods: Modifiers,
    },
    /// A touchpad's scroll phase from the window's DirectManipulation viewport
    /// (`crate::manipulation`), checked there.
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

/// The samples of one pointer message, oldest first: at most [`MAX_POINTER_SAMPLES`], with no
/// heap.
pub(crate) type Samples = Newest<PointerInput>;

/// What Windows read of one pointer message's samples, oldest first.
pub(crate) type Readings = Newest<PointerReading>;

/// The newest [`MAX_POINTER_SAMPLES`] values pushed, oldest first, with no heap.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Newest<T> {
    kept: [T; MAX_POINTER_SAMPLES],
    len: usize,
}

impl<T: Copy + Default> Newest<T> {
    /// Nothing kept.
    pub(crate) fn new() -> Newest<T> {
        Newest {
            kept: [T::default(); MAX_POINTER_SAMPLES],
            len: 0,
        }
    }

    /// Adds the next value, newer than those kept; with the room full the oldest goes.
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

/// What the client answers to an input message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use = "the window answers the message and carries out the answer"]
pub(crate) struct InputAnswer {
    /// The window answers the message itself (0): the app or the shell took it. Otherwise it goes
    /// to `DefWindowProcW`.
    pub(crate) taken: bool,
    pub(crate) answer: Answer,
}

/// One sample of a pointer as Windows reads it (`POINTER_INFO`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct PointerReading {
    /// `pointerType`.
    pub(crate) pointer_type: i32,
    /// `pointerFlags`: in its low 16 bits the flags a pointer message's `wparam` carries.
    pub(crate) flags: u32,
    /// `ptPixelLocation`, on the screen.
    pub(crate) at: ScreenPoint,
    /// `InputData`: a wheel's delta, 120 a notch.
    pub(crate) input_data: i32,
    /// `PerformanceCount` on the frame clock (`messages::pointer::counter_ns`); 0 when Windows
    /// gave none.
    pub(crate) time_ns: i64,
}

/// What Windows answers about the input of the window, for its decoding. Each call sends
/// nothing.
pub(crate) trait InputReads {
    /// Fills `into` with the samples of pointer `id`'s message, oldest first: its history when
    /// `history` says so, else its newest sample alone. Nothing when Windows refuses the id: the
    /// pointer is gone, or another process made the message up.
    fn pointer_readings(&self, id: u16, history: bool, into: &mut Readings);
    /// The client area's top left on the screen; `None` when Windows refuses it.
    fn client_origin(&self) -> Option<ScreenPoint>;
    /// Whether the mouse sends pointer messages (`EnableMouseInPointer` was taken).
    fn mouse_is_pointer(&self) -> bool;
    /// Where the cursor was when Windows queued the message being handled (`GetMessagePos`):
    /// Windows' own record, which no process that posts a message sets.
    fn message_position(&self) -> ScreenPoint;
    /// The modifiers held now, for the message being handled (`GetKeyState`).
    fn modifiers(&self) -> Modifiers;
    /// The character `virtual_key` types with nothing held (`keys::base_character`).
    fn base_character(&self, virtual_key: u16) -> Option<char>;
    /// The lines a wheel's notch scrolls, or for a horizontal wheel the characters.
    fn wheel_units(&self, horizontal: bool) -> u32;
}

/// Decodes one input message of the window, whose client knows `told` (none before its first
/// size), at `now_ns`; `None` for a message that is no input, for a pointer Windows refuses to
/// read and when Windows refuses the client area's place. Every flag, position, delta and time of
/// a pointer comes from Windows' own record of it, never from the message, which any process can
/// post. The old wheel messages count only while the mouse is no pointer, and their position is
/// the one Windows kept for the message.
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

/// A wheel's turn with the user's setting, over the client area `told`.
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

/// The pointer message `msg` of `message`'s pointer with its samples, and its flags from the
/// newest sample's record. A pointer that leaves or loses its capture may be gone already, and is
/// then one sample with no type, now, with the message's own flags: its press still ends.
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
