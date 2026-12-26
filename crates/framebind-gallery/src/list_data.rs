//! The List page's data and state, shared by every tree of the page.
//!
//! The 10,000 rows are not stored. A row is its number, and everything the page shows about it
//! is a pure function of that number: its title, subtitle, initials, time, whether it is starred
//! or archived, and the section its time falls in. Nothing reads the clock, so every build, every
//! test and the native twins show the same rows. [`ListModel`] holds what changes: the chosen
//! filter, the search text, the deleted rows and the selected rows.

use framebind_core::{Memo, Signal, memo, signal};

/// How many rows the list starts with.
pub(crate) const ITEMS: u32 = 10_000;
/// [`ITEMS`] as the home screen's row writes it.
pub(crate) const ITEMS_LABEL: &str = "10,000";

/// How many minutes older each row is than the one above it.
const STEP_MINUTES: u64 = 7;
/// The time of the first row, in minutes after midnight: 09:41.
const FIRST_ROW_MINUTES: u64 = 9 * 60 + 41;
const DAY_MINUTES: u64 = 24 * 60;
/// How far back the section "Today" goes, in minutes.
const TODAY_WINDOW_MINUTES: u64 = 60;
/// Every third row is starred, every fifth archived.
const STARRED_EVERY: u32 = 3;
const ARCHIVED_EVERY: u32 = 5;
/// The longest title "row N" can be as bytes: the word, a space and the digits of a `u32`.
const MAX_TITLE_BYTES: usize = 4 + 10;

/// The letters initials are made of.
const LETTERS: &[u8; 26] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ";
/// How far the second initial is from the first in the alphabet.
const INITIAL_SHIFT: usize = 11;

/// What the filter chips choose, in the order the chips show them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Filter {
    All,
    Today,
    Starred,
    Archived,
}

impl Filter {
    pub(crate) const ALL: [Filter; 4] = [
        Filter::All,
        Filter::Today,
        Filter::Starred,
        Filter::Archived,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Filter::All => "All",
            Filter::Today => "Today",
            Filter::Starred => "Starred",
            Filter::Archived => "Archived",
        }
    }

    /// The filter at `index` of [`Filter::ALL`].
    pub(crate) fn at(index: usize) -> Option<Filter> {
        Filter::ALL.get(index).copied()
    }

    /// Whether row `id` is one this filter keeps.
    fn keeps(self, id: u32) -> bool {
        match self {
            Filter::All => true,
            Filter::Today => is_today(id),
            Filter::Starred => is_starred(id),
            Filter::Archived => is_archived(id),
        }
    }
}

/// The group a row's time falls in, for the headers of a grouped list. They go back in time as
/// the row's number grows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum TimeSection {
    /// Within the last hour.
    Today,
    /// The rest of the first day.
    EarlierToday,
    /// The day before the first.
    Yesterday,
    /// Anything older.
    Older,
}

impl TimeSection {
    /// Every section, in the order of the list.
    pub(crate) const ALL: [TimeSection; SECTIONS] = [
        TimeSection::Today,
        TimeSection::EarlierToday,
        TimeSection::Yesterday,
        TimeSection::Older,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            TimeSection::Today => "Today",
            TimeSection::EarlierToday => "Earlier today",
            TimeSection::Yesterday => "Yesterday",
            TimeSection::Older => "Older",
        }
    }
}

/// How many time sections there are.
const SECTIONS: usize = 4;

/// One entry of the rows grouped by time ([`ListModel::grouped_at`]): a section's header, or a
/// row by its number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Entry {
    Header(TimeSection),
    Row(u32),
}

impl Entry {
    /// A key no other entry has: a row's number, or a number past every row's for a header.
    pub(crate) fn key(self) -> u32 {
        match self {
            Entry::Row(id) => id,
            Entry::Header(section) => ITEMS + 1 + section as u32,
        }
    }
}

pub(crate) fn title(id: u32) -> String {
    format!("Row {id}")
}

pub(crate) fn subtitle(id: u32) -> String {
    format!("Item {id} of {ITEMS_LABEL}")
}

/// Two letters from the number: the first walks the alphabet, the second is 11 letters on.
pub(crate) fn initials(id: u32) -> String {
    let first = id.saturating_sub(1) as usize % LETTERS.len();
    let second = (first + INITIAL_SHIFT) % LETTERS.len();
    [LETTERS[first], LETTERS[second]]
        .iter()
        .map(|letter| char::from(*letter))
        .collect()
}

/// How many minutes before the first row's time row `id` is.
fn age_minutes(id: u32) -> u64 {
    u64::from(id.saturating_sub(1)) * STEP_MINUTES
}

/// How many days before the first row's day row `id` is: 0 for the first day.
pub(crate) fn day(id: u32) -> u64 {
    let age = age_minutes(id);
    if age <= FIRST_ROW_MINUTES {
        return 0;
    }
    1 + (age - FIRST_ROW_MINUTES - 1) / DAY_MINUTES
}

/// The minutes after midnight of row `id`'s clock time, on whichever day it falls: 09:41 is 581.
pub(crate) fn minute_of_day(id: u32) -> u64 {
    // Adding a day's minutes for each day back keeps the subtraction in `u64`.
    let back = age_minutes(id) % DAY_MINUTES;
    (FIRST_ROW_MINUTES + DAY_MINUTES - back) % DAY_MINUTES
}

/// The time shown at the end of the row: the clock on the first day, then "Yesterday" and "N days
/// ago".
pub(crate) fn time_text(id: u32) -> String {
    match day(id) {
        0 => {
            let minutes = minute_of_day(id);
            format!("{:02}:{:02}", minutes / 60, minutes % 60)
        }
        1 => "Yesterday".to_owned(),
        days => format!("{days} days ago"),
    }
}

/// Whether row `id` falls on the first day, which is what the chip "Today" keeps.
pub(crate) fn is_today(id: u32) -> bool {
    day(id) == 0
}

pub(crate) fn is_starred(id: u32) -> bool {
    id.is_multiple_of(STARRED_EVERY)
}

pub(crate) fn is_archived(id: u32) -> bool {
    id.is_multiple_of(ARCHIVED_EVERY)
}

pub(crate) fn time_section(id: u32) -> TimeSection {
    match day(id) {
        0 if age_minutes(id) < TODAY_WINDOW_MINUTES => TimeSection::Today,
        0 => TimeSection::EarlierToday,
        1 => TimeSection::Yesterday,
        _ => TimeSection::Older,
    }
}

/// Whether the title "Row N" holds `needle`, which is lower case; the case of the title does not
/// matter. The title is written into a stack buffer, so a search over every row allocates
/// nothing per row.
fn title_matches(id: u32, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    let mut buffer = [0_u8; MAX_TITLE_BYTES];
    let mut length = buffer.len();
    let mut rest = id;
    loop {
        length -= 1;
        buffer[length] = b'0' + (rest % 10) as u8;
        rest /= 10;
        if rest == 0 {
            break;
        }
    }
    length -= 1;
    buffer[length] = b' ';
    for byte in b"row".iter().rev() {
        length -= 1;
        buffer[length] = *byte;
    }
    let haystack = &buffer[length..];
    haystack
        .windows(needle.len())
        .any(|window| window == needle.as_bytes())
}

/// The numbers of the rows that `filter` keeps and whose title holds `query` (lower case), less
/// the numbers in `deleted` (sorted), in the order of the list.
pub(crate) fn matching_ids(filter: Filter, query: &str, deleted: &[u32]) -> Vec<u32> {
    (1..=ITEMS)
        .filter(|id| {
            filter.keeps(*id) && title_matches(*id, query) && deleted.binary_search(id).is_err()
        })
        .collect()
}

/// What changes on the List page: made once in the page's scope, so it outlives each tree the
/// page shows and is freed with the page. `Copy`; UI thread only. The sets of deleted and selected
/// rows hold at most [`ITEMS`] numbers each.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ListModel {
    filter: Signal<usize>,
    query: Signal<String>,
    /// The deleted rows' numbers, ascending.
    deleted: Signal<Vec<u32>>,
    selected: Signal<Vec<u32>>,
    /// The rows the filter and the search leave, in order.
    visible: Memo<Vec<u32>>,
    /// The rows left after the deletes, whatever the filter and the search say: for a tree
    /// that has neither. Nothing computes it until it is read.
    remaining: Memo<Vec<u32>>,
    /// How many of [`ListModel::remaining`]'s rows each time section holds, in the order of
    /// [`TimeSection::ALL`]: what the grouped entries are read from.
    section_counts: Memo<[usize; SECTIONS]>,
}

impl ListModel {
    pub(crate) fn new() -> ListModel {
        let (filter, query) = (signal(0), signal(String::new()));
        let deleted = signal(Vec::new());
        let visible = memo(move || {
            let kept = Filter::at(filter.get()).unwrap_or(Filter::All);
            query.with(|query| deleted.with(|deleted| matching_ids(kept, query, deleted)))
        });
        let remaining =
            memo(move || deleted.with(|deleted| matching_ids(Filter::All, "", deleted)));
        let section_counts = memo(move || {
            let mut counts = [0; SECTIONS];
            remaining.with(|ids| {
                for id in ids {
                    counts[time_section(*id) as usize] += 1;
                }
            });
            counts
        });
        ListModel {
            filter,
            query,
            deleted,
            selected: signal(Vec::new()),
            visible,
            remaining,
            section_counts,
        }
    }

    /// The chosen filter's place in [`Filter::ALL`], tracked.
    pub(crate) fn filter_index(self) -> usize {
        self.filter.get()
    }

    /// The chosen filter, tracked.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "the Glass tree of the List page reads it; only the tests do until it is built"
        )
    )]
    pub(crate) fn filter(self) -> Filter {
        Filter::at(self.filter_index()).unwrap_or(Filter::All)
    }

    /// Chooses the filter at `index`; an index past the end changes nothing.
    pub(crate) fn choose_filter(self, index: usize) {
        if Filter::at(index).is_some() && self.filter.get_untracked() != index {
            self.filter.set(index);
        }
    }

    /// The search text as the model keeps it: trimmed and lower case, tracked.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "the Glass tree of the List page reads it; only the tests do until it is built"
        )
    )]
    pub(crate) fn query(self) -> String {
        self.query.get()
    }

    /// Searches for `text`, trimmed and in lower case.
    pub(crate) fn set_query(self, text: &str) {
        let wanted = text.trim().to_lowercase();
        if self.query.with(|now| *now != wanted) {
            self.query.set(wanted);
        }
    }

    /// How many rows the filter and the search leave, tracked.
    pub(crate) fn visible_len(self) -> usize {
        self.visible.with(Vec::len)
    }

    /// The number of the `index`th row the filter and the search leave, tracked.
    pub(crate) fn visible_at(self, index: usize) -> Option<u32> {
        self.visible.with(|ids| ids.get(index).copied())
    }

    /// How many rows are left after the deletes, whatever the filter and the search say.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "the tests read it; the Glass tree reads the grouped entries"
        )
    )]
    pub(crate) fn remaining_len(self) -> usize {
        self.remaining.with(Vec::len)
    }

    /// The number of the `index`th row left after the deletes.
    pub(crate) fn remaining_at(self, index: usize) -> Option<u32> {
        self.remaining.with(|ids| ids.get(index).copied())
    }

    /// How many entries the rows left after the deletes make when grouped by time: the rows and
    /// one header for each section that still holds a row. Tracked.
    pub(crate) fn grouped_len(self) -> usize {
        self.section_counts.with(|counts| {
            counts
                .iter()
                .map(|count| count + usize::from(*count > 0))
                .sum()
        })
    }

    /// The `index`th entry of the rows left after the deletes, grouped by time: each section that
    /// holds a row starts with its header. Tracked; it allocates nothing.
    pub(crate) fn grouped_at(self, index: usize) -> Option<Entry> {
        let counts = self.section_counts.get();
        let (mut rest, mut before) = (index, 0);
        for (section, count) in TimeSection::ALL.into_iter().zip(counts) {
            if count == 0 {
                continue;
            }
            if rest == 0 {
                return Some(Entry::Header(section));
            }
            rest -= 1;
            if rest < count {
                return self.remaining_at(before + rest).map(Entry::Row);
            }
            rest -= count;
            before += count;
        }
        None
    }

    /// Whether row `id` is the first and whether it is the last row of its time section among
    /// the rows left after the deletes. Tracked, so a row kept across a delete follows its place.
    pub(crate) fn place_in_section(self, id: u32) -> (bool, bool) {
        let section = time_section(id) as usize;
        let counts = self.section_counts.get();
        let start: usize = counts[..section].iter().sum();
        let Ok(at) = self.remaining.with(|ids| ids.binary_search(&id)) else {
            return (false, false);
        };
        (at == start, at + 1 == start + counts[section])
    }

    /// Deletes row `id`, and takes it out of the selection. False when it was deleted already or
    /// is no row.
    pub(crate) fn delete(self, id: u32) -> bool {
        if !(1..=ITEMS).contains(&id) {
            return false;
        }
        let place = self.deleted.with(|deleted| deleted.binary_search(&id));
        let Err(at) = place else {
            return false;
        };
        self.deleted.update(|deleted| deleted.insert(at, id));
        self.selected
            .update(|selected| selected.retain(|row| *row != id));
        true
    }

    /// Puts a deleted row back: it returns to its place, since the order is the numbers'.
    pub(crate) fn restore(self, id: u32) {
        if let Ok(at) = self.deleted.with(|deleted| deleted.binary_search(&id)) {
            self.deleted.update(|deleted| {
                deleted.remove(at);
            });
        }
    }

    pub(crate) fn is_deleted(self, id: u32) -> bool {
        self.deleted
            .with(|deleted| deleted.binary_search(&id).is_ok())
    }

    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "the Glass tree of the List page reads it; only the tests do until it is built"
        )
    )]
    pub(crate) fn deleted_count(self) -> usize {
        self.deleted.with(Vec::len)
    }

    /// Whether row `id` is selected, tracked.
    pub(crate) fn is_selected(self, id: u32) -> bool {
        self.selected.with(|selected| selected.contains(&id))
    }

    /// Whether any row is selected, tracked: a tap toggles a row while this is true.
    pub(crate) fn selecting(self) -> bool {
        self.selected.with(|selected| !selected.is_empty())
    }

    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "the Glass tree of the List page reads it; only the tests do until it is built"
        )
    )]
    pub(crate) fn selected_count(self) -> usize {
        self.selected.with(Vec::len)
    }

    /// Selects row `id` if it is a row that has not been deleted; it stays selected if it was.
    pub(crate) fn select(self, id: u32) {
        if !(1..=ITEMS).contains(&id) || self.is_deleted(id) || self.is_selected(id) {
            return;
        }
        self.selected.update(|selected| selected.push(id));
    }

    /// Selects row `id`, or takes it out of the selection when it is in it.
    pub(crate) fn toggle(self, id: u32) {
        if self.is_selected(id) {
            self.selected
                .update(|selected| selected.retain(|row| *row != id));
        } else {
            self.select(id);
        }
    }

    pub(crate) fn clear_selection(self) {
        if self.selecting() {
            self.selected.update(Vec::clear);
        }
    }
}
