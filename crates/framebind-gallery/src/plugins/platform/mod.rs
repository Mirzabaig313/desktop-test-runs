//! The Plugins page's cards for host services: actions, values, a permission, connectivity and the
//! file picker.
//!
//! Only the connectivity card asks for something before a tap. No card shows a path.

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

/// A column built again whenever a signal that `make` reads changes, for a part whose lines come
/// and go.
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
