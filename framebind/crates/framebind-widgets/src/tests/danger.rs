//! `ButtonVariant::Danger` draws the four danger roles of the installed look: the fill, a line in
//! the pressed colour, the label, and the pressed fill. The tests install a look whose danger
//! roles differ from every other role and from each other, so a button that reads another role
//! draws a colour no test expects.

use framebind_core::testing;
use framebind_core::{App, Density, PointerEvent, PointerPhase, Rgba};
use framebind_render::instances::QuadInstance;

use super::{MS, app_at, glyph_colors_at, premul};
use crate::{
    ButtonVariant, ColorRole, Look, LookInput, SOFT, Theme, button, column, default_theme, set_look,
};

const FILL: Rgba = Rgba(201, 11, 22, 255);
const HOVER: Rgba = Rgba(202, 12, 23, 255);
const PRESSED: Rgba = Rgba(203, 13, 24, 255);
const LABEL: Rgba = Rgba(204, 14, 25, 255);

fn danger_theme(input: LookInput) -> Theme {
    let base = default_theme(input.dark);
    let colors = base
        .colors
        .with_role(ColorRole::DangerFill, FILL)
        .with_role(ColorRole::DangerHover, HOVER)
        .with_role(ColorRole::DangerPressed, PRESSED)
        .with_role(ColorRole::OnDanger, LABEL);
    let mut controls = base.controls;
    controls.border_width = 1.25;
    Theme::new(colors, base.type_scale, base.space, base.radius).with_controls(controls)
}

fn danger_app(look: Look) -> App {
    let mut app = app_at(400, 1.0, || {
        column((
            button("Delete")
                .variant(ButtonVariant::Danger)
                .on_tap(|| {}),
            button("Save").on_tap(|| {}),
        ))
    });
    app.update(move || set_look(look));
    app
}

fn quads(app: &mut App) -> Vec<QuadInstance> {
    app.repaint_all();
    let frame = app.frame(2_000 * MS).expect("drawn");
    testing::instances(&frame.scene).quads
}

fn on_fill(quads: &[QuadInstance], fill: Rgba) -> Vec<QuadInstance> {
    quads
        .iter()
        .filter(|q| q.fill == premul(fill))
        .copied()
        .collect()
}

#[test]
fn danger_button_uses_the_danger_roles() {
    let mut app = danger_app(Look::new(danger_theme));
    let rest = quads(&mut app);
    let danger = on_fill(&rest, FILL);
    assert_eq!(danger.len(), 1, "one quad on the danger fill");
    assert_eq!(
        danger[0].border,
        premul(PRESSED),
        "a line in the pressed role"
    );
    assert_eq!(
        danger[0].border_width, 1.25,
        "as wide as the control border"
    );
    let primary = default_theme(false).colors.primary_fill;
    assert_eq!(
        on_fill(&rest, primary).len(),
        1,
        "the filled button keeps its fill"
    );
    assert!(
        glyph_colors_at(&mut app, 2_100 * MS).contains(&premul(LABEL)),
        "the label reads the danger label role"
    );
    // Pressed, the container is the pressed role.
    let at = danger[0].bounds;
    app.pointer(PointerEvent::touch(
        PointerPhase::Down,
        0,
        at[0] + at[2] / 2.0,
        at[1] + at[3] / 2.0,
        0,
    ));
    let pressed = quads(&mut app);
    assert_eq!(
        on_fill(&pressed, PRESSED).len(),
        1,
        "pressed: the pressed role"
    );
    assert!(
        on_fill(&pressed, FILL).is_empty(),
        "pressed: no resting fill"
    );
}

#[test]
fn danger_button_in_soft_is_red_with_a_white_label() {
    let c = SOFT
        .theme(LookInput::new(false, Density::Touch, false, false, false))
        .colors;
    let mut app = danger_app(SOFT);
    let rest = quads(&mut app);
    let danger = on_fill(&rest, c.danger_fill);
    assert_eq!(danger.len(), 1, "one quad on Soft's danger fill");
    assert_eq!(danger[0].border, premul(c.danger_pressed));
    assert_eq!(danger[0].border_width, 1.0, "Soft's 1 dp control line");
    assert!(glyph_colors_at(&mut app, 2_100 * MS).contains(&premul(Rgba(255, 255, 255, 255))));
}
