//! The store's methods on the app: each read needs a lock and stays in the text, each edit is
//! checked before it reaches the field, a composition marks its range, and a secret or a field
//! that allows no copy gives a text service nothing of its text.

use framebind_core::{ImeSelection, InputKind, PlatformRequest};

use super::super::methods::{
    MAX_TEXT_READ_UNITS, Selection, TS_AE_END, TextRead, client_point, composition_ended,
    composition_started, composition_updated, end, insert_at_selection, offset_at, query_insert,
    screen_rect, selection, set_selection, set_text, status, text, text_box,
};
use super::{Hop, TS_LF_READ, TS_LF_READWRITE, Typist, config, typist};
use crate::messages::ScreenPoint;
use crate::tsf_map::{StoreError, TextChange, TextRange};

const TS_IAS_QUERYONLY: u32 = 0x2;
const TS_DEFAULT_SELECTION: u32 = u32::MAX;
const BULLET: u16 = 0x2022;

/// The first field of `kind` holding `text`, focused, its work taken.
fn focused(kind: InputKind, text: &str) -> Typist {
    focused_with(config(kind), text)
}

fn focused_with(config: framebind_core::InputConfig, text: &str) -> Typist {
    let mut typist = typist(config, text);
    typist.focus_first();
    let _ = typist.work();
    typist
}

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

/// `GetText` of `ends` into a buffer of `room` units, under a read lock: what it read, and the
/// units.
fn read_text(
    typist: &mut Typist,
    ends: (i32, i32),
    room: usize,
) -> (Result<TextRead, StoreError>, Vec<u16>) {
    typist.locked(TS_LF_READ, |typist| {
        typist.call(|core, store| {
            let mut into = vec![0; room];
            let read = text(core, store, ends, &mut into);
            let copied = read.map_or(0, |read| read.copied);
            into.truncate(copied);
            ((read, into), false)
        })
    })
}

/// `SetText` of `new` over `ends`, under the lock held.
fn set(typist: &mut Typist, ends: (i32, i32), new: &str) -> Result<TextChange, StoreError> {
    let new = units(new);
    typist.call(|core, store| match set_text(core, store, ends, &new) {
        Ok((change, wanted)) => (Ok(change), wanted),
        Err(error) => (Err(error), false),
    })
}

/// [`set`] under a read-write lock.
fn write(typist: &mut Typist, ends: (i32, i32), new: &str) -> Result<TextChange, StoreError> {
    typist.locked(TS_LF_READWRITE, |typist| set(typist, ends, new))
}

#[test]
fn a_read_needs_a_lock() {
    let mut typist = focused(InputKind::Text, "hello");
    let refused = typist.call(|core, store| {
        let mut into = [0; 4];
        let refusals = [
            text(core, store, (0, 2), &mut into).err(),
            selection(core, store, 0, 1).err(),
            end(core, store).err(),
            text_box(core, store, (0, 1)).err(),
            offset_at(core, store, (1.0, 1.0)).err(),
        ];
        (refusals, false)
    });
    assert_eq!(refused, [Some(StoreError::NoLock); 5]);
}

#[test]
fn a_read_gives_the_range_and_where_it_stopped() {
    let mut typist = focused(InputKind::Text, "hello");
    let (read, got) = read_text(&mut typist, (1, 4), 16);
    assert_eq!(got, units("ell"));
    assert_eq!(read.map(|read| read.next), Ok(4));
    let (_, all) = read_text(&mut typist, (0, -1), 16);
    assert_eq!(all, units("hello"), "-1 is the text's end");
    let (_, cut) = read_text(&mut typist, (0, -1), 2);
    assert_eq!(cut, units("he"), "no more than the buffer holds");
}

#[test]
fn a_read_outside_the_text_is_refused() {
    let mut typist = focused(InputKind::Text, "hello");
    for ends in [(0, 6), (-1, 2), (3, 2), (6, -1)] {
        let (read, _) = read_text(&mut typist, ends, 16);
        assert_eq!(read, Err(StoreError::BadPosition), "{ends:?}");
    }
}

#[test]
fn a_read_stops_at_its_bound() {
    let long = "a".repeat(MAX_TEXT_READ_UNITS + 10);
    let mut typist = focused(InputKind::Text, &long);
    let (read, got) = read_text(&mut typist, (0, -1), MAX_TEXT_READ_UNITS + 10);
    assert_eq!(got.len(), MAX_TEXT_READ_UNITS);
    assert_eq!(read.map(|read| read.next), Ok(MAX_TEXT_READ_UNITS));
}

#[test]
fn a_read_with_no_buffer_covers_its_run() {
    let mut typist = focused(InputKind::Text, "hello");
    let (read, _) = read_text(&mut typist, (1, -1), 0);
    assert_eq!(read.map(|read| (read.copied, read.next)), Ok((0, 5)));
}

#[test]
fn a_field_that_allows_no_copy_reads_as_bullets() {
    let mut typist = focused_with(config(InputKind::Text).with_copy_allowed(false), "secret");
    let (_, got) = read_text(&mut typist, (0, -1), 16);
    assert_eq!(got, vec![BULLET; 6]);
    // A text service's own composing text it reads back.
    typist.locked(TS_LF_READWRITE, |typist| {
        let (ok, _) = typist.call(|core, store| {
            let started = composition_started(core, store, Some((6, 0)));
            (started, started.1)
        });
        assert!(ok);
        assert!(set(typist, (6, 6), "ka").is_ok());
    });
    let (_, got) = read_text(&mut typist, (4, -1), 16);
    assert_eq!(got, [BULLET, BULLET, u16::from(b'k'), u16::from(b'a')]);
    // Widened over the field's text, the composition shows no more of it.
    typist.locked(TS_LF_READWRITE, |typist| {
        typist.call(|core, store| ((), composition_updated(core, store, Some((0, 8)))));
    });
    let (_, got) = read_text(&mut typist, (0, -1), 16);
    assert_eq!(shown(&got), "......ka");
}

/// What a read gave, a bullet as a dot.
fn shown(units: &[u16]) -> String {
    String::from_utf16_lossy(units).replace('\u{2022}', ".")
}

/// `OnStartComposition` over `extent`, under a read-write lock; whether it is allowed.
fn compose_over(typist: &mut Typist, extent: (i32, i32)) -> bool {
    typist.locked(TS_LF_READWRITE, |typist| {
        typist.call(|core, store| {
            let started = composition_started(core, store, Some(extent));
            (started.0, started.1)
        })
    })
}

#[test]
fn a_composition_over_text_the_service_did_not_write_reads_as_bullets() {
    let mut typist = focused_with(config(InputKind::Text).with_copy_allowed(false), "secret");
    let read = |typist: &mut Typist| shown(&read_text(typist, (0, -1), 16).1);
    assert!(compose_over(&mut typist, (0, 6)));
    assert_eq!(read(&mut typist), "......", "it started over the text");
    assert!(write(&mut typist, (2, 4), "XY").is_ok());
    assert_eq!(read(&mut typist), "..XY..", "what it wrote alone");
    assert!(write(&mut typist, (4, 4), "Z").is_ok());
    assert_eq!(read(&mut typist), "..XYZ..");
    assert!(write(&mut typist, (0, 0), "a").is_ok());
    assert_eq!(read(&mut typist), "...XYZ..", "moved by an edit before it");
    typist.locked(TS_LF_READWRITE, |typist| {
        typist.call(|core, store| ((), composition_ended(core, store)));
    });
    assert!(compose_over(&mut typist, (0, 8)));
    assert_eq!(read(&mut typist), "........", "another composition");
    assert_eq!(typist.first_text(), "aseXYZet");
}

#[test]
fn an_edit_the_field_rounded_shows_none_of_its_text() {
    let text = "e\u{301}x";
    let mut typist = focused_with(config(InputKind::Text).with_copy_allowed(false), text);
    assert!(compose_over(&mut typist, (0, 3)));
    // Inside the first character: the field puts it before, so the place asked holds the "e".
    assert!(write(&mut typist, (1, 1), "k").is_ok());
    assert_eq!(typist.first_text(), "ke\u{301}x");
    let (_, got) = read_text(&mut typist, (0, -1), 16);
    assert_eq!(shown(&got), "....");
}

/// The second field ("other") with the focus, its work taken, in an app that moves the focus to
/// the first, a secret one holding "hunter2", once the second is as `when` says.
fn before_a_secret(when: Hop) -> Typist {
    let mut typist = typist(config(InputKind::Secret { revealed: false }), "hunter2");
    typist.focus_second();
    let _ = typist.work();
    let hop = typist.hop;
    typist.app(|| hop.set(Some(when)));
    typist
}

#[test]
fn an_edit_that_moves_the_focus_to_a_secret_tells_and_marks_nothing_of_it() {
    let mut typist = before_a_secret(|second| second.text().len() > 5);
    assert!(compose_over(&mut typist, (0, 5)));
    typist.locked(TS_LF_READWRITE, |typist| {
        assert_eq!(
            set(typist, (5, 5), "k"),
            Ok(TextChange {
                start: 5,
                old_end: 5,
                new_end: 5
            }),
            "no length of the secret"
        );
        // The same lock goes on.
        let (len, marked) = typist.call(|core, store| {
            let selection = core.app().ime_selection();
            let marked = selection.and_then(|(selection, _)| selection.composing);
            ((end(core, store), marked), false)
        });
        assert_eq!(len, Ok(0));
        assert_eq!(marked, None, "no composing range in the secret");
        assert_eq!(set(typist, (0, 0), "x"), Err(StoreError::ReadOnly));
    });
    assert_eq!(typist.second_text(), "otherk");
    assert_eq!(typist.first_text(), "hunter2");
}

#[test]
fn a_text_does_not_follow_the_focus_into_a_secret() {
    // The selection the edit sets first moves the focus, before its text is in.
    let mut typist = before_a_secret(|second| second.selection_utf16().0 == 0);
    assert!(write(&mut typist, (0, 0), "k").is_ok());
    assert_eq!(typist.first_text(), "hunter2");
    assert_eq!(typist.second_text(), "other");
}

#[test]
fn a_new_field_is_not_served_before_the_window_moved_the_focus() {
    let mut typist = typist(config(InputKind::Text), "abc");
    typist.focus_second();
    let _ = typist.work();
    typist.focus_first();
    // The text services still have the context of the field before.
    let (read, got) = read_text(&mut typist, (0, -1), 16);
    assert_eq!(read.map(|read| read.next), Ok(0));
    assert!(got.is_empty());
    assert_eq!(write(&mut typist, (0, 0), "x"), Err(StoreError::ReadOnly));
    let _ = typist.work();
    let (_, got) = read_text(&mut typist, (0, -1), 16);
    assert_eq!(got, units("abc"));
}

#[test]
fn a_secret_gives_no_text_and_takes_no_edit() {
    let mut typist = focused(InputKind::Secret { revealed: false }, "hunter2");
    let (read, got) = read_text(&mut typist, (0, -1), 16);
    assert_eq!(read.map(|read| read.next), Ok(0), "an empty text");
    assert!(got.is_empty());
    let len = typist.locked(TS_LF_READ, |typist| {
        typist.call(|core, store| (end(core, store), false))
    });
    assert_eq!(len, Ok(0));
    assert_eq!(write(&mut typist, (0, 0), "x"), Err(StoreError::ReadOnly));
    let boxed = typist.locked(TS_LF_READ, |typist| {
        typist.call(|core, store| (text_box(core, store, (0, 0)), false))
    });
    assert_eq!(
        boxed,
        Err(StoreError::NoLayout),
        "no place of a password leaves"
    );
    assert_eq!(typist.first_text(), "hunter2");
}

#[test]
fn a_secret_is_no_field_whatever_the_focus_says() {
    let mut typist = focused(InputKind::Secret { revealed: false }, "hunter2");
    // A request out of order points the store at a field while the secret has the focus.
    let start = PlatformRequest::StartInput {
        config: config(InputKind::Text),
        selection: ImeSelection::new(7, 7, None),
        len_utf16: 7,
        focus_moved: false,
    };
    assert!(typist.store().request(start).is_none());
    let (read, got) = read_text(&mut typist, (0, -1), 16);
    assert_eq!(read.map(|read| read.next), Ok(0));
    assert!(got.is_empty());
    assert_eq!(write(&mut typist, (0, 0), "x"), Err(StoreError::ReadOnly));
    assert_eq!(typist.first_text(), "hunter2");
}

#[test]
fn an_edit_reaches_the_field_and_says_what_it_took() {
    let mut typist = focused(InputKind::Text, "hello");
    let change = write(&mut typist, (5, 5), " world");
    assert_eq!(
        change,
        Ok(TextChange {
            start: 5,
            old_end: 5,
            new_end: 11
        })
    );
    assert_eq!(typist.first_text(), "hello world");
    assert_eq!(
        write(&mut typist, (0, 5), "HELLO").map(|c| c.new_end),
        Ok(5)
    );
    assert_eq!(typist.first_text(), "HELLO world");
}

#[test]
fn an_edit_needs_a_write_lock() {
    let mut typist = focused(InputKind::Text, "hello");
    let refused = typist.locked(TS_LF_READ, |typist| {
        typist.call(|core, store| (set_text(core, store, (0, 0), &units("x")).err(), false))
    });
    assert_eq!(refused, Some(StoreError::NoLock));
    let unlocked =
        typist.call(|core, store| (set_text(core, store, (0, 0), &units("x")).err(), false));
    assert_eq!(unlocked, Some(StoreError::NoLock));
    assert_eq!(typist.first_text(), "hello");
}

#[test]
fn a_read_only_field_takes_no_edit() {
    let mut typist = focused_with(config(InputKind::Text).with_read_only(true), "hello");
    assert_eq!(write(&mut typist, (0, 0), "x"), Err(StoreError::ReadOnly));
    assert_eq!(typist.first_text(), "hello");
}

#[test]
fn a_bad_edit_changes_nothing() {
    let mut typist = focused(InputKind::Text, "hello");
    assert_eq!(
        write(&mut typist, (2, 9), "x"),
        Err(StoreError::BadPosition)
    );
    let lone_surrogate = [0xD800];
    let refused = typist.locked(TS_LF_READWRITE, |typist| {
        typist.call(|core, store| (set_text(core, store, (0, 0), &lone_surrogate).err(), false))
    });
    assert_eq!(refused, Some(StoreError::BadArgument));
    assert_eq!(typist.first_text(), "hello");
}

#[test]
fn an_insertion_replaces_the_selection() {
    let mut typist = focused(InputKind::Text, "hello");
    let inserted = typist.locked(TS_LF_READWRITE, |typist| {
        typist.call(
            |core, store| match insert_at_selection(core, store, 0, &units("!")) {
                Ok((inserted, wanted)) => (Some(inserted.range), wanted),
                Err(_) => (None, false),
            },
        )
    });
    assert_eq!(inserted, Some(TextRange { start: 5, end: 6 }));
    assert_eq!(typist.first_text(), "hello!");
}

#[test]
fn a_query_insertion_changes_nothing() {
    let mut typist = focused(InputKind::Text, "hello");
    let buffer = typist.first.buffer;
    typist.app(|| buffer.update(|b| b.select(1, 3)));
    let asked = typist.locked(TS_LF_READ, |typist| {
        typist.call(|core, store| {
            let asked = insert_at_selection(core, store, TS_IAS_QUERYONLY, &[]);
            (
                asked.map(|(inserted, _)| {
                    let TextRange { start, end } = inserted.range;
                    ((start, end), inserted.change)
                }),
                false,
            )
        })
    });
    assert_eq!(asked, Ok(((1, 3), None)), "the selection");
    assert_eq!(typist.first_text(), "hello");
}

#[test]
fn the_one_selection_is_fetched() {
    let mut typist = focused(InputKind::Text, "hello");
    let buffer = typist.first.buffer;
    typist.app(|| buffer.update(|b| b.select(4, 1)));
    let fetched = typist.locked(TS_LF_READ, |typist| {
        typist.call(|core, store| {
            let one = selection(core, store, TS_DEFAULT_SELECTION, 1);
            let past = selection(core, store, 1, 1);
            ((one, past), false)
        })
    });
    assert_eq!(
        fetched.0,
        Ok(Some(Selection {
            range: TextRange { start: 1, end: 4 },
            active_end: TS_AE_END
        }))
    );
    assert_eq!(fetched.1, Ok(None), "one selection only");
}

#[test]
fn a_selection_set_moves_the_fields() {
    let mut typist = focused(InputKind::Text, "hello");
    let moved = typist.locked(TS_LF_READWRITE, |typist| {
        typist.call(|core, store| {
            let set = set_selection(core, store, 1, (1, 3), TS_AE_END);
            let now = selection(core, store, 0, 1);
            ((set.is_ok(), now), false)
        })
    });
    assert!(moved.0);
    assert_eq!(
        moved.1,
        Ok(Some(Selection {
            range: TextRange { start: 1, end: 3 },
            active_end: TS_AE_END
        }))
    );
}

#[test]
fn the_status_names_read_only_and_suggestions() {
    let status_of = |config| {
        let mut typist = focused_with(config, "x");
        typist.call(|core, store| (status(core, store), false))
    };
    let plain = status_of(config(InputKind::Text));
    assert_eq!((plain.dynamic, plain.fixed), (0x8 | 0x10, 0x8));
    let read_only = status_of(
        config(InputKind::Text)
            .with_read_only(true)
            .with_suggestions(false),
    );
    assert_eq!(read_only.dynamic, 0x1);
    let secret = status_of(config(InputKind::Secret { revealed: false }));
    assert_eq!(
        secret.dynamic, 0x1,
        "no field served: read-only, no suggestions"
    );
}

#[test]
fn a_composition_marks_and_replaces_its_range() {
    let mut typist = focused(InputKind::Text, "ab");
    typist.locked(TS_LF_READWRITE, |typist| {
        let (ok, _) = typist.call(|core, store| {
            let started = composition_started(core, store, Some((2, 0)));
            (started, started.1)
        });
        assert!(ok);
        assert_eq!(
            set(typist, (2, 2), "k"),
            Ok(TextChange {
                start: 2,
                old_end: 2,
                new_end: 3
            })
        );
        let composing = typist.call(|core, _| {
            (
                core.app().ime_selection().and_then(|(s, _)| s.composing),
                false,
            )
        });
        assert_eq!(composing, Some((2, 3)), "the field marks what is composed");
        typist.call(|core, store| ((), composition_updated(core, store, Some((2, 1)))));
        assert_eq!(
            set(typist, (2, 3), "\u{6F22}"),
            Ok(TextChange {
                start: 2,
                old_end: 3,
                new_end: 3
            })
        );
        typist.call(|core, store| ((), composition_ended(core, store)));
        let composing = typist.call(|core, _| {
            (
                core.app().ime_selection().and_then(|(s, _)| s.composing),
                false,
            )
        });
        assert_eq!(composing, None, "the composed text stays");
    });
    assert_eq!(typist.first_text(), "ab\u{6F22}");
}

#[test]
fn a_composition_the_field_cannot_hold_is_refused() {
    let mut typist = focused(InputKind::Text, "ab");
    let outside = typist.locked(TS_LF_READWRITE, |typist| {
        typist.call(|core, store| (composition_started(core, store, Some((2, 5))).0, false))
    });
    assert!(!outside, "past the text");
    let unread = typist.locked(TS_LF_READWRITE, |typist| {
        typist.call(|core, store| (composition_started(core, store, None).0, false))
    });
    assert!(!unread, "a range that could not be read");
    let mut read_only = focused_with(config(InputKind::Text).with_read_only(true), "ab");
    let refused = read_only.locked(TS_LF_READWRITE, |typist| {
        typist.call(|core, store| (composition_started(core, store, Some((0, 1))).0, false))
    });
    assert!(!refused, "a read-only field");
}

#[test]
fn the_text_has_a_box_once_laid_out() {
    let mut typist = focused(InputKind::Text, "hello");
    let boxed = typist.locked(TS_LF_READ, |typist| {
        typist.call(|core, store| {
            let caret = text_box(core, store, (5, 5));
            let word = text_box(core, store, (0, 5));
            let past = text_box(core, store, (0, 9));
            ((caret, word, past), false)
        })
    });
    assert!(boxed.0.is_ok(), "a caret has a box");
    assert!(
        boxed
            .1
            .is_ok_and(|[_, _, width, height]| width > 0.0 && height > 0.0)
    );
    assert_eq!(boxed.2, Err(StoreError::BadPosition));
    let at = typist.locked(TS_LF_READ, |typist| {
        typist.call(|core, store| (offset_at(core, store, (0.0, 5.0)), false))
    });
    assert_eq!(at, Ok(0), "left of the text is its start");
}

#[test]
fn a_box_goes_on_the_screen_and_a_point_comes_off_it() {
    let corner = ScreenPoint {
        x_px: 100,
        y_px: -50,
    };
    assert_eq!(
        screen_rect([10.4, 20.6, 5.0, 8.0], corner),
        [110, -29, 115, -21]
    );
    let odd = screen_rect([0.0, f32::NAN, f32::INFINITY, 0.0], corner);
    assert_eq!(odd, [100, -50, i32::MAX, -50], "saturated, and a NaN is 0");
    let point = ScreenPoint {
        x_px: 130,
        y_px: -40,
    };
    assert_eq!(client_point(point, corner), (30.0, 10.0));
}

#[test]
fn an_insertion_is_queried_inside_the_text() {
    let mut typist = focused(InputKind::Text, "hello");
    let asked = typist.call(|core, store| {
        let inside = query_insert(core, store, (1, 3));
        let outside = query_insert(core, store, (1, 9));
        ((inside, outside), false)
    });
    assert_eq!(
        asked.0,
        Ok(TextRange { start: 1, end: 3 }),
        "no lock is needed"
    );
    assert_eq!(asked.1, Err(StoreError::BadArgument), "E_INVALIDARG");
}

#[test]
fn a_read_inside_a_surrogate_pair_gives_its_half() {
    let text = "a\u{1F600}Z\u{1F600}";
    let all = units(text);
    for copy in [true, false] {
        let mut typist = focused_with(config(InputKind::Text).with_copy_allowed(copy), text);
        for start in 0..all.len() {
            for end in start + 1..=all.len() {
                for room in [1, 2, 3, 16] {
                    let stop = end.min(start + room);
                    let ends = [start, end].map(|at| i32::try_from(at).expect("small"));
                    let (read, got) = read_text(&mut typist, (ends[0], ends[1]), room);
                    let want = if copy {
                        all[start..stop].to_vec()
                    } else {
                        vec![BULLET; stop - start]
                    };
                    assert_eq!(got, want, "{start}..{end}, room {room}, copy {copy}");
                    assert_eq!(read.map(|read| read.next), Ok(stop), "it gets on");
                }
            }
        }
    }
}

#[test]
fn a_read_from_inside_a_pair_keeps_what_the_service_wrote_in_its_place() {
    let no_copy = config(InputKind::Text).with_copy_allowed(false);
    let mut typist = focused_with(no_copy, "\u{1F600}Z");
    assert!(compose_over(&mut typist, (3, 0)));
    assert!(write(&mut typist, (3, 3), "ka").is_ok());
    let (_, got) = read_text(&mut typist, (1, 5), 16);
    assert_eq!(shown(&got), "..ka", "not the user's Z");
    let (_, got) = read_text(&mut typist, (0, 1), 16);
    assert_eq!(shown(&got), ".", "an end inside the pair");
}

#[test]
fn a_field_that_allows_no_copy_tells_no_width_of_a_part() {
    let places = |copy| {
        let mut typist = focused_with(config(InputKind::Text).with_copy_allowed(copy), "wide i");
        typist.draw();
        typist.locked(TS_LF_READ, |typist| {
            typist.call(|core, store| {
                let boxes: Vec<_> = [(0, 1), (0, 6), (5, 6), (2, 2)]
                    .map(|ends| text_box(core, store, ends).expect("a box"))
                    .to_vec();
                let at: Vec<_> = [0.0, 20.0, 300.0]
                    .map(|x| offset_at(core, store, (x, 5.0)).expect("a place"))
                    .to_vec();
                assert_eq!(
                    text_box(core, store, (0, 9)),
                    Err(StoreError::BadPosition),
                    "still checked"
                );
                ((boxes, at), false)
            })
        })
    };
    let (boxes, at) = places(false);
    assert!(boxes.iter().all(|one| *one == boxes[0]), "one box for all");
    assert!(boxes[0][2] > 0.0, "the whole text's");
    assert_eq!(at, [6; 3], "the selection's end for every point");
    let (boxes, at) = places(true);
    assert_ne!(boxes[0], boxes[1], "an ordinary field tells each");
    assert_ne!(at[0], at[2]);
}

#[test]
fn an_edit_goes_on_when_the_focus_went_away_and_came_back() {
    let mut typist = before_a_secret(|second| second.selection_utf16().0 == 0);
    let comes_back = typist.comes_back;
    typist.app(|| comes_back.set(true));
    assert_eq!(
        write(&mut typist, (0, 0), "k").map(|change| change.new_end),
        Ok(1)
    );
    assert_eq!(typist.second_text(), "kother", "the field it was for");
    assert_eq!(typist.first_text(), "hunter2");
}

#[test]
fn an_edit_that_makes_its_field_a_secret_tells_nothing_more_of_it() {
    let mut typist = typist(config(InputKind::Text), "abc");
    typist.focus_second();
    let _ = typist.work();
    let hides = typist.hides;
    typist.app(|| hides.set(Some(|second| second.text().len() > 5)));
    assert!(compose_over(&mut typist, (0, 5)));
    typist.locked(TS_LF_READWRITE, |typist| {
        assert_eq!(set(typist, (5, 5), "k").map(|change| change.new_end), Ok(5));
        let (len, marked) = typist.call(|core, store| {
            let selection = core.app().ime_selection();
            let marked = selection.and_then(|(selection, _)| selection.composing);
            ((end(core, store), marked), false)
        });
        assert_eq!((len, marked), (Ok(0), None));
    });
    let (_, got) = read_text(&mut typist, (0, -1), 16);
    assert!(got.is_empty());
    assert_eq!(typist.second_text(), "otherk");
}
