//! The Lab page's Look control, which installs a look and its layout for the whole gallery.
//!
//! The Plugins page's "Use system accent" switch shares this state, so the accent stays when
//! another look is installed.

use framebind_core::{Signal, SystemAccent, View, signal};
use framebind_widgets::{Look, SOFT, segment, segmented, set_look};

use crate::Layout;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LookName {
    Glass,
    Soft,
}

impl LookName {
    const ALL: [LookName; 2] = [LookName::Glass, LookName::Soft];

    fn label(self) -> &'static str {
        match self {
            LookName::Glass => "Glass",
            LookName::Soft => "Soft",
        }
    }

    fn layout(self) -> Layout {
        match self {
            LookName::Glass => Layout::Glass,
            LookName::Soft => Layout::Soft,
        }
    }

    fn of(layout: Layout) -> LookName {
        match layout {
            Layout::Glass => LookName::Glass,
            Layout::Soft => LookName::Soft,
        }
    }
}

/// The looks the control offers. The gallery owns it, so the choice outlives the Lab page. UI
/// thread only.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LookSwitch {
    /// What "Glass" installs. "Soft" installs [`SOFT`].
    glass: Look,
    layout: Signal<Layout>,
    /// The platform's accent. It is followed only while the Plugins page is shown.
    accent: Signal<Option<SystemAccent>>,
    /// The state of the "Use system accent" switch, which can be on where the platform has no
    /// accent.
    use_accent: Signal<bool>,
}

impl LookSwitch {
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

    fn selected(self) -> usize {
        let now = LookName::of(self.layout.get());
        LookName::ALL.iter().position(|n| *n == now).unwrap_or(0)
    }

    /// Installs the look of the segment at `index` and its layout. The look only repaints; the
    /// layout builds each page again.
    fn choose(self, index: usize) {
        let Some(&name) = LookName::ALL.get(index) else {
            return;
        };
        self.layout.set(name.layout());
        self.install(name);
    }

    #[cfg(test)]
    pub(crate) fn choose_at(self, index: usize) {
        self.choose(index);
    }

    /// Installs the look of `name`, with the system accent if that is on and there is one.
    fn install(self, name: LookName) {
        let look = self.look(name);
        set_look(match self.accent.get_untracked() {
            Some(accent) if self.use_accent.get_untracked() => look.with_accent(accent.into()),
            _ => look,
        });
    }

    pub(crate) fn uses_system_accent(self) -> bool {
        self.use_accent.get()
    }

    /// Turns the system accent on or off and installs the look again.
    pub(crate) fn use_system_accent(self, on: bool, accent: Option<SystemAccent>) {
        self.use_accent.set(on);
        self.accent.set(accent);
        self.install(LookName::of(self.layout.get_untracked()));
    }

    /// Takes over a changed accent. The look is installed again only while the switch is on.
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

pub(super) fn control(looks: LookSwitch) -> impl View {
    segmented(LookName::ALL.map(|name| segment(name.label())))
        .selected(move || looks.selected())
        .on_change(move |index| looks.choose(index))
        .label("Look")
}
