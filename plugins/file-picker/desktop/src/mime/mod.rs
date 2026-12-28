//! The type a file's name stands for, by the list `globs2` of the shared MIME-info database
//! (section 2.4 of its specification). Each line is a rule, `weight:type:pattern[:flags]`.
//!
//! Only whole names (`makefile`) and endings (`*.tar.gz`) are used. Patterns with other wildcards
//! are skipped, and so are lines that are not a rule.

/// The specification's weights are 0 to 100.
const MAX_WEIGHT: u8 = 100;

/// The pattern of a line that takes back the rules of other folders' lists.
const NO_GLOBS: &[u8] = b"__NOGLOBS__";

/// The type of the strongest rule that `name` fits. `None` when it fits none, or when equally
/// strong rules differ, which the specification says not to rely on.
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

/// How strong a rule that fits a name is: the first field that differs decides.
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
    /// The whole name, or its ending with `is_ending`.
    text: &'a [u8],
    is_ending: bool,
    is_case_sensitive: bool,
}

impl<'a> Glob<'a> {
    /// `None` for a comment and any line that is not a rule used here.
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

fn read_weight(field: &[u8]) -> Option<u8> {
    if !field.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let weight = std::str::from_utf8(field).ok()?.parse().ok()?;
    (weight <= MAX_WEIGHT).then_some(weight)
}

/// Visible ASCII with a slash. The reply's writer checks the grammar and the length.
fn read_type(field: &[u8]) -> Option<&str> {
    let is_type = field.contains(&b'/') && field.iter().all(u8::is_ascii_graphic);
    std::str::from_utf8(field).ok().filter(|_| is_type)
}

#[cfg(test)]
mod tests;
