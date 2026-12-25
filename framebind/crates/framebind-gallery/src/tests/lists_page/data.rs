//! The Lists page's fixtures (`lists/data.rs`): a note, a tile and the flat index of the rows
//! grouped by the hour of their time. The numbers here come from a separate derivation (a script
//! that walks the 10,000 rows of `list_data.rs`'s clock and groups them by hour), not from the
//! functions under test; the Compose twin reads this file for its own shared vectors.

use framebind_widgets::ColorRole;

use crate::list_data::{self, ITEMS};
use crate::lists::data::{
    FIXED_TILES, NOTE_SENTENCES, NOTES, SectionEntry, TILE_ROLES, TILES, note_body, note_sentences,
    note_title, section_count, section_entry, section_entry_count, section_entry_index,
    section_header_text, tile_label, tile_role,
};

#[test]
fn note_fixture_sentences_cycle_by_four() {
    assert_eq!(NOTES, 10_000);
    assert_eq!(note_title(1), "Note 1");
    assert_eq!(note_title(10_000), "Note 10000");
    // A note has as many of the sentences as its number leaves over by 4, in their order.
    let [first, second, third] = NOTE_SENTENCES;
    assert!(
        NOTE_SENTENCES
            .iter()
            .all(|s| s.ends_with('.') && !s.is_empty())
    );
    for (n, want) in [
        (1, &[first][..]),
        (2, &[first, second][..]),
        (3, &[first, second, third][..]),
        (4, &[][..]),
        (5, &[first][..]),
        (6, &[first, second][..]),
        (7, &[first, second, third][..]),
        (8, &[][..]),
        (9_999, &[first, second, third][..]),
        (10_000, &[][..]),
    ] {
        assert_eq!(note_sentences(n), want, "note {n}");
    }
    // The body is the sentences with one space between, and empty when there are none.
    assert_eq!(note_body(4), "");
    assert_eq!(note_body(1), first);
    assert_eq!(note_body(3), format!("{first} {second} {third}"));
}

#[test]
fn tile_fixture_picks_four_roles() {
    assert_eq!(TILES, 10_000);
    assert_eq!(FIXED_TILES, 6);
    assert_eq!(tile_label(1), "Tile 1");
    assert_eq!(tile_label(10_000), "Tile 10000");
    assert_eq!(
        TILE_ROLES,
        [
            ColorRole::TileBlue,
            ColorRole::TileOrange,
            ColorRole::TilePurple,
            ColorRole::TileIndigo,
        ]
    );
    // The role is the tile's number modulo 4: 0 is the first of the four.
    for (n, want) in [
        (1, ColorRole::TileOrange),
        (2, ColorRole::TilePurple),
        (3, ColorRole::TileIndigo),
        (4, ColorRole::TileBlue),
        (5, ColorRole::TileOrange),
        (6, ColorRole::TilePurple),
        (9_999, ColorRole::TileIndigo),
        (10_000, ColorRole::TileBlue),
    ] {
        assert_eq!(tile_role(n), want, "tile {n}");
    }
}

fn header(day: u32, hour: u32) -> SectionEntry {
    SectionEntry::Header { day, hour }
}

#[test]
fn section_index_maps_headers_and_rows() {
    assert_eq!(section_count(), 1_167);
    assert_eq!(section_entry_count(), ITEMS + 1_167);
    assert_eq!(section_entry_count(), 11_167);
    // The first day starts at 09:41: row 1 to 6 are in the hour of 09:00, row 7 starts 08:00.
    for (index, want) in [
        (0, header(0, 9)),
        (1, SectionEntry::Row(1)),
        (6, SectionEntry::Row(6)),
        (7, header(0, 8)),
        (8, SectionEntry::Row(7)),
        (17, header(0, 7)),
        (84, header(0, 0)),
        (85, SectionEntry::Row(76)),
        (93, SectionEntry::Row(84)),
        (94, header(1, 23)),
        (95, SectionEntry::Row(85)),
        (103, header(1, 22)),
        (11_149, header(49, 20)),
        (11_158, header(49, 19)),
        (11_166, SectionEntry::Row(10_000)),
    ] {
        assert_eq!(section_entry(index), Some(want), "entry {index}");
    }
    assert_eq!(section_entry(11_167), None);
    assert_eq!(section_entry(u32::MAX), None);
    // A row's place is the entry that holds it.
    for (row, index) in [(1, 1), (6, 6), (7, 8), (76, 85), (85, 95), (10_000, 11_166)] {
        assert_eq!(section_entry_index(row), index, "row {row}");
    }
    assert_eq!(section_header_text(0, 9), "Today, 09:00");
    assert_eq!(section_header_text(0, 0), "Today, 00:00");
    assert_eq!(section_header_text(1, 23), "Yesterday, 23:00");
    assert_eq!(section_header_text(2, 5), "2 days ago, 05:00");
    assert_eq!(section_header_text(49, 19), "49 days ago, 19:00");
}

/// The whole index, entry by entry: the rows come in order with none missing, and each header
/// stands before the first row of its hour, names that hour, and is not repeated.
#[test]
fn section_index_walks_every_row_once() {
    let mut next_row = 1;
    let mut headers = 0;
    let mut hour = None;
    for index in 0..section_entry_count() {
        match section_entry(index).expect("an entry") {
            SectionEntry::Header { day, hour: h } => {
                headers += 1;
                assert_ne!(hour, Some((day, h)), "header {index} repeats");
                hour = Some((day, h));
            }
            SectionEntry::Row(row) => {
                assert_eq!(row, next_row, "entry {index}");
                assert_eq!(section_entry_index(row), index);
                let minutes = list_data::minute_of_day(row);
                let own = (
                    u32::try_from(list_data::day(row)).expect("day"),
                    (minutes / 60) as u32,
                );
                assert_eq!(hour, Some(own), "row {row} sits under its hour");
                next_row += 1;
            }
        }
    }
    assert_eq!(next_row, ITEMS + 1);
    assert_eq!(headers, section_count());
}
