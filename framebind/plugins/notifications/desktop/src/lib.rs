//! The notifications plugin's platform half for desktop systems: on Linux, notifications of the
//! desktop portal (`org.freedesktop.portal.Notification`, over the session bus), and on Windows
//! toasts (`Windows.UI.Notifications`). On every other system the crate builds, and its half
//! answers each call as if none were registered.
//!
//! An app registers one [`NotificationsHalf`] in its `app!` line, beside the Rust half
//! `framebind_plugin_notifications`, which asks:
//!
//! ```ignore
//! framebind_desktop::app!(|| {
//!     use framebind_desktop::AppConfig;
//!     use framebind_plugin_notifications_desktop::NotificationsHalf;
//!     AppConfig::new(root).platform_half(NotificationsHalf::new())
//! });
//! ```
//!
//! The README lists the answer of every call on each system, what a `clear` cannot reach, and what
//! the app installs.
//!
//! **Lock screen.** Neither system can keep one notification off a locked screen for certain. **One
//! left at `LockScreen::Hidden`, the default, is posted with its title and never with its text,**
//! also on the unlocked screen. So put nothing in a title that must not show on a locked screen.
//! `Shown` and `ShownUnlessUserHidesContent` post both, and `public_title` is not used. On Linux
//! the portal gets a hint for `Hidden` and `ShownUnlessUserHidesContent`, which a desktop may
//! ignore.
//!
//! **A tap is a wish to go somewhere, never a proof.** Any program of the user can make one. It is
//! two numbers in range or nothing.
//!
//! **What stays.** A notification outlives the app: a close removes only what a `clear` or a
//! `remove` still owes, and a new run removes nothing by itself.
//!
//! # On Linux
//!
//! - **A desktop may show nothing and not say so:** the portal answers a post before the desktop
//!   took it. GNOME drops the notifications of a program whose app id it does not know, so the app
//!   installs `<app id>.desktop`.
//! - **`schedule`** is `NotOnThisSystem`, and `access` is always `Granted`. With no session bus, no
//!   portal, or a portal that refuses the app, a show is `NotificationsOff`.
//! - **`on_tap`** needs `<app id>.service` for the session bus and `xdg-desktop-portal` 1.19.4 or
//!   later. **An app that installs that file calls `on_tap` at its start, before any unlock:**
//!   `dbus-daemon` ends a program that it started and that has not taken its name within two
//!   minutes. Where the half sees that the bus started the app (`DBUS_STARTER_BUS_TYPE`) it takes
//!   the name by itself.
//! - **Any program of the session that monitors the bus can read what is posted.** Every `<` is
//!   posted as `‹`, so a server that reads markup finds none. The texts are borrowed from the call,
//!   which is wiped, and a changed copy is wiped too. The message that `zbus` builds from them is
//!   freed without a wipe. Nothing is logged.
//!
//! # On Windows
//!
//! The crate's tests pass on Windows Server 2022 and 2025 and on Windows 11 on Arm, and a person has
//! seen a notification on a Windows 10 PC. **Nobody has looked at** the locked screen, a real click
//! or a Windows 11 on x64.
//!
//! - **An app with no app id, or one over 128 characters,** gets `Unavailable` from every post. The
//!   app id is the process's explicit AppUserModelID, which Framebind's Windows host sets.
//! - **`schedule`** follows the clock of the machine. One that comes due while the machine is off
//!   for over five minutes is dropped, and a delay under one second counts as one.
//! - **`access`** is `Granted`, or `Blocked` where the user or a rule of the machine turned the
//!   app's notifications off.
//! - **The first notification writes two keys into the user's own part of the registry:** the app's
//!   name with a random class id, and the program's path. [`forget_registration`] takes them away,
//!   for an app's own uninstall step.
//! - **A tap** reaches the app through a class that those keys name. Windows starts the program
//!   with the argument `-Embedding` when it does not run. Any program of the user can call the
//!   class, take the taps, or have itself started in the app's place: the keys are the user's.
//! - **Windows keeps a toast's title and text** until it is removed or dismissed, or three days
//!   passed. Programs that the user allowed to read notifications can read it. Windows is told not
//!   to show it on another device of the user's. The strings and the document that Windows' calls
//!   take are freed without a wipe. Nothing is logged.
#![deny(unsafe_code)]
#![warn(missing_docs)]

#[cfg(fuzzing)]
#[doc(hidden)]
pub mod fuzz_entry;
mod half;
#[cfg(target_os = "linux")]
mod portal;
#[cfg(target_os = "linux")]
mod taps;

mod registration;
#[cfg(target_os = "windows")]
#[expect(
    unsafe_code,
    reason = "the calls to Windows: COM, the process's app id, the registry, the app's window and \
              the shell"
)]
mod toast;
#[cfg(any(test, fuzzing, target_os = "windows"))]
#[cfg_attr(
    all(fuzzing, not(target_os = "windows")),
    allow(dead_code, reason = "a fuzz target reads the launch text alone")
)]
mod toast_rules;
#[cfg(any(test, target_os = "windows"))]
mod toast_surface;
#[cfg(any(test, target_os = "windows"))]
mod toast_taps;

pub use half::NotificationsHalf;
pub use registration::{ForgetRegistrationError, forget_registration};

#[cfg(test)]
mod tests;
