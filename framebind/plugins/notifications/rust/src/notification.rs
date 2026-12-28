use std::fmt;

use framebind_core::plugin::Zeroizing;

use crate::id::Place;
use crate::{LockScreen, posted};

/// Text from the user is wiped when it drops.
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
/// [`show`](crate::show) and [`schedule`](crate::schedule) check it and answer
/// [`NotificationError::Content`](crate::NotificationError::Content): a title has 1 to
/// `MAX_TITLE_BYTES` bytes and shows something, a text has at most `MAX_TEXT_BYTES`, and neither
/// holds a character that could hide, break or reorder it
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
    /// A `String` and a borrow of one do not compile here. **One that is kept in a `static`
    /// (`OnceLock`, `LazyLock`) or leaked does,** and it leaves the app like any other text. Text
    /// of the user's goes through [`with_user_text`](Self::with_user_text).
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
    /// this one's notifications. Some systems write it to the disk unencrypted. The app cannot take
    /// back what one of them kept.
    ///
    /// **On the iPhone, the Mac, Linux and Windows a locked screen can show the title,** with the
    /// default [`LockScreen::Hidden`] too. Never put a secret in it, nor what the app keeps behind
    /// a lock. Where a fixed sentence and a tap are enough, use [`fixed`](Self::fixed).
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

    /// A second line, in the app's own words. Like the title of [`fixed`](Self::fixed) it must not
    /// be a text of the user's that a `static` holds. It replaces an earlier one.
    ///
    /// Where the system cannot keep a notification off a locked screen, the text shows only with a
    /// [`lock_screen`](Self::lock_screen) other than `Hidden`.
    pub fn text(mut self, text: &'static str) -> Notification {
        self.text = Some(Text::Fixed(text));
        self
    }

    /// Where a tap leads, which [`on_tap`](crate::on_tap) gets back. [`Place::NONE`] by default.
    pub fn place(mut self, place: Place) -> Notification {
        self.place = place;
        self
    }

    /// The channel. [`NotificationChannel::DEFAULT`] by default.
    pub fn channel(mut self, channel: NotificationChannel) -> Notification {
        self.channel = channel;
        self
    }

    /// What a locked screen shows. [`LockScreen::Hidden`] by default. A `public_title` is for the
    /// app's own words and keeps the rules of a title. The [crate docs](crate#the-lock-screen) say
    /// what each mode does on each system.
    pub fn lock_screen(mut self, lock_screen: LockScreen) -> Notification {
        self.lock_screen = lock_screen;
        self
    }

    /// With its texts borrowed, for the rules and the wire.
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

impl fmt::Debug for Notification {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.posted().fmt_as("Notification", f)
    }
}

/// A kind of notification that the user can turn off or make silent on its own, where the system
/// has such a setting (Android). Elsewhere only its importance is used.
///
/// Declare each as a `const` and give it to [`Notification::channel`]. One run of an app uses at
/// most [`MAX_CHANNELS`](crate::MAX_CHANNELS).
///
/// **On Android a channel's importance is fixed** when its first notification is posted, and
/// belongs to the user from then on: another importance under the same id changes nothing. Another
/// name does change what the settings show.
///
/// `Debug` shows lengths and the importance, never the id or the name.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct NotificationChannel {
    id: &'static str,
    /// `None` only for the default channel, which then has the app's name.
    name: Option<&'static str>,
    importance: Importance,
}

impl NotificationChannel {
    /// The channel of a notification that names none: the id `default`, [`Importance::Normal`], and
    /// the app's own name in the settings. For another name make a channel with the id `default`.
    pub const DEFAULT: NotificationChannel = NotificationChannel {
        id: posted::DEFAULT_CHANNEL_ID,
        name: None,
        importance: Importance::Normal,
    };

    /// A channel. `id` is 1 to `MAX_CHANNEL_ID_BYTES` of `a` to `z`, `0` to `9` and `_`, and stays
    /// the same in every version of the app. `name` is what the user reads in the system's settings
    /// and keeps the rules of a title. A [`show`](crate::show) or a [`schedule`](crate::schedule)
    /// refuses one that breaks them.
    ///
    /// Both are for the app's own words: never pass a text of the user's that a `static` holds.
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

impl fmt::Debug for NotificationChannel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NotificationChannel")
            .field("id_len", &self.id.len())
            .field("name_len", &self.name.map(str::len))
            .field("importance", &self.importance)
            .finish()
    }
}

/// How much a channel's notifications ask for attention. The user's settings override it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Importance {
    /// Only in the list of notifications, with no sound.
    Silent,
    /// As the system shows a notification by default.
    #[default]
    Normal,
    /// Over the app in use, where the system lets an app ask for that (Android, Linux). Elsewhere
    /// like `Normal`.
    Urgent,
}
