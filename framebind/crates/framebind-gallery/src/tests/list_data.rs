//! The List page's shared model: the fixtures derived from a row's number, the rows a filter and
//! a search leave, delete and undo, the selection, the time sections the Glass tree groups by,
//! and how often the page builds. The fixtures are also the vectors the native twins port.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{App, Density};

use super::home_page::filled_with;
use super::phone;
use crate::list;
use crate::list_data::{self, Entry, Filter, ITEMS, ListModel, TimeSection};
use framebind_test::heap;

/// One row of the fixtures at the edges, as the twins port them. 09:41 is the first row's time and
/// a row is 7 minutes older than the one above it.
struct Vector {
    id: u32,
    title: &'static str,
    subtitle: &'static str,
    initials: &'static str,
    time: &'static str,
    starred: bool,
    archived: bool,
    section: &'static str,
}

const fn vector(
    id: u32,
    (title, subtitle): (&'static str, &'static str),
    (initials, time): (&'static str, &'static str),
    (starred, archived): (bool, bool),
    section: &'static str,
) -> Vector {
    Vector {
        id,
        title,
        subtitle,
        initials,
        time,
        starred,
        archived,
        section,
    }
}

const VECTORS: [Vector; 10] = [
    vector(
        1,
        ("Row 1", "Item 1 of 10,000"),
        ("AL", "09:41"),
        (false, false),
        "Today",
    ),
    vector(
        2,
        ("Row 2", "Item 2 of 10,000"),
        ("BM", "09:34"),
        (false, false),
        "Today",
    ),
    vector(
        3,
        ("Row 3", "Item 3 of 10,000"),
        ("CN", "09:27"),
        (true, false),
        "Today",
    ),
    vector(
        5,
        ("Row 5", "Item 5 of 10,000"),
        ("EP", "09:13"),
        (false, true),
        "Today",
    ),
    vector(
        10,
        ("Row 10", "Item 10 of 10,000"),
        ("JU", "08:38"),
        (false, true),
        "Earlier today",
    ),
    vector(
        84,
        ("Row 84", "Item 84 of 10,000"),
        ("FQ", "00:00"),
        (true, false),
        "Earlier today",
    ),
    vector(
        85,
        ("Row 85", "Item 85 of 10,000"),
        ("GR", "Yesterday"),
        (false, true),
        "Yesterday",
    ),
    vector(
        289,
        ("Row 289", "Item 289 of 10,000"),
        ("CN", "Yesterday"),
        (false, false),
        "Yesterday",
    ),
    vector(
        290,
        ("Row 290", "Item 290 of 10,000"),
        ("DO", "2 days ago"),
        (false, true),
        "Older",
    ),
    vector(
        10000,
        ("Row 10000", "Item 10000 of 10,000"),
        ("PA", "49 days ago"),
        (false, true),
        "Older",
    ),
];

#[test]
fn fixtures_are_the_same_on_every_build() {
    for Vector {
        id,
        title,
        subtitle,
        initials,
        time,
        starred,
        archived,
        section,
    } in VECTORS
    {
        assert_eq!(list_data::title(id), title, "title of {id}");
        assert_eq!(list_data::subtitle(id), subtitle, "subtitle of {id}");
        assert_eq!(list_data::initials(id), initials, "initials of {id}");
        assert_eq!(list_data::time_text(id), time, "time of {id}");
        assert_eq!(list_data::is_starred(id), starred, "starred {id}");
        assert_eq!(list_data::is_archived(id), archived, "archived {id}");
        assert_eq!(
            list_data::time_section(id).label(),
            section,
            "section of {id}"
        );
    }
    // Derived from the number alone: asking again gives the same answer.
    let again: Vec<_> = (1..=ITEMS).map(list_data::time_text).collect();
    assert_eq!(
        again,
        (1..=ITEMS).map(list_data::time_text).collect::<Vec<_>>()
    );
}

#[test]
fn time_sections_follow_the_fixtures() {
    // The sections only go back in time as the number grows, and the first day is the chip's.
    let sections: Vec<_> = (1..=ITEMS).map(list_data::time_section).collect();
    assert!(
        sections.windows(2).all(|w| w[0] <= w[1]),
        "no section comes back"
    );
    let count = |s: TimeSection| sections.iter().filter(|x| **x == s).count();
    assert_eq!(count(TimeSection::Today), 9, "the last hour");
    assert_eq!(
        count(TimeSection::EarlierToday),
        75,
        "the rest of the first day"
    );
    assert_eq!(count(TimeSection::Yesterday), 205);
    assert_eq!(count(TimeSection::Older), 10_000 - 84 - 205);
    let on_first_day = (1..=ITEMS).filter(|id| list_data::is_today(*id)).count();
    assert_eq!(on_first_day, 84, "Today is the rows of the first day");
    assert!(
        (1..=ITEMS).all(|id| list_data::is_today(id)
            == matches!(
                list_data::time_section(id),
                TimeSection::Today | TimeSection::EarlierToday
            )),
        "a section agrees with the chip"
    );
}

#[test]
fn matching_ids_agree_with_formatting() {
    let deleted = [3, 12, 120];
    for filter in Filter::ALL {
        for query in ["", "1", "12", "row 1", "00", "9999", "x", "row 10000"] {
            let want: Vec<u32> = (1..=ITEMS)
                .filter(|id| !deleted.contains(id))
                .filter(|id| match filter {
                    Filter::All => true,
                    Filter::Today => list_data::is_today(*id),
                    Filter::Starred => id % 3 == 0,
                    Filter::Archived => id % 5 == 0,
                })
                .filter(|id| format!("row {id}").contains(query))
                .collect();
            assert_eq!(
                list_data::matching_ids(filter, query, &deleted),
                want,
                "{filter:?} {query:?}"
            );
        }
    }
}

/// An app with one model made in its scope.
fn model_app() -> (App, ListModel) {
    let slot: Rc<Cell<Option<ListModel>>> = Rc::default();
    let keep = Rc::clone(&slot);
    let app = App::new(super::painter(), move || {
        move |cx: &mut framebind_core::BuildCx| {
            keep.set(Some(ListModel::new()));
            cx.element()
        }
    });
    (app, slot.get().expect("the root built the model"))
}

#[test]
fn delete_and_restore_keep_the_order() {
    let (mut app, m) = model_app();
    app.update(|| {
        assert_eq!((m.visible_len(), m.visible_at(2)), (10_000, Some(3)));
        m.delete(3);
        m.delete(1);
        m.delete(3);
        assert_eq!(m.deleted_count(), 2, "a row is deleted once");
        assert_eq!(
            (m.visible_len(), m.visible_at(0), m.visible_at(1)),
            (9_998, Some(2), Some(4))
        );
        m.restore(3);
        assert_eq!(
            m.visible_at(1),
            Some(3),
            "Row 3 is back between Row 2 and Row 4"
        );
        m.restore(3);
        assert_eq!(m.visible_len(), 9_999, "a row that is not deleted stays");
        assert!(m.is_deleted(1) && !m.is_deleted(3));
    });
}

#[test]
fn filter_and_search_leave_the_rows_they_match() {
    let (mut app, m) = model_app();
    app.update(|| {
        m.choose_filter(2);
        assert_eq!((m.filter(), m.visible_at(0)), (Filter::Starred, Some(3)));
        m.choose_filter(9);
        assert_eq!(
            m.filter(),
            Filter::Starred,
            "an index past the end changes nothing"
        );
        m.set_query("  ROW 1 ");
        assert_eq!(m.query(), "row 1", "the text is trimmed and lower case");
        assert_eq!(m.visible_at(0), Some(12));
        // The rows left after deletes do not follow the filter or the search.
        assert_eq!(m.remaining_len(), 10_000);
        m.delete(12);
        assert_eq!((m.remaining_len(), m.remaining_at(11)), (9_999, Some(13)));
        assert_eq!(m.visible_at(0), Some(15));
    });
}

#[test]
fn selection_toggles_and_a_delete_clears_its_row() {
    let (mut app, m) = model_app();
    app.update(|| {
        assert!(!m.selecting());
        m.select(5);
        m.select(5);
        m.toggle(6);
        assert_eq!(
            (m.selected_count(), m.is_selected(5), m.is_selected(7)),
            (2, true, false)
        );
        m.toggle(5);
        assert_eq!(m.selected_count(), 1);
        m.delete(6);
        assert!(!m.selecting(), "a deleted row is not selected");
        m.select(7);
        m.clear_selection();
        assert!(!m.selecting());
    });
}

#[test]
fn page_builds_once_across_a_look_change() {
    let mut p = phone();
    p.open(0);
    let before = (list::builds(), list::list_builds());
    assert_eq!(before.0, 1, "the page is built once");
    p.app.update(|| {
        framebind_widgets::set_look(filled_with(framebind_core::Rgba(200, 40, 40, 255)))
    });
    p.settle();
    assert_eq!(
        (list::builds(), list::list_builds()),
        before,
        "a recolouring look builds nothing"
    );
    p.app.set_system_dark(true);
    p.settle();
    assert_eq!(
        (list::builds(), list::list_builds()),
        before,
        "dark mode too"
    );
}

#[test]
fn row_height_follows_font_scale_with_one_rebuild() {
    let mut p = phone();
    p.open(0);
    let state = list::probe().expect("the list page is built");
    let first = 100.0;
    p.app.update(|| state.offset.set(first * list::ROW_HEIGHT));
    p.settle();
    let before = (list::builds(), list::list_builds());
    p.app.set_font_scale(1.5);
    p.settle();
    assert_eq!(list::builds(), before.0, "the page is not built again");
    assert_eq!(list::list_builds(), before.1 + 1, "the list is built once");
    let height = framebind_widgets::list_row_height(&framebind_widgets::theme(false), 1.5, 2);
    let offset = p.app.update(|| state.offset.get_untracked());
    assert!(
        (offset - first * height).abs() < 0.01,
        "the row at the top stays: {offset} against {}",
        first * height
    );
    p.app.set_font_scale(1.5);
    p.settle();
    assert_eq!(
        list::list_builds(),
        before.1 + 1,
        "the same scale builds nothing"
    );
}

#[test]
fn a_density_change_resizes_the_rows() {
    let mut p = phone();
    p.open(0);
    let before = (list::builds(), list::list_builds());
    p.app.set_density(Density::Compact);
    p.settle();
    assert_eq!(list::builds(), before.0, "the page is not built again");
    let after = list::list_builds();
    assert!(after <= before.1 + 1, "at most one new list");
}

/// Typing "1" into the search, from the call to the rows it leaves read: the text lower-cased,
/// and the ids that match found again in one pass over the 10,000 numbers.
const SEARCH_OPS: u64 = 26;
/// A tap on a chip: the filter written and the ids found again.
const CHOOSE_OPS: u64 = 23;

#[test]
fn a_search_and_a_chip_cost_their_pinned_counts() {
    let (mut app, m) = model_app();
    app.update(|| m.visible_len());
    let ((), ops) = heap::count(|| {
        app.update(|| {
            m.set_query("1");
            m.visible_len();
        });
    });
    assert_eq!(ops, SEARCH_OPS, "a search for 1");
    let ((), ops) = heap::count(|| {
        app.update(|| {
            m.choose_filter(2);
            m.visible_len();
        });
    });
    assert_eq!(ops, CHOOSE_OPS, "the Starred chip");
}

#[test]
fn reading_the_rows_allocates_nothing() {
    // The rows are a memo: a read after the first costs no work, so a scroll frame that asks for
    // a row's number allocates nothing for it.
    let (mut app, m) = model_app();
    app.update(|| (m.visible_len(), m.remaining_len()));
    let ((), ops) = heap::count(|| {
        app.update(|| {
            m.visible_len();
            m.visible_at(7);
            m.is_selected(7);
            m.remaining_len();
        });
    });
    assert_eq!(ops, 0, "reads of the model");
}

/// The grouped entries at the sections' edges, as the twins port them: a header before each
/// section's first row, keyed apart from every row.
const GROUPED: [(usize, Entry); 12] = [
    (0, Entry::Header(TimeSection::Today)),
    (1, Entry::Row(1)),
    (9, Entry::Row(9)),
    (10, Entry::Header(TimeSection::EarlierToday)),
    (11, Entry::Row(10)),
    (85, Entry::Row(84)),
    (86, Entry::Header(TimeSection::Yesterday)),
    (87, Entry::Row(85)),
    (291, Entry::Row(289)),
    (292, Entry::Header(TimeSection::Older)),
    (293, Entry::Row(290)),
    (10_003, Entry::Row(10_000)),
];

#[test]
fn grouped_entries_put_each_header_first() {
    let (mut app, m) = model_app();
    app.update(|| {
        assert_eq!(m.grouped_len(), 10_004, "the rows and four headers");
        for (index, entry) in GROUPED {
            assert_eq!(m.grouped_at(index), Some(entry), "entry {index}");
        }
        assert_eq!(m.grouped_at(10_004), None, "past the end");
        let keys: std::collections::HashSet<u32> = (0..m.grouped_len())
            .filter_map(|i| m.grouped_at(i))
            .map(Entry::key)
            .collect();
        assert_eq!(keys.len(), 10_004, "every entry has its own key");
    });
}

#[test]
fn an_emptied_section_drops_its_header() {
    let (mut app, m) = model_app();
    app.update(|| {
        for id in 1..=9 {
            m.delete(id);
        }
        assert_eq!(m.grouped_len(), 9_991 + 3);
        assert_eq!(
            (m.grouped_at(0), m.grouped_at(1)),
            (
                Some(Entry::Header(TimeSection::EarlierToday)),
                Some(Entry::Row(10))
            )
        );
        m.restore(5);
        assert_eq!(
            (m.grouped_at(0), m.grouped_at(1), m.grouped_at(2)),
            (
                Some(Entry::Header(TimeSection::Today)),
                Some(Entry::Row(5)),
                Some(Entry::Header(TimeSection::EarlierToday))
            ),
            "Undo brings the header back"
        );
    });
}

#[test]
fn a_rows_place_follows_the_deletes() {
    let (mut app, m) = model_app();
    app.update(|| {
        assert_eq!(
            m.place_in_section(10),
            (true, false),
            "Earlier today's first"
        );
        assert_eq!(m.place_in_section(84), (false, true), "its last");
        assert_eq!(m.place_in_section(50), (false, false));
        m.delete(10);
        m.delete(84);
        assert_eq!(m.place_in_section(11), (true, false));
        assert_eq!(m.place_in_section(83), (false, true));
        m.delete(1);
        m.delete(2);
        assert_eq!(m.place_in_section(3), (true, false));
    });
}

#[test]
fn reading_grouped_entries_allocates_nothing() {
    let (mut app, m) = model_app();
    app.update(|| (m.grouped_len(), m.grouped_at(500)));
    let ((), ops) = heap::count(|| {
        app.update(|| {
            m.grouped_len();
            m.grouped_at(7);
            m.grouped_at(9_000);
            m.place_in_section(9);
        });
    });
    assert_eq!(ops, 0, "reads of the grouped entries");
}
