//! The values of the scene set's glass, all of them: what each material is in each theme. A value
//! that a capture of the system's glass replaces is changed here, and one run of the golden file
//! (`UPDATE_SCENE_SET=1`) moves every scene.
//!
//! The numbers are the look design's (`docs/specs/2026-12-08-apple-look-design.md`, section 8.7),
//! but where a line says otherwise: 8.7's light was read off a mock-up that blends sRGB values, and
//! the renderer blends linear light, where the same alpha comes out milky. The gallery does not
//! depend on the look package, so the scenes hold the numbers themselves.

use framebind_core::{GlassStop, GlassStyle, Rgba, ShadowStyle};

/// What a glass surface of the scenes is made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Material {
    /// The standard glass: blurred, tinted, bent at the rim and lit.
    Regular,
    /// The most see-through: nearly no blur, so what lies under it can be read.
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

/// The rim's stops: `top` at the top left corner, fading to nothing on the sides, and `rest` after
/// the corner and at the bottom right.
fn rim(top: f32, rest: f32) -> [GlassStop; 5] {
    [
        (0.0, top),
        (0.22, rest),
        (0.45, 0.0),
        (0.78, 0.0),
        (1.0, rest),
    ]
    .map(|(position, alpha)| GlassStop { position, alpha })
}

/// A rim as bright all round.
fn even_rim(alpha: f32) -> [GlassStop; 5] {
    [0.0, 0.25, 0.5, 0.75, 1.0].map(|position| GlassStop { position, alpha })
}

/// The fill drawn in place of the glass.
pub(crate) fn fallback(dark: bool) -> Rgba {
    of(dark, Rgba(246, 246, 248, 255), Rgba(38, 38, 40, 255))
}

/// The edge line: its width in dp and its colour.
fn border(dark: bool) -> (f32, Rgba) {
    (0.5, Rgba(0, 0, 0, alpha(of(dark, 0.07, 0.28))))
}

/// The shadow under a surface: 8.7's larger one (its sigma is half the CSS radius there), with no
/// spread.
pub(crate) fn shadow(dark: bool) -> ShadowStyle {
    of(
        dark,
        ShadowStyle::new(10.0, 14.0, Rgba(0, 0, 0, alpha(0.16))),
        ShadowStyle::new(12.0, 16.0, Rgba(0, 0, 0, alpha(0.55))),
    )
}

/// `material` of `tier` in the light or dark theme.
pub(crate) fn style(material: Material, tier: Tier, dark: bool) -> GlassStyle {
    match material {
        Material::Regular => regular(tier, dark),
        Material::Clear => clear(dark),
        Material::Blur => regular(tier, dark)
            .with_lens_dp(0.0)
            .with_highlight(0.0, even_rim(0.0))
            .with_specular(0.0, 0.0)
            .with_glow(0.0, 0.0),
        Material::ReducedTransparency => reduced(dark),
    }
}

/// Estimate until a capture of the light regular glass: the light tints (8.7 has 0.24 and 0.58) and
/// both themes' glow (0.45 and 0.12) are set by eye for linear light.
fn regular(tier: Tier, dark: bool) -> GlassStyle {
    let bar = tier == Tier::Bar;
    let tint = match (bar, dark) {
        (true, false) => Rgba(255, 255, 255, alpha(0.16)),
        (true, true) => Rgba(40, 40, 44, alpha(0.16)),
        (false, false) => Rgba(255, 255, 255, alpha(0.40)),
        (false, true) => Rgba(30, 30, 32, alpha(0.56)),
    };
    let (contrast, brightness) = match (bar, dark) {
        (true, false) => (1.0, 1.06),
        (true, true) => (0.86, 1.1),
        (false, false) => (1.0, 1.05),
        (false, true) => (0.9, 1.06),
    };
    let dark_saturation = if bar { 1.8 } else { 1.7 };
    let top = of(dark, 0.95, 0.42);
    let (width_dp, edge) = border(dark);
    GlassStyle::new(tint, fallback(dark))
        .with_border(width_dp, edge)
        .with_blur_dp(if bar { 12.0 } else { 28.0 })
        .with_lens_dp(12.0)
        .with_saturation(of(dark, 1.6, dark_saturation))
        .with_lift(contrast, brightness)
        .with_highlight(1.0, rim(top, of(dark, 0.30, 0.07)))
        .with_specular(1.5, top)
        .with_glow(if bar { 14.0 } else { 24.0 }, of(dark, 0.07, 0.03))
}

/// Dark: measured on macOS's own glass at its clearest end (8.7). Light: estimate until a capture,
/// the same glass under a white tint.
fn clear(dark: bool) -> GlassStyle {
    let tint = of(
        dark,
        Rgba(255, 255, 255, alpha(0.30)),
        Rgba(53, 52, 50, alpha(0.785)),
    );
    GlassStyle::new(tint, fallback(dark))
        .with_blur_dp(0.5)
        .with_lens_dp(6.75)
        .with_highlight(1.0, even_rim(of(dark, 0.25, 0.04)))
        .with_glow(7.0, of(dark, 0.05, 0.006))
}

/// Estimate until a capture of the system's glass with Reduce Transparency on: the sheet's blur
/// under a nearly opaque tint, with no lens and no light.
fn reduced(dark: bool) -> GlassStyle {
    let tint = of(
        dark,
        Rgba(255, 255, 255, alpha(0.80)),
        Rgba(30, 30, 32, alpha(0.85)),
    );
    let (width_dp, edge) = border(dark);
    GlassStyle::new(tint, fallback(dark))
        .with_border(width_dp, edge)
        .with_blur_dp(28.0)
        .with_saturation(of(dark, 1.6, 1.7))
        .with_lift(of(dark, 1.0, 0.9), of(dark, 1.05, 1.06))
}
