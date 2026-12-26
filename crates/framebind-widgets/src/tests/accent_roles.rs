//! The two roles a look may take from the accent: `Controls::tinted_ink` (a tonal button's label, a
//! selected row's check) and `Controls::accent_fill` (a progress bar; a text selection's test is in
//! `fields`).

use framebind_core::testing;
use framebind_test::TestApp;

use super::premul;
use crate::{
    ButtonVariant, ColorRole, LookInput, Theme, button, column, default_theme, icon_button, icons,
    list_row, progress_bar, theme_override,
};

fn recoloured(_: LookInput, theme: Theme) -> Theme {
    let controls = theme
        .controls
        .with_tinted_ink(ColorRole::Danger)
        .with_accent_fill(ColorRole::TileGreen);
    theme.with_controls(controls)
}

/// How many glyphs and icons take each of the colours of `roles`, then how many quads do.
fn counts(app: &TestApp, roles: [ColorRole; 2]) -> [[usize; 2]; 2] {
    let drawn = testing::instances(app.scene());
    let colours = roles.map(|role| premul(default_theme(false).colors.get(role)));
    [
        colours.map(|c| drawn.glyphs.iter().filter(|g| g.color == c).count()),
        colours.map(|c| drawn.quads.iter().filter(|q| q.fill == c).count()),
    ]
}

#[test]
fn a_look_takes_the_accent_from_a_tint_and_from_a_bar() {
    let page = || {
        column((
            button("T").variant(ButtonVariant::Tonal).on_tap(|| {}),
            icon_button(icons::STAR, "Star")
                .variant(ButtonVariant::Tonal)
                .on_tap(|| {}),
            list_row("Row").selected(|| true).on_tap(|| {}),
            button("P").variant(ButtonVariant::Plain).on_tap(|| {}),
            progress_bar(|| Some(0.5)),
        ))
    };
    let roles = [ColorRole::Danger, ColorRole::TileGreen];
    let mut app = TestApp::new(page);
    app.settle();
    let accent = [ColorRole::Primary, ColorRole::TileGreen];
    assert_eq!(
        counts(&app, accent),
        [[4, 0], [1, 0]],
        "the accent by default"
    );
    let mut app = TestApp::new(move || theme_override(recoloured, page()));
    app.settle();
    assert_eq!(counts(&app, roles), [[3, 0], [0, 1]], "the look's roles");
    assert_eq!(counts(&app, accent)[0][0], 1, "the plain label keeps it");
}
