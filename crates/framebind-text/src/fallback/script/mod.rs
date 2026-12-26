//! Script runs (UAX #24) inside the itemiser's font runs, and the itemiser's run record and
//! carry.
//!
//! A run is shaped with one script. Left to itself the shaper takes a run's script from its
//! first letter, so "Latin and Кириллица" in one font would shape as Latin throughout; the
//! itemiser splits each font run where the script changes instead, and hands each run its
//! script. The script of a character is the shaper's own (`harfrust::unicode::script`), so the
//! itemiser and the shaper agree on every code point.
//!
//! The rule, HarfBuzz's and Pango's practice simplified:
//! - a grapheme cluster whose first character has a strong script (neither Common, Inherited
//!   nor Unknown) has that script, so a cluster is never split between runs and a combining
//!   mark goes with its base, whatever the mark's own script;
//! - any other cluster (digits, punctuation, spaces, emoji, and a cluster whose first
//!   character has no strong script, whatever its later ones have) takes the script of the
//!   last strong cluster before it in the paragraph, which a chunk of a long paragraph learns
//!   from the [`super::Carry`] the chunk before it left;
//! - Common text that opens a paragraph takes the first strong script after it;
//! - a paragraph with no strong script at all is one run of [`Script::COMMON`], which the
//!   shaper is not told, so it shapes as it did before scripts were split.
//!
//! Recorded limits: paired brackets are not matched (a "(" takes the script before it), and
//! Script_Extensions are not read (harfrust's public API has none).

use std::ops::Range;

use harfrust::Script;
use unicode_segmentation::GraphemeCursor;
use zeroize::Zeroize;

/// What itemising leaves for the text after it: the font of the last text cluster (not
/// neutral, not emoji) and of the last cluster of any kind, and the last strong script (see
/// the module's rule).
///
/// Its `Debug` prints the fonts, not the script, which tells what kind of text came before.
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
pub(crate) struct Carry {
    pub text: Option<u32>,
    pub any: Option<u32>,
    pub script: Option<harfrust::Script>,
}

impl Carry {
    /// Overwrites both fonts and the script with defined values, and leaves the carry empty.
    /// An `Option` that is `None` keeps the bytes of the last `Some` in its payload, and the
    /// compiler need not store a `None` over them: each payload is written zero through
    /// `zeroize` (a volatile write) while it is `Some`, then the option is emptied.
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

/// One run of [`super::FontCollection::itemise_after`]: a byte range of the text drawn with one font
/// and shaped with one script ([`harfrust::Script::COMMON`] when the text around it has no
/// strong script, see [`script`]).
///
/// Its `Debug` prints the range's length only: the range and the script map back to the text.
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

/// Appends the cluster at `range` to `runs`, joining it to the last run when it has the same
/// font and script.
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

/// Whether `script` is a strong script: not Common, Inherited or Unknown.
fn is_strong(script: Script) -> bool {
    !matches!(script, Script::COMMON | Script::INHERITED | Script::UNKNOWN)
}

/// The strong script of a character, if it has one.
fn strong_script(c: char) -> Option<Script> {
    Some(harfrust::unicode::script(u32::from(c))).filter(|&s| is_strong(s))
}

/// Whether byte `at` of `text` begins a grapheme cluster.
fn starts_cluster(text: &str, at: usize) -> bool {
    GraphemeCursor::new(at, text.len(), true).is_boundary(text, 0) == Ok(true)
}

/// The first character of `text` from byte `from` on that begins a cluster and has a strong
/// script: its offset and script.
fn first_strong(text: &str, from: usize) -> Option<(usize, char, Script)> {
    text[from..].char_indices().find_map(|(i, c)| {
        let script = strong_script(c)?;
        starts_cluster(text, from + i).then_some((from + i, c, script))
    })
}

/// Where the script of `text` stops depending on what follows it: the end of its first
/// cluster-starting character with a strong script, or 0 when it has none. Common text before
/// that point takes the first strong script after it, so a paragraph cut there would resolve
/// it differently in the chunk before the cut than it does whole.
pub(crate) fn script_settled_from(text: &str) -> usize {
    first_strong(text, 0).map_or(0, |(i, c, _)| i + c.len_utf8())
}

/// Resolves the script of each grapheme cluster of a text, in order, by the module's rule:
/// cluster by cluster ([`Self::next`]), or character by character ([`Self::next_char`]), which
/// asks where a cluster starts only where the script would change. Allocates nothing.
pub(super) struct ScriptResolver<'a> {
    text: &'a str,
    /// The script of the last strong cluster so far, or the carry, or the first strong script
    /// ahead once leading Common text asked for it.
    current: Option<Script>,
    /// Whether leading Common text looked ahead already (it does once).
    looked_ahead: bool,
}

impl<'a> ScriptResolver<'a> {
    /// A resolver for `text`, which follows text whose last strong script was `carry`.
    pub(super) fn new(text: &'a str, carry: Option<Script>) -> ScriptResolver<'a> {
        ScriptResolver {
            text,
            current: carry,
            looked_ahead: false,
        }
    }

    /// The script of `cluster`, the grapheme cluster at byte `at` of the text; the clusters
    /// come in text order. [`Script::COMMON`] when neither the cluster, the text before it,
    /// the carry nor the text after it has a strong script.
    pub(super) fn next(&mut self, at: usize, cluster: &str) -> Script {
        match cluster.chars().next().and_then(strong_script) {
            Some(script) => {
                self.current = Some(script);
                script
            }
            None => self.look_back(at),
        }
    }

    /// The script of `c`, the character at byte `at` of the text; the characters come in text
    /// order, and each has the script [`Self::next`] gives its cluster.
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

    /// The script of a cluster at byte `at` with no strong script of its own: the last strong
    /// one, else (leading text, once) the first strong one ahead, else [`Script::COMMON`].
    fn look_back(&mut self, at: usize) -> Script {
        if self.current.is_none() && !self.looked_ahead {
            self.looked_ahead = true;
            self.current = first_strong(self.text, at).map(|(_, _, script)| script);
        }
        self.current.unwrap_or(Script::COMMON)
    }

    /// The script the text after this one looks back to: its last strong script, else the
    /// carry it was given.
    pub(super) fn carry(&self) -> Option<Script> {
        self.current
    }
}

/// Calls `each` with the runs of one script that `text` splits into (byte range and script,
/// in text order and covering the text), where `text` follows text whose last strong script
/// was `carry`. Returns the carry after `text`.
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

/// The runs of [`each_script_run`] as a list, and the carry after `text`.
#[cfg(test)]
fn script_runs(text: &str, carry: Option<Script>) -> (Vec<(Range<usize>, Script)>, Option<Script>) {
    let mut runs = Vec::new();
    let after = each_script_run(text, carry, |range, script| runs.push((range, script)));
    (runs, after)
}

#[cfg(test)]
mod tests;
