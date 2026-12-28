//! The mouse buttons other than the first. Windows sends `WM_POINTERDOWN` for the first button that
//! goes down and `WM_POINTERUP` for the last that goes up. A change in between comes as a
//! `WM_POINTERUPDATE`, so the flags of each message are compared with the ones before.

use framebind_core::PointerButton;

/// `POINTER_MESSAGE_FLAG_SECONDBUTTON` to `FIFTHBUTTON`: four bits in the high word of `wparam`.
const SECOND_BUTTON_SHIFT: u16 = 5;
const OTHER_BUTTON_BITS: u16 = 0xF;

/// In the order of their bits.
const BUTTONS: [PointerButton; 4] = [
    PointerButton::Secondary,
    PointerButton::Middle,
    PointerButton::Back,
    PointerButton::Forward,
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct OtherButtons(u8);

impl OtherButtons {
    pub(crate) const NONE: OtherButtons = OtherButtons(0);

    /// `flags` is the high word of a pointer message's `wparam`.
    pub(crate) fn from_flags(flags: u16) -> OtherButtons {
        OtherButtons((flags >> SECOND_BUTTON_SHIFT & OTHER_BUTTON_BITS) as u8)
    }

    /// Empty for the primary button.
    pub(crate) fn of(button: PointerButton) -> OtherButtons {
        let place = BUTTONS.iter().position(|&known| known == button);
        OtherButtons(place.map_or(0, |place| 1 << place))
    }

    pub(crate) fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub(crate) fn contains(self, others: OtherButtons) -> bool {
        self.0 & others.0 == others.0
    }

    pub(crate) fn with(self, others: OtherButtons) -> OtherButtons {
        OtherButtons(self.0 | others.0)
    }

    pub(crate) fn without(self, others: OtherButtons) -> OtherButtons {
        OtherButtons(self.0 & !others.0)
    }

    /// Each button that changed, and whether it went down. Releases come first.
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
