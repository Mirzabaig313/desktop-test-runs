//! The look's focus ring, for widgets that take the keyboard focus.

use framebind_core::{Rgba, Visual};

use crate::theme::Theme;

/// `surface` is the colour the widget stands on. It fills the gap of a look that wants one.
pub(crate) fn focus_ring(visual: Visual, theme: &Theme, surface: Rgba) -> Visual {
    let controls = theme.controls;
    visual
        .focus_ring(theme.colors.focus)
        .focus_ring_width(controls.focus_ring_width)
        .focus_ring_offset(controls.focus_ring_offset)
        .focus_ring_gap(controls.focus_ring_gap.then_some(surface))
}

/// A ring against the widget's own edge, for rows with neighbours right above and below.
pub(crate) fn hugging_focus_ring(visual: Visual, theme: &Theme) -> Visual {
    visual
        .focus_ring(theme.colors.focus)
        .focus_ring_width(theme.controls.focus_ring_width)
        .focus_ring_offset(0.0)
}
