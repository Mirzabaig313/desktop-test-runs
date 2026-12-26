//! The type a file's name says, by the system's list `globs2` of the shared MIME-info database
//! (section 2.4 of its specification): one line a rule, `weight:type:pattern[:flags]`.
//!
//! The rules used are a whole name (`makefile`) and an ending (`*.tar.gz`). A pattern with any
//! other wildcard is passed over, and so is a line that is not a rule. The list is read by each
//! pick and kept by none.

/// The heaviest a rule can be: the database's `weight` is 0 to 100.
const MAX_WEIGHT: u8 = 100;

/// The pattern of a line that names no rule: it takes back the ones of other folders' lists.
const NO_GLOBS: &[u8] = b"__NOGLOBS__";

/// The type that the lines of `globs` give a file named `name`: that of the strongest rule the
/// name fits, and `None` when it fits none, or when equally strong ones differ, on which the
/// specification says not to rely.
pub(crate) fn type_by_name<'a>(name: &[u8], globs: &'a [u8]) -> Option<&'a str> {
    let mut strongest: Option<(Strength, Option<&'a str>)> = None;
    for glob in globs.split(|byte| *byte == b'\n').filter_map(Glob::parse) {
        let Some(strength) = glob.fits(name) else {
            continue;
        };
        match &mut strongest {
            Some((best, mime_type)) if *best == strength => {
                if *mime_type != Some(glob.mime_type) {
                    *mime_type = None;
                }
            }
            Some((best, _)) if *best > strength => {}
            _ => strongest = Some((strength, Some(glob.mime_type))),
        }
    }
    strongest.and_then(|(_, mime_type)| mime_type)
}

/// How a rule that fits a name stands against another: the first field that differs decides.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Strength {
    is_whole_name: bool,
    weight: u8,
    pattern_len: usize,
    /// `*.C` before `*.c` for `main.C`.
    is_case_sensitive: bool,
}

struct Glob<'a> {
    weight: u8,
    mime_type: &'a str,
    /// The name, or its ending with `is_ending`.
    text: &'a [u8],
    is_ending: bool,
    is_case_sensitive: bool,
}

impl<'a> Glob<'a> {
    /// The rule of `line`; `None` for a comment and anything else that is no rule this reads.
    fn parse(line: &'a [u8]) -> Option<Glob<'a>> {
        let mut fields = line.split(|byte| *byte == b':');
        let (weight, mime_type, pattern) = (fields.next()?, fields.next()?, fields.next()?);
        let mut flags = fields
            .next()
            .unwrap_or_default()
            .split(|byte| *byte == b',');
        let ending = pattern.strip_prefix(b"*");
        let text = ending.unwrap_or(pattern);
        let is_plain = !text.iter().any(|byte| b"*?[\\".contains(byte));
        if text.is_empty() || !is_plain || pattern == NO_GLOBS {
            return None;
        }
        Some(Glob {
            weight: read_weight(weight)?,
            mime_type: read_type(mime_type)?,
            text,
            is_ending: ending.is_some(),
            is_case_sensitive: flags.any(|flag| flag == b"cs"),
        })
    }

    fn fits(&self, name: &[u8]) -> Option<Strength> {
        let start = name.len().checked_sub(self.text.len())?;
        let is_same = if self.is_case_sensitive {
            name[start..] == *self.text
        } else {
            name[start..].eq_ignore_ascii_case(self.text)
        };
        (is_same && (self.is_ending || start == 0)).then_some(Strength {
            is_whole_name: !self.is_ending,
            weight: self.weight,
            pattern_len: self.text.len(),
            is_case_sensitive: self.is_case_sensitive,
        })
    }
}

/// A weight in decimal digits alone.
fn read_weight(field: &[u8]) -> Option<u8> {
    if !field.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let weight = std::str::from_utf8(field).ok()?.parse().ok()?;
    (weight <= MAX_WEIGHT).then_some(weight)
}

/// A type in visible ASCII with a slash. The reply's writer holds it to the wire's grammar and
/// its length.
fn read_type(field: &[u8]) -> Option<&str> {
    let is_type = field.contains(&b'/') && field.iter().all(u8::is_ascii_graphic);
    std::str::from_utf8(field).ok().filter(|_| is_type)
}

#[cfg(test)]
mod tests;
