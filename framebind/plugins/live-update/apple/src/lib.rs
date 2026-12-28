//! The Live Updates plugin's platform half for Apple systems (iPhone, Mac Catalyst and macOS): a
//! Live Activity on an iPhone that has them on, and a notification everywhere else. The twin of the
//! Kotlin class `LiveUpdatePlugin`, on the same channel and wire.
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
//! The app links UserNotifications itself: a static library's own link line does not reach the
//! `swiftc` link of an Apple app. The crate's manifest names it under
//! `[package.metadata.framebind.apple]`. An iPhone app also compiles the Swift functions that
//! `include/framebind_live_activity.h` declares, since ActivityKit has a Swift interface only. An
//! iPhone app without them does not link; Mac Catalyst and the Mac do not use them.
//!
//! **Lock screen.** Apple has no way to keep one notification or Live Activity off the lock screen.
//! A live update left at `LockScreen::Hidden`, the default, is posted all the same: its title, in a
//! Live Activity also its progress, and never its text, its chip text or its countdown, on the
//! unlocked screen either. A title that must not show on a locked screen does not go in a live
//! update.
//!
//! What the calls do on Apple systems:
//!
//! - **`access`:** `notifications` is whether the app may post notifications; `promotion` is whether
//!   Live Activities are on: `Unsupported` on the Mac, on Catalyst, before iOS 16.2 and in an app
//!   that is not built for them: without `NSSupportsLiveActivities` in its `Info.plist`, or without
//!   the plugin's widget extension.
//! - **`request_notifications`** shows the system's dialog the first time. The calls after it do not
//!   wait for the user.
//! - **`open_promotion_settings`** opens the app's page in an iPhone's Settings. The Mac and Catalyst
//!   have no such page.
//! - **A show** is a Live Activity where they are on, whether or not the app may post notifications,
//!   and else a notification, also when ActivityKit refuses the activity for good. It shows the title
//!   and the text: no chip, no progress and no countdown. A live update keeps the form its first
//!   show had. The first show of a notification raises a banner; a later one replaces it in
//!   Notification Center with neither banner nor sound.
//! - **An end** asks both for the removal at once. It succeeds once the system no longer lists the
//!   notification and says that the Live Activity is dismissed. While one is known to be on screen it
//!   fails, and is made again until it succeeds, as long as the app runs.
//!
//! **When the app quits, and when it starts.** A live update stays on screen when the app is killed,
//! and it can stay after a normal quit: the process can end before the removal is out. An app calls
//! [`end_all`](framebind_plugin_live_update::end_all) and waits for its answer before it quits, and
//! calls it again when it starts, which removes what an earlier run left. The README says what an app
//! does at lock, in the background and with two instances.
//!
//! **The notification center's delegate.** The system shows a notification while the app is in front
//! only when the center's one delegate says so. When the app has set none, this half sets the one of
//! `framebind-notice-center` before the first show of each live update. That one shows the
//! notifications of Framebind's plugins, no others; a tap on a live update opens the app and tells it
//! nothing. An app that posts notifications of its own, or wants their taps, sets its own delegate
//! when it launches: this half leaves it in place, and it also replaces the plugins' when it is set
//! later. It then decides about this half's notifications too, whose identifiers start with
//! `dev.framebind.live_update.`; one that it lets through after the live update's end can stay until
//! the next end.
//!
//! **What leaves the app.** The texts go to the system: to notification services, or to ActivityKit
//! and the app's own widget extension. A live update left at `Hidden` sends its title, and its
//! progress to a Live Activity. The system may keep a history of them after the end, and shows a Live
//! Activity on other devices too: a paired Apple Watch, CarPlay and a paired Mac's menu bar. The
//! strings Foundation and Swift hold cannot be wiped; this crate copies no text of its own. Nothing
//! is logged.
//!
//! A program with no bundle identifier, such as a command line tool, has no notification center: its
//! calls are answered `PluginError::Missing`. Off Apple systems the crate builds, and its half
//! answers every call the same way; its tests, with a fake system, run on every host.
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
