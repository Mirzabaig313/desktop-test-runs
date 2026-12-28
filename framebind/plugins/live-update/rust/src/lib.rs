#![forbid(unsafe_code)]
#![warn(missing_docs)]
//! Live Updates: an app starts, updates and ends a live status (an upload, a sync, a timer, a
//! journey with segments and points) that the system draws in its own status surfaces.
//!
//! This is the app's half of the plugin; a platform half answers on the same channel, which the app
//! registers with `AppConfig::platform_half` or, on Android, lists in its activity.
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
//! [`start`] takes one of [`MAX_LIVE_UPDATES`] slots and returns a [`LiveUpdate`], whose drop ends
//! the live update. [`LiveUpdate::state`] reads a signal, so a screen that shows it updates itself.
//! [`end_all`] ends every live update, for lock and sign-out.
//!
//! Every function and method runs on the UI thread inside the runtime, and panics outside it. A
//! live update outlives the screen that started it. There is no foreground service: updates go on
//! while the app is open, while a countdown is drawn by the system and keeps running in the
//! background.
//!
//! # Pacing
//!
//! Each live update has at most one show in flight and one content waiting. A newer update replaces
//! the waiting content, and the newest is sent when the answer comes, so the last state always
//! lands. The platform half answers a show [`MIN_UPDATE_INTERVAL_MS`] after its post, which keeps
//! the app under Android's limit of 5 updates a second. No timer of the app is involved. A show
//! that a full queue refuses is sent again at most [`MAX_BUSY_RETRIES`] times in a row.
//!
//! An end is never given up while the app runs. One that a full queue refuses counts as one of the
//! [`MAX_LIVE_UPDATES`], and is sent again when the plugin next runs, or after a wait of a second
//! that doubles up to a minute. That needs no frame, no call of the app and no foreground.
//!
//! # Updates while the app is in the background
//!
//! A frame ticker ([`Ticker::sleep`](framebind_core::Ticker::sleep)) and an
//! [`after`](framebind_core::after) timer need frames, and the Android host draws none while the
//! app is in the background (unless the app keeps its text there,
//! `AppConfig::keep_text_in_background`) or has no surface. So step a live update that must go on
//! in the background from a thread. It sends a message through a
//! [`UiSender`](framebind_core::UiSender), whose receiver runs on the UI thread with a frame or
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
//!     // One named thread, with an end. It leaves earlier when the screen is gone (`Closed`), and
//!     // skips a step that is refused as `Full`.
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
//! # Text leaves the app
//!
//! Every text in a live update is handed to the system, shown outside the app (the notification
//! shade, the status chip, the phone maker's island, screenshots of the unlocked phone) and read by
//! every app the user gave notification access. Never put secret or private data in it.
//!
//! By default ([`LockScreen::Hidden`]) nothing reaches the lock screen on Android and Windows. The
//! iPhone, Mac Catalyst, the Mac and Linux cannot keep one live update off the lock screen. There
//! its title shows, on an iPhone's Live Activity with the progress, and the plugin posts nothing
//! else of it.
//!
//! ## What each mode shows on each system
//!
//! **[`LockScreen::Hidden`]**, the default:
//!
//! - **Android:** nothing on a secure lock screen and while the screen is shared
//!   (`VISIBILITY_SECRET`).
//! - **iPhone, Mac Catalyst and Mac:** the title can show. A Live Activity draws the progress, a
//!   notification does not. The text, the chip text and the countdown are not posted, so the
//!   unlocked screen does not show them either.
//! - **Linux:** the same, with no progress. The plugin sets the desktop portal's hint to keep the
//!   notification off the lock screen, which the desktop may ignore. GNOME keeps the title on the
//!   disk, unencrypted, until the live update ends: after the app was killed it is shown again at
//!   the next login.
//! - **Windows:** nothing: no balloon is raised. The title is in the tooltip of an icon in the
//!   notification area and the progress on the taskbar's button, both on the desktop, which a
//!   locked session does not show.
//!
//! **[`LockScreen::ShownUnlessUserHidesContent`]**, whose `public_title` is at most
//! [`MAX_TITLE_BYTES`] bytes:
//!
//! - **Android:** everything, unless the user turned on "hide sensitive content"; then the app's
//!   icon and name, and `public_title` when given (`VISIBILITY_PRIVATE` with a public version).
//! - **iPhone:** the Lock Screen's view of a Live Activity shows only `public_title`, or the app's
//!   name, whatever the user's settings are. The smallest view, which StandBy draws on the Lock
//!   Screen, shows only the app's icon. No view shows the countdown.
//! - **A notification on Apple systems** shows the title and the text. The user's "Show Previews"
//!   setting decides what a locked screen shows of them, and `public_title` is not used.
//! - **Linux:** the title and the text, with the portal's hint to hide the content on a locked
//!   screen. `public_title` is not used. GNOME keeps both on the disk, as for `Hidden`.
//! - **Windows 11:** a balloon shows only `public_title`, or the name of the app's program file,
//!   whatever the user's settings are. Windows 10 gets no balloon, since it would keep one after
//!   the live update's end. The title and the progress are on the desktop, as for `Hidden`.
//!
//! **[`LockScreen::Shown`]** shows everything (Android's `VISIBILITY_PUBLIC`). On Windows 11 a
//! balloon shows the name of the app's program file, which a locked screen may show too, and never
//! the title or the text. Windows 10 gets no balloon.
//!
//! ## Characters
//!
//! A text may hold no control character, no line or paragraph separator (U+2028, U+2029), no
//! character that changes the direction of text (U+200E, U+200F, U+061C, U+202A to U+202E, U+2066
//! to U+2069) and no invisible character that could hide or pad a text (U+200B, U+2060, U+FEFF,
//! U+00AD, U+3164, U+115F, U+1160, U+FFA0). The joiners U+200D and U+200C are accepted.
//!
//! A title also needs at least one character that shows something: white space, joiners, tag
//! characters, variation selectors, U+180E, U+034F, U+2061 to U+2064 and U+2800 do not count.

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

/// The plugin's channel. Every platform half declares the same name, sensitivity and limit.
pub const CHANNEL: Channel =
    Channel::secret("framebind.live_update").max_message(MAX_MESSAGE_BYTES);

#[cfg(test)]
mod tests;
