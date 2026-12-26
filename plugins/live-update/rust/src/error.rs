//! The errors of the plugin. Each `Display` is a fixed sentence that names the field and never
//! holds the text that was refused (guideline 43, rule 7).

use std::fmt;

/// The field of a live update that a [`ContentError`] names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Field {
    /// `LiveContent::title`.
    Title,
    /// `LiveContent::text`.
    Text,
    /// `LiveContent::chip_text`.
    ChipText,
    /// The `public_title` of `LockScreen::ShownUnlessUserHidesContent`.
    PublicTitle,
    /// The name of the plugin's notification channel.
    ChannelName,
    /// `LiveContent::progress`: a determinate value over its maximum, or a maximum that is 0 or
    /// over `MAX_PROGRESS`; a journey whose segment lengths sum to more than `MAX_PROGRESS`, or
    /// whose value is over that sum.
    Progress,
    /// The segments of a journey.
    Segments,
    /// The points of a journey.
    Points,
    /// `LiveContent::countdown_ms`.
    Countdown,
    /// `LiveContent::stale_after_ms`.
    StaleAfter,
}

impl fmt::Display for Field {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Field::Title => "title",
            Field::Text => "text",
            Field::ChipText => "chip text",
            Field::PublicTitle => "public title",
            Field::ChannelName => "channel name",
            Field::Progress => "progress",
            Field::Segments => "segments",
            Field::Points => "points",
            Field::Countdown => "countdown",
            Field::StaleAfter => "stale-after time",
        })
    }
}

/// Why a live update's content, or the channel name, is refused. The error names the field, never
/// the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ContentError {
    /// The title is empty, or holds only characters that show nothing: white space, the joiners
    /// U+200D and U+200C, tag characters, variation selectors, U+180E, U+034F, U+2061 to U+2064
    /// and U+2800. A text may hold them; a title of them alone shows nothing. Android promotes a
    /// notification only when it has a title.
    EmptyTitle,
    /// A text is longer than its limit in UTF-8 bytes (`MAX_TITLE_BYTES`, `MAX_TEXT_BYTES`,
    /// `MAX_CHIP_TEXT_BYTES`).
    TooLong(Field),
    /// A journey has more segments or points than `MAX_SEGMENTS` or `MAX_POINTS`.
    TooManyItems(Field),
    /// A value is outside its range: a determinate value over its maximum, a maximum of 0 or
    /// over `MAX_PROGRESS`, a journey with no segments or a segment of length 0, a journey sum
    /// over `MAX_PROGRESS` or a journey value over the sum, a point at 0 or at the end, a
    /// countdown of 0 or over `MAX_COUNTDOWN_MS`, a `stale_after_ms` outside
    /// `MIN_STALE_AFTER_MS` to `MAX_STALE_AFTER_MS`, or an empty channel name.
    OutOfRange(Field),
    /// A text holds a control character, a line or paragraph separator, a character that changes
    /// the direction of text, or an invisible character that could hide or pad a text. Such
    /// characters could reorder, break or hide the text on the lock screen or in the chip.
    BadCharacter(Field),
}

impl fmt::Display for ContentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ContentError::EmptyTitle => f.write_str("the title is empty"),
            ContentError::TooLong(field) => write!(f, "the {field} is too long"),
            ContentError::TooManyItems(field) => write!(f, "there are too many {field}"),
            ContentError::OutOfRange(field) => write!(f, "the {field} is out of range"),
            ContentError::BadCharacter(field) => {
                write!(f, "the {field} holds a character that is not allowed")
            }
        }
    }
}

impl std::error::Error for ContentError {}

/// Why a live update could not be started or changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum LiveUpdateError {
    /// The content is refused.
    Content(ContentError),
    /// `MAX_LIVE_UPDATES` live updates are running already.
    TooManyLiveUpdates,
    /// The live update has ended, been removed or been refused; it takes no more updates.
    Ended,
}

impl From<ContentError> for LiveUpdateError {
    fn from(error: ContentError) -> LiveUpdateError {
        LiveUpdateError::Content(error)
    }
}

impl fmt::Display for LiveUpdateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LiveUpdateError::Content(error) => error.fmt(f),
            LiveUpdateError::TooManyLiveUpdates => f.write_str("too many live updates are running"),
            LiveUpdateError::Ended => f.write_str("the live update has ended"),
        }
    }
}

/// `Display` of `Content` is the content error's own sentence, so `source` stays empty and a
/// printed chain does not say it twice.
impl std::error::Error for LiveUpdateError {}
