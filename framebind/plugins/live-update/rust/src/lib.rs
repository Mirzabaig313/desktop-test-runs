#![forbid(unsafe_code)]
#![warn(missing_docs)]
//! The Live Updates plugin: an app starts, updates and ends a live status (an upload, a sync, a
//! timer, a journey with segments and points) in the system's own status surfaces, and the
//! system draws it. This is the app's half of the plugin; the platform half answers on the same
//! channel: on Android a Kotlin class, on any other platform a half written in Rust over
//! [`platform`], which the app registers with `AppConfig::platform_half`.
//!
//! ```no_run
//! use framebind_plugin_live_update::{LiveContent, LiveUpdateError, Progress, start};
//!
//! // On the UI thread, inside the runtime, for example in a button's handler.
//! fn upload() -> Result<(), LiveUpdateError> {
//!     let upload = start(LiveContent {
//!         title: "Uploading 3 files".into(),
//!         progress: Progress::Determinate { value: 40, max: 100 },
//!         ..LiveContent::default()
//!     })?;
//!     upload.update(LiveContent {
//!         title: "Uploading 3 files".into(),
//!         progress: Progress::Determinate { value: 70, max: 100 },
//!         ..LiveContent::default()
//!     })?;
//!     upload.end(); // dropping the handle does the same
//!     Ok(())
//! }
//! ```
//!
//! [`start`] takes one of [`MAX_LIVE_UPDATES`] slots and returns a [`LiveUpdate`]. Dropping the
//! handle ends the live update. [`LiveUpdate::state`] is a read of a signal, so a screen that
//! shows it updates itself. [`end_all`] ends every live update, for lock and sign-out.
//! [`access`], [`request_notifications`] and [`open_promotion_settings`] ask the phone what it
//! allows, and [`set_channel_name`] names the notification channel in the app's language.
//!
//! # Pacing
//!
//! Each live update has at most one show in flight and one content waiting. Updates made while
//! a show is in flight replace the waiting content, and the newest is sent when the answer
//! comes, so the last state always lands. The crate relies on the platform half to answer a show
//! [`MIN_UPDATE_INTERVAL_MS`] after it posts it, which keeps the app under the system's limit
//! of 5 updates a second. No timer of the app is involved, so the pacing works while the app has no
//! surface. A queue that answers a show busy is retried at most [`MAX_BUSY_RETRIES`] times in a
//! row.
//!
//! An end is never given up while the app runs: one that a full queue refuses is owed, counts as one
//! of the [`MAX_LIVE_UPDATES`], and is sent again when the plugin next runs, or after a wait of a
//! second that doubles up to a minute. A thread of its own waits (`framebind-live-ends`, one per app
//! at most, only while an end is owed), so it needs no frame, no call of the app and no foreground.
//!
//! # Updates while the app is in the background
//!
//! A frame ticker ([`Ticker::sleep`](framebind_core::Ticker::sleep)) and an
//! [`after`](framebind_core::after) timer run inside `App::frame`, and the Android host draws no
//! frame while the app is in the background (unless the app keeps its text there,
//! `AppConfig::keep_text_in_background`) or has no surface. A live update that must go on in the
//! background, a progress that follows a running job for example, cannot be stepped from either:
//! its next update never runs until the app returns. Step it from a thread instead. The thread
//! sends a message through a [`UiSender`](framebind_core::UiSender), and the receiver runs on the
//! UI thread at the next delivery, which the host makes when a thread sends, with a frame or
//! without one.
//!
//! ```no_run
//! use std::thread;
//! use std::time::Duration;
//!
//! use framebind_core::{UiSendError, ui_channel};
//! use framebind_plugin_live_update::{LiveContent, Progress, start};
//!
//! fn content(value: u32) -> LiveContent {
//!     LiveContent {
//!         title: "Uploading".into(),
//!         progress: Progress::Determinate { value, max: 100 },
//!         ..LiveContent::default()
//!     }
//! }
//!
//! // On the UI thread, inside the runtime, when the screen is built.
//! fn follow_an_upload() {
//!     let Ok(upload) = start(content(0)) else {
//!         return;
//!     };
//!     let mut value = 0;
//!     // The receiver belongs to the screen's scope: make it once, here, not in a handler.
//!     let steps = ui_channel(move |()| {
//!         value = (value + 10).min(100);
//!         upload.update(content(value)).ok();
//!     });
//!     // One named thread. It sends ten steps, which end the bar at 100, and ends earlier when
//!     // `send` says the screen is gone (`Closed`). A step refused as `Full` is skipped and
//!     // the thread goes on. When the system starts no thread, the status stays where it is.
//!     thread::Builder::new()
//!         .name("upload-steps".into())
//!         .spawn(move || {
//!             for _ in 0..10 {
//!                 thread::sleep(Duration::from_secs(1));
//!                 if matches!(steps.send(()), Err(UiSendError::Closed(_))) {
//!                     return;
//!                 }
//!             }
//!         })
//!         .ok();
//! }
//! ```
//!
//! A thread the app starts has a name, a bound on how many exist and an end, as the framework's
//! own threads do. The gallery's "Advance every second" does this (`stepper/mod.rs` in its
//! `plugins/live_update`), and ends its thread when stepping stops, when the page is popped,
//! when its owner is dropped and when a panic in the host's wake hook ends it (then it tells
//! the card, which switches off).
//!
//! # Threads and drops
//!
//! Every function and method runs on the UI thread inside the runtime, and panics outside it.
//! The plugin's state is app-local and lives in a root scope that nothing owns, so a live
//! update outlives the screen that started it. A handle's `Drop` only sends its id to the
//! plugin and needs no runtime.
//!
//! The content types are [`LiveContent`], [`Progress`], [`Segment`], [`Point`] and
//! [`LockScreen`]; the limits are the constants at the crate root; the errors are
//! [`LiveUpdateError`], [`ContentError`] and [`Field`]; what a live update reports is
//! [`LiveState`], [`Promotion`], [`Refusal`] and [`Access`]. The wire format is in
//! `plugins/live-update/wire-vectors.txt`, which this crate's tests read.
//!
//! There is no foreground service: updates go on while the app is open, a countdown is drawn by
//! the system and keeps running in the background. A live update that gets no show for its
//! `stale_after_ms` is removed: by Android's notification timeout, also when the app no longer runs;
//! elsewhere by the platform half, while the app runs.
//!
//! # Text leaves the app
//!
//! Every text in a live update is handed to the system: Android's notification service, or what
//! another platform shows live statuses with. It is shown outside
//! the app (the shade, the status chip, the phone maker's island, screenshots of the unlocked
//! phone) and read by every app the user gave notification access. Never put secret or private
//! data in it.
//!
//! By default ([`LockScreen::Hidden`]) nothing reaches the lock screen on Android and Windows. A
//! platform that cannot keep one live update off the lock screen shows its title there, with the
//! progress where it draws one; the plugin then posts nothing else of it. The iPhone, Mac Catalyst
//! and the Mac are such platforms, and of what they show only an iPhone's Live Activity draws the
//! progress. Linux is one too, and draws no progress.
//!
//! ## What each mode shows on each system
//!
//! **[`LockScreen::Hidden`]**, the default:
//!
//! - **Android:** nothing on a secure lock screen and while the screen is shared
//!   (`VISIBILITY_SECRET`).
//! - **iPhone, Mac Catalyst and Mac:** the title can show, as Apple has no way to keep one
//!   notification or Live Activity off the lock screen. A Live Activity draws the progress, a
//!   notification does not. The text, the chip text and the countdown are not posted, so the
//!   unlocked screen does not show them either.
//! - **Linux:** the same, with no progress. The desktop portal has a hint that asks to keep a
//!   notification off the lock screen, which the desktop may ignore. The plugin sets it. GNOME
//!   keeps the title on the disk, unencrypted, until the live update ends: after the app was
//!   killed it is shown again at the next login.
//! - **Windows:** nothing: no balloon is raised. The title is in the tooltip of an icon in the
//!   notification area and the progress on the taskbar's button, both on the desktop, in whose
//!   place a locked session shows another.
//!
//! **[`LockScreen::ShownUnlessUserHidesContent`]**, whose `public_title` is at most
//! [`MAX_TITLE_BYTES`] bytes:
//!
//! - **Android:** everything, unless the user turned on "hide sensitive content"; then the app's
//!   icon and name, and `public_title` when given (`VISIBILITY_PRIVATE` with a public version). No
//!   text, chip text or progress reaches the public version.
//! - **iPhone:** the Lock Screen's view of a Live Activity shows `public_title`, or the app's name,
//!   alone, whatever the user's settings are; the smallest view, which StandBy draws on the Lock
//!   Screen, shows the app's icon alone; and no view shows the countdown.
//! - **A notification on Apple systems** shows the title and the text, the user's "Show Previews"
//!   setting decides what a locked screen shows of them, and `public_title` is not used.
//! - **Linux:** the notification shows the title and the text, with the portal's hint to hide the
//!   content on a locked screen, and `public_title` is not used. GNOME keeps both on the disk, as
//!   for `Hidden`.
//! - **Windows 11:** a balloon shows `public_title`, or the name of the app's program file, alone,
//!   whatever the user's settings are. Windows 10 gets no balloon, since it would keep one after
//!   the live update's end. The title and the progress are on the desktop, as for `Hidden`.
//!
//! **[`LockScreen::Shown`]** shows everything (Android's `VISIBILITY_PUBLIC`). On Windows 11 a
//! balloon shows the name of the app's program file, which a locked screen may show too, and never
//! the title or the text; Windows 10 gets no balloon.
//!
//! ## Characters
//!
//! A text may hold no control character, no line or paragraph separator (U+2028, U+2029), no
//! character that changes the direction of text (U+200E, U+200F, U+061C, U+202A to U+202E,
//! U+2066 to U+2069) and no invisible character that could hide or pad a text (U+200B, U+2060,
//! U+FEFF, U+00AD, U+3164, U+115F, U+1160, U+FFA0). The joiners U+200D and U+200C are accepted.
//! A title holds at least one character that shows something: a title of white space, joiners,
//! tag characters, variation selectors, U+180E, U+034F, U+2061 to U+2064 and U+2800 alone is
//! refused, though a text may hold them (emoji need variation selectors and tags).
//!
//! # Which live updates Android allows
//!
//! Google's rules for a Live Update: the status is ongoing, started by the user and limited in
//! time (navigation, a call, a delivery, an upload); not an ad, a chat message or an alert.

mod calls;
mod content;
mod error;
#[cfg(fuzzing)]
pub mod fuzz_entry;
mod handle;
mod limits;
pub mod platform;
mod registry;
mod status;
mod validate;
mod wipe;
mod wire;

pub use calls::{access, open_promotion_settings, request_notifications, set_channel_name};
pub use content::{LiveContent, Point, Progress, Segment};
pub use error::{ContentError, Field, LiveUpdateError};
pub use handle::{LiveUpdate, end_all, start};
pub use limits::{
    DEFAULT_STALE_AFTER_MS, MAX_BUSY_RETRIES, MAX_CHIP_TEXT_BYTES, MAX_COUNTDOWN_MS,
    MAX_LIVE_UPDATES, MAX_MESSAGE_BYTES, MAX_POINTS, MAX_PROGRESS, MAX_SEGMENTS,
    MAX_STALE_AFTER_MS, MAX_TEXT_BYTES, MAX_TITLE_BYTES, MIN_STALE_AFTER_MS,
    MIN_UPDATE_INTERVAL_MS,
};
pub use status::{Access, LiveState, Promotion, PromotionAccess, Refusal};

use framebind_core::plugin::Channel;
pub use framebind_core::plugin::LockScreen;

/// The plugin's channel: `framebind.live_update`, sensitive, with `MAX_MESSAGE_BYTES` as its
/// message limit. The platform half must declare the same name, `sensitive` flag and
/// `maxMessage`.
pub const CHANNEL: Channel =
    Channel::secret("framebind.live_update").max_message(MAX_MESSAGE_BYTES);

#[cfg(test)]
mod tests;
