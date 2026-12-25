//! S10, glass bars: S6's card feed, with its spinner, under a top bar, a floating tab bar and a
//! floating button. The feed runs under the bars to the window's edges.

use framebind_core::{
    Align, Dimension, Justify, LayoutStyle, Offsets, Position, Signal, View, signal,
};
use framebind_widgets::{TypeRole, row, text};

use super::super::{Controls, feed};
use super::material::{Material, Tier};
use super::{Pane, capsule, label, whole_window};

/// The top bar's height below the status bar, in dp.
pub(super) const TOP_BAR_DP: f32 = 44.0;
/// The tab bar's height and its room to the window's sides and bottom, in dp (design 8.7).
const TAB_BAR_DP: f32 = 62.0;
const TAB_BAR_SIDE_DP: f32 = 21.0;
const TAB_BAR_BOTTOM_DP: f32 = 26.0;
/// The floating button: a circle, so far above the tab bar that the tab bar's blur does not
/// reach its shadow, and the three surfaces share one backdrop target.
const BUTTON_DP: f32 = 44.0;
const BUTTON_BOTTOM_DP: f32 = 204.0;

/// The feed scrolled by `c.offset`, under the three surfaces, each of `c.material`.
pub(crate) fn page(c: Controls) -> impl View {
    whole_window((
        feed::page(c.offset, true),
        top_bar(c.solid_glass, c.material),
        button(c.solid_glass, c.material),
        tab_bar(c.solid_glass, c.material),
    ))
}

/// A full-width bar behind the status bar, its title under it.
pub(super) fn top_bar(solid: bool, material: Signal<Material>) -> impl View {
    let layout = LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            top: Some(0.0),
            start: Some(0.0),
            end: Some(0.0),
            ..Offsets::default()
        },
        height: Dimension::Dp(TOP_BAR_DP),
        align_items: Align::Center,
        justify: Justify::Center,
        ..LayoutStyle::default()
    };
    Pane {
        behind_status_bar: true,
        material,
        ..regular(layout, [0.0; 4], solid)
    }
    .holding(text("Fixture feed").style(TypeRole::Headline))
}

/// A capsule that floats over the feed's end.
pub(super) fn tab_bar(solid: bool, material: Signal<Material>) -> impl View {
    let (layout, radii) = capsule(
        TAB_BAR_DP,
        Offsets {
            bottom: Some(TAB_BAR_BOTTOM_DP),
            start: Some(TAB_BAR_SIDE_DP),
            end: Some(TAB_BAR_SIDE_DP),
            ..Offsets::default()
        },
    );
    Pane {
        material,
        ..regular(layout, radii, solid)
    }
    .holding(row((label("Home"), label("Cards"), label("Search"))).gap(48.0))
}

/// A round button beside the feed's cards.
pub(super) fn button(solid: bool, material: Signal<Material>) -> impl View {
    let (layout, radii) = capsule(
        BUTTON_DP,
        Offsets {
            bottom: Some(BUTTON_BOTTOM_DP),
            end: Some(TAB_BAR_SIDE_DP),
            ..Offsets::default()
        },
    );
    let layout = LayoutStyle {
        width: Dimension::Dp(BUTTON_DP),
        ..layout
    };
    Pane {
        material,
        ..regular(layout, radii, solid)
    }
    .holding(text("+").style(TypeRole::Headline))
}

/// A bar of the regular glass.
pub(super) fn regular(layout: LayoutStyle, radii: [f32; 4], solid: bool) -> Pane {
    Pane {
        layout,
        behind_status_bar: false,
        radii,
        tier: Tier::Bar,
        material: signal(Material::Regular),
        solid,
    }
}
