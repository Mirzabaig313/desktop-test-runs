//! The marked blocks of the template's Gradle files.
//!
//! Each file holds one begin line and one end line. New lines go just before the end line, with the
//! begin line's indent and line ending, and every other byte stays. A line already in the block is
//! not added again, so a run that stopped halfway can be repeated.

use std::path::Path;

use crate::exit::Failure;
use crate::system::Os;

const BEGIN: &str = "// framebind add: plugins begin";

const END: &str = "// framebind add: plugins end";

/// Adds `lines` at the end of the marked block. `file` names the file in a refusal.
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

/// The byte offsets of the begin line and the end line, when there is one of each in that order.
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

/// `path` as the content of a Kotlin string literal. Windows separators become `/`, which Gradle
/// reads on every system. `$` is escaped, since it starts a template.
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
