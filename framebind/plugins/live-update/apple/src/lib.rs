//! The Live Updates plugin's platform half for Apple systems (iPhone, Mac Catalyst and macOS): a
//! Live Activity on an iPhone that has them on, and a notification everywhere else.
//!
//! An app registers one [`LiveUpdateHalf`] in its `app!` line, beside the Rust half
//! `framebind_plugin_live_update`, which asks:
//!
//! ```ignore
//! framebind_apple::app!(|| {
//!     use framebind_apple::AppConfig;
//!     use framebind_plugin_live_update_apple::LiveUpdateHalf;
//!     AppConfig::new(root).platform_half(LiveUpdateHalf::new())
//! });
//! ```
//!
//! The app links UserNotifications itself, as `[package.metadata.framebind.apple]` in the crate's
//! manifest says. An iPhone app also compiles the Swift functions that
//! `include/framebind_live_activity.h` declares, since ActivityKit has only a Swift interface;
//! without them it does not link. A program with no bundle identifier has no notification center,
//! and off Apple systems there is none: each call is answered as if no half were registered.
//!
//! **Lock screen.** Apple has no way to keep one notification or Live Activity off the lock screen.
//! **A live update left at `LockScreen::Hidden`, the default, is posted all the same:** its title,
//! in a Live Activity also its progress, and never its text, its chip text or its countdown, also
//! on the unlocked screen. So put nothing in a title that must not show on a locked screen.
//!
//! **A show** is a Live Activity where they are on, whether or not the app may post notifications,
//! and else a notification, also when ActivityKit refuses the activity for good. A notification
//! shows the title and the text, with no chip, no progress and no countdown. A live update keeps
//! the form its first show had.
//!
//! **An end** succeeds once the system no longer lists the notification and says that the Live
//! Activity is dismissed. Otherwise it fails, and is repeated as long as the app runs.
//!
//! **When the app quits, and when it starts.** A live update stays on screen when the app is
//! killed, and it can stay after a normal quit: the process can end before the removal is out. Call
//! [`end_all`](framebind_plugin_live_update::end_all) and wait for its answer before the app quits,
//! and call it again when it starts, which removes what an earlier run left. The README says what
//! to do at lock, in the background and with two instances.
//!
//! **The notification center's delegate.** An app has one, which decides what shows while the app
//! is in front. When the app has set none, this half sets one that shows the notifications of
//! Framebind's plugins and no others. A delegate of the app's stays in place, and replaces the
//! half's when it is set later. It then decides about this half's notifications too, whose
//! identifiers start with `dev.framebind.live_update.`; one that it lets through after the live
//! update's end can stay until the next end.
//!
//! **What leaves the app.** The texts go to notification services, or to ActivityKit and the app's
//! own widget extension. The system may keep a history of them after the end, and shows a Live
//! Activity on other devices too: a paired Apple Watch, CarPlay and a paired Mac's menu bar. The
//! strings Foundation and Swift hold cannot be wiped; this crate copies no text of its own. Nothing
//! is logged.
#![deny(unsafe_code)]
#![warn(missing_docs)]

#[cfg_attr(
    not(any(target_vendor = "apple", test)),
    expect(dead_code, reason = "only Apple systems have Live Activities")
)]
mod activity;
mod failure;
mod half;
#[cfg_attr(
    not(any(target_vendor = "apple", test)),
    expect(dead_code, reason = "only Apple systems have a notification center")
)]
mod notice;
#[cfg(any(all(target_os = "ios", not(target_abi = "macabi")), test))]
#[expect(
    unsafe_code,
    reason = "the C functions of the app's Swift code over ActivityKit, and their completion"
)]
mod shim;
#[cfg_attr(
    not(any(target_vendor = "apple", test)),
    expect(dead_code, reason = "only Apple systems have the surface")
)]
mod surface;

pub use half::LiveUpdateHalf;

#[cfg(test)]
mod tests;
