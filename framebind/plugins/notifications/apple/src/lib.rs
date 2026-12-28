//! The notifications plugin's platform half for Apple systems (iPhone, Mac Catalyst and macOS),
//! over the app's notification center (UserNotifications).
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
//! The app links UserNotifications itself, as `[package.metadata.framebind.apple]` in the crate's
//! manifest says. A program with no bundle identifier, such as a command line tool, and every other
//! system have no notification center: each call is answered as if no half were registered.
//!
//! **Lock screen.** Apple has no way to keep one notification off the lock screen: the user's "Show
//! Previews" setting decides for all of them. **A notification left at `LockScreen::Hidden`, the
//! default, is posted with its title and never with its text,** also on the unlocked screen. So put
//! nothing in a title that must not show on a locked screen. `ShownUnlessUserHidesContent` and
//! `Shown` post the title and the text; `public_title` is not used.
//!
//! **`remove` and `clear`** take away what is scheduled and what is on screen, from earlier runs
//! too, and succeed once the system lists neither. They are made once more a second later where one
//! can still be on its way, and one that fails is repeated while the app runs. On an iPhone the app
//! stays awake for it when it calls `clear` as it goes to the background. A close removes only what
//! a `clear` or a `remove` still owes, and a new run removes nothing by itself, so an app that
//! starts locked calls `clear` at its start. The README lists what no removal reaches.
//!
//! **The notification center's delegate.** An app has one, which decides what shows while the app
//! is in front and hears of the taps. The half sets its own as it is made, where the app has none.
//! A delegate of the app's stays in place and replaces the half's when it is set later: it then
//! decides about this half's notifications too, whose identifiers start with
//! `dev.framebind.notifications.`, no tap reaches `on_tap`, and `abilities` says
//! `tells_place_of_tap: false`.
//!
//! **What leaves the app.** The title, the text where the mode allows it, the channel's id and
//! numbers go to notification services: the place, and which post of which run of the app it is.
//! The strings that Foundation holds cannot be wiped; this crate copies no text. Nothing is logged.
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
