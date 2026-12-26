//! [`theme_override`]: one widget, or a part of the screen, under a theme of its own.

use framebind_core::{BuildCx, ElementId, Memo, View, inherited, provide};

use crate::look::{LookInput, adjusted_theme_memo, theme_memo};
use crate::theme::Theme;

/// The theme an override gives the views inside it. A type of this module's own, so that no
/// other code provides it or finds it.
struct OverrideTheme(Memo<Theme>);

/// The theme of the nearest [`theme_override`] around the code running now, if there is one.
pub(crate) fn nearest_override() -> Option<Memo<Theme>> {
    inherited::<OverrideTheme>().map(|found| found.0)
}

/// `child` under the theme around it passed through `adjust`: every widget in `child`, however
/// deep, draws with that theme, and nothing outside it does. Wrap one widget to theme it alone,
/// or a part of the screen to theme all of it.
///
/// ```
/// use framebind_widgets::{ColorRole, LookInput, Theme, button, row, theme_override};
///
/// /// Filled buttons in the look's danger fill, with the label colour that goes on it.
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
/// - **What `adjust` gets.** The theme of the nearest override around this one, else the app's,
///   and the input [`Look::with_adjust`](crate::Look::with_adjust)'s function gets: the app's
///   values, with the installed look's accent. So nested overrides apply from the outside in, the
///   innermost last, and one adjust function serves a look and an override alike. A plain
///   function, not a closure, as for a look.
/// - **It follows the app.** A change of the installed look ([`set_look`](crate::set_look)),
///   dark mode, the density or the display settings reaches the subtree's theme and repaints it
///   with no rebuild, as it does the app's.
/// - **The touch target's floor holds.** A `Controls::min_target` that `adjust` sets under the
///   density's floor (44 dp at `Touch`, 24 dp at `Compact`), or that is not finite, becomes the
///   floor, as for a look.
/// - **Where a view looks from.** A view finds the override it was built in (through
///   [`provide`]): what [`show_when`](crate::show_when) or a list builds later inside it, and a
///   [`dialog`](crate::dialog) built inside it, take its theme. A screen pushed onto a
///   [`navigator`](crate::navigator) takes the theme where the navigator was built, and a
///   snackbar's the theme where its host was built, whichever button showed them.
/// - **`child` can be a ready view.** A widget reads its theme while it builds, with a
///   [`BuildCx`], and the child is built inside the override.
/// - **Not checked: contrast and the display settings.** The framework checks no colour pair that
///   `adjust` sets: a fill needs the label colour that goes on it (`OnPrimary` with `PrimaryFill`,
///   as above), and its contrast is the app's to check ([`on_accent`](crate::on_accent) gives the
///   label that reads on a fill).
///   Honouring `input.increase_contrast` and `input.reduce_transparency` is `adjust`'s job too: it
///   runs after the look's function, so an `adjust` that sets a glass material brings back the
///   glass a look removed under Reduce Transparency.
///
/// It adds a scope and a memo, and no element. A read of the theme allocates nothing.
pub fn theme_override<V: View>(adjust: fn(LookInput, Theme) -> Theme, child: V) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let theme = adjusted_theme_memo(cx, theme_memo(cx), adjust);
        provide(OverrideTheme(theme), move || child).build(cx)
    }
}
