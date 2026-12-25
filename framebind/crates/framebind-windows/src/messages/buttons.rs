//! A mouse's buttons other than the first, as the flags of a pointer message hold them. Windows
//! sends `WM_POINTERDOWN` for the first button that goes down and `WM_POINTERUP` for the last one
//! that goes up; a button that changes while another is down comes as a `WM_POINTERUPDATE`. So the
//! shell keeps the buttons it told the app of, and each message's flags say which changed.

use framebind_core::PointerButton;

/// The flags in the high word of a pointer message's `wparam`: the second to the fifth button
/// (`POINTER_MESSAGE_FLAG_SECONDBUTTON` to `FIFTHBUTTON`), four bits from bit 5.
const SECOND_BUTTON_SHIFT: u16 = 5;
const OTHER_BUTTON_BITS: u16 = 0xF;

/// The buttons in the order of their bits: the right one, the middle one, and the two thumb
/// buttons (`XBUTTON1`, `XBUTTON2`).
const BUTTONS: [PointerButton; 4] = [
    PointerButton::Secondary,
    PointerButton::Middle,
    PointerButton::Back,
    PointerButton::Forward,
];

/// Which of a mouse's buttons other than the first are down.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct OtherButtons(u8);

impl OtherButtons {
    /// None down.
    pub(crate) const NONE: OtherButtons = OtherButtons(0);

    /// The buttons a pointer message's flags (the high word of its `wparam`) hold down.
    pub(crate) fn from_flags(flags: u16) -> OtherButtons {
        OtherButtons((flags >> SECOND_BUTTON_SHIFT & OTHER_BUTTON_BITS) as u8)
    }

    /// `button` alone; none for a button with no bit (the primary one).
    pub(crate) fn of(button: PointerButton) -> OtherButtons {
        let place = BUTTONS.iter().position(|&known| known == button);
        OtherButtons(place.map_or(0, |place| 1 << place))
    }

    pub(crate) fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Whether every one of `others` is among these.
    pub(crate) fn contains(self, others: OtherButtons) -> bool {
        self.0 & others.0 == others.0
    }

    /// These and `others`.
    pub(crate) fn with(self, others: OtherButtons) -> OtherButtons {
        OtherButtons(self.0 | others.0)
    }

    /// These but `others`.
    pub(crate) fn without(self, others: OtherButtons) -> OtherButtons {
        OtherButtons(self.0 & !others.0)
    }

    /// What changed from `self` to `now`, as each button and whether it went down: the releases
    /// first, then the presses, each in the order of the bits.
    pub(crate) fn changes(
        self,
        now: OtherButtons,
    ) -> impl Iterator<Item = (PointerButton, bool)> + use<> {
        let released = self.0 & !now.0;
        let pressed = now.0 & !self.0;
        let of = |bits: u8, down: bool| {
            BUTTONS
                .into_iter()
                .enumerate()
                .filter(move |&(place, _)| bits >> place & 1 != 0)
                .map(move |(_, button)| (button, down))
        };
        of(released, false).chain(of(pressed, true))
    }
}
