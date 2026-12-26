//! The fixtures of the Lists page's screens, all pure functions of a number: nothing is stored
//! and nothing reads the clock, so every build, every test and the Compose twin show the same
//! content. The Compose twin ports them and a shared-vector test reads this file.
//!
//! - Notes: a title and 0 to 3 sentences, so the rows have four different heights.
//! - Tiles: a label and a fill taken from four theme roles in turn.
//! - The flat section index: the 10,000 rows of the List page's clock grouped by the hour their
//!   time falls in, each hour a header entry before its rows.

use framebind_widgets::ColorRole;

use crate::list_data::{self, ITEMS};

/// How many notes the Mixed screen has.
pub(crate) const NOTES: u32 = 10_000;

/// The sentences a note draws from: the first `n % 4` of them, so a note has 0 to 3.
pub(crate) const NOTE_SENTENCES: [&str; 3] = [
    "A short line to start with.",
    "A second sentence adds a little more to read.",
    "The third one is longer, so on a narrow phone the text wraps onto a second line.",
];

/// The title of note `n`.
pub(crate) fn note_title(n: u32) -> String {
    format!("Note {n}")
}

/// The sentences of note `n`: the first `n % 4` of [`NOTE_SENTENCES`].
pub(crate) fn note_sentences(n: u32) -> &'static [&'static str] {
    &NOTE_SENTENCES[..(n % (NOTE_SENTENCES.len() as u32 + 1)) as usize]
}

/// The text under note `n`'s title: its sentences with a space between, empty for a note with
/// none.
pub(crate) fn note_body(n: u32) -> String {
    note_sentences(n).join(" ")
}

/// How many tiles the Grid screen has.
pub(crate) const TILES: u32 = 10_000;
/// How many tiles the Lists page's fixed grid shows: tiles 1 to 6.
pub(crate) const FIXED_TILES: u32 = 6;

/// The fills a tile takes, by its number modulo 4. They are the tile roles because each has its
/// own hue and a text role on it (`OnTile`) in every look.
pub(crate) const TILE_ROLES: [ColorRole; 4] = [
    ColorRole::TileBlue,
    ColorRole::TileOrange,
    ColorRole::TilePurple,
    ColorRole::TileIndigo,
];

/// The label of tile `n`.
pub(crate) fn tile_label(n: u32) -> String {
    format!("Tile {n}")
}

/// The fill of tile `n`.
pub(crate) fn tile_role(n: u32) -> ColorRole {
    TILE_ROLES[(n % TILE_ROLES.len() as u32) as usize]
}

/// One entry of the rows grouped by hour: the header of an hour, or a row of the List page by its
/// number. The entries are the headers and the rows in list order, numbered from 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SectionEntry {
    /// The hour `hour` (0 to 23) of the day `day` back from the first row's day (0 is the first).
    Header {
        day: u32,
        hour: u32,
    },
    Row(u32),
}

/// The hour (0 to 23) of row `n`'s time.
fn hour_of(n: u32) -> u32 {
    u32::try_from(list_data::minute_of_day(n) / 60).unwrap_or(u32::MAX)
}

/// The day of row `n`, counted back from the first row's.
fn day_of(n: u32) -> u32 {
    u32::try_from(list_data::day(n)).unwrap_or(u32::MAX)
}

/// The place of row `n`'s hour among the hours the rows pass through, from 0 for the first row's
/// hour. Every hour between two rows has a row, since a row is less than an hour after the next,
/// so the places are 0, 1, 2 and so on with no gap.
fn hour_place(n: u32) -> u32 {
    24 * day_of(n) + hour_of(1) - hour_of(n)
}

/// The first index in `0..end` for which `is_past` holds, or `end` when none does. `is_past`
/// holds from some index on and stays true.
fn first_past(end: u32, is_past: impl Fn(u32) -> bool) -> u32 {
    let (mut low, mut high) = (0, end);
    while low < high {
        let middle = low + (high - low) / 2;
        if is_past(middle) {
            high = middle;
        } else {
            low = middle + 1;
        }
    }
    low
}

/// The number of the first row in the hour at place `place`.
fn first_row_of(place: u32) -> u32 {
    first_past(ITEMS, |index| hour_place(index + 1) >= place) + 1
}

/// The entry index of the header of the hour at place `place`: the rows and headers before it.
fn header_index(place: u32) -> u32 {
    first_row_of(place) - 1 + place
}

/// How many hours (and so headers) the 10,000 rows fall in.
pub(crate) fn section_count() -> u32 {
    hour_place(ITEMS) + 1
}

/// How many entries the index has: every row and every header.
pub(crate) fn section_entry_count() -> u32 {
    ITEMS + section_count()
}

/// Entry `index`, or `None` past the last.
pub(crate) fn section_entry(index: u32) -> Option<SectionEntry> {
    if index >= section_entry_count() {
        return None;
    }
    let place = first_past(section_count(), |place| header_index(place) > index) - 1;
    if index == header_index(place) {
        let first = first_row_of(place);
        return Some(SectionEntry::Header {
            day: day_of(first),
            hour: hour_of(first),
        });
    }
    // Row `n` sits at `n + place`: the `n - 1` rows before it and the `place + 1` headers up to
    // its hour's.
    Some(SectionEntry::Row(index - place))
}

/// Whether entry `index` is an hour's header.
pub(crate) fn is_section_header(index: u32) -> bool {
    matches!(section_entry(index), Some(SectionEntry::Header { .. }))
}

/// The entry index of row `n` (1 to [`ITEMS`]).
#[cfg(test)]
pub(crate) fn section_entry_index(n: u32) -> u32 {
    n + hour_place(n)
}

/// The header text of an hour: "Today, 09:00", "Yesterday, 23:00" or "N days ago, 14:00".
pub(crate) fn section_header_text(day: u32, hour: u32) -> String {
    match day {
        0 => format!("Today, {hour:02}:00"),
        1 => format!("Yesterday, {hour:02}:00"),
        days => format!("{days} days ago, {hour:02}:00"),
    }
}
