//! The values of the scene set's glass, all of them: what each material is in each theme. A value
//! that a capture of the system's glass replaces is changed here, and one run of the golden file
//! (`UPDATE_SCENE_SET=1`) moves every scene.
//!
//! The glass is the model fitted to Apple's glass on macOS 27.3 at the slider's middle anchor (0.5),
//! the rows the Glass look's `glass_model` holds, in dp; the tints and the fallback are the look
//! design's (`docs/specs/2026-12-08-apple-look-design.md`, section 8.7). The gallery does not
//! depend on the look package, so the scenes hold the numbers themselves.

use framebind_core::{
    GLASS_LARGE_DP, GLASS_SMALL_DP, GlassModel, GlassRim, GlassStyle, Rgba, ShadowStyle,
};

/// What a glass surface of the scenes is made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Material {
    /// The standard glass: blurred, tinted, bent at the rim and lit.
    Regular,
    /// The most see-through: a light blur, so what lies under it can be read.
    Clear,
    /// The blur and the tint of the regular glass, with no lens and no light at the rim.
    Blur,
    /// What the system's Reduce Transparency asks for: a wide blur under a heavy tint.
    ReducedTransparency,
}

/// How thick a surface is drawn: a larger one blurs more and shows less.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tier {
    /// A bar or a floating control.
    Bar,
    /// A sheet.
    Sheet,
}

/// `alpha` (0 to 1) as the byte of a colour.
const fn alpha(alpha: f32) -> u8 {
    (alpha * 255.0 + 0.5) as u8
}

/// `light` or `dark`, as the theme is.
fn of<T>(dark: bool, light: T, dark_value: T) -> T {
    if dark { dark_value } else { light }
}

/// The fill drawn in place of the glass.
pub(crate) fn fallback(dark: bool) -> Rgba {
    of(dark, Rgba(246, 246, 248, 255), Rgba(38, 38, 40, 255))
}

/// The edge line, inside the surface: its width in dp and its colour. The look draws a line outside
/// the edge in its place (`GlassStyle::with_outline`), which the scenes' solid twins, made of an
/// element's own shadow, fill and border, cannot.
fn border(dark: bool) -> (f32, Rgba) {
    (0.5, Rgba(0, 0, 0, alpha(of(dark, 0.07, 0.28))))
}

/// The fitted model's shadow: how far down, its sigma in dp, and black's alpha under a large
/// surface.
fn model_shadow(dark: bool) -> (f32, f32, f32) {
    (6.0, 16.0, of(dark, 0.28, 0.41))
}

/// `style` with the model's shadow ([`model_shadow`]).
fn with_model_shadow(style: GlassStyle, dark: bool) -> GlassStyle {
    let (dy_dp, sigma_dp, alpha_large) = model_shadow(dark);
    style.with_shadow(dy_dp, sigma_dp, alpha_large)
}

/// The shadow `glass` casts under a surface `height` dp tall, its shorter side, as an element's
/// own shadow: what the solid twin of a glass surface casts.
pub(crate) fn solid_shadow(glass: &GlassStyle, height: f32) -> Option<ShadowStyle> {
    let shadow = glass.shadow?;
    let size = (height - GLASS_SMALL_DP) / (GLASS_LARGE_DP - GLASS_SMALL_DP);
    let black = Rgba(0, 0, 0, alpha(shadow.alpha * size.clamp(0.0, 1.0)));
    Some(ShadowStyle::new(shadow.dy_dp, shadow.sigma_dp, black))
}

/// `material` of `tier` in the light or dark theme.
pub(crate) fn style(material: Material, tier: Tier, dark: bool) -> GlassStyle {
    match material {
        Material::Regular => regular(tier, dark),
        Material::Clear => clear(dark),
        Material::Blur => {
            let [small, large] = regular_rows(dark).map(flat);
            regular(tier, dark).with_model(small, large)
        }
        Material::ReducedTransparency => reduced(dark),
    }
}

/// Regular's lens: a band of 0.34 and a curve of 0.22 of the shorter side, at most 40 and 18.5 dp.
const REGULAR_LENS: [(f32, f32); 2] = [(0.34, 40.0), (0.22, 18.5)];
/// Clear's lens: 0.46 and 0.32 of the shorter side, at most 43.5 and 17.5 dp.
const CLEAR_LENS: [(f32, f32); 2] = [(0.46, 43.5), (0.32, 17.5)];

/// Regular's rows at the slider's middle, small then large.
fn regular_rows(dark: bool) -> [GlassModel; 2] {
    if dark {
        let rim = |c: [f32; 4]| GlassRim::new([c[0], c[2]], [c[1], c[3]], 0.5, 3.0, 8.0, 0.1);
        [
            GlassModel::new(
                [0.126, 0.97, -0.373, 1.092],
                [0.5, 0.05],
                16.0,
                0.5,
                REGULAR_LENS,
                rim([38.1, 4.8, 25.6, 10.1]),
            ),
            GlassModel::new(
                [0.117, 0.941, -0.581, 0.919],
                [0.46, 0.27],
                34.0,
                5.3,
                REGULAR_LENS,
                rim([36.4, 0.0, 20.6, 16.9]),
            ),
        ]
    } else {
        let rim = |c: [f32; 4]| GlassRim::new([c[0], c[2]], [c[1], c[3]], 1.0, 6.0, 8.0, 0.1);
        [
            GlassModel::new(
                [0.521, 0.502, -0.032, 0.773],
                [0.06, 0.51],
                16.0,
                0.5,
                REGULAR_LENS,
                rim([10.5, 0.0, 62.3, 0.0]),
            ),
            GlassModel::new(
                [0.529, 0.596, -0.125, 0.759],
                [0.17, 0.4],
                19.0,
                5.3,
                REGULAR_LENS,
                rim([5.5, 0.0, 80.2, 0.0]),
            ),
        ]
    }
}

/// Clear's rows at the slider's middle, small then large: the same in both themes.
fn clear_rows() -> [GlassModel; 2] {
    let model = |c: [f32; 4]| {
        let rim = GlassRim::new([c[0], c[2]], [c[1], c[3]], 0.5, 3.0, 8.0, 0.1);
        GlassModel::new(
            [0.124, 0.962, -0.01, 0.938],
            [0.48, 0.48],
            2.6,
            0.5,
            CLEAR_LENS,
            rim,
        )
        .with_blur_bend(1.0)
    };
    [
        model([23.5, 0.0, 141.5, 40.2]),
        model([21.3, 0.0, 152.0, 36.7]),
    ]
}

/// `model` with no lens and no rim light: Blur's form of Regular.
fn flat(model: GlassModel) -> GlassModel {
    let mut m = model.with_lens((0.0, 0.0), (0.0, 0.0));
    m.rim.line = [0.0; 2];
    m.rim.glow = [0.0; 2];
    m
}

/// The fitted Regular glass with 8.7's tints, which reach no pixel; a sheet's tint is heavier.
fn regular(tier: Tier, dark: bool) -> GlassStyle {
    let bar = tier == Tier::Bar;
    let tint = match (bar, dark) {
        (true, false) => Rgba(255, 255, 255, alpha(0.16)),
        (true, true) => Rgba(40, 40, 44, alpha(0.16)),
        (false, false) => Rgba(255, 255, 255, alpha(0.40)),
        (false, true) => Rgba(30, 30, 32, alpha(0.56)),
    };
    let [small, large] = regular_rows(dark);
    let (width_dp, edge) = border(dark);
    let style = GlassStyle::new(tint, fallback(dark))
        .with_border(width_dp, edge)
        .with_model(small, large);
    with_model_shadow(style, dark)
}

/// The fitted Clear glass, with no shadow and no border; 8.7's tint.
fn clear(dark: bool) -> GlassStyle {
    let tint = of(
        dark,
        Rgba(255, 255, 255, alpha(0.30)),
        Rgba(53, 52, 50, alpha(0.785)),
    );
    let [small, large] = clear_rows();
    GlassStyle::new(tint, fallback(dark)).with_model(small, large)
}

/// Reduce Transparency: Regular's most tinted rows blurred by 34 dp with no sharp read, under a
/// nearly opaque tint.
fn reduced(dark: bool) -> GlassStyle {
    let tint = of(
        dark,
        Rgba(255, 255, 255, alpha(0.80)),
        Rgba(30, 30, 32, alpha(0.85)),
    );
    let rows = if dark {
        let rim = |c: [f32; 4]| GlassRim::new([c[0], c[2]], [c[1], c[3]], 0.5, 3.0, 8.0, 0.1);
        [
            GlassModel::new(
                [0.121, 0.528, -0.225, 0.494],
                [0.0; 2],
                34.0,
                0.5,
                REGULAR_LENS,
                rim([65.7, 0.0, 0.0, 12.6]),
            ),
            GlassModel::new(
                [0.127, 0.467, -0.26, 0.502],
                [0.0; 2],
                34.0,
                5.3,
                REGULAR_LENS,
                rim([52.7, 0.0, 8.9, 9.4]),
            ),
        ]
    } else {
        let rim = |c: [f32; 4]| GlassRim::new([c[0], c[2]], [c[1], c[3]], 1.0, 6.0, 8.0, 0.1);
        [
            GlassModel::new(
                [0.698, 0.322, -0.027, 0.465],
                [0.0; 2],
                34.0,
                0.5,
                REGULAR_LENS,
                rim([8.6, 0.0, 77.6, 0.0]),
            ),
            GlassModel::new(
                [0.722, 0.346, -0.07, 0.556],
                [0.0; 2],
                34.0,
                5.3,
                REGULAR_LENS,
                rim([4.2, 0.0, 101.3, 0.0]),
            ),
        ]
    };
    let (width_dp, edge) = border(dark);
    let style = GlassStyle::new(tint, fallback(dark))
        .with_border(width_dp, edge)
        .with_model(rows[0], rows[1]);
    with_model_shadow(style, dark)
}
