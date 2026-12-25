//! The edit filter of a text input ([`BuildCx::set_edit_filter`](crate::BuildCx)): every path
//! that puts text into the buffer runs it (the keyboard's commit and composition, a typed key,
//! a paste), the limit counts what a person sees as one character, the keyboard hears the
//! field's real state, and the app's own writes pass as they are.

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

use framebind_text::EditBuffer;

use super::{CTRL, NONE, config, fields, sel};
use crate::element::wipes;
use crate::{
    EditFilter, ImeEdit, InputKind, Key, KeyEvent, PlatformRequest, TextInputConfig, effect, signal,
};

/// A family of three (man, woman, girl): one character on screen, 18 bytes.
const FAMILY: &str = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";
/// "é" as "e" and a combining acute accent: one character, two code points.
const E_ACUTE: &str = "e\u{301}";

fn digits() -> EditFilter {
    EditFilter::new().with_accept(|c| c.is_ascii_digit())
}

/// Field a of `fields`, focused, over `text` of `kind`, with `filter`; the outbox empty.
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

/// The restart a filtered keyboard edit asks for: the field's own text, selection and length.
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
    // The selection it replaces makes room: one character out, one in.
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
    // The composition it replaces counts as room, so a composition at the limit can change.
    let mut f = filtered("", InputKind::Text, EditFilter::new().with_max_chars(3));
    assert!(compose(&mut f, "ab"));
    assert!(compose(&mut f, "abcd"));
    assert_eq!(f.text(f.a), "abc");
    assert!(compose(&mut f, "xy"));
    assert_eq!(f.text(f.a), "xy", "the whole composition was replaced");
    // An empty composition deletes the composing text: no insertion to filter.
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
    // A shortcut is no character, and still goes to the field's menu.
    assert!(f.app.key_event(KeyEvent::new(Key::Char('a'), CTRL)));
    assert_eq!(f.log(), ["a SelectAll"]);
}

#[test]
fn a_paste_is_filtered_and_cut() {
    let mut f = filtered("1", InputKind::Text, digits().with_max_chars(4));
    assert!(f.app.paste("a2b3c4d5"));
    assert_eq!(f.text(f.a), "1234");
    // A paste of accepted characters only is cut to the room.
    let mut f = filtered("12", InputKind::Text, digits().with_max_chars(4));
    assert!(f.app.paste("56789"));
    assert_eq!(f.text(f.a), "1256");
    // The keyboard did not make a paste: it hears of it as a selection change.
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
    // A character that does not fit is left out whole, never cut inside.
    let mut f = filtered("a", InputKind::Text, EditFilter::new().with_max_chars(2));
    assert!(commit(&mut f, &format!("b{FAMILY}")));
    assert_eq!(f.text(f.a), "ab");
    // An accent typed on its own joins the letter before it: a full field takes it.
    assert!(commit(&mut f, "\u{301}"));
    assert_eq!(f.text(f.a), "ab\u{301}");
    // The limit holds after every path.
    assert!(typed(&mut f, 'c'));
    assert!(f.app.paste("d"));
    assert!(compose(&mut f, "e"));
    assert_eq!(f.text(f.a), "ab\u{301}");
}

#[test]
fn flags_pair_across_the_seam() {
    // Two regional indicators are one flag: a lone one before the caret pairs with the first
    // of the insertion, which then counts as no new character.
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

/// What a secret field wipes for an insertion the filter left alone: the copy of the text its
/// editor drops when the text changes.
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
    // A plain field's text is not a secret: nothing is wiped for it.
    let mut f = filtered("", InputKind::Text, digits());
    let before = wipes();
    assert!(commit(&mut f, "1a"));
    assert_eq!(wipes(), before);
}

#[test]
fn a_buffer_the_filter_made_secret_is_wiped() {
    // The filter is user code: it may swap in a secret buffer before the edit lands. What is
    // secret is read when the edit is made, so the commit's text is wiped all the same.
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
    // A paste the filter only cuts, or leaves as it is, is inserted from the caller's text.
    let before = wipes();
    assert!(f.app.paste("34"));
    assert_eq!(f.text(f.a), "123");
    assert_eq!(wipes() - before, EDITOR_WIPES, "no copy was made");
}

#[test]
fn the_keyboard_hears_the_filtered_state() {
    let mut f = filtered("", InputKind::Text, digits());
    // A commit the filter changed: the keyboard's idea of the text is wrong, so input
    // restarts on the field, with its own text.
    assert!(commit(&mut f, "a1"));
    assert_eq!(f.app.take_requests(), [restart(InputKind::Text, 1, 1)]);
    // One it left alone is a selection report, as before.
    assert!(commit(&mut f, "2"));
    assert_eq!(
        f.app.take_requests(),
        [PlatformRequest::SelectionChanged(sel(2, 2, None))]
    );
    // A filtered composition restarts too, even when the buffer did not change.
    assert!(compose(&mut f, "b"));
    assert_eq!(f.text(f.a), "12");
    assert_eq!(f.app.take_requests(), [restart(InputKind::Text, 2, 2)]);
    // Inside the keyboard's batch (one edit to it) the restart waits for the outermost end,
    // as a selection report does.
    assert!(f.app.ime_edit(ImeEdit::BeginBatch));
    assert!(f.app.ime_edit(ImeEdit::BeginBatch));
    assert!(commit(&mut f, "3c"));
    assert_eq!(f.app.take_requests(), []);
    assert!(f.app.ime_edit(ImeEdit::EndBatch));
    assert_eq!(f.app.take_requests(), [], "an inner end");
    assert!(f.app.ime_edit(ImeEdit::EndBatch));
    assert_eq!(f.app.take_requests(), [restart(InputKind::Text, 3, 3)]);
    // A typed key or a paste the filter left nothing of changes nothing: nothing to tell.
    assert!(typed(&mut f, 'x'));
    assert!(f.app.paste("yz"));
    assert_eq!(f.app.take_requests(), []);
}

#[test]
fn a_reset_drops_the_waiting_restart() {
    // A new connection reads the field's state itself: the restart a batch held is not sent.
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
    // A filter is user code: it may dispose the field's buffer. The edit is dropped, with no
    // panic, and a secret's text is wiped as it is after any edit.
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
    // Over the limit already: an insertion finds no room, a delete works.
    assert!(commit(&mut f, "1"));
    assert_eq!(f.text(f.a), "abcd");
    assert!(f.app.key_event(KeyEvent::new(Key::Backspace, NONE)));
    assert_eq!(f.text(f.a), "abc");
}

#[test]
fn an_emptied_insertion_still_replaces_the_selection() {
    // The insertion is what the filter leaves, and an empty one deletes what it replaces.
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
            TextInputConfig {
                editable,
                buffer,
                input_config: Box::new(|| config(InputKind::Text).with_read_only(true)),
                on_action: None,
                on_menu: None,
            },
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
    // A filter that takes everything with no limit lets everything through.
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

/// One path text takes into field a.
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
    // The keyboard's text is wiped on the way out; a typed key's character sits in a stack slot
    // wiped on its own, and a paste's text is the caller's, not copied before the panic.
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
    // The field still works once the filter is replaced.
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

/// Letters no `Debug` or warning may hold: the text of a filtered secret commit.
const SECRET_CHARS: [char; 5] = ['\u{24DC}', '\u{24D0}', '\u{24E1}', '\u{24DA}', '\u{24E7}'];

#[test]
fn a_filtered_secret_reaches_no_log() {
    // What a host or a test can print after the call: the edit, the requests, the warnings
    // and the filter. None holds a character of the secret, kept or left out.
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
