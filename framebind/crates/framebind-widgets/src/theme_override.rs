//! [`theme_override`].

use framebind_core::{BuildCx, ElementId, Memo, View, inherited, provide};

use crate::look::{LookInput, adjusted_theme_memo, theme_memo};
use crate::theme::Theme;

/// A type of its own, so that no other code can provide it.
struct OverrideTheme(Memo<Theme>);

pub(crate) fn nearest_override() -> Option<Memo<Theme>> {
    inherited::<OverrideTheme>().map(|found| found.0)
}

/// Builds `child` with the theme around it changed by `adjust`, for one widget or for a part of the
/// screen.
///
/// ```
/// use framebind_widgets::{ColorRole, LookInput, Theme, button, row, theme_override};
///
/// /// Filled buttons in the look's danger colours.
/// fn danger_buttons(_: LookInput, base: Theme) -> Theme {
///     let mut themed = base;
///     themed.colors = base
///         .colors
///         .with_role(ColorRole::PrimaryFill, base.colors.danger_fill)
///         .with_role(ColorRole::OnPrimary, base.colors.on_danger);
///     themed
/// }
///
/// let actions = row((button("Keep"), theme_override(danger_buttons, button("Discard"))));
/// # let _ = actions;
/// ```
///
/// `adjust` gets the theme of the nearest override around this one, or else the app's, and the same
/// input as [`Look::with_adjust`](crate::Look::with_adjust). It runs again when the look, dark
/// mode, the density or a display setting changes.
///
/// - Dialogs, lists and [`show_when`](crate::show_when) inside `child` take the theme too. A screen
///   pushed onto a [`navigator`](crate::navigator) and a snackbar take the theme around the
///   navigator and the snackbar host.
/// - `Controls::min_target` stays at 44 dp or more at `Touch` and 24 dp at `Compact`.
/// - Contrast is not checked. Change a fill together with the colour of its label
///   ([`on_accent`](crate::on_accent)).
/// - `adjust` runs after the look, so it has to respect `input.increase_contrast` and
///   `input.reduce_transparency` itself.
pub fn theme_override<V: View>(adjust: fn(LookInput, Theme) -> Theme, child: V) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let theme = adjusted_theme_memo(cx, theme_memo(cx), adjust);
        provide(OverrideTheme(theme), move || child).build(cx)
    }
}
