//! The widgets read the installed look's levels, tonal fill, field border, sheet material and
//! separator width. The test look's tokens are all distinct, so a widget that keeps a constant
//! draws a value no test expects.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::testing;
use framebind_core::{
    Align, App, EditBuffer, Key, KeyEvent, PointerEvent, PointerPhase, Rgba, ShadowStyle, signal,
};
use framebind_render::testing::InstanceData;

use super::dialog::dialog_app;
use super::snackbar::snackbar_app;
use super::{MS, NONE, app_at, button_node, premul};
use crate::controls::TOUCH_CONTROLS;
use crate::{
    ButtonVariant, ColorRole, Level, Levels, Look, LookInput, Material, Materials, Radius, SOFT,
    SPACE, SwipeEdge, Theme, button, card, column, default_theme, divider, icon_button, icons,
    set_look, show_snackbar, swipe_row, text, text_field,
};

const HOVER: Rgba = Rgba(10, 20, 30, 255);
const FIELD_BORDER: Rgba = Rgba(15, 25, 35, 255);
const FOCUS: Rgba = Rgba(40, 50, 60, 255);
const OUTLINE: Rgba = Rgba(45, 55, 65, 255);
const DANGER: Rgba = Rgba(70, 80, 90, 255);
pub(super) const PRIMARY: Rgba = Rgba(100, 110, 120, 255);
const FILL: Rgba = Rgba(130, 140, 150, 255);
const SEPARATOR: Rgba = Rgba(160, 170, 180, 255);
pub(super) const MUTED: Rgba = Rgba(190, 200, 210, 255);
const PRESSED: Rgba = Rgba(220, 230, 240, 255);

const CARD_SHADOW: ShadowStyle = ShadowStyle::new(3.0, 8.0, Rgba(1, 2, 3, 200));
const RAISED_SHADOW: ShadowStyle = ShadowStyle::new(4.0, 9.0, Rgba(4, 5, 6, 201));
const SNACKBAR_SHADOW: ShadowStyle = ShadowStyle::new(5.0, 10.0, Rgba(7, 8, 9, 202));
pub(super) const OVERLAY_SHADOW: ShadowStyle = ShadowStyle::new(6.0, 11.0, Rgba(11, 12, 13, 203));

/// A look in which no two of these tokens are equal and none equals the default look's.
fn probe_theme(input: LookInput) -> Theme {
    let base = default_theme(input.dark);
    let colors = base
        .colors
        .with_role(ColorRole::Hover, HOVER)
        .with_role(ColorRole::FieldBorder, FIELD_BORDER)
        .with_role(ColorRole::Focus, FOCUS)
        .with_role(ColorRole::Outline, OUTLINE)
        .with_role(ColorRole::Danger, DANGER)
        .with_role(ColorRole::Primary, PRIMARY)
        .with_role(ColorRole::Fill, FILL)
        .with_role(ColorRole::Separator, SEPARATOR)
        .with_role(ColorRole::OnSurfaceMuted, MUTED)
        .with_role(ColorRole::PrimaryPressed, PRESSED);
    let mut controls = TOUCH_CONTROLS.with_tonal_fill(ColorRole::PrimaryPressed);
    controls.border_width = 1.25;
    controls.separator_width = 1.75;
    let levels = Levels::new(
        Level::new(7.0)
            .with_line(3.0, ColorRole::Hover)
            .with_shadow(CARD_SHADOW),
        Level::new(6.0)
            .with_line(2.0, ColorRole::Focus)
            .with_shadow(RAISED_SHADOW),
        Level::new(9.0)
            .with_line(1.5, ColorRole::Danger)
            .with_shadow(SNACKBAR_SHADOW),
        Level::new(11.0)
            .with_line(2.5, ColorRole::Primary)
            .with_shadow(OVERLAY_SHADOW),
    );
    let solid = |role| Material::Solid(role);
    let materials = Materials::new(
        solid(ColorRole::Surface),
        solid(ColorRole::Surface),
        solid(ColorRole::OnSurfaceMuted),
        solid(ColorRole::Separator),
    );
    Theme::new(
        colors,
        base.type_scale,
        SPACE,
        Radius::new(3.0, 13.0, 21.0, 999.0),
    )
    .with_controls(controls)
    .with_materials(materials)
    .with_levels(levels)
}

pub(super) const PROBE: Look = Look::new(probe_theme);

fn draw_with(app: &mut App, look: Look) -> InstanceData {
    app.update(move || set_look(look));
    draw(app)
}

fn draw(app: &mut App) -> InstanceData {
    app.repaint_all();
    let frame = app.frame(2_000 * MS).expect("drawn");
    testing::instances(&frame.scene)
}

/// The one quad with corner radius `radius` px on every corner.
fn quad_with_radius(
    i: &InstanceData,
    radius: f32,
    what: &str,
) -> framebind_render::instances::QuadInstance {
    let found: Vec<_> = i.quads.iter().filter(|q| q.radii == [radius; 4]).collect();
    assert_eq!(found.len(), 1, "{what}: one quad of radius {radius}");
    *found[0]
}

/// Asserts that there is exactly one shadow, of `style` and corner `radius`, `dy` below `quad`.
fn assert_one_shadow(
    i: &InstanceData,
    quad: &framebind_render::instances::QuadInstance,
    style: ShadowStyle,
    radius: f32,
    what: &str,
) {
    assert_eq!(i.shadows.len(), 1, "{what}: one shadow");
    let s = &i.shadows[0];
    assert_eq!(s.color, premul(style.color), "{what}: shadow colour");
    assert_eq!(s.blur, style.blur, "{what}: shadow sigma");
    assert_eq!(s.radius, radius, "{what}: shadow radius");
    assert_eq!(
        s.bounds[1] - quad.bounds[1],
        style.dy,
        "{what}: shadow offset"
    );
}

fn assert_edge(
    q: &framebind_render::instances::QuadInstance,
    fill: Rgba,
    line: (f32, Rgba),
    what: &str,
) {
    assert_eq!(q.fill, premul(fill), "{what}: fill");
    assert_eq!(q.border, premul(line.1), "{what}: line colour");
    assert_eq!(q.border_width, line.0, "{what}: line width");
}

#[test]
fn a_card_draws_the_cards_level_and_material() {
    let mut app = app_at(400, 1.0, || column((card((text(|| "Card".to_owned()),)),)));
    let i = draw_with(&mut app, PROBE);
    let q = quad_with_radius(&i, 7.0, "card");
    assert_edge(&q, SEPARATOR, (3.0, HOVER), "card");
    assert_one_shadow(&i, &q, CARD_SHADOW, 7.0, "card");
}

#[test]
fn a_card_without_a_shadow_level_draws_no_shadow() {
    let mut app = app_at(400, 1.0, || column((card((text(|| "Card".to_owned()),)),)));
    let i = draw_with(&mut app, SOFT);
    assert!(i.shadows.is_empty(), "Soft's cards draw no shadow");
}

#[test]
fn a_swipe_rows_sheet_draws_the_raised_level_and_the_sheet_material() {
    let mut app = app_at(400, 1.0, || {
        column((swipe_row(button(|| "Mail".to_owned()).on_tap(|| {}))
            .on_swipe(SwipeEdge::Start, || {})
            .button_label(SwipeEdge::Start, || "Archive".to_owned()),))
    });
    app.update(|| set_look(PROBE));
    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    let _ = button_node(&mut app, "Mail");
    assert!(app.key_event(KeyEvent::new(Key::ContextMenu, NONE)));
    app.frame(16 * MS);
    let i = draw(&mut app);
    let q = quad_with_radius(&i, 6.0, "sheet");
    assert_edge(&q, MUTED, (2.0, FOCUS), "sheet");
    assert_one_shadow(&i, &q, RAISED_SHADOW, 6.0, "sheet");
}

#[test]
fn the_snackbar_draws_its_level_and_keeps_its_inverse_fill() {
    let (mut app, _) = snackbar_app(1.0);
    app.update(|| set_look(PROBE));
    app.update(|| show_snackbar("Saved"));
    app.frame(1_000 * MS);
    let i = draw(&mut app);
    let q = quad_with_radius(&i, 9.0, "snackbar");
    assert_edge(
        &q,
        default_theme(false).colors.on_surface,
        (1.5, DANGER),
        "snackbar",
    );
    assert_one_shadow(&i, &q, SNACKBAR_SHADOW, 9.0, "snackbar");
}

#[test]
fn the_dialog_draws_the_overlay_level_and_the_sheet_material() {
    let (mut app, d) = dialog_app(true, 400);
    app.update(|| set_look(PROBE));
    let open = d.open;
    app.update(move || open.set(true));
    let i = draw(&mut app);
    let q = quad_with_radius(&i, 11.0, "dialog");
    assert_edge(&q, MUTED, (2.5, PRIMARY), "dialog");
    assert_one_shadow(&i, &q, OVERLAY_SHADOW, 11.0, "dialog");
}

/// A tonal fill can have the colour of the page, so the border is what shows the button.
#[test]
fn an_icon_button_has_the_fill_and_the_border_of_its_variant() {
    let quad_of = |variant: ButtonVariant| {
        let mut app = app_at(400, 1.0, move || {
            column((icon_button(icons::PLUS, "Add")
                .variant(variant)
                .on_tap(|| {}),))
            .align(Align::Start)
        });
        let i = draw_with(&mut app, PROBE);
        i.quads.iter().find(|q| q.bounds[2] > 0.0).copied()
    };
    let colors = default_theme(false).colors;
    let tonal = quad_of(ButtonVariant::Tonal).expect("a tonal button has a ground");
    assert_eq!(tonal.fill, premul(PRESSED));
    assert_eq!((tonal.border, tonal.border_width), (premul(OUTLINE), 1.25));
    let danger = quad_of(ButtonVariant::Danger).expect("a danger button has a ground");
    assert_eq!(danger.border, premul(colors.danger_pressed));
    let filled = quad_of(ButtonVariant::Filled).expect("a filled button has a ground");
    assert_eq!(filled.border_width, 0.0);
}

#[test]
fn a_tonal_button_draws_the_tonal_fill_and_the_control_border() {
    let taps = Rc::new(Cell::new(0));
    let t = Rc::clone(&taps);
    let mut app = app_at(400, 1.0, move || {
        column((
            button(|| "Tonal".to_owned())
                .variant(ButtonVariant::Tonal)
                .on_tap(move || t.set(t.get() + 1)),
            button(|| "Filled".to_owned()),
            button(|| "Plain".to_owned()).variant(ButtonVariant::Plain),
        ))
    });
    let i = draw_with(&mut app, PROBE);
    let tonal = i
        .quads
        .iter()
        .filter(|q| q.fill == premul(PRESSED))
        .collect::<Vec<_>>();
    assert_eq!(tonal.len(), 1, "one quad on the tonal fill");
    assert_eq!(
        tonal[0].border,
        premul(OUTLINE),
        "the control border colour"
    );
    assert_eq!(tonal[0].border_width, 1.25, "the control border width");
    let filled = i
        .quads
        .iter()
        .filter(|q| q.fill == premul(default_theme(false).colors.primary_fill))
        .count();
    assert_eq!(filled, 1, "the filled button keeps its container");
    assert!(
        i.quads.iter().filter(|q| q.border_width > 0.0).count() == 1,
        "only the tonal button has a border"
    );
    let at = tonal[0].bounds;
    app.pointer(PointerEvent::touch(
        PointerPhase::Down,
        0,
        at[0] + at[2] / 2.0,
        at[1] + at[3] / 2.0,
        0,
    ));
    let i = draw(&mut app);
    assert!(
        i.quads.iter().any(|q| q.fill == premul(OUTLINE)),
        "pressed: Outline"
    );
}

#[test]
fn a_field_draws_the_field_border_and_the_medium_radius() {
    let mut app = app_at(400, 1.0, || {
        column((text_field(signal(EditBuffer::new("name"))),))
    });
    let i = draw_with(&mut app, PROBE);
    let q = quad_with_radius(&i, 13.0, "field");
    assert_eq!(q.border, premul(FIELD_BORDER), "the field border role");
    assert_eq!(q.border_width, 1.0);
}

#[test]
fn a_divider_draws_the_separator_role_at_the_separator_width() {
    let mut app = app_at(400, 1.0, || column((divider(),)));
    let i = draw_with(&mut app, PROBE);
    // Not `==`: in a release build `premul(SEPARATOR)` is folded at compile time, and its `powf`
    // differs from the run-time one in the last bit.
    let want = premul(SEPARATOR);
    let line = i
        .quads
        .iter()
        .find(|q| q.fill.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-6))
        .expect("a quad in the separator colour");
    assert_eq!(line.bounds[3], 1.75, "as tall as the separator width");
}

#[test]
fn the_default_look_draws_the_levels_of_soft() {
    for dark in [false, true] {
        let t = default_theme(dark);
        assert_eq!(t.levels, Levels::standard(dark), "dark = {dark}");
        let (line, menu, dialog) = if dark {
            (
                ColorRole::Outline,
                ShadowStyle::new(6.0, 10.0, Rgba(0, 0, 0, 128)),
                ShadowStyle::new(20.0, 24.0, Rgba(0, 0, 0, 153)),
            )
        } else {
            (
                ColorRole::Separator,
                ShadowStyle::new(6.0, 10.0, Rgba(9, 9, 11, 26)),
                ShadowStyle::new(20.0, 24.0, Rgba(9, 9, 11, 51)),
            )
        };
        let l = t.levels;
        assert_eq!(
            l.card,
            Level::new(16.0).with_line(1.0, ColorRole::Separator)
        );
        assert_eq!(
            l.raised,
            Level::new(12.0).with_line(1.0, line).with_shadow(menu)
        );
        assert_eq!(l.snackbar, Level::new(12.0).with_shadow(menu));
        assert_eq!(
            l.overlay,
            Level::new(20.0).with_line(1.0, line).with_shadow(dialog)
        );
        assert_ne!(t.colors.field_border, t.colors.outline);
        let tonal = if dark {
            ColorRole::Fill
        } else {
            ColorRole::Surface
        };
        assert_eq!(t.controls.tonal_fill, tonal);
        assert_eq!(t.controls.border_width, 1.0);
    }
}

#[test]
fn a_theme_from_new_has_the_light_levels() {
    let t = Theme::new(
        default_theme(true).colors,
        default_theme(true).type_scale,
        SPACE,
        Radius::new(8.0, 12.0, 16.0, 999.0),
    );
    assert_eq!(t.levels, Levels::standard(false));
}

const ZINC_200: Rgba = Rgba(228, 228, 231, 255);
const ZINC_300: Rgba = Rgba(212, 212, 216, 255);
const ZINC_500: Rgba = Rgba(113, 113, 122, 255);
const ZINC_700: Rgba = Rgba(63, 63, 70, 255);
const ZINC_800: Rgba = Rgba(39, 39, 42, 255);
const ZINC_900: Rgba = Rgba(24, 24, 27, 255);
const WHITE: Rgba = Rgba(255, 255, 255, 255);

/// What Soft draws for a menu, a snackbar and a dialog in one theme.
struct SoftTheme {
    dark: bool,
    sheet: Rgba,
    line: Rgba,
    menu_shadow: ShadowStyle,
    dialog_shadow: ShadowStyle,
}

fn soft_themes() -> [SoftTheme; 2] {
    [
        SoftTheme {
            dark: false,
            sheet: WHITE,
            line: ZINC_200,
            menu_shadow: ShadowStyle::new(6.0, 10.0, Rgba(9, 9, 11, 26)),
            dialog_shadow: ShadowStyle::new(20.0, 24.0, Rgba(9, 9, 11, 51)),
        },
        SoftTheme {
            dark: true,
            sheet: ZINC_800,
            line: ZINC_700,
            menu_shadow: ShadowStyle::new(6.0, 10.0, Rgba(0, 0, 0, 128)),
            dialog_shadow: ShadowStyle::new(20.0, 24.0, Rgba(0, 0, 0, 153)),
        },
    ]
}

fn dark_app(app: &mut App, dark: bool) {
    app.set_system_dark(dark);
}

#[test]
fn soft_card_has_a_hairline_and_no_shadow_in_both_themes() {
    for t in soft_themes() {
        let mut app = app_at(400, 1.0, || column((card((text(|| "Card".to_owned()),)),)));
        dark_app(&mut app, t.dark);
        let i = draw_with(&mut app, SOFT);
        let q = quad_with_radius(&i, 16.0, "card");
        let (surface, line) = if t.dark {
            (ZINC_900, ZINC_800)
        } else {
            (WHITE, ZINC_200)
        };
        assert_edge(&q, surface, (1.0, line), "card");
        assert!(i.shadows.is_empty(), "dark {}: no shadow", t.dark);
    }
}

#[test]
fn soft_menu_and_dialog_draw_their_levels_in_both_themes() {
    for t in soft_themes() {
        let mut app = app_at(400, 1.0, || {
            column((swipe_row(button(|| "Mail".to_owned()).on_tap(|| {}))
                .on_swipe(SwipeEdge::Start, || {})
                .button_label(SwipeEdge::Start, || "Archive".to_owned()),))
        });
        dark_app(&mut app, t.dark);
        app.update(|| set_look(SOFT));
        assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
        assert!(app.key_event(KeyEvent::new(Key::ContextMenu, NONE)));
        app.frame(16 * MS);
        let i = draw(&mut app);
        // The row's own buttons have Soft's 12 dp radius too: the menu is the one in the sheet's
        // fill with a line.
        let menu: Vec<_> = i
            .quads
            .iter()
            .filter(|q| q.radii == [12.0; 4] && q.fill == premul(t.sheet) && q.border_width > 0.0)
            .collect();
        assert_eq!(menu.len(), 1, "dark {}: one menu", t.dark);
        let q = *menu[0];
        assert_edge(&q, t.sheet, (1.0, t.line), "menu");
        assert_one_shadow(&i, &q, t.menu_shadow, 12.0, "menu");

        let (mut app, d) = dialog_app(true, 400);
        dark_app(&mut app, t.dark);
        app.update(|| set_look(SOFT));
        let open = d.open;
        app.update(move || open.set(true));
        let i = draw(&mut app);
        let q = quad_with_radius(&i, 20.0, "dialog");
        assert_edge(&q, t.sheet, (1.0, t.line), "dialog");
        assert_one_shadow(&i, &q, t.dialog_shadow, 20.0, "dialog");
    }
}

#[test]
fn soft_snackbar_keeps_its_inverse_fill_and_takes_the_menu_shadow() {
    for t in soft_themes() {
        let (mut app, _) = snackbar_app(1.0);
        dark_app(&mut app, t.dark);
        app.update(|| set_look(SOFT));
        app.update(|| show_snackbar("Saved"));
        app.frame(1_000 * MS);
        let i = draw(&mut app);
        let q = quad_with_radius(&i, 12.0, "snackbar");
        let inverse = if t.dark {
            Rgba(250, 250, 250, 255)
        } else {
            ZINC_900
        };
        assert_eq!(q.fill, premul(inverse), "dark {}: the inverse fill", t.dark);
        assert_eq!(q.border_width, 0.0, "no line");
        assert_one_shadow(&i, &q, t.menu_shadow, 12.0, "snackbar");
    }
}

#[test]
fn soft_tonal_button_is_white_in_light_and_fill_in_dark_with_a_hairline() {
    for (dark, fill, line) in [(false, WHITE, ZINC_300), (true, ZINC_800, ZINC_700)] {
        let mut app = app_at(400, 1.0, || {
            column((button(|| "Tonal".to_owned()).variant(ButtonVariant::Tonal),))
        });
        dark_app(&mut app, dark);
        let i = draw_with(&mut app, SOFT);
        let tonal: Vec<_> = i.quads.iter().filter(|q| q.border_width > 0.0).collect();
        assert_eq!(tonal.len(), 1, "dark {dark}: one bordered quad");
        assert_edge(tonal[0], fill, (1.0, line), "tonal");
    }
}

#[test]
fn soft_field_border_is_zinc_500_in_both_themes() {
    for dark in [false, true] {
        let mut app = app_at(400, 1.0, || {
            column((text_field(signal(EditBuffer::new("name"))),))
        });
        dark_app(&mut app, dark);
        let i = draw_with(&mut app, SOFT);
        let q = quad_with_radius(&i, 12.0, "field");
        assert_eq!(q.border, premul(ZINC_500), "dark {dark}");
        assert_eq!(q.border_width, 1.0);
    }
}

#[test]
fn soft_divider_is_the_separator_line() {
    for (dark, line) in [(false, ZINC_200), (true, ZINC_800)] {
        let mut app = app_at(400, 1.0, || column((divider(),)));
        dark_app(&mut app, dark);
        let i = draw_with(&mut app, SOFT);
        let found = i.quads.iter().find(|q| q.fill == premul(line));
        assert_eq!(found.expect("the line").bounds[3], 1.0, "dark {dark}");
    }
}
