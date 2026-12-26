//! The checks on content, in field order: title, text, chip text, progress, countdown, lock
//! screen, stale-after time. The first refusal is the one returned. `start`, `update` and
//! `set_channel_name` call these functions before anything is encoded or sent, and a platform half
//! written in Rust applies them to what it decoded.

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
    if title.chars().all(is_blank_character) {
        return Err(ContentError::EmptyTitle);
    }
    Ok(())
}

/// A character that shows nothing, for the rule that a title shows something: white space, the
/// two joiners that emoji and several scripts need, the tag characters and variation selectors
/// that emoji use (a subdivision flag, a text or emoji form), and a few more characters that
/// draw nothing (the Mongolian vowel separator, the combining grapheme joiner, the invisible
/// operators and the Braille blank). A text may hold all of these; only a title made of nothing
/// else is refused. The characters that hide or pad a text are refused in every text.
fn is_blank_character(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            c,
            '\u{200C}'
                | '\u{200D}'
                | '\u{E0000}'..='\u{E007F}'
                | '\u{FE00}'..='\u{FE0F}'
                | '\u{E0100}'..='\u{E01EF}'
                | '\u{180E}'
                | '\u{034F}'
                | '\u{2061}'..='\u{2064}'
                | '\u{2800}'
        )
}

fn check_text(text: &str, field: Field, max_bytes: usize) -> Result<(), ContentError> {
    if text.len() > max_bytes {
        return Err(ContentError::TooLong(field));
    }
    if text.chars().any(is_refused_character) {
        return Err(ContentError::BadCharacter(field));
    }
    Ok(())
}

/// A character no text may hold. Control characters (C0, DEL and C1) and the line and paragraph
/// separators could break a line on the lock screen or in the chip; the direction marks and the
/// embedding, override and isolate characters could reorder the text around them; the zero-width
/// space, word joiner, byte order mark, soft hyphen and Hangul fillers could hide a text or pad
/// it with nothing.
fn is_refused_character(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{2028}'
                | '\u{2029}'
                | '\u{200E}'
                | '\u{200F}'
                | '\u{061C}'
                | '\u{202A}'..='\u{202E}'
                | '\u{2066}'..='\u{2069}'
                | '\u{200B}'
                | '\u{2060}'
                | '\u{FEFF}'
                | '\u{00AD}'
                | '\u{3164}'
                | '\u{115F}'
                | '\u{1160}'
                | '\u{FFA0}'
        )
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
