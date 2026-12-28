//! The notifications plugin's platform half for Apple systems (iPhone, Mac Catalyst and macOS),
//! over the app's notification center (UserNotifications), which `framebind-notice-center` calls.
//!
//! An app registers one [`NotificationsHalf`] in its `app!` line, beside the Rust half
//! `framebind_plugin_notifications`, which asks:
//!
//! ```ignore
//! framebind_apple::app!(|| {
//!     use framebind_apple::AppConfig;
//!     use framebind_plugin_notifications_apple::NotificationsHalf;
//!     AppConfig::new(root).platform_half(NotificationsHalf::new())
//! });
//! ```
//!
//! The app links UserNotifications itself: a static library's own link line does not reach the
//! `swiftc` link of an Apple app. The crate's manifest names it under
//! `[package.metadata.framebind.apple]`.
//!
//! **Lock screen.** Apple has no way to keep one notification off the lock screen: the user's "Show
//! Previews" setting decides what a locked screen shows of all of them. **A notification left at
//! `LockScreen::Hidden`, the default, is posted with its title and never with its text,** on the
//! unlocked screen either. So a title that must not show on a locked screen does not go in a
//! notification. At `ShownUnlessUserHidesContent` and at `Shown` the title and the text are posted;
//! `public_title` is not used. `abilities` says `hides_on_lock_screen: false`.
//!
//! What the calls do:
//!
//! - **`show`** posts one notification for each id, in the place of the one before, with a banner
//!   and the system's sound. One of a `Silent` channel goes to the list alone, and `Urgent` is as
//!   `Normal`, since the level above it needs an entitlement. The channel's id groups its
//!   notifications; its name is not used. While the app is in front a banner has no sound. With
//!   notifications turned off, and before the user was asked, the answer is
//!   `NotificationError::NotificationsOff`.
//! - **`schedule`** has the system show it at its time, also when the app is closed.
//! - **`remove` and `clear`** take away what is scheduled and what is on screen, from earlier runs
//!   too, and succeed once the system lists neither. They are made once more a second later where
//!   one can still be on its way: a post of this run, or a scheduled one whose time had just come.
//!   One that fails is made again while the app runs. On an iPhone the app stays awake for it when
//!   it calls `clear` as it goes to the background.
//! - **`request_access`** shows the system's dialog the first time. The calls after it do not wait
//!   for the user. The system asks once for an app: after a no, `access` is `Blocked`.
//! - **`open_settings`** opens the page for the app's notifications in an iPhone's settings. The
//!   Mac and Mac Catalyst have no such page.
//! - **`on_tap`** gets the id and the place of the notification that the user tapped, also when the
//!   tap started the app and the half was made on the main thread before the launch ended. A tap is
//!   a wish to go somewhere and no proof of who the user is: an app that is locked stays locked.
//!
//! **The notification center's delegate.** An app has one, which decides what shows while the app
//! is in front and hears of the taps. This half has `framebind-notice-center` set its own as it is
//! made, where the app has none. A delegate of the app's stays in place, and one that it sets later
//! takes the other's: it then decides about this half's notifications too, whose identifiers start
//! with `dev.framebind.notifications.`, no tap reaches `on_tap`, and `abilities` says
//! `tells_place_of_tap: false`.
//!
//! **What stays.** A notification outlives the app: a close removes only what a `clear` or a
//! `remove` still owes. An app that starts locked calls `clear` at its start, since a new run
//! removes nothing by itself. What no removal reaches is in the README.
//!
//! **What leaves the app.** The title, the text where the mode allows it, the channel's id and
//! numbers go to notification services: the place, and which post of which run of the app it is.
//! The strings that Foundation holds cannot be wiped; this crate copies no text. Nothing is logged.
//!
//! **Threads.** Every call to the system runs on a thread of the engine's
//! (`framebind_plugin_notifications::platform`), and never on the UI thread. At rest there is no
//! thread of the half's and no timer.
//!
//! A program with no bundle identifier, such as a command line tool, has no notification center:
//! its calls are answered `PluginError::Missing`. Off Apple systems the crate builds, and its half
//! answers every call the same way; its tests, with a fake center, run on every host.
#![forbid(unsafe_code)]
#![warn(missing_docs)]
#![warn(missing_debug_implementations)]

mod half;
#[cfg_attr(
    not(any(target_vendor = "apple", test)),
    expect(dead_code, reason = "only Apple systems have a notification center")
)]
mod notice;
#[cfg_attr(
    not(any(target_vendor = "apple", test)),
    expect(dead_code, reason = "only Apple systems have the surface")
)]
mod surface;

pub use half::NotificationsHalf;

#[cfg(test)]
mod tests;
