//! The template's marked blocks in `settings.gradle.kts` and the app module's
//! `build.gradle.kts`, and the paths `add` writes into them.
//!
//! A marker is a whole line, matched with its blanks and a `\r` before its line feed trimmed,
//! so a file saved with CRLF keeps its markers found. Each file holds exactly one begin line and
//! one end line after it; anything else is refused naming the file. The new lines go just
//! before the end line, each with the begin line's indent and its line ending (CRLF in a file
//! saved with CRLF, so the file keeps one kind of line ending); every other byte of
//! the file, the lines already between the markers included, stays as it was. A line already in
//! the block is not added again, so a run that stopped part way can be repeated.

use std::path::Path;

use crate::exit::Failure;
use crate::system::Os;

/// The line that opens the block `add` writes in.
const BEGIN: &str = "// framebind add: plugins begin";

/// The line that closes it.
const END: &str = "// framebind add: plugins end";

/// `text` with `lines` added at the end of its marked block; `file` names the file in a
/// refusal (exit 2).
pub(super) fn insert(text: &str, file: &str, lines: &[String]) -> Result<String, Failure> {
    let (begin, end) = block(text).ok_or_else(|| {
        Failure::setup(format!(
            "{file} does not hold the lines {BEGIN} and {END} once each, in that order; put \
             back the pair framebind create writes"
        ))
    })?;
    let begin_line = &text[begin..];
    let indent_length = begin_line.len() - begin_line.trim_start_matches([' ', '\t']).len();
    let indent = &begin_line[..indent_length];
    let ending = if begin_line
        .split_inclusive('\n')
        .next()
        .is_some_and(|line| line.ends_with("\r\n"))
    {
        "\r\n"
    } else {
        "\n"
    };
    let inside = &text[begin..end];
    let mut written = String::with_capacity(text.len() + lines.len() * 64);
    written.push_str(&text[..end]);
    for line in lines {
        let present = inside.lines().any(|kept| kept.trim() == line.trim());
        if !present {
            written.push_str(indent);
            written.push_str(line);
            written.push_str(ending);
        }
    }
    written.push_str(&text[end..]);
    Ok(written)
}

/// The byte offsets of the begin line's start and the end line's start, when the text holds
/// one of each with the begin line first.
fn block(text: &str) -> Option<(usize, usize)> {
    let mut begins = Vec::new();
    let mut ends = Vec::new();
    let mut start = 0;
    for line in text.split_inclusive('\n') {
        match line.trim() {
            BEGIN => begins.push(start),
            END => ends.push(start),
            _ => {}
        }
        start += line.len();
    }
    match (begins.as_slice(), ends.as_slice()) {
        ([begin], [end]) if begin < end => Some((*begin, *end)),
        _ => None,
    }
}

/// `path` as the text of a Kotlin string in a Gradle file: on Windows its `\` separators
/// written as `/`, which Gradle reads on every system, then `\`, `"` and `$` escaped, since
/// Kotlin reads `$` as the start of a template. A path that is not UTF-8 or holds a control
/// character is refused (exit 2).
pub(super) fn gradle_string(os: Os, path: &Path) -> Result<String, Failure> {
    let refused = || {
        Failure::setup(
            "the path from the Gradle root to the plugin's android folder holds a line break or \
             another control character, which a Gradle file cannot hold",
        )
    };
    let text = path.to_str().ok_or_else(|| {
        Failure::setup(
            "the path from the Gradle root to the plugin's android folder is not UTF-8, which a \
             Gradle file cannot hold",
        )
    })?;
    if text.chars().any(char::is_control) {
        return Err(refused());
    }
    let text = if os == Os::Windows {
        text.replace('\\', "/")
    } else {
        text.to_owned()
    };
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        if matches!(character, '\\' | '"' | '$') {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    Ok(escaped)
}
