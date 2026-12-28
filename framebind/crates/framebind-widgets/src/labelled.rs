//! A caption beside a view.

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

/// A caption above `content`, such as "Device" over a device name.
///
/// Screen readers read the caption as a label of its own just before the content. The content does
/// not take it as its name, so give the content a name where it has none.
pub fn labelled(caption: impl Into<TextValue>, content: impl View + 'static) -> Labelled {
    Labelled {
        caption: caption.into(),
        content: Box::new(content),
        below: false,
    }
}

impl Labelled {
    /// Puts the caption below the content.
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
