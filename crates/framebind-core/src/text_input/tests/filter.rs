//! The edit filter of a text input ([`BuildCx::set_edit_filter`](crate::BuildCx)).

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

use framebind_text::EditBuffer;

use super::{CTRL, NONE, config, fields, sel};
use crate::element::wipes;
use crate::{
    EditFilter, ImeEdit, InputKind, Key, KeyEvent, PlatformRequest, TextInputConfig, effect, signal,
};

/// Man, woman and girl: one character of 18 bytes.
const FAMILY: &str = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";
/// "é" as "e" and a combining accent.
const E_ACUTE: &str = "e\u{301}";

fn digits() -> EditFilter {
    EditFilter::new().with_accept(|c| c.is_ascii_digit())
}

/// Field a, focused, with an empty outbox.
fn filtered(text: &str, kind: InputKind, filter: EditFilter) -> super::Fields {
    let mut f = fields(EditBuffer::new(text), kind);
    let id = f.a.id;
    f.app.with_cx(move |cx| cx.set_edit_filter(id, filter));
    f.focus_a();
    f
}

fn commit(f: &mut super::Fields, text: &str) -> bool {
    f.app.ime_edit(ImeEdit::Commit {
        text: text.into(),
        cursor: 1,
    })
}

fn compose(f: &mut super::Fields, text: &str) -> bool {
    f.app.ime_edit(ImeEdit::Compose {
        text: text.into(),
        cursor: 1,
    })
}

fn typed(f: &mut super::Fields, c: char) -> bool {
    f.app.key_event(KeyEvent::new(Key::Char(c), NONE))
}

/// The restart after a filtered keyboard edit, with the field's own text, selection and length.
fn restart(kind: InputKind, at: usize, len: usize) -> PlatformRequest {
    PlatformRequest::StartInput {
        config: config(kind),
        selection: sel(at, at, None),
        len_utf16: len,
        focus_moved: false,
    }
}

#[test]
fn refused_characters_never_reach_the_buffer() {
    let mut f = filtered("", InputKind::Text, digits());
    assert!(commit(&mut f, "abc1"));
    assert_eq!(f.text(f.a), "1");
    assert!(commit(&mut f, "x2y3z"));
    assert_eq!(f.text(f.a), "123");
    assert!(commit(&mut f, "!?"));
    assert_eq!(f.text(f.a), "123", "nothing left to insert");
}

#[test]
fn a_commit_is_cut_at_the_limit() {
    let mut f = filtered("abc", InputKind::Text, EditFilter::new().with_max_chars(5));
    assert!(commit(&mut f, "defgh"));
    assert_eq!(f.text(f.a), "abcde", "the first characters that fit");
    f.edit(f.a, |b| b.select(0, 1));
    assert!(commit(&mut f, "xyz"));
    assert_eq!(f.text(f.a), "xbcde");
    assert_eq!(f.selection(f.a), (1, 1));
}

#[test]
fn a_composition_is_filtered_too() {
    let mut f = filtered("", InputKind::Text, digits());
    assert!(compose(&mut f, "1a2"));
    assert_eq!(f.text(f.a), "12");
    assert_eq!(f.app.ime_selection(), Some((sel(2, 2, Some((0, 2))), 2)));
    let mut f = filtered("", InputKind::Text, EditFilter::new().with_max_chars(3));
    assert!(compose(&mut f, "ab"));
    assert!(compose(&mut f, "abcd"));
    assert_eq!(f.text(f.a), "abc");
    assert!(compose(&mut f, "xy"));
    assert_eq!(f.text(f.a), "xy", "the whole composition was replaced");
    assert!(compose(&mut f, ""));
    assert_eq!(f.text(f.a), "");
}

#[test]
fn a_typed_key_is_filtered() {
    let mut f = filtered("", InputKind::Text, digits().with_max_chars(2));
    assert!(typed(&mut f, 'a'), "a refused key is still the field's");
    assert_eq!(f.text(f.a), "");
    assert!(typed(&mut f, '1'));
    assert!(typed(&mut f, '2'));
    assert!(typed(&mut f, '3'), "over the limit, still the field's");
    assert_eq!(f.text(f.a), "12");
    assert!(f.app.key_event(KeyEvent::new(Key::Char('a'), CTRL)));
    assert_eq!(f.log(), ["a SelectAll"]);
}

#[test]
fn a_paste_is_filtered_and_cut() {
    let mut f = filtered("1", InputKind::Text, digits().with_max_chars(4));
    assert!(f.app.paste("a2b3c4d5"));
    assert_eq!(f.text(f.a), "1234");
    let mut f = filtered("12", InputKind::Text, digits().with_max_chars(4));
    assert!(f.app.paste("56789"));
    assert_eq!(f.text(f.a), "1256");
    assert_eq!(
        f.app.take_requests(),
        [PlatformRequest::SelectionChanged(sel(4, 4, None))]
    );
}

#[test]
fn the_limit_counts_characters_not_bytes() {
    let mut f = filtered("", InputKind::Text, EditFilter::new().with_max_chars(2));
    let both = format!("{FAMILY}{E_ACUTE}x");
    assert!(commit(&mut f, &both));
    assert_eq!(
        f.text(f.a),
        format!("{FAMILY}{E_ACUTE}"),
        "two characters, 21 bytes"
    );
    let mut f = filtered("a", InputKind::Text, EditFilter::new().with_max_chars(2));
    assert!(commit(&mut f, &format!("b{FAMILY}")));
    assert_eq!(f.text(f.a), "ab");
    // The accent joins the letter before it.
    assert!(commit(&mut f, "\u{301}"));
    assert_eq!(f.text(f.a), "ab\u{301}");
    assert!(typed(&mut f, 'c'));
    assert!(f.app.paste("d"));
    assert!(compose(&mut f, "e"));
    assert_eq!(f.text(f.a), "ab\u{301}");
}

#[test]
fn flags_pair_across_the_seam() {
    // Two regional indicators are one flag, so the first of the insertion completes the one before
    // the caret.
    let mut f = filtered(
        "\u{1F1FA}",
        InputKind::Text,
        EditFilter::new().with_max_chars(2),
    );
    assert!(commit(&mut f, "\u{1F1F8}\u{1F1E9}\u{1F1EA}\u{1F1EB}"));
    assert_eq!(
        f.text(f.a),
        "\u{1F1FA}\u{1F1F8}\u{1F1E9}\u{1F1EA}",
        "two flags"
    );
}

/// The editor's copy of the text, dropped when the text changes.
const EDITOR_WIPES: usize = 1;

#[test]
fn a_secret_insertion_is_wiped_after_filtering() {
    let hidden = InputKind::Secret { revealed: false };
    let mut f = filtered("", hidden, digits().with_max_chars(3));
    let before = wipes();
    assert!(commit(&mut f, "1"));
    assert_eq!(
        wipes() - before,
        EDITOR_WIPES + 1,
        "the editor's copy and the commit's text"
    );
    let before = wipes();
    assert!(commit(&mut f, "a2b3c4"));
    assert_eq!(f.text(f.a), "123");
    assert_eq!(
        wipes() - before,
        EDITOR_WIPES + 1,
        "the commit's text, once, filtered"
    );
    let before = wipes();
    assert!(compose(&mut f, "x"));
    assert_eq!(f.text(f.a), "123");
    assert_eq!(
        wipes() - before,
        1,
        "a composition the filter emptied: its text only"
    );
    let mut f = filtered("", InputKind::Text, digits());
    let before = wipes();
    assert!(commit(&mut f, "1a"));
    assert_eq!(wipes(), before);
}

#[test]
fn a_buffer_the_filter_made_secret_is_wiped() {
    // The filter can replace the buffer with a secret one before the edit lands.
    let swapped = Rc::new(Cell::new(false));
    let mut f = fields(EditBuffer::new(""), InputKind::Text);
    let (id, buffer, done) = (f.a.id, f.a.buffer, swapped.clone());
    f.app.with_cx(move |cx| {
        let filter = EditFilter::new().with_accept(move |_| {
            if !done.replace(true) {
                buffer.set(EditBuffer::new_secret());
            }
            true
        });
        cx.set_edit_filter(id, filter);
    });
    f.focus_a();
    let before = wipes();
    assert!(commit(&mut f, "1"));
    assert!(swapped.get());
    assert_eq!(f.text(f.a), "1");
    assert_eq!(wipes() - before, 1, "the commit's text");
}

#[test]
fn a_secret_paste_copy_is_wiped() {
    let hidden = InputKind::Secret { revealed: false };
    let mut f = filtered("", hidden, digits().with_max_chars(3));
    let before = wipes();
    assert!(f.app.paste("1a2"));
    assert_eq!(f.text(f.a), "12");
    assert_eq!(
        wipes() - before,
        EDITOR_WIPES + 1,
        "the editor's copy and the filtered copy"
    );
    // Inserted from the caller's text, without a copy.
    let before = wipes();
    assert!(f.app.paste("34"));
    assert_eq!(f.text(f.a), "123");
    assert_eq!(wipes() - before, EDITOR_WIPES, "no copy was made");
}

#[test]
fn the_keyboard_hears_the_filtered_state() {
    let mut f = filtered("", InputKind::Text, digits());
    // The keyboard's idea of the text is wrong.
    assert!(commit(&mut f, "a1"));
    assert_eq!(f.app.take_requests(), [restart(InputKind::Text, 1, 1)]);
    assert!(commit(&mut f, "2"));
    assert_eq!(
        f.app.take_requests(),
        [PlatformRequest::SelectionChanged(sel(2, 2, None))]
    );
    assert!(compose(&mut f, "b"));
    assert_eq!(f.text(f.a), "12");
    assert_eq!(f.app.take_requests(), [restart(InputKind::Text, 2, 2)]);
    assert!(f.app.ime_edit(ImeEdit::BeginBatch));
    assert!(f.app.ime_edit(ImeEdit::BeginBatch));
    assert!(commit(&mut f, "3c"));
    assert_eq!(f.app.take_requests(), []);
    assert!(f.app.ime_edit(ImeEdit::EndBatch));
    assert_eq!(f.app.take_requests(), [], "an inner end");
    assert!(f.app.ime_edit(ImeEdit::EndBatch));
    assert_eq!(f.app.take_requests(), [restart(InputKind::Text, 3, 3)]);
    assert!(typed(&mut f, 'x'));
    assert!(f.app.paste("yz"));
    assert_eq!(f.app.take_requests(), []);
}

#[test]
fn a_reset_drops_the_waiting_restart() {
    // The new connection reads the state itself, so the restart is not sent.
    let mut f = filtered("", InputKind::Text, digits());
    assert!(f.app.ime_edit(ImeEdit::BeginBatch));
    assert!(commit(&mut f, "1x"));
    assert!(f.app.ime_edit(ImeEdit::Reset));
    assert_eq!(f.app.take_requests(), []);
    assert!(commit(&mut f, "2"));
    assert_eq!(
        f.app.take_requests(),
        [PlatformRequest::SelectionChanged(sel(2, 2, None))]
    );
}

#[test]
fn a_panic_while_copying_a_paste_wipes_the_copy() {
    // The filter refuses "x", so the paste is being copied when it panics on "p".
    let hidden = InputKind::Secret { revealed: false };
    let bomb = EditFilter::new().with_accept(|c| {
        assert!(c != 'p', "filter");
        c != 'x'
    });
    let mut f = filtered("ab", hidden, bomb);
    let before = wipes();
    let ran = catch_unwind(AssertUnwindSafe(|| f.app.paste("1xp")));
    assert!(ran.is_err(), "the panic goes on to the caller");
    assert_eq!(f.text(f.a), "ab", "the buffer is as it was");
    assert_eq!(wipes() - before, 1, "the copy, holding \"1\"");
}

#[test]
fn a_filter_that_drops_its_buffer_drops_the_edit() {
    // The filter can dispose the buffer of its field.
    let hidden = InputKind::Secret { revealed: false };
    let paths: [(Path, InputKind, usize); 4] = [
        (|f| commit(f, "1"), hidden, 1),
        (|f| compose(f, "1"), InputKind::Text, 0),
        (|f| typed(f, '1'), InputKind::Text, 0),
        (|f| f.app.paste("1"), hidden, 0),
    ];
    for (path, kind, wiped) in paths {
        let mut f = fields(EditBuffer::new("ab"), kind);
        let (id, scope) = (f.a.id, f.a.buffer_scope);
        f.app.with_cx(move |cx| {
            let filter = EditFilter::new().with_accept(move |_| {
                scope.dispose();
                true
            });
            cx.set_edit_filter(id, filter);
        });
        f.focus_a();
        let before = wipes();
        assert!(path(&mut f), "the call reached the field");
        let buffer = f.a.buffer;
        assert!(!f.app.update(move || buffer.is_alive()));
        assert_eq!(wipes() - before, wiped);
        assert_eq!(
            f.app.ime_selection(),
            None,
            "no field holds the keyboard now"
        );
    }
}

#[test]
fn app_writes_are_not_filtered() {
    let mut f = filtered("", InputKind::Text, digits().with_max_chars(2));
    f.edit(f.a, |b| b.set_text("abcd"));
    assert_eq!(f.text(f.a), "abcd", "the app's own text");
    assert!(commit(&mut f, "1"));
    assert_eq!(f.text(f.a), "abcd");
    assert!(f.app.key_event(KeyEvent::new(Key::Backspace, NONE)));
    assert_eq!(f.text(f.a), "abc");
}

#[test]
fn an_emptied_insertion_still_replaces_the_selection() {
    let mut f = filtered("123", InputKind::Text, digits());
    f.edit(f.a, |b| b.select(0, 3));
    assert!(commit(&mut f, "x"));
    assert_eq!(f.text(f.a), "");
    let mut f = filtered("123", InputKind::Text, digits());
    f.edit(f.a, |b| b.select(1, 2));
    assert!(typed(&mut f, 'x'));
    assert_eq!(f.text(f.a), "13");
}

#[test]
fn a_read_only_field_refuses_before_filtering() {
    let calls = Rc::new(Cell::new(0_u32));
    let c = calls.clone();
    let accept = EditFilter::new().with_accept(move |_| {
        c.set(c.get() + 1);
        true
    });
    let mut f = filtered("ab", InputKind::Text, accept);
    let (id, editable, buffer) = (f.a.id, f.a.editable, f.a.buffer);
    f.app.with_cx(move |cx| {
        cx.text_input(
            id,
            TextInputConfig::new(editable, buffer, || {
                config(InputKind::Text).with_read_only(true)
            }),
        );
    });
    f.app.take_requests();
    assert!(!commit(&mut f, "c"));
    assert!(!compose(&mut f, "c"));
    assert!(!typed(&mut f, 'c'));
    assert!(!f.app.paste("c"));
    assert_eq!(f.text(f.a), "ab");
    assert_eq!(calls.get(), 0, "the filter never ran");
}

#[test]
fn a_new_filter_applies_to_the_next_edit() {
    let mut f = filtered("", InputKind::Text, digits());
    assert!(commit(&mut f, "a1"));
    assert_eq!(f.text(f.a), "1");
    let id = f.a.id;
    f.app.with_cx(move |cx| {
        cx.set_edit_filter(id, EditFilter::new().with_accept(char::is_alphabetic));
    });
    assert!(commit(&mut f, "b2"));
    assert_eq!(f.text(f.a), "1b");
    f.app
        .with_cx(move |cx| cx.set_edit_filter(id, EditFilter::new()));
    assert!(commit(&mut f, "c3"));
    assert_eq!(f.text(f.a), "1bc3");
}

#[test]
fn max_chars_zero_refuses_every_insertion() {
    let mut f = filtered("", InputKind::Text, EditFilter::new().with_max_chars(0));
    assert!(commit(&mut f, "a"));
    assert!(compose(&mut f, "b"));
    assert!(typed(&mut f, 'c'));
    assert!(f.app.paste("d"));
    assert_eq!(f.text(f.a), "");
    assert_eq!(f.app.ime_selection(), Some((sel(0, 0, None), 0)));
}

/// A way for text to get into field a.
type Path = fn(&mut super::Fields) -> bool;

#[test]
fn a_panicking_filter_leaves_the_buffer() {
    let calls = Rc::new(Cell::new(0_u32));
    let c = calls.clone();
    let hidden = InputKind::Secret { revealed: false };
    let bomb = EditFilter::new().with_accept(move |_| {
        c.set(c.get() + 1);
        panic!("filter");
    });
    let mut f = filtered("ab", hidden, bomb);
    // A typed character has a buffer of its own that is wiped, and a paste's text is still the
    // caller's.
    let paths: [(Path, usize); 4] = [
        (|f| commit(f, "c"), 1),
        (|f| compose(f, "c"), 1),
        (|f| typed(f, 'c'), 0),
        (|f| f.app.paste("c"), 0),
    ];
    for (path, wiped) in paths {
        let before = wipes();
        let ran = catch_unwind(AssertUnwindSafe(|| path(&mut f)));
        assert!(ran.is_err(), "the panic goes on to the caller");
        assert_eq!(f.text(f.a), "ab", "the buffer is as it was");
        assert_eq!(wipes() - before, wiped);
    }
    assert_eq!(calls.get(), 4, "the filter was kept");
    let id = f.a.id;
    f.app
        .with_cx(move |cx| cx.set_edit_filter(id, EditFilter::new()));
    f.app.take_requests();
    assert!(commit(&mut f, "c"));
    assert_eq!(f.text(f.a), "abc");
}

#[test]
fn a_filter_panic_goes_on_after_the_flush() {
    let mut f = filtered("ab", InputKind::Text, EditFilter::new());
    let count = f.app.update(|| signal(0_u32));
    let runs = Rc::new(Cell::new(0_u32));
    let r = runs.clone();
    f.app.update(move || {
        effect(move || {
            count.get();
            r.set(r.get() + 1);
        });
    });
    let id = f.a.id;
    f.app.with_cx(move |cx| {
        let filter = EditFilter::new().with_accept(move |_| {
            count.update(|n| *n += 1);
            panic!("filter");
        });
        cx.set_edit_filter(id, filter);
    });
    let paths: [Path; 4] = [
        |f| commit(f, "c"),
        |f| compose(f, "c"),
        |f| typed(f, 'c'),
        |f| f.app.paste("c"),
    ];
    for (n, path) in (2..).zip(paths) {
        let ran = catch_unwind(AssertUnwindSafe(|| path(&mut f)));
        assert!(ran.is_err());
        assert_eq!(
            runs.get(),
            n,
            "the effect of the filter's write ran before the panic went on"
        );
    }
}

/// The text of a filtered secret commit, which no `Debug` or warning may hold.
const SECRET_CHARS: [char; 5] = ['\u{24DC}', '\u{24D0}', '\u{24E1}', '\u{24DA}', '\u{24E7}'];

#[test]
fn a_filtered_secret_reaches_no_log() {
    let hidden = InputKind::Secret { revealed: false };
    let filter = EditFilter::new().with_accept(|c| c != '\u{24E7}');
    let mut f = filtered("", hidden, filter);
    let text: String = SECRET_CHARS.iter().collect();
    let edit = ImeEdit::Commit { text, cursor: 1 };
    let mut printed = format!("{edit:?}");
    assert!(f.app.ime_edit(edit));
    printed += &format!("{:?}", f.app.take_requests());
    printed += &format!("{:?}", f.app.take_warnings());
    let id = f.a.id;
    f.app
        .with_cx(move |cx| cx.set_edit_filter(id, EditFilter::new()));
    assert_eq!(
        f.app.ime_selection().map(|(_, len)| len),
        Some(4),
        "four kept"
    );
    for c in SECRET_CHARS {
        assert!(
            !printed.contains(c),
            "a character of the secret was printed"
        );
    }
}

#[test]
fn an_edit_filter_prints_no_text() {
    let filter = digits().with_max_chars(6);
    assert_eq!(
        format!("{filter:?}"),
        "EditFilter { accept: true, max_chars: Some(6) }"
    );
    assert_eq!(
        format!("{:?}", EditFilter::default()),
        "EditFilter { accept: false, max_chars: None }"
    );
}
