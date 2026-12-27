//! The errors of the plugin. Each `Display` is a fixed sentence that names the field and never
//! holds the text that was refused.

use std::fmt;

use framebind_core::plugin::PluginError;

/// The part of a notification that a [`ContentError`] names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Field {
    /// The id of its [`NotificationChannel`](crate::NotificationChannel).
    ChannelId,
    /// The name of its [`NotificationChannel`](crate::NotificationChannel).
    ChannelName,
    /// The title.
    Title,
    /// The text.
    Text,
    /// The `public_title` of `LockScreen::ShownUnlessUserHidesContent`.
    PublicTitle,
}

impl fmt::Display for Field {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Field::ChannelId => "channel id",
            Field::ChannelName => "channel name",
            Field::Title => "title",
            Field::Text => "text",
            Field::PublicTitle => "public title",
        })
    }
}

/// Why a notification is refused before it is sent. The error names the field, never the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ContentError {
    /// The title, the public title, the channel's name or its id is empty, or one of the first
    /// three holds only characters that show nothing (`framebind_core::plugin::shows_something`).
    Empty(Field),
    /// A text is longer than its limit in UTF-8 bytes (`MAX_TITLE_BYTES`, `MAX_TEXT_BYTES`,
    /// `MAX_CHANNEL_ID_BYTES`).
    TooLong(Field),
    /// A text holds a character that could hide, break or reorder it
    /// (`framebind_core::plugin::check_outside_text`), or a channel id one other than `a` to `z`,
    /// `0` to `9` and `_`.
    BadCharacter(Field),
}

impl fmt::Display for ContentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ContentError::Empty(field) => write!(f, "the {field} is empty"),
            ContentError::TooLong(field) => write!(f, "the {field} is too long"),
            ContentError::BadCharacter(field) => {
                write!(f, "the {field} holds a character that is not allowed")
            }
        }
    }
}

impl std::error::Error for ContentError {}

/// Why a call of the plugin did not do what it was asked.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum NotificationError {
    /// The notification breaks a rule. Nothing was sent.
    Content(ContentError),
    /// The delay of a schedule is 0 or over `MAX_SCHEDULE_AHEAD_MS`. Nothing was sent.
    DelayOutOfRange,
    /// This run of the app uses `MAX_CHANNELS` channels already. Nothing was sent.
    TooManyChannels,
    /// `MAX_WAITING_SHOWS` shows wait already, or a queue on the way to the system is full. The
    /// call was not made; make it again later. A `clear` goes on by itself after this answer.
    Busy,
    /// The notification was never sent: while it waited, a newer one of its id took its place, or
    /// a `remove` or a `clear` took it away.
    Dropped,
    /// The user turned off this app's notifications, or did not allow them. Nothing shows.
    /// [`access`](crate::access) says which: at `Denied` [`request_access`](crate::request_access)
    /// can ask, and at `Blocked` only the user can, on the page that
    /// [`open_settings`](crate::open_settings) opens.
    NotificationsOff,
    /// The user turned off this notification's channel. Nothing shows. Only the user turns it on,
    /// on the page that [`open_settings`](crate::open_settings) opens.
    ChannelOff,
    /// The system cannot do this ([`Abilities`](crate::Abilities)).
    NotOnThisSystem,
    /// No platform half answers: none is registered for this system, it is gone, or it is older
    /// than the call. On Android the app's activity lists the half; elsewhere the app registers one
    /// with `AppConfig::platform_half`.
    Unavailable,
    /// The platform half failed, or answered with a message that does not decode.
    Plugin(PluginError),
}

impl From<ContentError> for NotificationError {
    fn from(error: ContentError) -> NotificationError {
        NotificationError::Content(error)
    }
}

impl From<PluginError> for NotificationError {
    /// `Busy` is `Busy`, no half or no such method is `Unavailable`, and the rest is `Plugin`.
    fn from(error: PluginError) -> NotificationError {
        match error {
            PluginError::Busy => NotificationError::Busy,
            PluginError::Missing | PluginError::UnknownMethod | PluginError::HostGone => {
                NotificationError::Unavailable
            }
            error => NotificationError::Plugin(error),
        }
    }
}

impl fmt::Display for NotificationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            NotificationError::Content(error) => return error.fmt(f),
            NotificationError::Plugin(error) => return error.fmt(f),
            NotificationError::DelayOutOfRange => "the delay is out of range",
            NotificationError::TooManyChannels => "too many notification channels are in use",
            NotificationError::Busy => "too many notification calls are waiting",
            NotificationError::Dropped => "a newer call took the notification's place",
            NotificationError::NotificationsOff => {
                "the app's notifications are off: see `access`, then `request_access` or \
                 `open_settings`"
            }
            NotificationError::ChannelOff => "the notification's channel is off",
            NotificationError::NotOnThisSystem => "the system cannot do this",
            NotificationError::Unavailable => {
                "no platform half answers: register the notifications plugin's half for this system"
            }
        })
    }
}

/// `Display` of `Content` and `Plugin` is the inner error's own sentence, so `source` stays empty
/// and a printed chain does not say it twice.
impl std::error::Error for NotificationError {}
