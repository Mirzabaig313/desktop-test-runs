//! What one notification of the desktop portal holds: the title, the text where the lock-screen
//! mode allows it, how loud it is, and what it asks of a lock screen. It knows no bus.

use std::fmt;

use framebind_plugin_live_update::platform::{PostedContent, PostedLockScreen};
use zeroize::Zeroizing;

#[cfg(test)]
mod tests;

/// The portal's `priority`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Priority {
    Low,
    Normal,
}

impl Priority {
    /// The portal's word for it.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Priority::Low => "low",
            Priority::Normal => "normal",
        }
    }
}

/// A text as it is posted: the app's own, or a copy that wipes itself.
pub(crate) enum PostedText<'a> {
    Same(&'a str),
    Changed(Zeroizing<String>),
}

impl PostedText<'_> {
    pub(crate) fn as_str(&self) -> &str {
        match self {
            PostedText::Same(text) => text,
            PostedText::Changed(text) => text,
        }
    }
}

/// One notification. `Debug` shows lengths, never a text.
pub(crate) struct Notice<'a> {
    pub(crate) title: PostedText<'a>,
    pub(crate) body: Option<PostedText<'a>>,
    pub(crate) priority: Priority,
    /// The portal's `display-hint`, which the desktop may ignore.
    pub(crate) display_hint: Option<&'static str>,
}

impl<'a> Notice<'a> {
    /// The notification of `content`. A hidden one has the title and never the text, since the
    /// desktop may show it on a locked screen all the same.
    pub(crate) fn new(content: &PostedContent<'a>, priority: Priority) -> Notice<'a> {
        let (text, display_hint) = match content.lock_screen {
            PostedLockScreen::Shown => (content.text, None),
            PostedLockScreen::ShownUnlessUserHidesContent { .. } => {
                (content.text, Some("hide-content-on-lock-screen"))
            }
            // A mode this crate does not know is hidden too.
            _ => (None, Some("hide-on-lock-screen")),
        };
        Notice {
            title: plain(content.title),
            body: text.map(plain),
            priority,
            display_hint,
        }
    }
}

impl fmt::Debug for Notice<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Notice")
            .field("title_len", &self.title.as_str().len())
            .field(
                "body_len",
                &self.body.as_ref().map(|body| body.as_str().len()),
            )
            .field("priority", &self.priority)
            .field("display_hint", &self.display_hint)
            .finish()
    }
}

/// `text` with `‹` for each `<` that a reader of markup takes as the start of a tag.
///
/// The portal's `title` and `body` are plain text, and the GTK and the KDE portal pass them on to a
/// notification server that can read XML markup in them: a name that somebody else chose for a file
/// could make a link there. An escape (`&lt;`) shows as it is on a server that reads none.
pub(crate) fn plain(text: &str) -> PostedText<'_> {
    let starts_tag = |(at, _): &(usize, &str)| {
        let next = text.as_bytes().get(at + 1);
        next.is_some_and(|byte| byte.is_ascii_alphabetic() || b"/!?".contains(byte))
    };
    let tags = text.match_indices('<').filter(starts_tag);
    let count = tags.clone().count();
    if count == 0 {
        return PostedText::Same(text);
    }
    // Made at its full length: a copy that grows leaves the shorter one unwiped.
    let len = text.len() + count * ('‹'.len_utf8() - '<'.len_utf8());
    let mut changed = Zeroizing::new(String::with_capacity(len));
    let mut done = 0;
    for (at, tag) in tags {
        changed.push_str(&text[done..at]);
        changed.push('‹');
        done = at + tag.len();
    }
    changed.push_str(&text[done..]);
    PostedText::Changed(changed)
}
