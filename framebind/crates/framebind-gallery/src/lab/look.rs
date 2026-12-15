//! The Lab page's Look control: a segmented control with a segment for each look, which installs
//! the look and its layout for the whole gallery.

use framebind_core::{Signal, View};
use framebind_widgets::{Look, SOFT, segment, segmented, set_look};

use crate::Layout;

/// The two looks the switch offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LookName {
    Glass,
    Soft,
}

impl LookName {
    /// The segments' order.
    const ALL: [LookName; 2] = [LookName::Glass, LookName::Soft];

    fn label(self) -> &'static str {
        match self {
            LookName::Glass => "Glass",
            LookName::Soft => "Soft",
        }
    }

    /// The layout that goes with the look.
    fn layout(self) -> Layout {
        match self {
            LookName::Glass => Layout::Glass,
            LookName::Soft => Layout::Soft,
        }
    }

    /// The look that goes with `layout`.
    fn of(layout: Layout) -> LookName {
        match layout {
            Layout::Glass => LookName::Glass,
            Layout::Soft => LookName::Soft,
        }
    }
}

/// The looks the control offers. `Copy`; UI thread only.
///
/// The gallery owns it, so the choice outlives the Lab page: it is the gallery's layout, which
/// the page opened again shows.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LookSwitch {
    /// What the "Glass" segment installs: the look the gallery was given for it.
    glass: Look,
    /// The gallery's layout: the control's choice, which a tap writes.
    layout: Signal<Layout>,
}

impl LookSwitch {
    /// A control whose "Glass" segment installs `glass` and whose "Soft" segment installs
    /// [`SOFT`], each with its layout written to `layout`.
    pub(crate) fn new(glass: Look, layout: Signal<Layout>) -> LookSwitch {
        LookSwitch { glass, layout }
    }

    fn look(self, name: LookName) -> Look {
        match name {
            LookName::Glass => self.glass,
            LookName::Soft => SOFT,
        }
    }

    /// The place of the chosen look in [`LookName::ALL`], tracked: the gallery's layout.
    fn selected(self) -> usize {
        let now = LookName::of(self.layout.get());
        LookName::ALL.iter().position(|n| *n == now).unwrap_or(0)
    }

    /// Installs the look of the `index`th segment and its layout; an index past the end changes
    /// nothing. [`set_look`] reruns what reads the theme and rebuilds nothing; the layout
    /// builds each page again once.
    fn choose(self, index: usize) {
        let Some(&name) = LookName::ALL.get(index) else {
            return;
        };
        self.layout.set(name.layout());
        set_look(self.look(name));
    }
}

/// The control: a segment for each look, named "Look".
pub(super) fn control(looks: LookSwitch) -> impl View {
    segmented(LookName::ALL.map(|name| segment(name.label())))
        .selected(move || looks.selected())
        .on_change(move |index| looks.choose(index))
        .label("Look")
}
