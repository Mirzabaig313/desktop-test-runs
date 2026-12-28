//! The mouse cursor.

/// The shape of the mouse cursor, set with [`BuildCx::set_cursor`](crate::BuildCx::set_cursor). A
/// platform without the shape shows its nearest one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Cursor {
    /// The platform's arrow.
    #[default]
    Default,
    /// A beam, for text that can be selected or edited.
    Text,
    /// A pointing hand, for links.
    Pointer,
    /// Left and right arrows, for a vertical edge that can be dragged.
    ResizeHorizontal,
    /// Up and down arrows, for a horizontal edge that can be dragged.
    ResizeVertical,
    /// A barred circle, for what cannot be used now.
    NotAllowed,
}
