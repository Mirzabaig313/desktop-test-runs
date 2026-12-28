//! Splits the itemiser's font runs where the script changes (UAX #24). The shaper on its own would
//! shape a whole run with the script of its first letter.
//!
//! - A grapheme cluster has the script of its first character, when that is a strong one (not
//!   Common, Inherited or Unknown).
//! - Any other cluster, such as digits, punctuation, spaces and emoji, takes the script of the last
//!   strong cluster before it in the paragraph.
//! - Common text that opens a paragraph takes the first strong script after it.
//! - A paragraph without a strong script is one run of [`Script::COMMON`].
//!
//! Paired brackets are not matched, and Script_Extensions are not read.

use std::ops::Range;

use harfrust::Script;
use unicode_segmentation::GraphemeCursor;
use zeroize::Zeroize;

/// What itemising leaves for the text after it: the font of the last cluster that is neither
/// neutral nor emoji, the font of the last cluster of any kind, and the last strong script.
///
/// `Debug` leaves out the script, which tells what kind of text came before.
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
pub(crate) struct Carry {
    pub text: Option<u32>,
    pub any: Option<u32>,
    pub script: Option<harfrust::Script>,
}

impl Carry {
    /// Overwrites the fonts and the script and leaves the carry empty. Writing `None` alone would
    /// leave the last value in the payload, so each payload is zeroed while it is `Some`.
    pub(crate) fn wipe(&mut self) {
        for font in [&mut self.text, &mut self.any] {
            *font = Some(0);
            font.zeroize();
        }
        self.script = Some(Script::COMMON);
        zeroize::optimization_barrier(&*self);
        self.script = None;
        zeroize::optimization_barrier(&*self);
    }
}

impl std::fmt::Debug for Carry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Carry")
            .field("text", &self.text)
            .field("any", &self.any)
            .finish_non_exhaustive()
    }
}

/// A byte range of the text drawn with one font and shaped with one script.
///
/// `Debug` prints the range's length only, because the range and the script map back to the text.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct TextRun {
    pub range: Range<usize>,
    pub font: u32,
    pub script: harfrust::Script,
}

impl std::fmt::Debug for TextRun {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TextRun")
            .field("len", &self.range.len())
            .finish_non_exhaustive()
    }
}

/// Appends the cluster at `range`, joining it to the last run when the font and script are the
/// same.
pub(super) fn push_run(
    runs: &mut Vec<TextRun>,
    range: Range<usize>,
    font: u32,
    script: harfrust::Script,
) {
    match runs.last_mut() {
        Some(last) if last.font == font && last.script == script => last.range.end = range.end,
        _ => runs.push(TextRun {
            range,
            font,
            script,
        }),
    }
}

fn is_strong(script: Script) -> bool {
    !matches!(script, Script::COMMON | Script::INHERITED | Script::UNKNOWN)
}

fn strong_script(c: char) -> Option<Script> {
    Some(harfrust::unicode::script(u32::from(c))).filter(|&s| is_strong(s))
}

fn starts_cluster(text: &str, at: usize) -> bool {
    GraphemeCursor::new(at, text.len(), true).is_boundary(text, 0) == Ok(true)
}

/// The first character from byte `from` on that begins a cluster and has a strong script.
fn first_strong(text: &str, from: usize) -> Option<(usize, char, Script)> {
    text[from..].char_indices().find_map(|(i, c)| {
        let script = strong_script(c)?;
        starts_cluster(text, from + i).then_some((from + i, c, script))
    })
}

/// Where the script of `text` stops depending on what follows: the end of its first strong
/// cluster-starting character, or 0. Common text before that point takes the script after it, so a
/// paragraph must not be cut there.
pub(crate) fn script_settled_from(text: &str) -> usize {
    first_strong(text, 0).map_or(0, |(i, c, _)| i + c.len_utf8())
}

/// Resolves the script of each cluster of a text in order, by the module's rule: cluster by cluster
/// ([`Self::next`]), or character by character ([`Self::next_char`]), which looks for cluster
/// boundaries only where the script would change.
pub(super) struct ScriptResolver<'a> {
    text: &'a str,
    /// The last strong script, the carry, or the script found ahead for leading Common text.
    current: Option<Script>,
    /// Leading Common text looks ahead only once.
    looked_ahead: bool,
}

impl<'a> ScriptResolver<'a> {
    /// `carry` is the last strong script of the text before this one.
    pub(super) fn new(text: &'a str, carry: Option<Script>) -> ScriptResolver<'a> {
        ScriptResolver {
            text,
            current: carry,
            looked_ahead: false,
        }
    }

    /// The script of the grapheme cluster at byte `at`. Call it in text order.
    pub(super) fn next(&mut self, at: usize, cluster: &str) -> Script {
        match cluster.chars().next().and_then(strong_script) {
            Some(script) => {
                self.current = Some(script);
                script
            }
            None => self.look_back(at),
        }
    }

    /// The script of the cluster that `c`, at byte `at`, belongs to. Call it in text order.
    pub(super) fn next_char(&mut self, at: usize, c: char) -> Script {
        match strong_script(c) {
            Some(script) if self.current == Some(script) => script,
            Some(script) if starts_cluster(self.text, at) => {
                self.current = Some(script);
                script
            }
            _ => self.look_back(at),
        }
    }

    /// The script of a cluster without a strong script of its own.
    fn look_back(&mut self, at: usize) -> Script {
        if self.current.is_none() && !self.looked_ahead {
            self.looked_ahead = true;
            self.current = first_strong(self.text, at).map(|(_, _, script)| script);
        }
        self.current.unwrap_or(Script::COMMON)
    }

    /// The script that the text after this one starts from.
    pub(super) fn carry(&self) -> Option<Script> {
        self.current
    }
}

/// Calls `each` with the runs of one script that `text` splits into, in text order, and returns the
/// carry after it.
pub(super) fn each_script_run(
    text: &str,
    carry: Option<Script>,
    mut each: impl FnMut(Range<usize>, Script),
) -> Option<Script> {
    let mut resolver = ScriptResolver::new(text, carry);
    let mut open: Option<(Range<usize>, Script)> = None;
    for (at, c) in text.char_indices() {
        let script = resolver.next_char(at, c);
        let end = at + c.len_utf8();
        match &mut open {
            Some((range, s)) if *s == script => range.end = end,
            _ => {
                if let Some((range, s)) = open.replace((at..end, script)) {
                    each(range, s);
                }
            }
        }
    }
    if let Some((range, s)) = open {
        each(range, s);
    }
    resolver.carry()
}

#[cfg(test)]
fn script_runs(text: &str, carry: Option<Script>) -> (Vec<(Range<usize>, Script)>, Option<Script>) {
    let mut runs = Vec::new();
    let after = each_script_run(text, carry, |range, script| runs.push((range, script)));
    (runs, after)
}

#[cfg(test)]
mod tests;
