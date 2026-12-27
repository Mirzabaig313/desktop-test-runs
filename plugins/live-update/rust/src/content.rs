//! What an app shows in a live update: the types of its content.
//!
//! Every text in [`LiveContent`] is copied into Android's notification service. See
//! [`LiveContent`] for what that means for the text an app may put there.

use std::fmt;

use framebind_core::Rgba;
use framebind_core::plugin::LockScreen;

use crate::limits::DEFAULT_STALE_AFTER_MS;

/// The content of one live update.
///
/// Build it with struct-update syntax from `LiveContent::default()`; the title is required, so
/// the default is refused until it has one. Every text field holds text that leaves the app: it is
/// shown outside the app and read by apps with notification access. Never put secret or private
/// data in it.
#[derive(Clone, PartialEq, Eq)]
pub struct LiveContent {
    /// The first line of the card (Android's content title). Required: it holds a character that
    /// shows something (see [`crate::ContentError::EmptyTitle`]), and is at most `MAX_TITLE_BYTES`
    /// bytes. This text leaves the app: it is shown outside the app and read by
    /// apps with notification access. Never put secret or private data in it.
    pub title: String,
    /// The second line (Android's content text), at most `MAX_TEXT_BYTES` bytes. This text leaves
    /// the app: it is shown outside the app and read by apps with notification access. Never put
    /// secret or private data in it.
    pub text: Option<String>,
    /// The short text beside the status chip (Android's short critical text), at most
    /// `MAX_CHIP_TEXT_BYTES` bytes; the status chip shows about 7 characters. This text leaves the
    /// app: it is shown outside the app and read by apps with notification access. Never put
    /// secret or private data in it.
    pub chip_text: Option<String>,
    /// The progress bar, if any.
    pub progress: Progress,
    /// A countdown to show, in ms from now, between 1 and `MAX_COUNTDOWN_MS`.
    pub countdown_ms: Option<u32>,
    /// What the lock screen shows. The default, [`LockScreen::Hidden`], shows nothing on Android
    /// and Windows; a platform that cannot hide a live update there shows the title, and the
    /// progress where it draws one.
    pub lock_screen: LockScreen,
    /// How long the live update stays when no update follows, in ms, between `MIN_STALE_AFTER_MS`
    /// and `MAX_STALE_AFTER_MS`; one with a countdown stays at least until a minute after its end.
    /// On Android the system counts it, also when the app no longer runs; elsewhere the platform
    /// half does, while the app runs. An iPhone hides the texts of a stale one by itself when the
    /// app no longer runs, 2 minutes after the update at the earliest, also for a shorter time.
    pub stale_after_ms: u32,
}

impl Default for LiveContent {
    /// No texts, no progress, no countdown, [`LockScreen::Hidden`] and
    /// [`DEFAULT_STALE_AFTER_MS`]. The empty title is refused until the app sets one.
    fn default() -> LiveContent {
        LiveContent {
            title: String::new(),
            text: None,
            chip_text: None,
            progress: Progress::None,
            countdown_ms: None,
            lock_screen: LockScreen::Hidden,
            stale_after_ms: DEFAULT_STALE_AFTER_MS,
        }
    }
}

/// Shows the text lengths, the progress kind and counts, whether a countdown is set, the
/// lock-screen mode and `stale_after_ms`; never a text or a progress value.
impl fmt::Debug for LiveContent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LiveContent")
            .field("title_len", &self.title.len())
            .field("text_len", &self.text.as_ref().map(String::len))
            .field("chip_text_len", &self.chip_text.as_ref().map(String::len))
            .field("progress", &self.progress)
            .field("has_countdown", &self.countdown_ms.is_some())
            .field("lock_screen", &self.lock_screen)
            .field("stale_after_ms", &self.stale_after_ms)
            .finish()
    }
}

/// The progress bar of a live update.
#[derive(Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum Progress {
    /// No progress bar.
    #[default]
    None,
    /// A bar that moves with no known end.
    Indeterminate,
    /// A bar at `value` of `max`: `max` is between 1 and `MAX_PROGRESS`, and `value` is at most
    /// `max`.
    Determinate {
        /// How far the work has come.
        value: u32,
        /// The end of the bar.
        max: u32,
    },
    /// A bar made of segments with points on it, as for a journey. Its end is the sum of the
    /// segment lengths, which is at most `MAX_PROGRESS`. `value` is at most that sum. There are
    /// 1 to `MAX_SEGMENTS` segments, each of length 1 or more, and at most `MAX_POINTS` points,
    /// each after the start and before the end.
    Journey {
        /// How far the journey has come.
        value: u32,
        /// The parts of the bar, in order.
        segments: Vec<Segment>,
        /// The marks on the bar.
        points: Vec<Point>,
    },
}

/// Shows the kind and the counts, never the values.
impl fmt::Debug for Progress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Progress::None => f.write_str("None"),
            Progress::Indeterminate => f.write_str("Indeterminate"),
            Progress::Determinate { .. } => f.write_str("Determinate"),
            Progress::Journey {
                segments, points, ..
            } => f
                .debug_struct("Journey")
                .field("segments", &segments.len())
                .field("points", &points.len())
                .finish(),
        }
    }
}

/// One part of a journey's bar. `Debug` shows no field.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Segment {
    /// The length of the part, in the units of the journey's `value`: 1 or more.
    pub length: u32,
    /// The colour of the part.
    pub color: Rgba,
}

/// One mark on a journey's bar. `Debug` shows no field.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Point {
    /// Where the mark sits, in the units of the journey's `value`: after 0 and before the end of
    /// the bar.
    pub position: u32,
    /// The colour of the mark.
    pub color: Rgba,
}

impl fmt::Debug for Segment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Segment").finish_non_exhaustive()
    }
}

impl fmt::Debug for Point {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Point").finish_non_exhaustive()
    }
}
