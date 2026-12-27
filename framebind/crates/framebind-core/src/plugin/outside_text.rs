//! What a plugin that hands an app's text to the system needs: the rule every such text keeps, and
//! what the lock screen may show of it.
//!
//! A notification or a live status is drawn outside the app, beside text of others, so a character
//! that hides, breaks or reorders a text is refused there. A plugin's Rust half checks a text
//! with [`check_outside_text`] before it sends it, and its platform half checks it again. The
//! Kotlin twin is `dev.framebind.host.plugin.OutsideText`. `plugins/outside-text-vectors.txt`
//! lists both sets of characters, and the Rust and Kotlin tests both read it.

use std::fmt;

/// Why [`check_outside_text`] refuses a text. The error names the fault, never the text.
///
/// Its Kotlin twin is `dev.framebind.host.plugin.OutsideTextError`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum OutsideTextError {
    /// The text is longer than its limit in UTF-8 bytes.
    TooLong,
    /// The text holds a control character, a line or paragraph separator, a character that changes
    /// the direction of text, or an invisible character that could hide or pad a text.
    BadCharacter,
}

impl fmt::Display for OutsideTextError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            OutsideTextError::TooLong => "the text is too long",
            OutsideTextError::BadCharacter => "the text holds a character that is not allowed",
        })
    }
}

impl std::error::Error for OutsideTextError {}

/// Checks a text that leaves the app: at most `max_bytes` UTF-8 bytes, and no character that could
/// hide, break or reorder it where the system shows it. The length is checked first.
///
/// Refused are the control characters (C0, DEL and C1), the line and paragraph separators (U+2028,
/// U+2029), the characters that change the direction of text (U+200E, U+200F, U+061C, U+202A to
/// U+202E, U+2066 to U+2069) and the invisible characters U+200B, U+2060, U+FEFF, U+00AD, U+3164,
/// U+115F, U+1160 and U+FFA0. The joiners U+200D and U+200C are accepted, as emoji and several
/// scripts need them. An empty text passes.
///
/// The check says nothing about what a text means: it does not make a secret safe to show.
///
/// # Errors
///
/// [`OutsideTextError::TooLong`] or [`OutsideTextError::BadCharacter`].
pub fn check_outside_text(text: &str, max_bytes: usize) -> Result<(), OutsideTextError> {
    if text.len() > max_bytes {
        return Err(OutsideTextError::TooLong);
    }
    if text.chars().any(is_refused_character) {
        return Err(OutsideTextError::BadCharacter);
    }
    Ok(())
}

/// Whether `text` holds a character that shows something, which a title needs. An empty text does
/// not, and neither does one of white space, joiners, tag characters, variation selectors, U+180E,
/// U+034F, U+2061 to U+2064 and U+2800 alone.
///
/// It is a rule beside [`check_outside_text`], not part of it: the characters that check refuses
/// count as shown here, unless they are white space.
pub fn shows_something(text: &str) -> bool {
    !text.chars().all(is_blank_character)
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

/// What the lock screen shows of what a plugin posts.
///
/// A system can show a whole notification on the lock screen, so a mode other than
/// [`Hidden`](LockScreen::Hidden) puts the app's text on a screen that anyone near the device can
/// read. What each mode does on each system is in the docs of the plugin that takes it.
///
/// Its Kotlin twin is `dev.framebind.host.plugin.LockScreen`.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum LockScreen {
    /// Nothing on a locked screen. The default.
    ///
    /// Some systems have no certain way to keep one post off the lock screen. There the plugin
    /// posts its title and what its docs name beside it, and no other text, on the unlocked screen
    /// either. A title that must not show on a locked screen is not posted on such a system.
    #[default]
    Hidden,
    /// Everything, unless the user turned on the system's setting that hides content on the lock
    /// screen; then the app's icon and name, and `public_title` when given. Where that setting is a
    /// hint that the system may ignore, a locked screen can show everything.
    ShownUnlessUserHidesContent {
        /// The title of the public version, meant for a literal compiled into the app. A `String`
        /// or a borrow of one does not compile here. A text kept in a `static` (`OnceLock`,
        /// `LazyLock`) or leaked does, so never pass one that holds the user's data. The plugin's
        /// limit for a title holds for it. This text leaves the app: it is shown outside the app
        /// and read by apps with notification access.
        public_title: Option<&'static str>,
    },
    /// Everything.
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
