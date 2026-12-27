//! A caption beside a view: see [`labelled`].

use framebind_core::{BuildCx, ElementId, View};

use crate::theme::SPACE;
use crate::{TextValue, column};

/// A view with a caption above it: see [`labelled`].
#[must_use]
pub struct Labelled {
    caption: TextValue,
    content: Box<dyn View>,
    below: bool,
}

/// A caption above `content`: a [`caption`](crate::caption) line (small, in the muted colour)
/// over the view, [`SPACE.xs`](SPACE) apart, in a column: a value under its name, such as a
/// device name under "Device".
///
/// To accessibility services the caption is a label node of its own, read just before the
/// content (just after with [`Labelled::below`]); it is not merged into the content's node, as
/// a widget cannot merge the semantics of any view it is given. The content keeps its own role
/// and name. Nothing is allocated after the build.
pub fn labelled(caption: impl Into<TextValue>, content: impl View + 'static) -> Labelled {
    Labelled {
        caption: caption.into(),
        content: Box::new(content),
        below: false,
    }
}

impl Labelled {
    /// Puts the caption under the content instead of above it.
    pub fn below(mut self) -> Self {
        self.below = true;
        self
    }
}

impl View for Labelled {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        let Labelled {
            caption,
            content,
            below,
        } = self;
        let caption: Box<dyn View> = Box::new(crate::caption(caption));
        let parts = if below {
            vec![content, caption]
        } else {
            vec![caption, content]
        };
        column(parts).gap(SPACE.xs).build(cx)
    }
}
