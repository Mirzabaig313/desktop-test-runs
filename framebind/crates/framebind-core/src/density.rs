//! How closely a look sets its controls.

/// How large a look makes its controls and rows, read from [`Env::density`](crate::Env::density).
/// The display scale is [`Env::scale`](crate::Env::scale).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Density {
    /// For fingers: targets are large enough for a thumb. The value at start.
    #[default]
    Touch,
    /// For a mouse or a trackpad: targets and rows may be smaller.
    Compact,
}
