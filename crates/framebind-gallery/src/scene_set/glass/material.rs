//! The glass of the scenes. The numbers are a model fitted to Apple's glass on macOS 27.3 with the
//! system's slider in the middle, in dp. The gallery does not depend on the look package, so it
//! holds a copy of its `glass_model` rows.
//!
//! A change here moves the golden hashes of the glass scenes (`UPDATE_SCENE_SET=1`).

use framebind_core::{
    GLASS_LARGE_DP, GLASS_SMALL_DP, GlassModel, GlassRim, GlassStyle, Rgba, ShadowStyle,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Material {
    /// Blurred, tinted, bent at the rim and lit.
    Regular,
    /// A light blur, through which text can be read.
    Clear,
    /// Regular's blur and tint, without its lens and rim light.
    Blur,
    /// A wide blur under a heavy tint, for the system's Reduce Transparency.
    ReducedTransparency,
}

/// A larger surface blurs more and shows less.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tier {
    /// A bar or a floating control.
    Bar,
    Sheet,
}

/// `alpha` (0 to 1) as a colour's byte.
const fn alpha(alpha: f32) -> u8 {
    (alpha * 255.0 + 0.5) as u8
}

fn of<T>(dark: bool, light: T, dark_value: T) -> T {
    if dark { dark_value } else { light }
}

/// The fill drawn in place of the glass.
pub(crate) fn fallback(dark: bool) -> Rgba {
    of(dark, Rgba(246, 246, 248, 255), Rgba(38, 38, 40, 255))
}

/// The width in dp and the colour of the line inside the edge. The look uses
/// `GlassStyle::with_outline`, which the solid version of a pane could not copy with an element's
/// border.
fn border(dark: bool) -> (f32, Rgba) {
    (0.5, Rgba(0, 0, 0, alpha(of(dark, 0.07, 0.28))))
}

/// The offset down and the sigma in dp, and black's alpha under a large surface.
fn model_shadow(dark: bool) -> (f32, f32, f32) {
    (6.0, 16.0, of(dark, 0.28, 0.41))
}

fn with_model_shadow(style: GlassStyle, dark: bool) -> GlassStyle {
    let (dy_dp, sigma_dp, alpha_large) = model_shadow(dark);
    style.with_shadow(dy_dp, sigma_dp, alpha_large)
}

/// The shadow of `glass` as an element's own shadow, for the solid version of a surface `height` dp
/// tall.
pub(crate) fn solid_shadow(glass: &GlassStyle, height: f32) -> Option<ShadowStyle> {
    let shadow = glass.shadow?;
    let size = (height - GLASS_SMALL_DP) / (GLASS_LARGE_DP - GLASS_SMALL_DP);
    let black = Rgba(0, 0, 0, alpha(shadow.alpha * size.clamp(0.0, 1.0)));
    Some(ShadowStyle::new(shadow.dy_dp, shadow.sigma_dp, black))
}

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

/// The lens's band and curve, each as a share of the shorter side and its limit in dp.
const REGULAR_LENS: [(f32, f32); 2] = [(0.34, 40.0), (0.22, 18.5)];
/// The lens's band and curve, each as a share of the shorter side and its limit in dp.
const CLEAR_LENS: [(f32, f32); 2] = [(0.46, 43.5), (0.32, 17.5)];

/// Regular's rows, small then large.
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

/// Clear's rows, small then large. They are the same in both themes.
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

/// `model` without its lens and rim light.
fn flat(model: GlassModel) -> GlassModel {
    let mut m = model.with_lens((0.0, 0.0), (0.0, 0.0));
    m.rim.line = [0.0; 2];
    m.rim.glow = [0.0; 2];
    m
}

/// The tint is not drawn. A look reads it.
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

/// Clear glass has no shadow and no border.
fn clear(dark: bool) -> GlassStyle {
    let tint = of(
        dark,
        Rgba(255, 255, 255, alpha(0.30)),
        Rgba(53, 52, 50, alpha(0.785)),
    );
    let [small, large] = clear_rows();
    GlassStyle::new(tint, fallback(dark)).with_model(small, large)
}

/// Regular's most tinted rows with a 34 dp blur, under a nearly opaque tint.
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
