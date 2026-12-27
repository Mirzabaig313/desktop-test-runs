//! What an app writes: a notification and its channel.

use std::fmt;

use framebind_core::plugin::Zeroizing;

use crate::id::Place;
use crate::{LockScreen, posted};

/// A title or a text. One that came from the user wipes itself when it drops.
#[derive(Clone, PartialEq, Eq)]
enum Text {
    Fixed(&'static str),
    User(Zeroizing<String>),
}

impl Text {
    fn as_str(&self) -> &str {
        match self {
            Text::Fixed(text) => text,
            Text::User(text) => text,
        }
    }
}

/// What to show. Start with [`Notification::fixed`]; each method sets one more part.
///
/// The rules are checked by [`show`](crate::show) and [`schedule`](crate::schedule), which answer
/// [`NotificationError::Content`](crate::NotificationError::Content): a title of 1 to
/// `MAX_TITLE_BYTES` bytes that shows something, a text of at most `MAX_TEXT_BYTES`, and no
/// character that could hide, break or reorder them
/// (`framebind_core::plugin::check_outside_text`).
///
/// `Debug` shows lengths and numbers, never a text.
#[derive(Clone, PartialEq, Eq)]
#[must_use = "a notification shows nothing until `show` or `schedule` gets it"]
pub struct Notification {
    title: Text,
    text: Option<Text>,
    place: Place,
    channel: NotificationChannel,
    lock_screen: LockScreen,
}

impl Notification {
    /// A notification whose title is written in the app's code, such as "Sync finished". Use this
    /// one.
    ///
    /// A `String` does not compile here, and neither does a borrow of one. **One that is kept in a
    /// `static` (`OnceLock`, `LazyLock`) or leaked does,** and the compiler cannot tell it from the
    /// app's own words. Never pass such a text: it leaves the app like any other. Text of the
    /// user's goes through [`with_user_text`](Self::with_user_text).
    ///
    /// ```compile_fail,E0308
    /// use framebind_plugin_notifications::Notification;
    /// let note_title = String::from("a title the user wrote");
    /// let _ = Notification::fixed(note_title);
    /// ```
    ///
    /// ```compile_fail,E0597
    /// use framebind_plugin_notifications::Notification;
    /// let note_title = String::from("a title the user wrote");
    /// let _ = Notification::fixed(&note_title);
    /// ```
    pub const fn fixed(title: &'static str) -> Notification {
        Notification::of(Text::Fixed(title), None)
    }

    /// A notification with text that is not the app's own.
    ///
    /// **This text leaves the app.** It can be read on a locked screen, by apps with notification
    /// access, in the system's notification history, on a watch and on another computer that shows
    /// this one's notifications. Some systems write it to the disk unencrypted. The app cannot
    /// take back what one of them kept.
    ///
    /// **On the iPhone, the Mac, Linux and Windows a locked screen can show the title,** at the
    /// default [`LockScreen::Hidden`] too: only Android keeps it off. Never put a secret in it, nor
    /// what the app keeps behind a lock. When a fixed sentence and a tap do, use
    /// [`fixed`](Self::fixed).
    ///
    /// Both texts are wiped when the notification was sent, or drops.
    pub fn with_user_text(title: String, text: Option<String>) -> Notification {
        let user = |text| Text::User(Zeroizing::new(text));
        Notification::of(user(title), text.map(user))
    }

    const fn of(title: Text, text: Option<Text>) -> Notification {
        Notification {
            title,
            text,
            place: Place::NONE,
            channel: NotificationChannel::DEFAULT,
            lock_screen: LockScreen::Hidden,
        }
    }

    /// A second line, the app's own words like the title of [`fixed`](Self::fixed), and with the
    /// same limit to what the compiler sees: never pass a text of the user's that a `static` holds.
    /// It takes the place of an earlier one.
    ///
    /// Where the system cannot keep a notification off a locked screen it shows only with a
    /// [`lock_screen`](Self::lock_screen) other than `Hidden`.
    pub fn text(mut self, text: &'static str) -> Notification {
        self.text = Some(Text::Fixed(text));
        self
    }

    /// Where a tap leads, which [`on_tap`](crate::on_tap) gets back. Without it,
    /// [`Place::NONE`].
    pub fn place(mut self, place: Place) -> Notification {
        self.place = place;
        self
    }

    /// The channel. Without it, [`NotificationChannel::DEFAULT`].
    pub fn channel(mut self, channel: NotificationChannel) -> Notification {
        self.channel = channel;
        self
    }

    /// What a locked screen shows. Without it, [`LockScreen::Hidden`]. A `public_title` is for the
    /// app's own words, as the title of [`fixed`](Self::fixed) is, and keeps the rules of a title.
    /// What each mode does on each system is in the [crate docs](crate#the-lock-screen).
    pub fn lock_screen(mut self, lock_screen: LockScreen) -> Notification {
        self.lock_screen = lock_screen;
        self
    }

    /// The notification with its texts borrowed, for the rules and the wire.
    pub(crate) fn posted(&self) -> posted::PostedNotification<'_> {
        posted::PostedNotification {
            channel: posted::PostedChannel {
                id: self.channel.id,
                name: self.channel.name,
                importance: self.channel.importance,
            },
            title: self.title.as_str(),
            text: self.text.as_ref().map(Text::as_str),
            place: self.place,
            lock_screen: self.lock_screen.into(),
        }
    }

    pub(crate) fn channel_id(&self) -> &'static str {
        self.channel.id
    }
}

/// Lengths and numbers, never a text.
impl fmt::Debug for Notification {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.posted().fmt_as("Notification", f)
    }
}

/// A kind of notification that the user can turn off or make silent on its own, where the system
/// has such a setting (Android). Elsewhere only its importance is used.
///
/// Declare each as a `const` and give it to [`Notification::channel`]; nothing is registered
/// first. One run of an app uses at most [`MAX_CHANNELS`](crate::MAX_CHANNELS).
///
/// **A channel is for ever on Android.** Its importance is taken when the first notification of the
/// channel is posted, and belongs to the user from then on: another importance under the same id
/// changes nothing there. Another name does change what the settings show.
///
/// `Debug` shows lengths and the importance, never the id or the name.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct NotificationChannel {
    id: &'static str,
    /// `None` for the default channel alone, which then has the app's name.
    name: Option<&'static str>,
    importance: Importance,
}

impl NotificationChannel {
    /// The channel of a notification that names none: the id `default`, [`Importance::Normal`],
    /// and the app's own name in the settings. An app that wants another name for it makes a
    /// channel with the id `default`.
    pub const DEFAULT: NotificationChannel = NotificationChannel {
        id: posted::DEFAULT_CHANNEL_ID,
        name: None,
        importance: Importance::Normal,
    };

    /// A channel. `id` is the app's own name for it, 1 to `MAX_CHANNEL_ID_BYTES` of `a` to `z`,
    /// `0` to `9` and `_`, and stays the same in every version of the app. `name` is what the user
    /// reads in the system's settings, in the user's language, and keeps the rules of a title. Both
    /// are for the app's own words: never pass a text of the user's that a `static` holds. A
    /// [`show`](crate::show) or a [`schedule`](crate::schedule) refuses one that does not.
    pub const fn new(
        id: &'static str,
        name: &'static str,
        importance: Importance,
    ) -> NotificationChannel {
        NotificationChannel {
            id,
            name: Some(name),
            importance,
        }
    }
}

/// The lengths of the id and the name, and the importance.
impl fmt::Debug for NotificationChannel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NotificationChannel")
            .field("id_len", &self.id.len())
            .field("name_len", &self.name.map(str::len))
            .field("importance", &self.importance)
            .finish()
    }
}

/// How much a channel's notifications ask for attention. The user's settings go before it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Importance {
    /// In the list of notifications only, with no sound.
    Silent,
    /// As the system shows a notification by default.
    #[default]
    Normal,
    /// Over the app in use, where the system lets an app ask for that (Android, Linux). Elsewhere
    /// as `Normal`.
    Urgent,
}
