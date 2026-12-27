use super::*;

const THUMB_MEDIUM: &str = "\u{1F44D}\u{1F3FD}";
const FAMILY: &str = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";

/// What a keyboard sees: the text, the selection and the composing range, in UTF-16.
fn state(b: &EditBuffer) -> (&str, (usize, usize), Option<(usize, usize)>) {
    (b.text(), b.selection_utf16(), b.composing_utf16())
}

// Plain typing and composition.

#[test]
fn gboard_word_typing() {
    let mut b = EditBuffer::new("");
    b.set_composing_text("h", 1);
    assert_eq!(state(&b), ("h", (1, 1), Some((0, 1))));
    b.set_composing_text("he", 1);
    b.set_composing_text("hel", 1);
    assert_eq!(state(&b), ("hel", (3, 3), Some((0, 3))));
    b.commit_text("hello ", 1);
    assert_eq!(state(&b), ("hello ", (6, 6), None));
}

#[test]
fn autocorrect_replaces_composition() {
    let mut b = EditBuffer::new("I said ");
    b.set_composing_text("teh", 1);
    assert_eq!(state(&b), ("I said teh", (10, 10), Some((7, 10))));
    b.commit_text("the", 1);
    assert_eq!(state(&b), ("I said the", (10, 10), None));
}

#[test]
fn set_composing_region_on_existing_word() {
    let mut b = EditBuffer::new("hello world");
    b.set_composing_region_utf16(6, 11);
    assert_eq!(state(&b), ("hello world", (11, 11), Some((6, 11))));
    b.set_composing_text("earth", 1);
    assert_eq!(state(&b), ("hello earth", (11, 11), Some((6, 11))));
    // Reversed ends are swapped.
    b.set_composing_region_utf16(5, 0);
    assert_eq!(b.composing_utf16(), Some((0, 5)));
    // Equal ends end the composition.
    b.set_composing_region_utf16(3, 3);
    assert_eq!(b.composing_utf16(), None);
}

#[test]
fn new_cursor_position_rules() {
    // "X" replaces the caret at 5 in "helloworld": it spans 5..6 in the new text of 11 units.
    // AOSP: positive n puts the caret at end + n - 1, otherwise at start + n, clamped.
    let cases: [(i32, usize); 9] = [
        (0, 5),
        (1, 6),
        (2, 7),
        (5, 10),
        (-1, 4),
        (-5, 0),
        (-100, 0),
        (i32::MAX, 11),
        (i32::MIN, 0),
    ];
    for (n, caret) in cases {
        let mut b = EditBuffer::new("helloworld");
        b.set_caret(5);
        b.commit_text("X", n);
        assert_eq!(
            state(&b),
            ("helloXworld", (caret, caret), None),
            "commit n = {n}"
        );

        let mut b = EditBuffer::new("helloworld");
        b.set_caret(5);
        b.set_composing_text("X", n);
        assert_eq!(
            state(&b),
            ("helloXworld", (caret, caret), Some((5, 6))),
            "compose n = {n}"
        );
    }
    // Measured in UTF-16 against the new text: 👍 is two units.
    let mut b = EditBuffer::new("ab");
    b.set_caret(1);
    b.commit_text("\u{1F44D}", 2);
    assert_eq!(state(&b), ("a\u{1F44D}b", (4, 4), None));
}

#[test]
fn empty_composing_text_ends_composition() {
    let mut b = EditBuffer::new("say ");
    b.set_composing_text("ab", 1);
    assert_eq!(b.composing_utf16(), Some((4, 6)));
    b.set_composing_text("", 1);
    assert_eq!(state(&b), ("say ", (4, 4), None));

    let mut b = EditBuffer::new("hello");
    b.set_composing_region_utf16(0, 5);
    b.finish_composing();
    assert_eq!(state(&b), ("hello", (5, 5), None));
}

// Deleting around the caret.

#[test]
fn delete_surrounding_skips_selection_and_composition() {
    let mut b = EditBuffer::new("abcdefgh");
    b.set_composing_region_utf16(2, 4);
    b.set_selection_utf16(5, 6);
    // Deletes one unit before the composing start ("b") and one after the selection end ("g").
    b.delete_surrounding_utf16(1, 1);
    assert_eq!(state(&b), ("acdefh", (4, 5), Some((1, 3))));
    assert_eq!(b.selected_text(), "f");

    let mut b = EditBuffer::new("abcdefgh");
    b.set_composing_region_utf16(2, 4);
    b.set_selection_utf16(5, 6);
    b.delete_surrounding_code_points(1, 1);
    assert_eq!(state(&b), ("acdefh", (4, 5), Some((1, 3))));

    // Code points, not units: one code point before the caret is the whole 👍.
    let mut b = EditBuffer::new("a\u{1F44D}b");
    b.set_caret(5);
    b.delete_surrounding_code_points(1, 0);
    assert_eq!(state(&b), ("ab", (1, 1), None));
}

#[test]
fn backspace_after_emoji_sequences() {
    let text = format!("a{THUMB_MEDIUM}");
    for before in [2, 1] {
        let mut b = EditBuffer::new(&text);
        b.delete_surrounding_utf16(before, 0);
        // The skin tone is a surrogate pair; one unit rounds out to the whole pair.
        assert_eq!(b.text(), "a\u{1F44D}", "before = {before}");
        assert!(b.text().is_char_boundary(b.focus()));
        assert_eq!(b.selection(), 5..5);
    }

    let mut b = EditBuffer::new(&text);
    b.backspace();
    assert_eq!(state(&b), ("a", (1, 1), None));

    let mut b = EditBuffer::new(&format!("x{FAMILY}"));
    b.backspace();
    assert_eq!(state(&b), ("x", (1, 1), None));

    let mut b = EditBuffer::new(&format!("{FAMILY}x"));
    b.set_caret(0);
    b.delete_forward();
    assert_eq!(state(&b), ("x", (0, 0), None));

    // Nothing before the caret: nothing happens.
    let mut b = EditBuffer::new("ab");
    b.set_caret(0);
    b.backspace();
    assert_eq!(state(&b), ("ab", (0, 0), None));
    // A selection is deleted whole.
    b.select(0, 1);
    b.delete_forward();
    assert_eq!(state(&b), ("b", (0, 0), None));
}

// Scripts and length.

#[test]
fn pinyin_composition_commit() {
    let mut b = EditBuffer::new("");
    b.set_composing_text("ni", 1);
    assert_eq!(state(&b), ("ni", (2, 2), Some((0, 2))));
    b.set_composing_text("nihao", 1);
    assert_eq!(state(&b), ("nihao", (5, 5), Some((0, 5))));
    b.commit_text("你好", 1);
    assert_eq!(state(&b), ("你好", (2, 2), None));
    assert_eq!(b.selection(), 6..6);
}

#[test]
fn max_len_truncates_on_a_grapheme() {
    let input = format!("ab{THUMB_MEDIUM}");
    let mut b = EditBuffer::new("").with_max_len(5);
    b.insert(&input);
    assert_eq!(state(&b), ("ab", (2, 2), None));

    let mut b = EditBuffer::new("").with_max_len(5);
    b.commit_text(&input, 1);
    assert_eq!(state(&b), ("ab", (2, 2), None));

    let mut b = EditBuffer::new("").with_max_len(5);
    b.set_composing_text(&input, 1);
    assert_eq!(state(&b), ("ab", (2, 2), Some((0, 2))));

    // A replaced selection makes room.
    let mut b = EditBuffer::new("abcde").with_max_len(5);
    b.insert("x");
    assert_eq!(b.text(), "abcde");
    b.select(1, 4);
    b.insert("xyzw");
    assert_eq!(state(&b), ("axyze", (4, 4), None));

    // A shorter limit cuts existing text on a grapheme too.
    let b = EditBuffer::new(&input).with_max_len(9);
    assert_eq!(state(&b), ("ab", (2, 2), None));
    assert_eq!(EditBuffer::new("").text().len(), 0);
    assert_eq!(DEFAULT_MAX_LEN_BYTES, 1 << 20);
}

// Offsets and selection.

#[test]
fn ime_calls_with_stale_offsets_clamp() {
    let mut b = EditBuffer::new("hello");
    b.set_selection_utf16(99, 2);
    assert_eq!(state(&b), ("hello", (5, 5), None));
    b.set_selection_utf16(1, 99);
    assert_eq!(b.selection_utf16(), (5, 5));
    b.set_composing_region_utf16(1, 999);
    assert_eq!(b.composing_utf16(), Some((1, 5)));
    b.set_composing_region_utf16(999, 998);
    assert_eq!(b.composing_utf16(), None);

    let mut b = EditBuffer::new("hello world");
    b.set_selection_utf16(4, 7);
    b.delete_surrounding_utf16(1000, 1000);
    assert_eq!(state(&b), ("o w", (0, 3), None));
    b.delete_surrounding_code_points(1000, 1000);
    assert_eq!(state(&b), ("o w", (0, 3), None));

    // 👍 is units 1..3; an offset of 2 sits inside it and rounds down to 1.
    let mut b = EditBuffer::new("a\u{1F44D}b");
    b.set_selection_utf16(2, 2);
    assert_eq!(b.selection_utf16(), (1, 1));
    b.set_composing_region_utf16(2, 4);
    assert_eq!(b.composing_utf16(), Some((1, 4)));
    assert!(
        b.text()
            .is_char_boundary(b.composing().expect("composing").start)
    );
    b.set_selection_utf16(4, 2);
    assert_eq!((b.anchor(), b.focus()), (6, 1));
    assert_eq!(b.selection_utf16(), (1, 4));
    assert_eq!(b.len_utf16(), 4);

    // A caret never lands inside a grapheme: between 👍 and its skin tone rounds down.
    let mut b = EditBuffer::new(THUMB_MEDIUM);
    b.set_selection_utf16(2, 2);
    assert_eq!(b.selection_utf16(), (0, 0));
    b.commit_text("x", 0);
    assert_eq!(b.text(), format!("x{THUMB_MEDIUM}"));
}

#[test]
fn utf16_maps_round_trip() {
    let text = format!("aé€\u{1F44D}{FAMILY}你\u{10FFFF}z");
    let mut units = 0;
    for (byte, c) in text.char_indices().chain([(text.len(), ' ')]) {
        assert_eq!(byte_to16(&text, byte), units, "byte {byte}");
        assert_eq!(from16(&text, units), byte, "unit {units}");
        units += c.len_utf16();
    }
    // Inside a surrogate pair rounds down; past the end clamps.
    let thumb = text.find('\u{1F44D}').expect("thumb");
    assert_eq!(from16(&text, byte_to16(&text, thumb) + 1), thumb);
    assert_eq!(from16(&text, 10_000), text.len());
    assert_eq!(byte_to16(&text, text.len()), text.encode_utf16().count());
}

#[test]
fn word_motions_and_select_word() {
    let text = "hello,  big world";
    let mut b = EditBuffer::new(text);
    b.set_caret(0);
    let mut stops = Vec::new();
    for _ in 0..5 {
        b.move_caret(CaretMotion::WordRight, false);
        stops.push(b.focus());
    }
    // Punctuation is skipped like whitespace, as Android's `WordIterator` does on Ctrl+arrow.
    assert_eq!(stops, [5, 11, 17, 17, 17]);

    let mut stops = Vec::new();
    for _ in 0..5 {
        b.move_caret(CaretMotion::WordLeft, false);
        stops.push(b.focus());
    }
    assert_eq!(stops, [12, 8, 0, 0, 0]);

    // From inside a word, a word motion goes to that word's edge.
    b.set_caret(9);
    b.move_caret(CaretMotion::WordLeft, false);
    assert_eq!(b.focus(), 8);
    b.set_caret(9);
    b.move_caret(CaretMotion::WordRight, true);
    assert_eq!((b.anchor(), b.focus()), (9, 11));
    assert_eq!(b.selected_text(), "ig");

    // Left and Right collapse a selection, and step one grapheme otherwise.
    b.move_caret(CaretMotion::Left, false);
    assert_eq!(b.selection(), 9..9);
    b.select(9, 11);
    b.move_caret(CaretMotion::Right, false);
    assert_eq!(b.selection(), 11..11);
    b.move_caret(CaretMotion::Right, true);
    assert_eq!((b.anchor(), b.focus()), (11, 12));
    b.move_caret(CaretMotion::Start, true);
    assert_eq!(b.selection(), 0..11);
    b.move_caret(CaretMotion::End, false);
    assert_eq!(b.selection(), 17..17);

    // With no word to go to, a word motion runs to the edge of the text.
    let mut b = EditBuffer::new("a -- !!");
    b.set_caret(1);
    b.move_caret(CaretMotion::WordRight, false);
    assert_eq!(b.focus(), 7);
    b.set_caret(3);
    b.move_caret(CaretMotion::WordLeft, false);
    assert_eq!(b.focus(), 0);

    let mut b = EditBuffer::new(&format!("x{FAMILY}y"));
    b.set_caret(1);
    b.move_caret(CaretMotion::Right, false);
    assert_eq!(b.focus(), 1 + FAMILY.len());
    b.move_caret(CaretMotion::Left, false);
    assert_eq!(b.focus(), 1);

    let mut b = EditBuffer::new(text);
    for (at, word) in [
        (0, "hello"),
        (2, "hello"),
        // Right after a word (here before its ",") selects that word.
        (5, "hello"),
        (11, "big"),
        (17, "world"),
        // Whitespace and punctuation away from any word select one grapheme.
        (6, " "),
        (7, " "),
        (9, "big"),
    ] {
        b.select_word_at(at);
        assert_eq!(b.selected_text(), word, "at {at}");
    }
    for (text, at, range) in [
        ("hello world", 5, 0..5),
        ("hello,", 5, 0..5),
        ("hello,", 6, 0..5),
        ("hello  ", 6, 6..7),
        ("(x)", 0, 0..1),
        ("x (y", 2, 2..3),
    ] {
        let mut b = EditBuffer::new(text);
        b.select_word_at(at);
        assert_eq!(b.selection(), range, "{text:?} at {at}");
    }
    let mut b = EditBuffer::new("");
    b.select_word_at(0);
    assert_eq!(b.selection(), 0..0);
}

#[test]
fn select_all_then_insert_replaces() {
    let mut b = EditBuffer::new("hello");
    b.select_all();
    assert_eq!(b.selection(), 0..5);
    assert_eq!(b.selected_text(), "hello");
    b.insert("bye");
    assert_eq!(state(&b), ("bye", (3, 3), None));

    let mut b = EditBuffer::new("abc");
    b.select(0, 2);
    assert_eq!(*b.cut(), "ab");
    assert_eq!(state(&b), ("c", (0, 0), None));
    assert_eq!(*b.cut(), "");

    // An editing command ends the composition first.
    let mut b = EditBuffer::new("ab");
    b.set_composing_region_utf16(0, 2);
    b.insert("c");
    assert_eq!(state(&b), ("abc", (3, 3), None));

    let mut b = EditBuffer::new("ab");
    b.set_text("new text");
    assert_eq!(state(&b), ("new text", (8, 8), None));
}

#[test]
fn revision_bumps_only_on_text_change() {
    let mut b = EditBuffer::new("hello");
    let r0 = b.revision();
    b.set_caret(1);
    b.select_all();
    b.set_selection_utf16(1, 2);
    b.set_composing_region_utf16(0, 5);
    b.finish_composing();
    b.move_caret(CaretMotion::WordRight, true);
    b.select_word_at(0);
    b.set_caret(0);
    b.backspace();
    b.delete_surrounding_utf16(0, 0);
    b.cut();
    assert_eq!(b.revision(), r0);

    // Each text change gives a new, larger revision.
    let mut last = r0;
    let mut changed = |b: &EditBuffer| {
        assert!(b.revision() > last, "{} after {last}", b.revision());
        last = b.revision();
    };
    b.insert("x");
    changed(&b);
    b.backspace();
    changed(&b);
    b.commit_text("y", 1);
    changed(&b);
    b.delete_surrounding_utf16(1, 0);
    changed(&b);
    b.set_text("other");
    changed(&b);
}

#[test]
fn revisions_are_unique_across_buffers() {
    let a = EditBuffer::new("same");
    let b = EditBuffer::new("same");
    assert_ne!(a.revision(), b.revision(), "two new buffers");
    // A clone keeps the revision while its text is the same, then they part.
    let mut c = a.clone();
    assert_eq!(c.revision(), a.revision());
    let mut a = a;
    a.insert("x");
    c.insert("y");
    assert_ne!(a.revision(), c.revision());
}

// Secrets.

#[test]
fn secret_queries_return_bullets() {
    let mut b = EditBuffer::new_secret();
    assert!(b.is_secret());
    assert!(!EditBuffer::new("").is_secret());
    b.insert("p\u{1F44D}");
    assert_eq!(b.text_before_utf16(10), "•••");
    assert_eq!(b.text_before_utf16(2), "••");
    assert_eq!(b.text_after_utf16(10), "");
    b.set_caret(0);
    assert_eq!(b.text_after_utf16(10), "•••");
    b.select_all();
    assert_eq!(b.selected_text_for_ime(), "•••");
    // Copy while revealed takes the real text.
    assert_eq!(b.selected_text(), "p\u{1F44D}");

    // A plain buffer hands back the real text, never half a surrogate pair.
    let mut b = EditBuffer::new("ab\u{1F44D}cd");
    b.set_selection_utf16(4, 5);
    assert_eq!(b.text_before_utf16(10), "ab\u{1F44D}");
    assert_eq!(b.text_before_utf16(3), "b\u{1F44D}");
    assert_eq!(b.text_before_utf16(2), "\u{1F44D}");
    assert_eq!(b.text_before_utf16(1), "");
    assert_eq!(b.text_after_utf16(10), "d");
    assert_eq!(b.selected_text_for_ime(), "c");
}

/// What `make_secret` keeps: everything but the flag and the place of the bytes.
#[test]
fn make_secret_moves_the_text_and_sets_the_flag() {
    let mut b = EditBuffer::new("hunter2");
    b.select(1, 4);
    b.set_composing_region_utf16(0, 2);
    let (text, selection, composing) = (b.text().to_owned(), b.selection(), b.composing());
    let (revision, place) = (b.revision(), b.text().as_ptr());
    assert!(!b.is_secret());

    b.make_secret();
    assert!(b.is_secret());
    assert_eq!(b.text(), text);
    assert_eq!((b.selection(), b.composing()), (selection, composing));
    assert_eq!(b.revision(), revision, "the text did not change");
    assert_ne!(b.text().as_ptr(), place, "a new `String` holds it");
    assert_eq!(format!("{b:?}"), "EditBuffer { secret: true, .. }");
    // It is a secret now: the keyboard sees bullets.
    assert_eq!(b.selected_text_for_ime(), "•••");
    b.insert("!");
    assert_eq!(b.text(), "h!er2");
}

#[test]
fn make_secret_on_a_secret_buffer_does_nothing() {
    let mut b = EditBuffer::new_secret();
    b.insert("hunter2");
    let (revision, place, wiped) = (b.revision(), b.text().as_ptr(), made_secret_wipes());
    b.make_secret();
    assert!(b.is_secret());
    assert_eq!(b.text(), "hunter2");
    assert_eq!(b.revision(), revision);
    assert_eq!(b.text().as_ptr(), place, "the same `String`");
    assert_eq!(made_secret_wipes(), wiped, "nothing wiped");
}

#[test]
fn make_secret_wipes_the_old_text() {
    let mut b = EditBuffer::new("hunter2");
    let wiped = made_secret_wipes();
    b.make_secret();
    assert_eq!(made_secret_wipes() - wiped, 1);
    b.make_secret();
    assert_eq!(
        made_secret_wipes() - wiped,
        1,
        "a second call wipes nothing"
    );
}

#[test]
fn debug_prints_no_text_and_no_position() {
    // A secret buffer prints only that it is one: not even its length.
    let mut b = EditBuffer::new_secret();
    b.insert("hunter2");
    b.set_composing_region_utf16(0, 3);
    assert_eq!(format!("{b:?}"), "EditBuffer { secret: true, .. }");

    // A plain buffer cannot know whether its field is a secret one: no length either.
    let mut b = EditBuffer::new("plain words");
    b.select(2, 7);
    b.set_composing_region_utf16(1, 4);
    assert_eq!(format!("{b:?}"), "EditBuffer { secret: false, .. }");
}

#[test]
fn secret_grows_by_doubling() {
    let mut b = EditBuffer::new_secret();
    let mut capacity = b.text.capacity();
    for i in 0..100 {
        b.insert("a");
        let now = b.text.capacity();
        if now != capacity {
            assert!(now >= 2 * capacity, "grew from {capacity} to {now} at {i}");
            capacity = now;
        }
    }
    assert_eq!(b.text(), "a".repeat(100));
    b.select(10, 20);
    b.backspace();
    b.set_caret(5);
    b.insert("xyz");
    assert_eq!(b.text(), format!("aaaaaxyz{}", "a".repeat(85)));
    b.set_text("short");
    assert_eq!(b.text(), "short");
}

#[test]
fn masked_maps_by_grapheme() {
    let mut b = EditBuffer::new_secret();
    let text = format!("a{THUMB_MEDIUM}b");
    b.insert(&text);
    assert_eq!(b.masked(), "•••");
    let bullet = '•'.len_utf8();
    for (byte, masked) in [(0, 0), (1, bullet), (9, 2 * bullet), (10, 3 * bullet)] {
        assert_eq!(b.masked_of_byte(byte), masked, "byte {byte}");
        assert_eq!(b.byte_of_masked(masked), byte, "masked {masked}");
    }
    // Inside a grapheme or a bullet rounds down; past the end clamps.
    assert_eq!(b.masked_of_byte(5), bullet);
    assert_eq!(b.byte_of_masked(bullet + 1), 1);
    assert_eq!(b.byte_of_masked(100), 10);
    assert_eq!(EditBuffer::new_secret().masked(), "");
}

#[test]
fn graphemes_and_word_starts_follow_the_motions() {
    let text = format!("a{THUMB_MEDIUM}b\r\nc");
    let b = EditBuffer::new(&text);
    let graphemes: Vec<(usize, &str)> = b.grapheme_indices().collect();
    assert_eq!(
        graphemes,
        [
            (0, "a"),
            (1, THUMB_MEDIUM),
            (9, "b"),
            (10, "\r\n"),
            (12, "c")
        ]
    );
    // One grapheme per bullet, so the two count alike.
    assert_eq!(graphemes.len(), b.masked().chars().count());

    // Where WordLeft stops, from the end back.
    let text = "hello,  big world";
    let mut b = EditBuffer::new(text);
    let starts: Vec<usize> = b.word_starts().collect();
    assert_eq!(starts, [0, 8, 12]);
    let mut stops = Vec::new();
    loop {
        b.move_caret(CaretMotion::WordLeft, false);
        stops.push(b.focus());
        if b.focus() == 0 {
            break;
        }
    }
    stops.reverse();
    assert_eq!(stops, starts);
    assert_eq!(EditBuffer::new("-- !!").word_starts().count(), 0);
}

// T2: grapheme steps near the end of a long text.

/// A text of about `bytes` bytes mixing ASCII, Japanese, combining marks and emoji.
fn long_text(bytes: usize) -> String {
    let piece = format!("Note 日本語 e\u{301} {THUMB_MEDIUM} {FAMILY} \u{1F1E9}\u{1F1EA}.\n");
    piece.repeat(bytes / piece.len() + 1)
}

/// Prints how long the grapheme-stepping calls take at the end of a 1 MiB text (run with
/// `--ignored --nocapture`; there is no timed assertion). Recorded in the task report.
#[test]
#[ignore = "a timing printout, not a check"]
fn grapheme_steps_at_the_end_of_a_long_text() {
    let text = long_text(DEFAULT_MAX_LEN_BYTES - 64);
    let mut b = EditBuffer::new(&text);
    let end = b.text().len();
    let time = |label: &str, f: &mut dyn FnMut()| {
        let start = std::time::Instant::now();
        for _ in 0..10 {
            f();
        }
        println!("{label}: {:?}", start.elapsed() / 10);
    };
    time("set_caret near the end", &mut || {
        b.clone().set_caret(end - 3)
    });
    time("Left at the end", &mut || {
        b.clone().move_caret(CaretMotion::Left, false)
    });
    time("backspace at the end", &mut || b.clone().backspace());
    time("insert at the end", &mut || b.clone().insert("x"));
    time("masked", &mut || {
        let _ = b.masked();
    });
    b.set_caret(end);
}

/// Every grapheme step at the end of a 1 MiB text hands the cursor a few windows of it, not
/// the text (T2: a scan from the start took 200 ms there). Counted, not timed.
#[test]
fn grapheme_steps_at_the_end_of_a_long_text_read_little_of_it() {
    let text = long_text(DEFAULT_MAX_LEN_BYTES - 64);
    let b = EditBuffer::new(&text);
    let end = b.text().len();
    let walked = |f: &mut dyn FnMut()| {
        WALKED.with(|w| w.set(0));
        f();
        WALKED.with(std::cell::Cell::get)
    };
    let steps: [(&str, &mut dyn FnMut()); 6] = [
        ("set_caret", &mut || b.clone().set_caret(end - 3)),
        ("Left", &mut || {
            b.clone().move_caret(CaretMotion::Left, false)
        }),
        ("Right", &mut || {
            let mut c = b.clone();
            c.set_caret(end - 30);
            c.move_caret(CaretMotion::Right, false);
        }),
        ("backspace", &mut || b.clone().backspace()),
        ("insert", &mut || b.clone().insert("x")),
        ("floor", &mut || {
            floor_grapheme(&text, end - 5);
        }),
    ];
    for (label, step) in steps {
        let bytes = walked(step);
        // Some steps take no grapheme step at all; none reads more than a few windows.
        assert!(bytes <= 2048, "{label}: {bytes} bytes");
    }
    // The steps do run through the cursor (the count is not of nothing).
    assert!(walked(&mut || b.clone().move_caret(CaretMotion::Left, false)) > 0);
}

/// The grapheme helpers find the same boundaries as a scan from the start of the text, at
/// every byte (char boundaries or not) and past the end.
#[test]
fn grapheme_steps_match_a_scan_from_the_start() {
    let texts = [
        String::new(),
        "a".to_owned(),
        format!("a{THUMB_MEDIUM}b\r\nc"),
        format!("{FAMILY}e\u{301}\u{1F1E9}\u{1F1EA}\u{1F1EB}\u{1F1F7}\u{1F1EC}x"),
        "\u{1100}\u{1161}\u{11A8}か\u{3099}日本".to_owned(),
        // Clusters and runs longer than the cursor's window (see `with_cursor`), so it asks
        // for the text before and after: 41 regional indicators (an odd run), a letter with 60
        // accents, and a chain of joined emoji.
        format!("ab{}c", "\u{1F1E9}".repeat(41)),
        format!("x{}y", "\u{301}".repeat(60)),
        format!("q{}r", [FAMILY; 6].join("\u{200D}")),
    ];
    for text in &texts {
        let starts: Vec<usize> = text.grapheme_indices(true).map(|(i, _)| i).collect();
        let ends: Vec<usize> = text
            .grapheme_indices(true)
            .map(|(i, g)| i + g.len())
            .collect();
        let b = EditBuffer::new(text);
        for byte in 0..=text.len() + 2 {
            let floor = if byte >= text.len() {
                text.len()
            } else {
                starts
                    .iter()
                    .copied()
                    .take_while(|&i| i <= byte)
                    .last()
                    .unwrap_or(0)
            };
            let prev = starts
                .iter()
                .copied()
                .take_while(|&i| i < byte)
                .last()
                .unwrap_or(0);
            let next = ends
                .iter()
                .copied()
                .find(|&e| e > byte)
                .unwrap_or(text.len());
            assert_eq!(b.floor_grapheme(byte), floor, "{text:?} floor {byte}");
            assert_eq!(b.prev_grapheme(byte), prev, "{text:?} prev {byte}");
            assert_eq!(b.next_grapheme(byte), next, "{text:?} next {byte}");
            let fitted = ends
                .iter()
                .copied()
                .take_while(|&e| e <= byte)
                .last()
                .unwrap_or(0);
            let want = if text.len() <= byte {
                text.len()
            } else {
                fitted
            };
            assert_eq!(fit(text, byte).len(), want, "{text:?} fit {byte}");
        }
    }
}

#[test]
fn masked_count_follows_the_text() {
    let mut b = EditBuffer::new_secret();
    b.insert(&format!("ab{FAMILY}"));
    assert_eq!(b.masked(), "\u{2022}".repeat(3));
    let all = b.masked_of_byte(b.text().len());
    assert_eq!(all, 3 * BULLET.len_utf8());
    assert_eq!(b.byte_of_masked(all), b.text().len());
    // A copy shares the count; an edit changes the revision and so the count.
    let copy = b.clone();
    b.backspace();
    assert_eq!(b.masked(), "\u{2022}".repeat(2));
    assert_eq!(b.masked_of_byte(usize::MAX), 2 * BULLET.len_utf8());
    assert_eq!(copy.masked(), "\u{2022}".repeat(3));
    b.insert("e\u{301}");
    assert_eq!(b.masked().chars().count(), 3);
    assert_eq!(b.byte_of_masked(2 * BULLET.len_utf8()), 2);
    assert_eq!(b.byte_of_masked(99), b.text().len());
}

#[test]
fn edit_buffer_is_send_and_sync() {
    fn assert_sync<T: Send + Sync>() {}
    assert_sync::<EditBuffer>();
}

// UTF-16 ranges and offsets, for a keyboard that names text by them.

#[test]
fn text_utf16_takes_a_range() {
    let b = EditBuffer::new("ab\u{1F44D}cd");
    assert_eq!(b.text_utf16(0, 2), "ab");
    assert_eq!(b.text_utf16(2, 4), "\u{1F44D}");
    assert_eq!(b.text_utf16(4, 6), "cd");
    assert_eq!(b.text_utf16(0, 6), "ab\u{1F44D}cd");
    assert_eq!(b.text_utf16(3, 3), "");
    // Past the text, each end is held to it.
    assert_eq!(b.text_utf16(4, 100), "cd");
    assert_eq!(b.text_utf16(100, 200), "");
}

#[test]
fn text_utf16_rounds_off_a_half_pair() {
    let b = EditBuffer::new("ab\u{1F44D}cd");
    // 3 is inside the pair: it rounds down to the pair's start (2), at either end.
    assert_eq!(b.text_utf16(0, 3), "ab");
    assert_eq!(b.text_utf16(3, 6), "\u{1F44D}cd");
    assert_eq!(b.text_utf16(3, 3), "");
}

#[test]
fn a_reversed_range_is_empty() {
    let b = EditBuffer::new("hello");
    assert_eq!(b.text_utf16(4, 1), "");
    let mut s = EditBuffer::new_secret();
    s.insert("hello");
    assert_eq!(s.text_utf16(4, 1), "");
}

#[test]
fn a_secret_range_is_bullets() {
    let mut b = EditBuffer::new_secret();
    b.insert("p\u{1F44D}x");
    // One bullet per UTF-16 unit, so offsets still line up.
    assert_eq!(b.text_utf16(0, 4), "\u{2022}\u{2022}\u{2022}\u{2022}");
    assert_eq!(b.text_utf16(1, 3), "\u{2022}\u{2022}");
    assert_eq!(b.text_utf16(3, 100), "\u{2022}");
    assert!(!b.text_utf16(0, 4).contains('p'));
}

#[test]
fn utf16_offsets_round_trip() {
    let b = EditBuffer::new("a\u{1F44D}\u{3042}z");
    // Bytes: a 0, the thumb 1..5, the kana 5..8, z 8..9. Units: 0, 1..3, 3, 4.
    for (byte, units) in [(0, 0), (1, 1), (5, 3), (8, 4), (9, 5)] {
        assert_eq!(b.utf16_of_byte(byte), units);
        assert_eq!(b.byte_of_utf16(units), byte);
    }
    // Inside a pair: rounds down to the pair's start.
    assert_eq!(b.byte_of_utf16(2), 1);
    // Past the text: clamped to its end.
    assert_eq!(b.byte_of_utf16(99), 9);
    assert_eq!(b.utf16_of_byte(99), 5);
}
