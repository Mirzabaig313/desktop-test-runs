//! What one notification of the desktop portal holds, and the texts that a notification server
//! could read as markup. It knows no bus.

use std::fmt;

use zeroize::Zeroizing;

#[cfg(test)]
mod tests;

/// The portal's `priority`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Priority {
    /// For which a desktop can leave the banner out.
    Low,
    /// With a banner, where the desktop shows them.
    Normal,
    /// More urgent than `Normal`. What that changes is the desktop's.
    High,
}

impl Priority {
    /// The portal's word for it.
    pub fn name(self) -> &'static str {
        match self {
            Priority::Low => "low",
            Priority::Normal => "normal",
            Priority::High => "high",
        }
    }
}

/// What a notification asks of a locked screen, which the desktop may ignore.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum DisplayHint {
    /// Not to show it there.
    HideOnLockScreen,
    /// To show there that it is, and not what it says.
    HideContentOnLockScreen,
}

impl DisplayHint {
    /// The portal's word for it.
    pub(super) fn name(self) -> &'static str {
        match self {
            DisplayHint::HideOnLockScreen => "hide-on-lock-screen",
            DisplayHint::HideContentOnLockScreen => "hide-content-on-lock-screen",
        }
    }
}

/// A text as it is posted. [`plain`] alone makes one, so none is posted that could start a tag.
pub struct PostedText<'a>(Text<'a>);

/// The app's own text, or a copy that wipes itself.
enum Text<'a> {
    Same(&'a str),
    Changed(Zeroizing<String>),
}

impl PostedText<'_> {
    /// The text.
    pub fn as_str(&self) -> &str {
        match &self.0 {
            Text::Same(text) => text,
            Text::Changed(text) => text,
        }
    }
}

/// What a tap on a notification calls on the app itself: `ActivateAction` of
/// `org.freedesktop.Application`, on the app's id as a bus name. The bus starts the app for it when
/// it does not run and a service file names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct TapAction {
    /// The action's name as it comes with the call. It is posted with `app.` in front, which has
    /// the desktop call the app and not send a signal.
    pub name: &'static str,
    /// The two numbers that come with it.
    pub target: (u32, u32),
}

impl TapAction {
    /// The action `name` with `target`.
    pub const fn new(name: &'static str, target: (u32, u32)) -> TapAction {
        TapAction { name, target }
    }
}

/// One notification. `Debug` shows lengths, never a text.
#[non_exhaustive]
pub struct Notice<'a> {
    /// The first line.
    pub title: PostedText<'a>,
    /// The text below it.
    pub body: Option<PostedText<'a>>,
    /// How loud it is. On Plasma every notification is of low priority, since that desktop keeps
    /// an expired one of another in its history.
    pub priority: Priority,
    /// The portal's `display-hint`. A portal of the interface's version 1
    /// is not given it.
    pub display_hint: Option<DisplayHint>,
    /// What a tap calls on the app. A portal with no registry for app ids is not given it
    /// ([`Notices::has_registry`](super::Notices::has_registry)). With `None` the desktop does what it does by itself: GNOME
    /// opens the app, others do nothing.
    pub tap_action: Option<TapAction>,
}

impl<'a> Notice<'a> {
    /// A notification of the title alone, which asks nothing of a lock screen.
    pub const fn new(title: PostedText<'a>, priority: Priority) -> Notice<'a> {
        Notice {
            title,
            body: None,
            priority,
            display_hint: None,
            tap_action: None,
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
            .field("tap_action", &self.tap_action)
            .finish()
    }
}

/// `text` with `‹` for each `<` that a reader of markup takes as the start of a tag.
///
/// The portal's `title` and `body` are plain text, and the GTK and the KDE portal pass them on to a
/// notification server that can read XML markup in them: a name that somebody else chose for a file
/// could make a link there. An escape (`&lt;`) shows as it is on a server that reads none.
pub fn plain(text: &str) -> PostedText<'_> {
    let starts_tag = |(at, _): &(usize, &str)| {
        let next = text.as_bytes().get(at + 1);
        next.is_some_and(|byte| byte.is_ascii_alphabetic() || b"/!?".contains(byte))
    };
    let tags = text.match_indices('<').filter(starts_tag);
    let count = tags.clone().count();
    if count == 0 {
        return PostedText(Text::Same(text));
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
    PostedText(Text::Changed(changed))
}
