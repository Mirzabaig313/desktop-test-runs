//! The Plugins page's Platform cards, one for each platform basic, the gallery's half of the
//! comparison against the Compose twin's Platform page (`--es open platform`), with the same
//! fixed texts:
//!
//! - **Platform actions** (`actions`): Open link, Share text, the eight haptics and Open app
//!   settings, each one host request;
//! - **Platform values** (`values`): the locale, the lifecycle, the app's folders, its version,
//!   the device and the platform's accent, with the "Use system accent" switch that gives the
//!   gallery's look that accent;
//! - **Permission** (`permission`): the demo plugin's notification access, read and asked, with
//!   Open app settings while it is blocked;
//! - **Connectivity** (`connectivity`): the connectivity plugin's state, followed live;
//! - **File** (`file`): one file picked with the file picker plugin, shown by its name, type,
//!   size and byte sum.
//!
//! No card sends anything before a tap but the connectivity card, which asks for the state and
//! listens while the page is shown. No line shows a path, and nothing is logged.

mod actions;
mod connectivity;
mod file;
mod permission;
mod values;

pub(crate) use actions::actions_card;
pub(crate) use connectivity::connectivity_card;
#[cfg(test)]
pub(crate) use file::add_to_sum;
pub(crate) use file::file_card;
pub(crate) use permission::permission_card;
pub(crate) use values::values_card;

use framebind_core::{BuildCx, Direction, ElementId, LayoutStyle, View};
use framebind_widgets::SPACE;

/// A column whose content `make` gives (none for `None`), built again whenever a signal `make`
/// reads changes: for a card part whose lines differ in number from one state to another.
pub(super) fn rebuilt(mut make: impl FnMut() -> Option<Box<dyn View>> + 'static) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let e = cx.element();
        cx.bind_layout(e, || LayoutStyle {
            direction: Direction::Column,
            gap: SPACE.s,
            ..LayoutStyle::default()
        });
        cx.bind_children(e, move |cx| {
            make().into_iter().map(|v| v.build(cx)).collect()
        });
        e
    }
}
