//! A notification as it goes over the wire, each text borrowed, and the rules it keeps. The rules
//! and the wire are written once, over this form.

use std::fmt;

use framebind_core::plugin::{LockScreen, OutsideTextError, check_outside_text, shows_something};

use crate::error::{ContentError, Field};
use crate::id::Place;
use crate::limits::{MAX_CHANNEL_ID_BYTES, MAX_TEXT_BYTES, MAX_TITLE_BYTES};
use crate::notification::Importance;

/// The id of the channel that needs no name.
pub(crate) const DEFAULT_CHANNEL_ID: &str = "default";

/// What a [`NoticeSurface`](crate::platform::NoticeSurface) hands to the system: a
/// [`Notification`](crate::Notification) with its texts borrowed. Every rule of one holds for it.
///
/// The texts are wiped once the surface returns: a surface that needs one after that copies it, and
/// wipes its copy. `Debug` shows lengths and numbers, never a text.
#[derive(Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct PostedNotification<'a> {
    /// `Notification::channel`.
    pub channel: PostedChannel<'a>,
    /// The title.
    pub title: &'a str,
    /// The text; `None` too when a locked screen could show what has to stay off it.
    pub text: Option<&'a str>,
    /// Where a tap leads. It goes to the system with the notification.
    pub place: Place,
    /// What a locked screen shows.
    pub lock_screen: PostedLockScreen<'a>,
}

/// A [`NotificationChannel`](crate::NotificationChannel) with its texts borrowed. `Debug` shows
/// lengths and the importance.
#[derive(Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct PostedChannel<'a> {
    /// Its id, 1 to `MAX_CHANNEL_ID_BYTES` of `a` to `z`, `0` to `9` and `_`.
    pub id: &'a str,
    /// Its name in the system's settings; `None` for the default channel alone.
    pub name: Option<&'a str>,
    /// How much its notifications ask for attention.
    pub importance: Importance,
}

/// A [`LockScreen`] with the public title borrowed. A surface treats a mode that it does not know
/// as
/// [`Hidden`](PostedLockScreen::Hidden). `Debug` shows the mode and a length.
#[derive(Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum PostedLockScreen<'a> {
    /// `LockScreen::Hidden`. A surface that cannot keep a notification off a locked screen gets no
    /// text with it.
    Hidden,
    /// `LockScreen::ShownUnlessUserHidesContent`.
    ShownUnlessUserHidesContent {
        /// The title that shows in place of the content.
        public_title: Option<&'a str>,
    },
    /// `LockScreen::Shown`.
    Shown,
}

impl From<LockScreen> for PostedLockScreen<'static> {
    fn from(lock_screen: LockScreen) -> PostedLockScreen<'static> {
        match lock_screen {
            LockScreen::ShownUnlessUserHidesContent { public_title } => {
                PostedLockScreen::ShownUnlessUserHidesContent { public_title }
            }
            LockScreen::Shown => PostedLockScreen::Shown,
            // `Hidden`, and a mode this crate does not know.
            _ => PostedLockScreen::Hidden,
        }
    }
}

impl<'a> PostedNotification<'a> {
    /// A notification with `title` and what [`Notification::fixed`](crate::Notification::fixed)
    /// leaves at its default.
    pub const fn new(title: &'a str) -> PostedNotification<'a> {
        PostedNotification {
            channel: PostedChannel {
                id: DEFAULT_CHANNEL_ID,
                name: None,
                importance: Importance::Normal,
            },
            title,
            text: None,
            place: Place::NONE,
            lock_screen: PostedLockScreen::Hidden,
        }
    }

    /// The notification for a system that cannot keep it off a locked screen: at
    /// `PostedLockScreen::Hidden` the title and never the text.
    pub(crate) fn without_hidden_text(self) -> PostedNotification<'a> {
        let is_hidden = self.lock_screen == PostedLockScreen::Hidden;
        PostedNotification {
            text: self.text.filter(|_| !is_hidden),
            ..self
        }
    }

    /// Checks every rule, in the order of the wire; the first refusal is the one returned.
    pub(crate) fn validate(&self) -> Result<(), ContentError> {
        self.channel.validate()?;
        check_title(self.title, Field::Title)?;
        if let Some(text) = self.text {
            check_text(text, Field::Text, MAX_TEXT_BYTES)?;
        }
        if let PostedLockScreen::ShownUnlessUserHidesContent {
            public_title: Some(public_title),
        } = self.lock_screen
        {
            check_title(public_title, Field::PublicTitle)?;
        }
        Ok(())
    }

    /// `Debug` under the name `name`: lengths and numbers, never a text.
    pub(crate) fn fmt_as(&self, name: &str, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (lock_screen, public_title) = match self.lock_screen {
            PostedLockScreen::Hidden => (0, None),
            PostedLockScreen::ShownUnlessUserHidesContent { public_title } => (1, public_title),
            PostedLockScreen::Shown => (2, None),
        };
        f.debug_struct(name)
            .field("channel_id_len", &self.channel.id.len())
            .field("channel_name_len", &self.channel.name.map(str::len))
            .field("importance", &self.channel.importance)
            .field("title_len", &self.title.len())
            .field("text_len", &self.text.map(str::len))
            .field("place", &self.place.number())
            .field("lock_screen", &lock_screen)
            .field("public_title_len", &public_title.map(str::len))
            .finish()
    }
}

/// Lengths and numbers, never a text.
impl fmt::Debug for PostedNotification<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.fmt_as("PostedNotification", f)
    }
}

/// The lengths of the id and the name, and the importance.
impl fmt::Debug for PostedChannel<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PostedChannel")
            .field("id_len", &self.id.len())
            .field("name_len", &self.name.map(str::len))
            .field("importance", &self.importance)
            .finish()
    }
}

/// The mode and the length of a public title, never the title.
impl fmt::Debug for PostedLockScreen<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PostedLockScreen::Hidden => f.write_str("Hidden"),
            PostedLockScreen::ShownUnlessUserHidesContent { public_title } => f
                .debug_struct("ShownUnlessUserHidesContent")
                .field("public_title_len", &public_title.map(str::len))
                .finish(),
            PostedLockScreen::Shown => f.write_str("Shown"),
        }
    }
}

impl PostedChannel<'_> {
    fn validate(&self) -> Result<(), ContentError> {
        check_channel_id(self.id)?;
        match self.name {
            Some(name) => check_title(name, Field::ChannelName),
            None if self.id == DEFAULT_CHANNEL_ID => Ok(()),
            None => Err(ContentError::Empty(Field::ChannelName)),
        }
    }
}

/// A channel's id: 1 to `MAX_CHANNEL_ID_BYTES` of `a` to `z`, `0` to `9` and `_`.
fn check_channel_id(id: &str) -> Result<(), ContentError> {
    if id.is_empty() {
        return Err(ContentError::Empty(Field::ChannelId));
    }
    if id.len() > MAX_CHANNEL_ID_BYTES {
        return Err(ContentError::TooLong(Field::ChannelId));
    }
    if !id
        .bytes()
        .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_'))
    {
        return Err(ContentError::BadCharacter(Field::ChannelId));
    }
    Ok(())
}

/// A title, a public title or a channel's name: the rules of a text, and it shows something.
fn check_title(title: &str, field: Field) -> Result<(), ContentError> {
    check_text(title, field, MAX_TITLE_BYTES)?;
    if shows_something(title) {
        Ok(())
    } else {
        Err(ContentError::Empty(field))
    }
}

/// The shared rule for text that leaves the app, with its fault told for `field`.
fn check_text(text: &str, field: Field, max_bytes: usize) -> Result<(), ContentError> {
    check_outside_text(text, max_bytes).map_err(|error| match error {
        OutsideTextError::TooLong => ContentError::TooLong(field),
        // `BadCharacter`: the only other fault there is.
        _ => ContentError::BadCharacter(field),
    })
}
