//! The Lab page's Look control: a segmented control with a segment for each look, which installs
//! the look and its layout for the whole gallery. The Plugins page's "Use system accent" switch
//! gives the installed look the platform's accent through the same state, so the control keeps
//! the accent when it installs another look.

use framebind_core::{Signal, SystemAccent, View, signal};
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
    /// The platform's accent the installed look takes, `None` for the look's own: written by the
    /// Plugins page's "Use system accent" switch, and kept up with the system's accent only
    /// while that page is shown (its values card follows `Env::system_accent`); a change made
    /// while another page shows reaches the look when the Plugins page shows again.
    accent: Signal<Option<SystemAccent>>,
    /// Whether the "Use system accent" switch is on. It can be on with no accent to take, where
    /// the platform has none.
    use_accent: Signal<bool>,
}

impl LookSwitch {
    /// A control whose "Glass" segment installs `glass` and whose "Soft" segment installs
    /// [`SOFT`], each with its layout written to `layout`.
    pub(crate) fn new(glass: Look, layout: Signal<Layout>) -> LookSwitch {
        LookSwitch {
            glass,
            layout,
            accent: signal(None),
            use_accent: signal(false),
        }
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
        self.install(name);
    }

    /// [`choose`](Self::choose) for the tests outside this file: `index` is the segment's place,
    /// Glass first.
    #[cfg(test)]
    pub(crate) fn choose_at(self, index: usize) {
        self.choose(index);
    }

    /// Installs the look of `name`, with the system accent when the switch is on and the
    /// platform has one.
    fn install(self, name: LookName) {
        let look = self.look(name);
        set_look(match self.accent.get_untracked() {
            Some(accent) if self.use_accent.get_untracked() => look.with_accent(accent.into()),
            _ => look,
        });
    }

    /// Whether the "Use system accent" switch is on, tracked.
    pub(crate) fn uses_system_accent(self) -> bool {
        self.use_accent.get()
    }

    /// Turns the "Use system accent" switch to `on`, with `accent` as the platform's accent
    /// now, and installs the gallery's look again with it or without it.
    pub(crate) fn use_system_accent(self, on: bool, accent: Option<SystemAccent>) {
        self.use_accent.set(on);
        self.accent.set(accent);
        self.install(LookName::of(self.layout.get_untracked()));
    }

    /// Follows a change of the platform's accent: the look is installed again only while the
    /// switch is on.
    pub(crate) fn follow_system_accent(self, accent: Option<SystemAccent>) {
        if self.accent.get_untracked() == accent {
            return;
        }
        self.accent.set(accent);
        if self.use_accent.get_untracked() {
            self.install(LookName::of(self.layout.get_untracked()));
        }
    }
}

/// The control: a segment for each look, named "Look".
pub(super) fn control(looks: LookSwitch) -> impl View {
    segmented(LookName::ALL.map(|name| segment(name.label())))
        .selected(move || looks.selected())
        .on_change(move |index| looks.choose(index))
        .label("Look")
}
