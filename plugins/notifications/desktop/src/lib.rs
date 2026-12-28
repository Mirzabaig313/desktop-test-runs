//! The notifications plugin's platform half for desktop systems: on Linux, notifications of the
//! desktop portal (`org.freedesktop.portal.Notification`, over the session bus), and on Windows
//! toasts (`Windows.UI.Notifications`). On every other system the crate builds, and its half answers
//! each call as with no half.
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
//! # On Linux
//!
//! **Lock screen.** Linux has no certain way to keep one notification off the lock screen: the
//! portal has a hint for it, which a desktop may ignore, and a portal of the interface's version 1
//! has none. **A notification left at `LockScreen::Hidden`, the default, is posted with its title
//! and that hint, and never with its text,** on the unlocked screen either. So a title that must
//! not show on a locked screen does not go in a notification. `ShownUnlessUserHidesContent` posts
//! the title and the text with the hint to hide the content, `Shown` posts both with no hint, and
//! `public_title` is not used.
//!
//! What the calls do:
//!
//! - **`show`** posts one notification for each id, in the place of the one before. A channel's
//!   importance is its priority: low, normal or high. Its id and its name are not used.
//! - **`schedule`** answers `NotificationError::NotOnThisSystem`: the portal has no such call, and
//!   the half runs no timer in its place.
//! - **`remove` and `clear`** ask the portal, for the one name or for all 24, so they reach what an
//!   earlier run of the app left. They ask once more a second later, since a removal can overtake
//!   the post before it. A removal is held back until its post is half a second old, since the GTK
//!   and the KDE portal lose one for good that is removed sooner. One that fails is made again
//!   while the app runs.
//! - **`access`** says `Granted`: the system has no permission to ask for, and the portal tells no
//!   app whether its notifications show. `request_access` answers the same and asks nobody, and
//!   `open_settings` opens nothing.
//! - **`on_tap`** hears each tap, also the one that started the app, where the app installs
//!   `<app id>.service` for the session bus and the portal is 1.19.4 or later. `tells_place_of_tap`
//!   says whether it does. The other **`abilities`** are false.
//! - With no session bus, no portal, or a portal that refuses the app, a show is answered
//!   `NotificationError::NotificationsOff`.
//!
//! **A desktop may show nothing and not say so.** The portal answers a post before the desktop took
//! it. GNOME drops the notifications of a program whose app id it does not know, and the show has
//! succeeded all the same. The app installs `<app id>.desktop`, and the host sets the app id, which
//! the half tells the portal (`xdg-desktop-portal` 1.19.4 and later).
//!
//! **A tap.** While the app listens the half has the app id as its name on the session bus, and what
//! it posts has an action there with two numbers, the id and the place. Any program of the user can
//! call it: a tap is a wish to go somewhere and never a proof. Every other call is refused, and no
//! text of one is used but the activation token, which `framebind-portal` keeps for the window.
//! Without the service file, where another program has the name, and with a portal before 1.19.4, no
//! notification has the action. The README says what is in the file, and why such a portal gets none.
//!
//! **An app that installs that file calls `on_tap` at its start, before any unlock.** `dbus-daemon`
//! ends a program that it started and that has not taken its name within two minutes. Where the half
//! sees that the bus started the app (`DBUS_STARTER_BUS_TYPE`) it takes the name by itself, holds it
//! until the close and keeps the newest tap for `on_tap`.
//!
//! **What stays.** A notification outlives the app: a close removes only what a `clear` or a
//! `remove` still owes. What no removal reaches is in the README: a history of the desktop's own,
//! what another app id posted, and a post that the notification server was slow to take.
//!
//! **What leaves the app.** What a show posts goes to the portal and to the desktop's notification
//! server, and any program of the session that monitors the bus can read it. Every `<`
//! is posted as `‹`, so a server that reads markup in a text finds none. The texts are
//! borrowed from the call, which is wiped, and a changed copy is wiped too. The message that `zbus`
//! builds from them is freed without a wipe. Nothing is logged.
//!
//! **Threads.** Every call to the portal runs on a thread of the engine's
//! (`framebind_plugin_notifications::platform`), never on the UI thread, over a connection of its
//! own that ends with it. At rest an app that does not listen for taps has no thread of the half's,
//! no timer and no connection. One that listens has `framebind-notice-taps` with one connection, both
//! asleep until a call comes, until it stops listening or closes, and so has one that the bus started,
//! until it closes. One more thread,
//! `framebind-notice-late`, starts only when the portal did not answer a post within
//! 2,000 ms: it waits for that answer over the post's connection, so that a post which lands after
//! its `clear` is removed. There is one for each of the 24 ids at most, and each ends with the
//! answer, the connection or the half's close.
//!
//! # On Windows
//!
//! The crate's tests pass on Windows Server 2022 and 2025 and on a Windows 11 on Arm (2026-12-27), and
//! there an app of Framebind's posted a notification and heard a click on it, made by a program
//! (2026-12-28). A person has seen a notification of the gallery on a Windows 10 PC. **Nobody has looked
//! at** the locked screen, a real click with the window in front, or a Windows 11 on x64. The README has
//! the list.
//!
//! **Lock screen.** No property of a toast keeps it off a locked screen; the user's settings decide.
//! **A notification left at `LockScreen::Hidden`, the default, is posted with its title and never
//! with its text,** on the unlocked screen either. The other two modes post both, and
//! `public_title` is not used.
//!
//! What the calls do:
//!
//! - **`show`** raises a toast in the place of the one with its id. One of a `Silent` channel goes
//!   to the notification center with no banner; `Normal` and `Urgent` are the same. A channel's id
//!   and name are not used.
//! - **`schedule`** hands the toast to Windows, which shows it also when the app is closed, by the
//!   clock of the machine. One that comes while the machine is off for over five minutes is dropped.
//!   A delay under one second counts as one. A show or a schedule of an id whose scheduled one has
//!   just come due waits until that is there, about a second at most, so that the newer one stays.
//! - **`remove` and `clear`** reach what an earlier run left, shown and scheduled, and look until it
//!   is gone, at most two seconds each. They ask once more a second later.
//! - **`access`** is `Granted`, or `Blocked` where the user or a rule of the machine turned the app's
//!   notifications off. `request_access` answers the same and asks nobody, and `open_settings` opens
//!   Windows' page for notifications.
//! - **`on_tap`** hears each tap, also the one that started the app. Until the app listens the newest
//!   one waits.
//! - **`abilities`**: `schedules_while_closed` and `reports_when_off` are true, and
//!   `tells_place_of_tap` unless Windows refused the app's class.
//! - **An app with no app id, or one over 128 characters,** is answered as with no half. The app id
//!   is the process's explicit AppUserModelID, which Framebind's Windows host sets from the app's
//!   window identity.
//!
//! **What stays installed.** The first notification, and nothing before it, writes two keys into the
//! user's own part of the registry: the app's name with a random class id, and the program's path.
//! [`forget_registration`] takes them away, for an app's own uninstall step. A program that is
//! deleted by hand leaves them.
//!
//! **A tap.** Windows calls a class of the app's own, which those keys name, and starts the program
//! with the argument `-Embedding` when it does not run. The half has that class from the app's start to
//! its close, so a click on a running app starts no second copy. Any program of the user can call it:
//! **a tap is a wish to go somewhere and never a proof.** It is two numbers in range or nothing. Such a
//! program can also take the taps, or have itself started in the app's place: the keys are the user's.
//! The app's window comes to the front as far as Windows lets it.
//!
//! **What leaves the app.** Windows has a toast's title and text until it is removed or dismissed, or
//! three days passed. Programs that the user allowed to read notifications can read it. A toast is
//! marked so that Windows does not show it on another device of the user's. The texts are borrowed
//! from the call, which is wiped; the strings and the document that Windows' calls take are freed
//! without a wipe. Nothing is logged.
//!
//! **Threads.** Every call runs on a thread of the engine's, never on the UI thread. The first show
//! asks the app's window for its title, which waits for the UI thread. As the app starts
//! `framebind-notice-class` looks for the app id and the keys, for ten seconds at most, and
//! `framebind-notice-taps` is there from a tap to its telling. At rest the half has no thread and no
//! timer; the process keeps COM's multithreaded apartment, whose own threads wait for a call.
#![deny(unsafe_code)]
#![warn(missing_docs)]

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
#[cfg(any(test, target_os = "windows"))]
mod toast_rules;
#[cfg(any(test, target_os = "windows"))]
mod toast_surface;
#[cfg(any(test, target_os = "windows"))]
mod toast_taps;

pub use half::NotificationsHalf;
pub use registration::{ForgetRegistrationError, forget_registration};

#[cfg(test)]
mod tests;
