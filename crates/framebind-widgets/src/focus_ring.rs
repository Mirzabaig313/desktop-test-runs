//! The focus ring a look sets, on the visual of a widget that takes the keyboard focus.

use framebind_core::{Rgba, Visual};

use crate::theme::Theme;

/// `visual` with the look's focus ring: `Focus`, at the width and the offset of its controls, and,
/// where the look wants a gap, a gap in `surface`, the colour the widget sits on.
pub(crate) fn focus_ring(visual: Visual, theme: &Theme, surface: Rgba) -> Visual {
    let controls = theme.controls;
    visual
        .focus_ring(theme.colors.focus)
        .focus_ring_width(controls.focus_ring_width)
        .focus_ring_offset(controls.focus_ring_offset)
        .focus_ring_gap(controls.focus_ring_gap.then_some(surface))
}

/// `visual` with the look's focus ring against the widget's own edge, with no offset and so no gap:
/// for a row that has its neighbours right above and below it.
pub(crate) fn hugging_focus_ring(visual: Visual, theme: &Theme) -> Visual {
    visual
        .focus_ring(theme.colors.focus)
        .focus_ring_width(theme.controls.focus_ring_width)
        .focus_ring_offset(0.0)
}
