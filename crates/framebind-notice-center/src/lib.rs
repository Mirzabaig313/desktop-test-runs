//! An Apple app's notification center (`UNUserNotificationCenter`), shared by the platform halves
//! of Framebind's plugins that post notifications. It owns the center's one delegate. An app
//! registers the halves and does not use this crate itself.
//!
//! # What a half does
//!
//! 1. It names its notifications in a constant ([`Names`]): the plugin's own prefix, and how many
//!    there are. A notification is a slot below that number and has the same name in every run of
//!    the app.
//! 2. It makes its [`Notices`] with a [`NoticeOwner`], which decides how a notification shows while
//!    the app is in front, and hears of taps.
//! 3. It calls [`Notices::show`], and [`Notices::begin_removal`] with [`PendingRemoval::finish`].
//!    Only [`Removal::Done`] means that the notification is certainly gone. A post can land after
//!    its show gave up on it, so `show` takes a function that runs then and can remove it. A plugin
//!    that also schedules ([`Notices::schedule`]) removes with [`Notices::begin_scheduled_removal`]
//!    and then [`Notices::begin_shown_removal`].
//! 4. When it closes, it calls [`Notices::close`] before it removes what it shows.
//!
//! ```no_run
//! # #[cfg(target_vendor = "apple")]
//! # mod half {
//! use std::sync::Arc;
//! use std::sync::atomic::{AtomicBool, Ordering};
//! use std::thread;
//! use std::time::Duration;
//!
//! use framebind_notice_center::{
//!     Arrival, Names, Notice, NoticeError, NoticeOwner, Notices, Presentation, Removal,
//!     SECOND_REMOVAL_MS, ShowAnswer, Tap,
//! };
//!
//! const NAMES: Names = Names::new("dev.framebind.example.", 4);
//!
//! struct Owner;
//!
//! impl NoticeOwner for Owner {
//!     fn present(&self, _arrival: Arrival) -> Presentation {
//!         Presentation::ListAndBanner
//!     }
//!
//!     fn tapped(&self, _tap: Tap) {}
//! }
//!
//!     /// Removes the notification for certain. Never on the main thread.
//! fn remove(notices: &Notices) {
//!     while notices.begin_removal(&[0]).finish() != Ok(Removal::Done) {
//!         // The second removal, or another try after a failure.
//!         thread::sleep(Duration::from_millis(SECOND_REMOVAL_MS.into()));
//!     }
//! }
//!
//! /// Shows it, and leaves nothing behind when that fails.
//! fn show(notices: &Arc<Notices>) -> Result<ShowAnswer, NoticeError> {
//!     let is_over = Arc::new(AtomicBool::new(false));
//!     let (late, was_given_up) = (Arc::clone(notices), Arc::clone(&is_over));
//!     let landed = move || {
//!         if was_given_up.load(Ordering::SeqCst) {
//!             thread::spawn(move || remove(&late));
//!         }
//!     };
//!     let shown = notices.show(0, true, &Notice::new("Sync finished"), landed);
//!     if shown.is_err() {
//!         is_over.store(true, Ordering::SeqCst);
//!         remove(notices);
//!     }
//!     shown
//! }
//!
//! # fn half() -> Result<(), Box<dyn std::error::Error>> {
//! let notices = Arc::new(Notices::new(NAMES, Arc::new(Owner))?);
//! show(&notices)?;
//!     // Close first, so that no show posts any more, then remove what is on screen.
//! notices.close();
//! remove(&notices);
//! # Ok(())
//! # }
//! # }
//! ```
//!
//! # The delegate
//!
//! The center has one delegate for the app. This crate sets its own only if the app has none, on
//! the main thread, before a first show and at [`Notices::claim_delegate`]. An app's own delegate
//! stays, and one that the app sets later replaces this crate's. The app's delegate then decides
//! about every notification, and no owner hears of a tap.
//!
//! While the app is in front, these do not show: a notification that no plugin has a name for, one
//! that its plugin removed, one whose owner panics, and one that an earlier run left unless its
//! owner says otherwise ([`NoticeOwner::present_left`]). Taps on a notification without an owner
//! are ignored.
//!
//! # What leaves the app
//!
//! The title, the text and the name of the group ([`Notice::thread`]) go to the system, with the
//! numbers of the run, the post and the place ([`Notice::place`]), and the due time of a scheduled
//! notification. Foundation's copies of the strings cannot be wiped. This crate keeps no copy of a
//! text, logs nothing, and returns no error message of the system's.
//!
//! # What is promised
//!
//! Nothing here is: the crate is for the halves of Framebind's own plugins. It is outside the
//! version promise that `framebind-core`'s crate doc states and may change in any release.
//!
//! On systems other than Apple's there is no notification center and `Notices` has no constructor.
//! The rest builds and is tested there.
#![deny(unsafe_code)]
#![warn(missing_docs)]
#![warn(missing_debug_implementations)]

mod background;
mod guard;
mod names;
mod notices;
mod owners;
#[cfg(target_vendor = "apple")]
#[expect(
    unsafe_code,
    reason = "UserNotifications, declared by hand, its completion blocks, the center's delegate, \
              and UIKit's settings page"
)]
mod system;
/// For the halves' tests, [outside the version promise](crate#what-is-promised).
pub mod testing;
/// For Framebind's own halves, [outside the version promise](crate#what-is-promised).
pub mod wait;

/// For Framebind's own halves, [outside the version promise](crate#what-is-promised).
pub use names::{MAX_NOTICE_NAMES, Names};
/// For Framebind's own halves, [outside the version promise](crate#what-is-promised).
pub use notices::{
    Authorization, MAX_DUE_SHOW_WAIT_MS, MAX_NOTICE_WAIT_MS, Notice, NoticeError, Notices,
    PendingRemoval, Removal, SECOND_REMOVAL_MS, ShowAnswer,
};
/// For Framebind's own halves, [outside the version promise](crate#what-is-promised).
pub use owners::{Arrival, MAX_NOTICE_OWNERS, NoticeOwner, Presentation, RegisterError, Tap};
