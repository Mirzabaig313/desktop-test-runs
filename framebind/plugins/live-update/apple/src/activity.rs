//! What a Live Activity shows of a live update, and the numbers the app's Swift code answers. No
//! code of the platform's: every host tests it.
//!
//! `include/framebind_live_activity.h` holds the twins of the constants.

use framebind_core::Rgba;
use framebind_core::plugin::PluginError;
use framebind_notice_center::wait::Done;
use framebind_plugin_live_update::platform::{Outcome, PostedContent, PostedLockScreen, Removal};
use framebind_plugin_live_update::{Progress, Promotion, PromotionAccess};

use crate::failure::failed;

/// Live Activities are off for the app. Any number but this one and [`ACCESS_ON`] says that the system
/// has none.
pub(crate) const ACCESS_OFF: i32 = 1;
/// The app may start a Live Activity.
pub(crate) const ACCESS_ON: i32 = 2;

/// A show: ActivityKit took the content. An end: nothing of it is on screen. Any number but the
/// `ANSWER_` ones says that the call failed.
pub(crate) const ANSWER_DONE: i32 = 1;
/// A show: the user or the system ended the activity before, and nothing was posted.
pub(crate) const ANSWER_REMOVED: i32 = 2;
/// A show: this app can start no Live Activity, and a later try would say the same. Nothing was
/// posted. 3 was an answer of an older Swift side.
pub(crate) const ANSWER_UNAVAILABLE: i32 = 4;
/// An end: the system took its background task back. It failed, and no other task may begin for a
/// while.
pub(crate) const ANSWER_OUT_OF_TIME: i32 = 5;

pub(crate) const PROGRESS_NONE: i32 = 0;
pub(crate) const PROGRESS_INDETERMINATE: i32 = 1;
pub(crate) const PROGRESS_DETERMINATE: i32 = 2;
pub(crate) const PROGRESS_JOURNEY: i32 = 3;

/// Has a call's completion do nothing from now on.
pub(crate) type Forget = Box<dyn FnOnce()>;

/// The app's Live Activities. Each `done` takes one of the `ANSWER_` numbers.
pub(crate) trait Activities: Send + Sync {
    /// One of the `ACCESS_` numbers, at once.
    fn access(&self) -> i32;
    /// Starts the activity of `slot` with a first show, and updates it with a later one.
    fn show(&self, slot: usize, is_first: bool, content: &ActivityContent<'_>, done: Done<i32>);
    /// Ends the activity of `slot`. What it gives forgets the call: `done` is then not called.
    /// `holds_app` says whether a background task may begin for it.
    fn end(&self, slot: usize, holds_app: bool, done: Done<i32>) -> Forget;
    /// Ends every activity of the app's live updates, those of an earlier run too.
    fn end_all(&self, holds_app: bool, done: Done<i32>) -> Forget;
    /// Opens the app's page in Settings, and does not wait for it.
    fn open_settings(&self);
}

/// What the access number `code` means to an app.
pub(crate) fn promotion_access(code: i32) -> PromotionAccess {
    match code {
        ACCESS_ON => PromotionAccess::Allowed,
        ACCESS_OFF => PromotionAccess::NotAllowed,
        _ => PromotionAccess::Unsupported,
    }
}

/// How a live update that starts now is promoted: [`Promotion::Promoted`] is a Live Activity.
pub(crate) fn promotion(code: i32) -> Promotion {
    match code {
        ACCESS_ON => Promotion::Promoted,
        ACCESS_OFF => Promotion::NotAllowed,
        _ => Promotion::Unsupported,
    }
}

pub(crate) fn show_outcome(answer: i32) -> Result<Outcome, PluginError> {
    match answer {
        ANSWER_DONE => Ok(Outcome::Shown),
        ANSWER_REMOVED => Ok(Outcome::Removed),
        _ => Err(failed("the Live Activity was not shown")),
    }
}

/// What an end's answer means. An activity that is still on screen is a failure, which the engine
/// makes again until it is gone.
pub(crate) fn removal(answer: i32) -> Result<Removal, PluginError> {
    match answer {
        ANSWER_DONE => Ok(Removal::Done),
        _ => Err(failed("the Live Activity was not ended")),
    }
}

/// A part of a journey's bar, or a mark on it: a length or a position, and 0xRRGGBBAA.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Mark {
    pub(crate) at: u32,
    pub(crate) color: u32,
}

/// What the Swift code gets of a live update: only what some view of the activity shows.
#[cfg_attr(
    all(
        target_vendor = "apple",
        not(any(all(target_os = "ios", not(target_abi = "macabi")), test))
    ),
    expect(dead_code, reason = "only an iPhone's Swift code reads the fields")
)]
pub(crate) struct ActivityContent<'a> {
    pub(crate) title: &'a str,
    pub(crate) text: Option<&'a str>,
    pub(crate) chip_text: Option<&'a str>,
    /// `Some` when the Lock Screen's view shows this title alone, or the app's name for `None`.
    pub(crate) public_form: Option<Option<&'a str>>,
    /// One of the `PROGRESS_` numbers.
    pub(crate) progress_kind: i32,
    pub(crate) progress_value: u32,
    pub(crate) progress_max: u32,
    pub(crate) segments: Vec<Mark>,
    pub(crate) points: Vec<Mark>,
    pub(crate) countdown_ms: Option<u32>,
    pub(crate) stale_after_ms: u32,
}

impl<'a> ActivityContent<'a> {
    /// `content`, as much as its lock screen mode lets out. One activity has one content for the
    /// locked and the unlocked screen, so what a hidden one does not show there does not leave the
    /// app. A mode this crate does not know counts as hidden.
    pub(crate) fn of(content: &PostedContent<'a>) -> ActivityContent<'a> {
        let mut activity = ActivityContent {
            title: content.title,
            text: None,
            chip_text: None,
            public_form: None,
            progress_kind: PROGRESS_NONE,
            progress_value: 0,
            progress_max: 0,
            segments: Vec::new(),
            points: Vec::new(),
            countdown_ms: None,
            stale_after_ms: content.stale_after_ms,
        };
        activity.set_progress(&content.progress);
        match content.lock_screen {
            PostedLockScreen::Shown => activity.countdown_ms = content.countdown_ms,
            PostedLockScreen::ShownUnlessUserHidesContent { public_title } => {
                activity.public_form = Some(public_title);
            }
            _ => return activity,
        }
        activity.text = content.text;
        activity.chip_text = content.chip_text;
        activity
    }

    fn set_progress(&mut self, progress: &Progress) {
        match progress {
            Progress::Indeterminate => self.progress_kind = PROGRESS_INDETERMINATE,
            Progress::Determinate { value, max } => {
                self.progress_kind = PROGRESS_DETERMINATE;
                self.progress_value = *value;
                self.progress_max = *max;
            }
            Progress::Journey {
                value,
                segments,
                points,
            } => {
                self.progress_kind = PROGRESS_JOURNEY;
                self.progress_value = *value;
                let mark = |at: u32, color: Rgba| Mark {
                    at,
                    color: u32::from_be_bytes([color.0, color.1, color.2, color.3]),
                };
                self.segments = segments.iter().map(|s| mark(s.length, s.color)).collect();
                self.points = points.iter().map(|p| mark(p.position, p.color)).collect();
                let lengths = segments.iter().map(|segment| segment.length);
                self.progress_max = lengths.fold(0, u32::saturating_add);
            }
            // `None`, and a kind this crate does not know.
            _ => {}
        }
    }
}
