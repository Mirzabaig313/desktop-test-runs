//! The roles the gallery's Illustrations card draws its layers in (`Icon`, `OnSurfaceMuted` and
//! `Primary`, in `framebind-gallery/src/images/cards.rs`) read on a card in the Glass look: each
//! reaches 3:1 against the card's surface, light and dark, at both densities. The gallery's own
//! test of that card runs in the default look, as the gallery cannot install this one.

use framebind_core::Density;
use framebind_look_glass::GLASS;
use framebind_render::color::to_linear_premul;
use framebind_widgets::{ColorRole, LookInput, Material, MaterialRole, contrast_ratio_linear};

/// The roles the gallery's Illustrations card uses for its layers.
const ROLES: [ColorRole; 3] = [
    ColorRole::Icon,
    ColorRole::OnSurfaceMuted,
    ColorRole::Primary,
];

/// The least contrast of a layer on its card (WCAG 1.4.11, non-text contrast).
const MIN_LAYER_CONTRAST: f32 = 3.0;

/// `top`, linear and premultiplied, laid over the opaque `base`, as the renderer blends it.
fn over(top: [f32; 4], base: [f32; 4]) -> [f32; 4] {
    let keep = 1.0 - top[3];
    [
        top[0] + base[0] * keep,
        top[1] + base[1] * keep,
        top[2] + base[2] * keep,
        1.0,
    ]
}

#[test]
fn illustration_roles_read_on_a_glass_card() {
    let mut failures = Vec::new();
    for dark in [false, true] {
        for density in [Density::Touch, Density::Compact] {
            let theme = GLASS.theme(LookInput::new(dark, density, false, false, false));
            // The card is drawn in the surface colour: what the layers are measured against.
            assert_eq!(
                theme.materials.get(MaterialRole::Card),
                Material::Solid(ColorRole::Surface),
                "dark {dark} {density:?}: the card is the plain surface"
            );
            let card = to_linear_premul(theme.colors.surface);
            for role in ROLES {
                let layer = over(to_linear_premul(theme.colors.get(role)), card);
                let ratio = contrast_ratio_linear(layer, card);
                if ratio < MIN_LAYER_CONTRAST {
                    failures.push(format!("dark {dark} {density:?} {role:?}: {ratio:.2}"));
                }
            }
        }
    }
    assert!(failures.is_empty(), "under 3:1 on the card: {failures:?}");
}
