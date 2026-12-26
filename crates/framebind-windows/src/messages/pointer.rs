//! The pointer messages (`WM_POINTER*`, which carry the mouse, the pen and touch), the table
//! that gives each pressed pointer an id of the host's range, and the calls each sample makes:
//! one for the press (`HostCore::touch`, `HostCore::cancel_pointer`) and one for the hover
//! (`HostCore::hover`, `HostCore::hover_end`).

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

/// The flags in the high word of `wparam`.
const POINTER_MESSAGE_FLAG_INCONTACT: u16 = 0x0004;
const POINTER_MESSAGE_FLAG_FIRSTBUTTON: u16 = 0x0010;
const POINTER_MESSAGE_FLAG_PRIMARY: u16 = 0x2000;
const POINTER_MESSAGE_FLAG_CANCELED: u16 = 0x8000;

/// `POINTER_INPUT_TYPE`, as `POINTER_INFO.pointerType` gives it.
pub(crate) const PT_TOUCH: i32 = 2;
pub(crate) const PT_PEN: i32 = 3;
pub(crate) const PT_MOUSE: i32 = 4;

/// The most pointers pressed at once: the host's ids are 0 to 31 (`docs/host-contract.md` §5,
/// duty 4).
pub(crate) const MAX_POINTERS: usize = 32;

/// What a pointer message says happened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PointerStep {
    /// Pressed: a contact, or the first button of a mouse.
    Down,
    /// Moved in contact.
    Move,
    /// Moved with no contact.
    Hover,
    /// Lifted.
    Up,
    /// Taken away: the pointer was cancelled or its capture was lost.
    Cancel,
    /// Left the window.
    Leave,
}

/// One decoded pointer message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PointerMessage {
    /// Windows' pointer id: any 16-bit number, not the host's id ([`PointerTable`]).
    pub(crate) id: u16,
    pub(crate) step: PointerStep,
    /// Where it is, or `None` for a lost capture, whose `lparam` is a window handle.
    pub(crate) at: Option<ScreenPoint>,
    /// The first button is down: the left one of a mouse. A touch in contact has it too.
    pub(crate) first_button: bool,
    /// The primary pointer of its kind: for touch the first finger down, while no other is.
    pub(crate) primary: bool,
    /// The mouse's other buttons that are down.
    pub(crate) other_buttons: OtherButtons,
}

/// Whether `msg` is one of the pointer messages, the two wheels' among them: the window answers
/// each itself, since Windows leaves what an app does with only some of them undefined.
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

/// Decodes a pointer wheel message (`WM_POINTERWHEEL`, `WM_POINTERHWHEEL`): the pointer's id and
/// whether the wheel is horizontal. The delta and the position are the pointer's own record's
/// (`POINTER_INFO.InputData`, `ptPixelLocation`), never the message's. `None` for any other.
pub(crate) fn pointer_wheel(msg: u32, wparam: usize) -> Option<(u16, bool)> {
    let horizontal = match msg {
        WM_POINTERWHEEL => false,
        WM_POINTERHWHEEL => true,
        _ => return None,
    };
    Some((low_word(wparam), horizontal))
}

/// Decodes one pointer message; `None` for any other.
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

/// What the message does not carry, from `GetPointerInfo`: one sample of the pointer. A move
/// that stands for several samples (`GetPointerInfoHistory`) is routed once for each, oldest
/// first.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct PointerInput {
    /// `POINTER_INFO.pointerType`; any other number once the pointer is gone.
    pub(crate) pointer_type: i32,
    /// The position in the client area ([`ScreenPoint::in_client`]).
    pub(crate) x_px: f32,
    pub(crate) y_px: f32,
    /// The client area's width and height now (`GetClientRect`).
    pub(crate) client_px: (f32, f32),
    /// The time on the frame clock ([`counter_ns`]).
    pub(crate) time_ns: i64,
}

impl PointerInput {
    /// Whether the position is inside the client area: a captured mouse can be released
    /// outside it.
    pub(crate) fn is_in_client(self) -> bool {
        let (width_px, height_px) = self.client_px;
        (0.0..width_px).contains(&self.x_px) && (0.0..height_px).contains(&self.y_px)
    }
}

/// The calls one sample makes on the host: `press` first, then `hover`. Every route has both,
/// so the hover that follows a press (`docs/host-contract.md` §5) is part of the answer.
#[derive(Clone, Copy, Debug)]
#[must_use = "both calls are the shell's to make"]
pub(crate) struct PointerRoute {
    pub(crate) press: PressCall,
    pub(crate) hover: HoverCall,
}

/// The call for a pressed pointer.
#[derive(Clone, Copy, Debug)]
pub(crate) enum PressCall {
    /// `HostCore::touch`.
    Touch(PointerSample),
    /// `HostCore::cancel_pointer`: this pointer's press ends, and the others go on.
    Cancel { pointer: i32, time_ns: i64 },
    /// No call.
    Nothing,
}

/// The call for a pointer that is not pressed.
#[derive(Clone, Copy, Debug)]
pub(crate) enum HoverCall {
    /// `HostCore::hover`.
    At { x_px: f32, y_px: f32, time_ns: i64 },
    /// `HostCore::hover_end`.
    End,
    /// No call.
    Nothing,
}

impl PointerRoute {
    /// No call: the app has no use for the sample, or it is refused.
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

/// A pressed pointer: Windows' id, and the kind it was pressed with.
#[derive(Clone, Copy, Debug)]
struct Pressed {
    id: u16,
    tool_type: i32,
}

/// The pressed pointers. A pointer's place in the table is its id for the host, from its press
/// to its lift: the lowest place free, since Windows' own ids are not held to the host's 0 to
/// 31. With every place taken, a further pointer's press and its later messages are dropped.
#[derive(Debug, Default)]
pub(crate) struct PointerTable {
    places: [Option<Pressed>; MAX_POINTERS],
}

impl PointerTable {
    pub(crate) fn new() -> PointerTable {
        PointerTable::default()
    }

    /// Forgets every press. The shell calls it whenever it cancels every touch itself
    /// (`HostCore::touch` with `ACTION_CANCEL`), since no lift may come after:
    ///
    /// - the window lost the focus (`WM_KILLFOCUS`, or `WM_ACTIVATE` with `WA_INACTIVE`);
    /// - it was minimised;
    /// - `WM_CANCELMODE` came;
    /// - the session was locked.
    ///
    /// A place left taken makes every later press a further finger's, which the app ignores.
    pub(crate) fn clear(&mut self) {
        self.places = [None; MAX_POINTERS];
    }

    /// The calls one sample of `message`'s pointer makes.
    ///
    /// Only the first button of a mouse presses: another one says nothing to the app, and a
    /// held mouse that loses the first button is lifted. A pointer out of contact whose lift
    /// never came is lifted too. A lift or a cancel of a pointer that is not pressed goes
    /// nowhere, so each press ends once.
    ///
    /// A pressed touch or pen that leaves the window has no lift to come, so its press is
    /// cancelled. A pressed mouse stays pressed, since a drag goes on outside the window; when
    /// its lift is lost, its next sample with no button down ends the press.
    pub(crate) fn route(&mut self, message: PointerMessage, input: PointerInput) -> PointerRoute {
        let mouse_type = tool_type(input.pointer_type) == Some(TOOL_TYPE_MOUSE);
        let place = match (message.step, self.place_of(message.id)) {
            (PointerStep::Down, _) => return self.press(message, input),
            // The first button that goes down while another one is comes as an update.
            (PointerStep::Move, None) if mouse_type && message.first_button => {
                return self.press(message, input);
            }
            // A mouse with only another button down is not pressed: it hovers.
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

    /// A press: the pointer takes its place, or keeps the one a press whose lift was lost left
    /// it. The first pointer down starts a gesture (`ACTION_DOWN`), which ends any left open.
    ///
    /// The primary touch goes down while no other touch is, so a touch still held then lost its
    /// lift: it is forgotten, and `ACTION_DOWN` ends what it left open.
    ///
    /// A touch ends the hover, so nothing stays hovered under a finger.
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

    /// Frees the places of every touch but `id`'s; true when there was one.
    fn forget_touches_but(&mut self, id: u16) -> bool {
        let mut forgot = false;
        for place in &mut self.places {
            let other =
                |pressed: &mut Pressed| pressed.tool_type == TOOL_TYPE_FINGER && pressed.id != id;
            forgot |= place.take_if(other).is_some();
        }
        forgot
    }

    /// Ends the press at `place` with its lift. A mouse then hovers where it was let go, or
    /// hovers nothing when that is outside the client area.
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

    /// Ends the press at `place` as taken away. A mouse or a pen may be outside the window, with
    /// its leave already past, so its hover ends too and starts again with its next move.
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

    /// The sample of the pointer at `place`, with the kind it was pressed with: at its lift the
    /// pointer may be gone, and its type with it.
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

    /// Whether Windows' pointer `id` holds a press.
    pub(crate) fn holds(&self, id: u16) -> bool {
        self.place_of(id).is_some()
    }

    /// Whether a pointer is pressed.
    pub(crate) fn is_pressed(&self) -> bool {
        self.places.iter().any(Option::is_some)
    }

    /// The host's id of the mouse `id` for a button other than the first: the place its first
    /// button holds, else the lowest place free; `None` with every place taken.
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

/// A pointer that is not pressed: a mouse's or a pen's hover. A touch has none.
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

/// The host's tool type of a `POINTER_INPUT_TYPE`; `None` for one that presses nothing in this
/// window (`PT_TOUCHPAD` among them) or that no Windows names.
fn tool_type(pointer_type: i32) -> Option<i32> {
    match pointer_type {
        PT_TOUCH => Some(TOOL_TYPE_FINGER),
        PT_PEN => Some(TOOL_TYPE_STYLUS),
        PT_MOUSE => Some(TOOL_TYPE_MOUSE),
        _ => None,
    }
}

/// `count` ticks of a counter of `frequency` ticks a second in ns
/// (`POINTER_INFO.PerformanceCount` with `QueryPerformanceFrequency`). 0, which the host reads
/// as no time, for a frequency of 0 and for a time past an `i64`.
pub(crate) fn counter_ns(count: u64, frequency: u64) -> i64 {
    const NS_PER_S: u128 = 1_000_000_000;
    (u128::from(count) * NS_PER_S)
        .checked_div(u128::from(frequency))
        .and_then(|ns| i64::try_from(ns).ok())
        .unwrap_or(0)
}
