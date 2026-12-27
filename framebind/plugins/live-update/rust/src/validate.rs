//! The checks on content, in field order: title, text, chip text, progress, countdown, lock
//! screen, stale-after time. The first refusal is the one returned. `start`, `update` and
//! `set_channel_name` call these functions before anything is encoded or sent, and a platform half
//! written in Rust applies them to what it decoded.

use framebind_core::plugin::{OutsideTextError, check_outside_text, shows_something};

use crate::content::{LiveContent, Point, Progress, Segment};
use crate::error::{ContentError, Field};
use crate::limits::{
    MAX_CHIP_TEXT_BYTES, MAX_COUNTDOWN_MS, MAX_POINTS, MAX_PROGRESS, MAX_SEGMENTS,
    MAX_STALE_AFTER_MS, MAX_TEXT_BYTES, MAX_TITLE_BYTES, MIN_STALE_AFTER_MS,
};
use crate::platform::{PostedContent, PostedLockScreen};

impl LiveContent {
    /// Checks every rule of the content.
    pub(crate) fn validate(&self) -> Result<(), ContentError> {
        self.borrowed().validate()
    }
}

impl PostedContent<'_> {
    /// Checks every rule of the content.
    pub(crate) fn validate(&self) -> Result<(), ContentError> {
        check_title(self.title)?;
        if let Some(text) = self.text {
            check_text(text, Field::Text, MAX_TEXT_BYTES)?;
        }
        if let Some(chip_text) = self.chip_text {
            check_text(chip_text, Field::ChipText, MAX_CHIP_TEXT_BYTES)?;
        }
        check_progress(&self.progress)?;
        if let Some(countdown_ms) = self.countdown_ms {
            check_range(countdown_ms, 1, MAX_COUNTDOWN_MS, Field::Countdown)?;
        }
        if let PostedLockScreen::ShownUnlessUserHidesContent {
            public_title: Some(public_title),
        } = self.lock_screen
        {
            check_text(public_title, Field::PublicTitle, MAX_TITLE_BYTES)?;
        }
        check_range(
            self.stale_after_ms,
            MIN_STALE_AFTER_MS,
            MAX_STALE_AFTER_MS,
            Field::StaleAfter,
        )
    }
}

/// Checks the name of the plugin's notification channel: the length and character rules of a
/// text, and the name is not empty.
pub(crate) fn validate_channel_name(name: &str) -> Result<(), ContentError> {
    if name.is_empty() {
        return Err(ContentError::OutOfRange(Field::ChannelName));
    }
    check_text(name, Field::ChannelName, MAX_TITLE_BYTES)
}

/// The title is required: it is not empty, and it holds a character that shows something.
fn check_title(title: &str) -> Result<(), ContentError> {
    if title.is_empty() {
        return Err(ContentError::EmptyTitle);
    }
    check_text(title, Field::Title, MAX_TITLE_BYTES)?;
    if !shows_something(title) {
        return Err(ContentError::EmptyTitle);
    }
    Ok(())
}

/// The shared rule for text that leaves the app, with its fault told for `field`.
fn check_text(text: &str, field: Field, max_bytes: usize) -> Result<(), ContentError> {
    check_outside_text(text, max_bytes).map_err(|error| match error {
        OutsideTextError::TooLong => ContentError::TooLong(field),
        // `BadCharacter`: the only other fault there is.
        _ => ContentError::BadCharacter(field),
    })
}

fn check_range(value: u32, min: u32, max: u32, field: Field) -> Result<(), ContentError> {
    if (min..=max).contains(&value) {
        Ok(())
    } else {
        Err(ContentError::OutOfRange(field))
    }
}

fn check_progress(progress: &Progress) -> Result<(), ContentError> {
    match progress {
        Progress::None | Progress::Indeterminate => Ok(()),
        Progress::Determinate { value, max } => {
            check_range(*max, 1, MAX_PROGRESS, Field::Progress)?;
            check_range(*value, 0, *max, Field::Progress)
        }
        Progress::Journey {
            value,
            segments,
            points,
        } => check_journey(*value, segments, points),
    }
}

fn check_journey(value: u32, segments: &[Segment], points: &[Point]) -> Result<(), ContentError> {
    if segments.len() > MAX_SEGMENTS {
        return Err(ContentError::TooManyItems(Field::Segments));
    }
    if points.len() > MAX_POINTS {
        return Err(ContentError::TooManyItems(Field::Points));
    }
    if segments.is_empty() || segments.iter().any(|segment| segment.length == 0) {
        return Err(ContentError::OutOfRange(Field::Segments));
    }
    // At most 10 lengths of at most u32::MAX each: a u64 cannot overflow.
    let end: u64 = segments
        .iter()
        .map(|segment| u64::from(segment.length))
        .sum();
    if end > u64::from(MAX_PROGRESS) {
        return Err(ContentError::OutOfRange(Field::Progress));
    }
    if u64::from(value) > end {
        return Err(ContentError::OutOfRange(Field::Progress));
    }
    if points
        .iter()
        .any(|point| point.position == 0 || u64::from(point.position) >= end)
    {
        return Err(ContentError::OutOfRange(Field::Points));
    }
    Ok(())
}
