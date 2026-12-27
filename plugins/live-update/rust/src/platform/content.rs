//! The content of a live update as a platform half posts it: the same fields as
//! [`LiveContent`](crate::LiveContent), with each text borrowed.
//!
//! A half's texts stay in the call's payload, which wipes itself, so no copy of them is made. The
//! rules (`validate`) and the wire (`wire::show`, `decode`) are written once, over this form.

use std::borrow::Cow;
use std::fmt;

use framebind_core::plugin::LockScreen;

use crate::limits::{COUNTDOWN_GRACE_MS, DEFAULT_STALE_AFTER_MS};
use crate::{LiveContent, Progress};

/// What a [`LiveSurface`](super::LiveSurface) posts for one live update. Every rule of
/// [`LiveContent`](crate::LiveContent) holds for it.
///
/// The texts are borrowed from the call's payload, which is wiped once the surface returns: a
/// surface that needs one after that copies it, and wipes its copy. `Debug` shows lengths and
/// kinds, never a text.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct PostedContent<'a> {
    /// `LiveContent::title`.
    pub title: &'a str,
    /// `LiveContent::text`.
    pub text: Option<&'a str>,
    /// `LiveContent::chip_text`.
    pub chip_text: Option<&'a str>,
    /// `LiveContent::progress`.
    pub progress: Cow<'a, Progress>,
    /// `LiveContent::countdown_ms`.
    pub countdown_ms: Option<u32>,
    /// `LiveContent::lock_screen`.
    pub lock_screen: PostedLockScreen<'a>,
    /// How long the live update stays when no show follows: `LiveContent::stale_after_ms`, or, when
    /// that is later, a minute past its countdown's end. The countdown counts here also where the
    /// surface does not get it.
    pub stale_after_ms: u32,
}

/// [`LockScreen`](crate::LockScreen), with the public title borrowed. A surface treats a mode it
/// does not know as [`Hidden`](PostedLockScreen::Hidden).
#[derive(Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum PostedLockScreen<'a> {
    /// `LockScreen::Hidden`. A surface that cannot keep a live update off the lock screen gets
    /// the title and the progress only (see
    /// [`keeps_off_lock_screen`](super::LiveSurface::keeps_off_lock_screen)).
    Hidden,
    /// `LockScreen::ShownUnlessUserHidesContent`.
    ShownUnlessUserHidesContent {
        /// The title of the public version.
        public_title: Option<&'a str>,
    },
    /// `LockScreen::Shown`.
    Shown,
}

impl<'a> PostedContent<'a> {
    /// Content with `title` and the defaults of [`LiveContent`](crate::LiveContent).
    pub const fn new(title: &'a str) -> PostedContent<'a> {
        PostedContent {
            title,
            text: None,
            chip_text: None,
            progress: Cow::Owned(Progress::None),
            countdown_ms: None,
            lock_screen: PostedLockScreen::Hidden,
            stale_after_ms: DEFAULT_STALE_AFTER_MS,
        }
    }

    /// How long the live update stays when no show follows: `stale_after_ms`, or its countdown's end
    /// and `COUNTDOWN_GRACE_MS` more. Kotlin twin `LiveContentModel.timeoutMs`.
    fn time_limit_ms(&self) -> u32 {
        let countdown_end = self
            .countdown_ms
            .map_or(0, |ms| ms.saturating_add(COUNTDOWN_GRACE_MS));
        self.stale_after_ms.max(countdown_end)
    }

    /// The content for a surface that `keeps_off_lock_screen` or does not. At
    /// `PostedLockScreen::Hidden` one that does not gets the title and the progress, and never
    /// the text, the chip text or the countdown: what it posts can show on a locked screen.
    /// `stale_after_ms` becomes the time a countdown needs, for either.
    pub(super) fn for_surface(mut self, keeps_off_lock_screen: bool) -> PostedContent<'a> {
        self.stale_after_ms = self.time_limit_ms();
        if keeps_off_lock_screen || self.lock_screen != PostedLockScreen::Hidden {
            return self;
        }
        PostedContent {
            progress: self.progress,
            stale_after_ms: self.stale_after_ms,
            ..PostedContent::new(self.title)
        }
    }
}

impl LiveContent {
    /// The content with its texts borrowed.
    pub(crate) fn borrowed(&self) -> PostedContent<'_> {
        PostedContent {
            title: &self.title,
            text: self.text.as_deref(),
            chip_text: self.chip_text.as_deref(),
            progress: Cow::Borrowed(&self.progress),
            countdown_ms: self.countdown_ms,
            lock_screen: match self.lock_screen {
                LockScreen::Hidden => PostedLockScreen::Hidden,
                LockScreen::ShownUnlessUserHidesContent { public_title } => {
                    PostedLockScreen::ShownUnlessUserHidesContent { public_title }
                }
                LockScreen::Shown => PostedLockScreen::Shown,
                // A mode this crate does not know shows nothing it was not asked to show.
                _ => PostedLockScreen::Hidden,
            },
            stale_after_ms: self.stale_after_ms,
        }
    }
}

/// Lengths, kinds and counts, never a text or a progress value.
impl fmt::Debug for PostedContent<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PostedContent")
            .field("title_len", &self.title.len())
            .field("text_len", &self.text.map(str::len))
            .field("chip_text_len", &self.chip_text.map(str::len))
            .field("progress", &self.progress)
            .field("has_countdown", &self.countdown_ms.is_some())
            .field("lock_screen", &self.lock_screen)
            .field("stale_after_ms", &self.stale_after_ms)
            .finish()
    }
}

/// The mode and the length of a public title, never the title.
impl fmt::Debug for PostedLockScreen<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PostedLockScreen::Hidden => f.write_str("Hidden"),
            PostedLockScreen::ShownUnlessUserHidesContent { public_title } => f
                .debug_struct("ShownUnlessUserHidesContent")
                .field("public_title_len", &public_title.map(str::len))
                .finish(),
            PostedLockScreen::Shown => f.write_str("Shown"),
        }
    }
}
