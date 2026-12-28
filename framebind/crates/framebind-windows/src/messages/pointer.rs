//! The pointer messages (`WM_POINTER*`) of the mouse, the pen and touch, and the presses and hovers
//! they make for the app.

use framebind_host::host::{
    ACTION_DOWN, ACTION_MOVE, ACTION_POINTER_DOWN, ACTION_UP, PointerSample, TOOL_TYPE_FINGER,
    TOOL_TYPE_MOUSE, TOOL_TYPE_STYLUS,
};

use super::buttons::OtherButtons;
use super::{ScreenPoint, high_word, low_word};

pub(crate) const WM_POINTERUPDATE: u32 = 0x0245;
pub(crate) const WM_POINTERDOWN: u32 = 0x0246;
pub(crate) const WM_POINTERUP: u32 = 0x0247;
pub(crate) const WM_POINTERLEAVE: u32 = 0x024A;
pub(crate) const WM_POINTERCAPTURECHANGED: u32 = 0x024C;
pub(crate) const WM_POINTERWHEEL: u32 = 0x024E;
pub(crate) const WM_POINTERHWHEEL: u32 = 0x024F;

/// In the high word of `wparam`.
const POINTER_MESSAGE_FLAG_INCONTACT: u16 = 0x0004;
const POINTER_MESSAGE_FLAG_FIRSTBUTTON: u16 = 0x0010;
const POINTER_MESSAGE_FLAG_PRIMARY: u16 = 0x2000;
const POINTER_MESSAGE_FLAG_CANCELED: u16 = 0x8000;

/// `POINTER_INPUT_TYPE`.
pub(crate) const PT_TOUCH: i32 = 2;
pub(crate) const PT_PEN: i32 = 3;
pub(crate) const PT_MOUSE: i32 = 4;

/// The host's pointer ids are 0 to 31.
pub(crate) const MAX_POINTERS: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PointerStep {
    /// A contact, or the first button of a mouse.
    Down,
    /// Moved in contact.
    Move,
    /// Moved without contact.
    Hover,
    Up,
    /// The pointer was cancelled or its capture lost.
    Cancel,
    /// Left the window.
    Leave,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PointerMessage {
    /// Windows' id, any 16-bit number. [`PointerTable`] gives the host's.
    pub(crate) id: u16,
    pub(crate) step: PointerStep,
    /// `None` for a lost capture, whose `lparam` is a window handle.
    pub(crate) at: Option<ScreenPoint>,
    /// The left button of a mouse, or a touch in contact.
    pub(crate) first_button: bool,
    /// For touch, the first finger down while no other is.
    pub(crate) primary: bool,
    pub(crate) other_buttons: OtherButtons,
}

/// The window answers all of these itself: Windows does not define what happens when an app handles
/// only some of them.
pub(crate) fn is_pointer_message(msg: u32) -> bool {
    matches!(
        msg,
        WM_POINTERUPDATE
            | WM_POINTERDOWN
            | WM_POINTERUP
            | WM_POINTERLEAVE
            | WM_POINTERCAPTURECHANGED
            | WM_POINTERWHEEL
            | WM_POINTERHWHEEL
    )
}

/// The id of a pointer wheel message and whether the wheel is horizontal. The delta and the
/// position are read from the pointer's record, since any process can post the message.
pub(crate) fn pointer_wheel(msg: u32, wparam: usize) -> Option<(u16, bool)> {
    let horizontal = match msg {
        WM_POINTERWHEEL => false,
        WM_POINTERHWHEEL => true,
        _ => return None,
    };
    Some((low_word(wparam), horizontal))
}

/// Decodes a pointer message other than the wheel's.
pub(crate) fn pointer(msg: u32, wparam: usize, lparam: isize) -> Option<PointerMessage> {
    let flags = high_word(wparam);
    let step = match msg {
        WM_POINTERDOWN => PointerStep::Down,
        WM_POINTERUP => PointerStep::Up,
        WM_POINTERUPDATE if flags & POINTER_MESSAGE_FLAG_INCONTACT != 0 => PointerStep::Move,
        WM_POINTERUPDATE => PointerStep::Hover,
        WM_POINTERLEAVE => PointerStep::Leave,
        WM_POINTERCAPTURECHANGED => PointerStep::Cancel,
        _ => return None,
    };
    let canceled = flags & POINTER_MESSAGE_FLAG_CANCELED != 0;
    Some(PointerMessage {
        id: low_word(wparam),
        step: if canceled { PointerStep::Cancel } else { step },
        at: (msg != WM_POINTERCAPTURECHANGED).then(|| ScreenPoint::from_lparam(lparam)),
        first_button: flags & POINTER_MESSAGE_FLAG_FIRSTBUTTON != 0,
        primary: flags & POINTER_MESSAGE_FLAG_PRIMARY != 0,
        other_buttons: OtherButtons::from_flags(flags),
    })
}

/// One sample of a pointer, from `GetPointerInfo` or `GetPointerInfoHistory`.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct PointerInput {
    /// `POINTER_INFO.pointerType`. Any number once the pointer is gone.
    pub(crate) pointer_type: i32,
    /// In the client area.
    pub(crate) x_px: f32,
    pub(crate) y_px: f32,
    /// The client area's width and height.
    pub(crate) client_px: (f32, f32),
    /// On the frame clock, see [`counter_ns`].
    pub(crate) time_ns: i64,
}

impl PointerInput {
    /// A captured mouse can be released outside the client area.
    pub(crate) fn is_in_client(self) -> bool {
        let (width_px, height_px) = self.client_px;
        (0.0..width_px).contains(&self.x_px) && (0.0..height_px).contains(&self.y_px)
    }
}

/// The app calls for one sample: `press` first, then `hover`.
#[derive(Clone, Copy, Debug)]
#[must_use = "both calls are the shell's to make"]
pub(crate) struct PointerRoute {
    pub(crate) press: PressCall,
    pub(crate) hover: HoverCall,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum PressCall {
    /// `HostCore::touch`.
    Touch(PointerSample),
    /// `HostCore::cancel_pointer`. Other presses go on.
    Cancel {
        pointer: i32,
        time_ns: i64,
    },
    Nothing,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum HoverCall {
    /// `HostCore::hover`.
    At {
        x_px: f32,
        y_px: f32,
        time_ns: i64,
    },
    /// `HostCore::hover_end`.
    End,
    Nothing,
}

impl PointerRoute {
    /// The app has no use for the sample.
    const NOTHING: PointerRoute = PointerRoute {
        press: PressCall::Nothing,
        hover: HoverCall::Nothing,
    };

    fn hover(hover: HoverCall) -> PointerRoute {
        PointerRoute {
            hover,
            ..PointerRoute::NOTHING
        }
    }
}

/// The type is kept, because Windows may no longer know it at the lift.
#[derive(Clone, Copy, Debug)]
struct Pressed {
    id: u16,
    tool_type: i32,
}

/// The pressed pointers. The host's id of a pointer is its place here, the lowest one that was free
/// at its press. When all are taken, further pointers are ignored.
#[derive(Debug, Default)]
pub(crate) struct PointerTable {
    places: [Option<Pressed>; MAX_POINTERS],
}

impl PointerTable {
    pub(crate) fn new() -> PointerTable {
        PointerTable::default()
    }

    /// Forgets every press. Called when the shell cancels them all, since their lifts may never
    /// come. A place left taken would turn every later press into that of a further finger, which
    /// the app ignores.
    pub(crate) fn clear(&mut self) {
        self.places = [None; MAX_POINTERS];
    }

    /// The app calls for one sample. Each press ends exactly once, also when Windows never sends
    /// its lift:
    ///
    /// - A pressed mouse that leaves the window stays pressed, since a drag goes on outside. Its
    ///   next sample without the first button ends the press.
    /// - A pressed touch or pen that leaves the window gets no lift, so its press is cancelled.
    /// - A pointer that is out of contact is lifted.
    pub(crate) fn route(&mut self, message: PointerMessage, input: PointerInput) -> PointerRoute {
        let mouse_type = tool_type(input.pointer_type) == Some(TOOL_TYPE_MOUSE);
        let place = match (message.step, self.place_of(message.id)) {
            (PointerStep::Down, _) => return self.press(message, input),
            // The first button went down while another one was: Windows sends an update.
            (PointerStep::Move, None) if mouse_type && message.first_button => {
                return self.press(message, input);
            }
            // A mouse with only another button down hovers.
            (PointerStep::Hover | PointerStep::Move, None) => {
                return PointerRoute::hover(hover(input));
            }
            (PointerStep::Leave, None) => return PointerRoute::hover(HoverCall::End),
            (_, None) => return PointerRoute::NOTHING,
            (_, Some(place)) => place,
        };
        let mouse = self.tool_type_at(place) == Some(TOOL_TYPE_MOUSE);
        match message.step {
            PointerStep::Move if message.first_button || !mouse => PointerRoute {
                press: self.touch(place, ACTION_MOVE, input),
                ..PointerRoute::NOTHING
            },
            PointerStep::Leave if mouse => PointerRoute::NOTHING,
            PointerStep::Leave | PointerStep::Cancel => self.cancel(place, input),
            PointerStep::Down | PointerStep::Move | PointerStep::Hover | PointerStep::Up => {
                self.lift(place, input)
            }
        }
    }

    /// A pointer keeps its place if the lift of its last press was lost.
    ///
    /// The primary touch goes down only while no other touch is, so a touch that is still in the
    /// table lost its lift. It is forgotten, and `ACTION_DOWN` ends what it left open. A touch also
    /// ends the hover, since nothing hovers under a finger.
    fn press(&mut self, message: PointerMessage, input: PointerInput) -> PointerRoute {
        let Some(tool_type) = tool_type(input.pointer_type) else {
            return PointerRoute::NOTHING;
        };
        if tool_type == TOOL_TYPE_MOUSE && !message.first_button {
            return PointerRoute::NOTHING;
        }
        let touch = tool_type == TOOL_TYPE_FINGER;
        let lifts_lost = touch && message.primary && self.forget_touches_but(message.id);
        let Some(place) = self
            .place_of(message.id)
            .or_else(|| self.places.iter().position(Option::is_none))
        else {
            return PointerRoute::NOTHING;
        };
        self.places[place] = Some(Pressed {
            id: message.id,
            tool_type,
        });
        let alone = self.places.iter().flatten().count() == 1;
        let action = if alone || lifts_lost {
            ACTION_DOWN
        } else {
            ACTION_POINTER_DOWN
        };
        PointerRoute {
            press: self.touch(place, action, input),
            hover: if touch {
                HoverCall::End
            } else {
                HoverCall::Nothing
            },
        }
    }

    /// True when there was another touch.
    fn forget_touches_but(&mut self, id: u16) -> bool {
        let mut forgot = false;
        for place in &mut self.places {
            let other =
                |pressed: &mut Pressed| pressed.tool_type == TOOL_TYPE_FINGER && pressed.id != id;
            forgot |= place.take_if(other).is_some();
        }
        forgot
    }

    /// Ends the press. A mouse then hovers where it was let go, unless that is outside the client
    /// area.
    fn lift(&mut self, place: usize, input: PointerInput) -> PointerRoute {
        let press = self.touch(place, ACTION_UP, input);
        let mouse = self.tool_type_at(place) == Some(TOOL_TYPE_MOUSE);
        self.places[place] = None;
        let hover = match (mouse, input.is_in_client()) {
            (false, _) => HoverCall::Nothing,
            (true, true) => HoverCall::At {
                x_px: input.x_px,
                y_px: input.y_px,
                time_ns: input.time_ns,
            },
            (true, false) => HoverCall::End,
        };
        PointerRoute { press, hover }
    }

    /// Cancels the press. A mouse or a pen may have left the window already, so its hover ends too.
    fn cancel(&mut self, place: usize, input: PointerInput) -> PointerRoute {
        let hovers = self.tool_type_at(place) != Some(TOOL_TYPE_FINGER);
        self.places[place] = None;
        let Ok(pointer) = i32::try_from(place) else {
            return PointerRoute::NOTHING;
        };
        PointerRoute {
            press: PressCall::Cancel {
                pointer,
                time_ns: input.time_ns,
            },
            hover: if hovers {
                HoverCall::End
            } else {
                HoverCall::Nothing
            },
        }
    }

    fn touch(&self, place: usize, action: i32, input: PointerInput) -> PressCall {
        let (Some(tool_type), Ok(id)) = (self.tool_type_at(place), i32::try_from(place)) else {
            return PressCall::Nothing;
        };
        PressCall::Touch(PointerSample::new(
            action,
            id,
            tool_type,
            input.x_px,
            input.y_px,
            input.time_ns,
        ))
    }

    /// Whether the pointer with Windows' id `id` is pressed.
    pub(crate) fn holds(&self, id: u16) -> bool {
        self.place_of(id).is_some()
    }

    pub(crate) fn is_pressed(&self) -> bool {
        self.places.iter().any(Option::is_some)
    }

    /// The host's id for another button of the mouse `id`: the place of its first button, or the
    /// lowest free one.
    pub(crate) fn mouse_pointer(&self, id: u16) -> Option<i32> {
        let place = self
            .place_of(id)
            .or_else(|| self.places.iter().position(Option::is_none))?;
        i32::try_from(place).ok()
    }

    fn place_of(&self, id: u16) -> Option<usize> {
        self.places
            .iter()
            .position(|place| place.is_some_and(|pressed| pressed.id == id))
    }

    fn tool_type_at(&self, place: usize) -> Option<i32> {
        self.places[place].map(|pressed| pressed.tool_type)
    }
}

/// A touch has no hover.
fn hover(input: PointerInput) -> HoverCall {
    match tool_type(input.pointer_type) {
        Some(TOOL_TYPE_MOUSE | TOOL_TYPE_STYLUS) => HoverCall::At {
            x_px: input.x_px,
            y_px: input.y_px,
            time_ns: input.time_ns,
        },
        _ => HoverCall::Nothing,
    }
}

/// `None` for a type that presses nothing here, such as a touchpad.
fn tool_type(pointer_type: i32) -> Option<i32> {
    match pointer_type {
        PT_TOUCH => Some(TOOL_TYPE_FINGER),
        PT_PEN => Some(TOOL_TYPE_STYLUS),
        PT_MOUSE => Some(TOOL_TYPE_MOUSE),
        _ => None,
    }
}

/// Converts ticks of the performance counter to ns. 0 for a `frequency` of 0 and on overflow, which
/// the host reads as no time.
pub(crate) fn counter_ns(count: u64, frequency: u64) -> i64 {
    const NS_PER_S: u128 = 1_000_000_000;
    (u128::from(count) * NS_PER_S)
        .checked_div(u128::from(frequency))
        .and_then(|ns| i64::try_from(ns).ok())
        .unwrap_or(0)
}
