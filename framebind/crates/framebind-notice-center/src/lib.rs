//! An Apple app's notification center, for the platform halves of Framebind's plugins that post
//! notifications: the calls of UserNotifications, when a notification is gone for certain, and the
//! center's one delegate, which every such plugin of an app shares. An app does not use this crate:
//! it registers the halves, which do.
//!
//! # What a half does
//!
//! 1. It names its notifications in a constant ([`Names`]): a prefix of the plugin's own and how
//!    many it has. A notification is a slot below that number, and has one name in every run of the
//!    app.
//! 2. It makes its [`Notices`] with an owner ([`NoticeOwner`]), which the delegate asks how one of
//!    them shows while the app is in front, and tells of a tap.
//! 3. It calls [`Notices::show`], and [`Notices::begin_removal`] with [`PendingRemoval::finish`].
//!    A removal answers [`Removal::Done`] only when the notification is gone for certain. A post
//!    can land after its show gave up on it: what the half gives `show` for that removes it.
//!    A plugin that schedules ([`Notices::schedule`]) removes with
//!    [`Notices::begin_scheduled_removal`] and then [`Notices::begin_shown_removal`].
//! 4. It calls [`Notices::close`] as it closes, before it removes what it shows.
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
//! /// Removes the notification for certain. Never on the main thread.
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
//! // The half closes: no show posts from here on, and then what is on screen goes.
//! notices.close();
//! remove(&notices);
//! # Ok(())
//! # }
//! # }
//! ```
//!
//! # The delegate
//!
//! The center has one delegate for the app. This crate sets its own only where the app has none, on
//! the main thread, before a first show and at [`Notices::claim_delegate`]. A delegate of the app's
//! stays in place, and one that the app sets later takes the place of this crate's. Then the app's
//! decides about every notification, and no owner hears of a tap.
//!
//! A notification that no plugin has a name for does not show while the app is in front, and nobody
//! hears of its tap, as with no delegate. One that its plugin removed does not show either, nor one
//! whose owner panics, nor one that an earlier run left unless its owner says how
//! ([`NoticeOwner::present_left`]).
//!
//! # What leaves the app
//!
//! The title, the text and the name of the group ([`Notice::thread`]) go to notification services,
//! with the numbers of the run, of the post and of the place ([`Notice::place`]). The strings that
//! Foundation holds of them cannot be wiped; this crate copies no text of its own. Nothing is
//! logged, and no error holds a message of the system's.
//!
//! # What is promised
//!
//! Nothing here is: the crate is for the halves of Framebind's own plugins, outside the version
//! promise that `framebind-core`'s crate doc states, and may change in any release. It holds only
//! what more than one of them needs.
//!
//! On any system but Apple's the crate has no notification center: what knows no system builds and
//! is tested there, and `Notices` has no constructor.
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
