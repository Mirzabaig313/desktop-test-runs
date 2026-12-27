//! The mouse cursor an element asks for while the pointer is over it.

/// The shape of the mouse cursor. An element asks for one with
/// [`BuildCx::set_cursor`](crate::BuildCx::set_cursor); the host reads the one in force with
/// [`App::cursor`](crate::App::cursor) after each hover and draws it in the platform's own
/// form. A platform with no such shape draws its nearest one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Cursor {
    /// The platform's ordinary arrow. The value when nothing under the pointer asks for another.
    #[default]
    Default,
    /// A beam over text that can be selected or edited.
    Text,
    /// A pointing hand, for a link the platform draws that way.
    Pointer,
    /// Left and right arrows, over a vertical edge that resizes what is beside it.
    ResizeHorizontal,
    /// Up and down arrows, over a horizontal edge that resizes what is above it.
    ResizeVertical,
    /// A barred circle, over what cannot be used now.
    NotAllowed,
}
