//! The content of a notification, and the guard against text that a notification server could read
//! as markup.

use std::fmt;

use zeroize::Zeroizing;

#[cfg(test)]
mod tests;

/// The portal's `priority`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Priority {
    /// The desktop may leave out the banner.
    Low,
    /// With a banner, where the desktop shows them.
    Normal,
    /// More urgent than `Normal`. The desktop decides what that means.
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

/// What a notification asks of a locked screen. The desktop may ignore it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum DisplayHint {
    /// Do not show it there.
    HideOnLockScreen,
    /// Show that there is one, but not its content.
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

/// A text ready to post. Only [`plain`] makes one, so no posted text can start a tag.
pub struct PostedText<'a>(Text<'a>);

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

/// What a tap calls on the app: `ActivateAction` of `org.freedesktop.Application`, on the app's id
/// as a bus name. If the app does not run and a service file names it, the bus starts it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct TapAction {
    /// The action's name as it arrives with the call. It is posted with `app.` in front, which
    /// makes the desktop call the app instead of sending a signal.
    pub name: &'static str,
    /// Two numbers that come with the call.
    pub target: (u32, u32),
}

impl TapAction {
    /// The action `name` with `target`.
    pub const fn new(name: &'static str, target: (u32, u32)) -> TapAction {
        TapAction { name, target }
    }
}

/// One notification. `Debug` shows the lengths of the texts, never the texts.
#[non_exhaustive]
pub struct Notice<'a> {
    /// The first line.
    pub title: PostedText<'a>,
    /// The text below it.
    pub body: Option<PostedText<'a>>,
    /// How urgent it is. On Plasma it is always posted as low, since that desktop keeps other
    /// expired notifications in its history.
    pub priority: Priority,
    /// The portal's `display-hint`. Left out on a portal of the interface's version 1.
    pub display_hint: Option<DisplayHint>,
    /// What a tap calls on the app. Left out on a portal with no registry for app ids
    /// ([`Notices::has_registry`](super::Notices::has_registry)). With `None` the desktop decides:
    /// GNOME opens the app, others do nothing.
    pub tap_action: Option<TapAction>,
}

impl<'a> Notice<'a> {
    /// A notification with a title only and no display hint.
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

/// `text` with `‹` for each `<`.
///
/// The portal's `title` and `body` are plain text, but the GTK and the KDE portal pass them to a
/// notification server that may read markup in them. A file name chosen by somebody else could then
/// make a link. Servers differ in what they accept between `<` and a tag's name, so every `<` is
/// replaced, even in `3 < 5`. An escape (`&lt;`) would show as it is on a server that reads no
/// markup.
pub fn plain(text: &str) -> PostedText<'_> {
    let count = text.matches('<').count();
    if count == 0 {
        return PostedText(Text::Same(text));
    }
    // Allocated at full length: growing would leave an unwiped copy behind.
    let len = text.len() + count * ('‹'.len_utf8() - '<'.len_utf8());
    let mut changed = Zeroizing::new(String::with_capacity(len));
    changed.extend(text.chars().map(|c| if c == '<' { '‹' } else { c }));
    PostedText(Text::Changed(changed))
}
