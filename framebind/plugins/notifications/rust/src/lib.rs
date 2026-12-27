#![forbid(unsafe_code)]
#![warn(missing_docs)]
//! The notifications plugin: an app posts, replaces, removes and schedules local notifications,
//! and learns which one the user tapped. This is the app's half of the plugin; a platform half
//! answers on the same channel, one written in Rust over [`platform`]. With none registered every
//! call answers [`NotificationError::Unavailable`].
//!
//! ```no_run
//! use framebind_plugin_notifications::{
//!     Notification, NotificationError, NotificationId, Place, clear, on_tap, show,
//! };
//!
//! const SYNC_DONE: NotificationId = NotificationId::new(0); // 0 to 23
//! const INBOX: Place = Place::new(1); // a number the app gives a meaning
//!
//! // Once, in the root view's build.
//! fn follow_taps() {
//!     on_tap(|tap| {
//!         if tap.place == INBOX {
//!             // Go to the inbox. An app that is locked stays locked and goes there after.
//!         }
//!     });
//! }
//!
//! fn sync_finished() {
//!     show(SYNC_DONE, Notification::fixed("Sync finished").place(INBOX), |result| {
//!         if result == Err(NotificationError::NotificationsOff) {
//!             // Say so on the screen.
//!         }
//!     });
//! }
//!
//! // At lock and at sign-out.
//! fn lock() {
//!     clear(|_| {});
//! }
//! ```
//!
//! # Text leaves the app
//!
//! A notification is handed to the system. It can be read on a locked screen, by apps with
//! notification access, in the system's notification history, on a watch and on another computer
//! that shows this one's notifications. Nothing in this crate changes that, so it makes the safe
//! notification the shortest one to write:
//!
//! - [`Notification::fixed`] is for the app's own words. It takes a `&'static str`, so a `String`
//!   and a borrow of one do not compile.
//! - Text from the user needs [`Notification::with_user_text`]. A search for that name finds every
//!   place where an app sends user text on purpose.
//! - A [`Place`] is a number: use one for a screen, never one for a record.
//! - [`LockScreen::Hidden`] is the default.
//! - [`clear`] takes everything away, for lock and sign-out, and at the start of an app that starts
//!   locked: a new run removes nothing by itself.
//!
//! What this does not stop: a text of the user's that is kept in a `static` (`OnceLock`,
//! `LazyLock`) or leaked is a `&'static str` too, and compiles in `fixed`, in
//! [`text`](Notification::text), as a public title and as a channel's name. Never pass one there. A
//! fixed sentence can also tell something by its time alone.
//!
//! ## The lock screen
//!
//! Only Android can keep one notification off a locked screen. The iPhone, the Mac, Linux and
//! Windows decide by the user's settings, and [`Abilities::hides_on_lock_screen`] is false there.
//!
//! - **[`LockScreen::Hidden`]**, the default: on Android nothing of it shows on a secure lock
//!   screen; with several of them Android can show a summary of its own there, the app's name and
//!   icon and no text. On the other systems the notification has its title and nothing more, on
//!   the unlocked screen too.
//! - **[`LockScreen::ShownUnlessUserHidesContent`]**: on Android everything, unless the user hides
//!   sensitive content; then `public_title`, when given. On the other systems the title and the
//!   text, and `public_title` is not used.
//! - **[`LockScreen::Shown`]**: the title and the text.
//!
//! # A tap
//!
//! A tap tells the app two numbers, the notification's id and its place ([`Tap`]), and nothing
//! else. On Linux and Windows any program of the same user can make a false one. So a tap is a
//! wish to go somewhere, never a proof that the user did something: it opens no lock and confirms
//! nothing.
//!
//! # Order and pace
//!
//! Every function here runs on the UI thread, inside the runtime. One show is on its way at a time,
//! and the platform half answers it [`MIN_SHOW_INTERVAL_MS`] after it posted, so an app stays under
//! the number of posts a system takes in a second. The shows after it wait, at most
//! [`MAX_WAITING_SHOWS`]. A newer show of a waiting id takes its place, and the older one answers
//! [`NotificationError::Dropped`]. A schedule does not wait, but for a waiting show of its own id.
//! A waiting text is wiped when it is sent, replaced or dropped.
//!
//! A `show`, `schedule`, `remove` or `clear` goes on when the screen that made it is gone. Its
//! callback runs once, never from inside the call, and not at all once the screen is gone. A
//! callback given outside every scope runs in the plugin's own, and what it makes lives as long as
//! the app.
//!
//! A [`clear`] is a barrier. A show or a schedule made after it goes out once the platform half has
//! taken the `clear`, never before, and waits until then. When a full queue refuses the `clear`,
//! its callback gets [`NotificationError::Busy`], and the plugin sends it again after a second,
//! then after waits that double up to a minute, until it is taken. A thread waits for that
//! (`framebind-notice-clear`, one per app at most, only while such a `clear` is owed), so it needs
//! no frame, no call of the app and no foreground.
//!
//! The wire format is in `plugins/notifications/wire-vectors.txt`, which this crate's tests read.

mod abilities;
mod answer;
mod calls;
mod error;
#[cfg(fuzzing)]
pub mod fuzz_entry;
mod id;
mod limits;
mod notification;
pub mod platform;
mod posted;
mod queue;
mod wire;

pub use abilities::Abilities;
pub use calls::{
    abilities, access, clear, on_tap, open_settings, remove, request_access, schedule, show,
};
pub use error::{ContentError, Field, NotificationError};
pub use id::{NotificationId, Place, Tap};
pub use limits::{
    MAX_CHANNEL_ID_BYTES, MAX_CHANNELS, MAX_MESSAGE_BYTES, MAX_NOTIFICATIONS,
    MAX_SCHEDULE_AHEAD_MS, MAX_TEXT_BYTES, MAX_TITLE_BYTES, MAX_WAITING_SHOWS,
    MIN_SHOW_INTERVAL_MS,
};
pub use notification::{Importance, Notification, NotificationChannel};

use framebind_core::plugin::Channel;
pub use framebind_core::plugin::{LockScreen, PermissionState};

/// The plugin's channel: `framebind.notifications`, sensitive, with [`MAX_MESSAGE_BYTES`] as its
/// message limit. A platform half declares the same name, `sensitive` flag and message limit.
pub const CHANNEL: Channel =
    Channel::secret("framebind.notifications").max_message(MAX_MESSAGE_BYTES);

#[cfg(test)]
mod tests;
