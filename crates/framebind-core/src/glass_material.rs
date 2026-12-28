//! The glass material of a look.

/// The material of a look's glass surfaces, which the app chooses in
/// [`Env::glass_material`](crate::Env::glass_material). The core only stores it.
/// [`GlassLevel`](crate::GlassLevel) sets how tinted each material is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum GlassMaterial {
    /// Blurs and tints what is under it, with a bent and lit rim.
    #[default]
    Regular,
    /// Has nearly no blur, so what is under it stays readable. The rim is bent.
    Clear,
    /// Blurs and tints, without the rim.
    Blur,
}
