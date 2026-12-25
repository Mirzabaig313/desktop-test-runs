//! What an app shows in a live update: the types of its content.
//!
//! Every text in [`LiveContent`] is copied into Android's notification service. See
//! [`LiveContent`] for what that means for the text an app may put there.

use std::fmt;

use framebind_core::Rgba;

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

/// What the lock screen shows of a live update.
///
/// Android shows the full notification on the lock screen unless the user turned on "hide
/// sensitive content", so a mode other than [`Hidden`](LockScreen::Hidden) puts the app's text on
/// a screen that anyone near the phone can read.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum LockScreen {
    /// On Android, nothing on a secure lock screen and while the screen is shared
    /// (`VISIBILITY_SECRET`). The default.
    ///
    /// On a platform with no certain way to keep one live update off the lock screen, the title
    /// can show there, and the progress where the platform draws one. There the plugin posts the
    /// title and the progress only, and never the text, the chip text or the countdown, on the
    /// unlocked screen either. A title that must not show on a locked screen does not go in a live
    /// update on such a platform.
    ///
    /// The iPhone, Mac Catalyst and the Mac are such platforms: Apple has no way to keep one
    /// notification or Live Activity off the lock screen. A Live Activity draws the progress, a
    /// notification does not.
    ///
    /// Linux is such a platform too: the desktop portal has a hint that asks to keep a notification
    /// off the lock screen, which the desktop may ignore. The plugin sets it, and the notification
    /// draws no progress. GNOME keeps the title on the disk, unencrypted, until the live update
    /// ends: after the app was killed it is shown again at the next login.
    ///
    /// On Windows nothing reaches the lock screen: no balloon is raised. The title is in the
    /// tooltip of an icon in the notification area and the progress on the taskbar's button, both on
    /// the desktop, in whose place a locked session shows another.
    #[default]
    Hidden,
    /// Everything, unless the user turned on "hide sensitive content"; then the app's icon and
    /// name, and `public_title` when given (Android's `VISIBILITY_PRIVATE` with a public
    /// version). No text, chip text or progress reaches the public version. On a platform where the
    /// setting is a hint that the desktop may ignore, a locked screen can show everything.
    ///
    /// On an iPhone the Lock Screen's view of a Live Activity shows `public_title`, or the app's
    /// name, alone, whatever the user's settings are; the smallest view, which StandBy draws on the
    /// Lock Screen, shows the app's icon alone; and no view shows the countdown. A notification
    /// on Apple systems shows the title and the text, the user's "Show Previews" setting decides what
    /// a locked screen shows of them, and `public_title` is not used.
    ///
    /// On Linux the notification shows the title and the text, with the portal's hint to hide the
    /// content on a locked screen, and `public_title` is not used. GNOME keeps both on the disk, as
    /// for [`Hidden`](LockScreen::Hidden).
    ///
    /// On Windows 11 a balloon shows `public_title`, or the name of the app's program file, alone,
    /// whatever the user's settings are. Windows 10 gets no balloon, since it would keep one after
    /// the live update's end. The title and the progress are on the desktop, as for
    /// [`Hidden`](LockScreen::Hidden).
    ShownUnlessUserHidesContent {
        /// The title of the public version. A `&'static str` is a literal compiled into the app,
        /// so no user data reaches it; a table loaded at run time cannot be used without a
        /// deliberate `String::leak`. At most `MAX_TITLE_BYTES` bytes. This text leaves the app:
        /// it is shown outside the app and read by apps with notification access. Never put
        /// secret or private data in it.
        public_title: Option<&'static str>,
    },
    /// Everything (Android's `VISIBILITY_PUBLIC`). On Windows 11 a balloon shows the name of the app's
    /// program file, which a locked screen may show too, and never the title or the text; Windows 10
    /// gets no balloon.
    Shown,
}

/// Shows the mode and the length of a public title, never the title.
impl fmt::Debug for LockScreen {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LockScreen::Hidden => f.write_str("Hidden"),
            LockScreen::ShownUnlessUserHidesContent { public_title } => f
                .debug_struct("ShownUnlessUserHidesContent")
                .field("public_title_len", &public_title.map(str::len))
                .finish(),
            LockScreen::Shown => f.write_str("Shown"),
        }
    }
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
