//! Which glass a look draws: the app's choice of one of three materials.

/// The glass a look makes its see-through surfaces of. The app chooses it in
/// [`Env::glass_material`](crate::Env::glass_material), for a look to read; core itself draws
/// nothing by it. [`GlassLevel`](crate::GlassLevel) moves each from clear to tinted. More materials
/// may come.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum GlassMaterial {
    /// The standard glass: what is under it is blurred and tinted, bent at the rim and lit there.
    #[default]
    Regular,
    /// The most see-through: nearly no blur, so what is under it can be read, with the bent rim.
    Clear,
    /// The blur and the tint alone, with no bent rim and no light at it.
    Blur,
}
