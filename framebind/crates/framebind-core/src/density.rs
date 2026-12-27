//! How close together a look sets its controls, chosen by how the user points.

/// How a look sizes its controls: the minimum target, the control height and the row height.
/// The host sets it ([`App::set_density`](crate::App::set_density)); a look reads it through
/// [`Env::density`](crate::Env::density). Not the display scale: that is
/// [`Env::scale`](crate::Env::scale), set by `set_viewport`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Density {
    /// Fingers: phones and tablets. Targets are large enough to hit with a thumb. The start
    /// value.
    #[default]
    Touch,
    /// A window used with a mouse or a trackpad. A pointer is exact, so targets and rows may
    /// be smaller.
    Compact,
}
