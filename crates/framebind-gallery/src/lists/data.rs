//! The fixtures of the Lists page's screens. All are functions of a number, so every build shows
//! the same content.

use framebind_widgets::ColorRole;

use crate::list_data::{self, ITEMS};

pub(crate) const NOTES: u32 = 10_000;

/// Note `n` has the first `n % 4` of these, so the rows have four heights.
pub(crate) const NOTE_SENTENCES: [&str; 3] = [
    "A short line to start with.",
    "A second sentence adds a little more to read.",
    "The third one is longer, so on a narrow phone the text wraps onto a second line.",
];

pub(crate) fn note_title(n: u32) -> String {
    format!("Note {n}")
}

pub(crate) fn note_sentences(n: u32) -> &'static [&'static str] {
    &NOTE_SENTENCES[..(n % (NOTE_SENTENCES.len() as u32 + 1)) as usize]
}

pub(crate) fn note_body(n: u32) -> String {
    note_sentences(n).join(" ")
}

pub(crate) const TILES: u32 = 10_000;
pub(crate) const FIXED_TILES: u32 = 6;

/// A tile's fill, by its number modulo 4.
pub(crate) const TILE_ROLES: [ColorRole; 4] = [
    ColorRole::TileBlue,
    ColorRole::TileOrange,
    ColorRole::TilePurple,
    ColorRole::TileIndigo,
];

pub(crate) fn tile_label(n: u32) -> String {
    format!("Tile {n}")
}

pub(crate) fn tile_role(n: u32) -> ColorRole {
    TILE_ROLES[(n % TILE_ROLES.len() as u32) as usize]
}

/// An entry of the rows grouped by hour: an hour's header, or a List page row by its number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SectionEntry {
    /// `day` counts back from the first row's day.
    Header {
        day: u32,
        hour: u32,
    },
    Row(u32),
}

fn hour_of(n: u32) -> u32 {
    u32::try_from(list_data::minute_of_day(n) / 60).unwrap_or(u32::MAX)
}

fn day_of(n: u32) -> u32 {
    u32::try_from(list_data::day(n)).unwrap_or(u32::MAX)
}

/// The place of row `n`'s hour among the hours that the rows pass through. Rows are less than an
/// hour apart, so no hour is skipped.
fn hour_place(n: u32) -> u32 {
    24 * day_of(n) + hour_of(1) - hour_of(n)
}

/// The first index in `0..end` where `is_past` holds, or `end`. Once it holds it must stay true.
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

/// The first row in the hour at `place`.
fn first_row_of(place: u32) -> u32 {
    first_past(ITEMS, |index| hour_place(index + 1) >= place) + 1
}

/// The entry index of the header of the hour at `place`.
fn header_index(place: u32) -> u32 {
    first_row_of(place) - 1 + place
}

/// How many hours the rows fall in.
pub(crate) fn section_count() -> u32 {
    hour_place(ITEMS) + 1
}

/// How many entries there are, rows and headers.
pub(crate) fn section_entry_count() -> u32 {
    ITEMS + section_count()
}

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
    // Before row `n` come `n - 1` rows and `place + 1` headers.
    Some(SectionEntry::Row(index - place))
}

pub(crate) fn is_section_header(index: u32) -> bool {
    matches!(section_entry(index), Some(SectionEntry::Header { .. }))
}

#[cfg(test)]
pub(crate) fn section_entry_index(n: u32) -> u32 {
    n + hour_place(n)
}

/// "Today, 09:00", "Yesterday, 23:00" or "N days ago, 14:00".
pub(crate) fn section_header_text(day: u32, hour: u32) -> String {
    match day {
        0 => format!("Today, {hour:02}:00"),
        1 => format!("Yesterday, {hour:02}:00"),
        days => format!("{days} days ago, {hour:02}:00"),
    }
}
