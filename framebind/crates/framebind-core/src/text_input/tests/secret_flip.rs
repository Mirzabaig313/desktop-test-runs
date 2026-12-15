//! A text that turns secret (its field's kind changes to a secret one, a secret buffer replaces
//! a plain one, its style turns sensitive) lets go of every layout made while it was plain, at
//! once, lays out sensitive from then on, and leaves no paragraph of its plain text cached;
//! other texts keep theirs.

use std::rc::Weak;

use framebind_text::{EditBuffer, TextLayout, TextStyle};

use framebind_layout::{Dimension, LayoutStyle};

use super::{Fields, INK, Log, SCALE, SECOND_NS, TOP_B, field, fields, painter, style};
use crate::{App, BuildCx, ElementId, InputKind, signal};

/// Whether every layout `e` keeps now is a sensitive one (read through its `Debug`, which
/// names nothing else of a sensitive layout).
fn all_sensitive(f: &mut Fields, e: ElementId) -> bool {
    let kept = f.app.kept_layouts_of(e);
    !kept.is_empty()
        && kept.iter().all(|l| {
            l.upgrade()
                .is_some_and(|l| format!("{l:?}").starts_with("TextLayout { sensitive: true"))
        })
}

/// A plain field with "hunter2" in it, painted, its plain layouts and cache entry checked.
fn plain_field_painted() -> (Fields, Vec<Weak<TextLayout>>, usize) {
    // `fields` paints once.
    let mut f = fields(EditBuffer::new("hunter2"), InputKind::Text);
    let a = f.a.id;
    let held = f.app.kept_layouts_of(a);
    assert!(!held.is_empty(), "laid out and painted");
    assert!(!all_sensitive(&mut f, a), "laid out plain");
    let cached = f.app.text_painter_mut().cached_paragraphs();
    assert!(cached > 0, "its paragraph is cached");
    (f, held, cached)
}

fn none_alive(held: &[Weak<TextLayout>]) -> bool {
    held.iter().all(|l| l.upgrade().is_none())
}

#[test]
fn a_field_that_turns_to_a_secret_kind_drops_its_plain_layouts_at_once() {
    let (mut f, held, cached) = plain_field_painted();
    let kind = f.a.kind;
    f.app
        .update(|| kind.set(InputKind::Secret { revealed: true }));
    assert!(none_alive(&held), "no plain layout of its text is held");
    f.app.frame(2 * SECOND_NS).expect("the revealed text shows");
    let a = f.a.id;
    assert!(all_sensitive(&mut f, a), "laid out sensitive from then on");
    // Its plain paragraph went when its sensitive layout began; field b's stays.
    assert_eq!(f.app.text_painter_mut().cached_paragraphs(), cached - 1);
}

#[test]
fn a_secret_buffer_with_the_same_text_drops_the_plain_layouts_at_once() {
    let (mut f, held, cached) = plain_field_painted();
    let buffer = f.a.buffer;
    f.app.update(move || {
        let mut secret = EditBuffer::new_secret();
        secret.insert("hunter2");
        buffer.set(secret);
    });
    assert!(none_alive(&held), "no plain layout of its text is held");
    f.app.frame(2 * SECOND_NS).expect("the text shows");
    let a = f.a.id;
    assert!(all_sensitive(&mut f, a), "laid out sensitive from then on");
    assert_eq!(
        f.app.text_painter_mut().cached_paragraphs(),
        cached - 1,
        "nothing of it kept, field b's kept"
    );
}

#[test]
fn a_field_that_stays_plain_keeps_its_layouts() {
    let (mut f, held, cached) = plain_field_painted();
    let kind = f.a.kind;
    f.app.update(|| kind.set(InputKind::Email));
    // Nothing to lay out again: the frame may draw nothing.
    let _ = f.app.frame(2 * SECOND_NS);
    assert!(
        !none_alive(&held),
        "nothing turned secret, so nothing was dropped"
    );
    assert_eq!(f.app.text_painter_mut().cached_paragraphs(), cached);
}

#[test]
fn a_secret_field_keeps_its_sensitive_layouts_when_the_caret_moves() {
    // The kind's effect runs again on every change of the buffer, the caret's included: once
    // the field is a secret, that drops nothing more and leaves the cache alone.
    let (mut f, _, _) = plain_field_painted();
    let kind = f.a.kind;
    f.app
        .update(|| kind.set(InputKind::Secret { revealed: true }));
    f.app.frame(2 * SECOND_NS).expect("the revealed text shows");
    let a = f.a.id;
    let held = f.app.kept_layouts_of(a);
    f.app
        .text_painter_mut()
        .layout("note", &TextStyle::new(16.0), None);
    let cached = f.app.text_painter_mut().cached_paragraphs();
    assert!(cached > 0);
    f.edit(f.a, |b| b.select(2, 2));
    assert!(held.iter().all(|l| l.upgrade().is_some()), "still held");
    let _ = f.app.frame(3 * SECOND_NS);
    assert_eq!(
        f.app.text_painter_mut().cached_paragraphs(),
        cached,
        "the cache is left alone"
    );
}

#[test]
fn a_text_whose_style_turns_sensitive_empties_the_paragraph_cache() {
    let sensitive = std::rc::Rc::new(std::cell::Cell::new(None));
    let s = sensitive.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let flag = signal(false);
            s.set(Some(flag));
            cx.text(
                || "hunter2".into(),
                move || (TextStyle::new(16.0).with_sensitive(flag.get()), INK),
            )
        }
    });
    app.set_viewport(400, 400, 1.0);
    app.frame(0).expect("first frame");
    assert!(
        app.text_painter_mut().cached_paragraphs() > 0,
        "kept while plain"
    );
    let flag = sensitive.get().expect("built");
    app.update(|| flag.set(true));
    app.frame(SECOND_NS).expect("laid out again");
    assert_eq!(
        app.text_painter_mut().cached_paragraphs(),
        0,
        "nothing of it kept"
    );
}

#[test]
fn a_plain_buffer_swapped_for_a_secret_one_while_masking_forgets_the_old_text() {
    // The new content is the bullets, so the sensitive layout that begins is not of the old
    // text: the old text's own paragraph goes too.
    let (mut f, held, cached) = plain_field_painted();
    let (kind, buffer) = (f.a.kind, f.a.buffer);
    f.app.update(move || {
        kind.set(InputKind::Secret { revealed: false });
        let mut secret = EditBuffer::new_secret();
        secret.insert("hunter2");
        buffer.set(secret);
    });
    assert!(none_alive(&held), "no plain layout of the old text is held");
    f.app.frame(2 * SECOND_NS).expect("the bullets show");
    let a = f.a.id;
    assert_eq!(f.app.text_content(a).as_deref(), Some("•••••••"));
    assert!(all_sensitive(&mut f, a), "the bullets laid out sensitive");
    assert_eq!(
        f.app.text_painter_mut().cached_paragraphs(),
        cached - 1,
        "no entry of the old text, field b's kept"
    );
}

/// A plain text holding `note`, then a field of `kind` over a buffer holding `typed`, built in
/// that order and painted: how many paragraphs the cache keeps.
fn cached_after_a_note_and_a_field(
    note: &'static str,
    typed: &'static str,
    kind: InputKind,
) -> usize {
    let log: Log = std::rc::Rc::default();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let note = cx.text(move || note.into(), style);
            let f = field(cx, EditBuffer::new(typed), kind, TOP_B, "f", &log);
            cx.set_children(root, &[note, f.id]);
            root
        }
    });
    app.set_viewport((400.0 * SCALE) as u32, (800.0 * SCALE) as u32, SCALE);
    app.frame(0).expect("first frame");
    app.text_painter_mut().cached_paragraphs()
}

#[test]
fn a_secret_field_built_after_a_plain_text_keeps_its_cached_paragraphs() {
    let plain = cached_after_a_note_and_a_field("a plain note", "", InputKind::Text);
    let masked = InputKind::Secret { revealed: false };
    let secret = cached_after_a_note_and_a_field("a plain note", "", masked);
    // The plain field's empty text is one paragraph more; the note's is kept either way.
    assert!(secret >= 1, "the note's paragraph is kept");
    assert_eq!(secret, plain - 1);
}

#[test]
fn a_canvas_text_whose_style_turns_sensitive_leaves_no_plain_entry() {
    let sensitive = std::rc::Rc::new(std::cell::Cell::new(None));
    let s = sensitive.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let flag = signal(false);
            s.set(Some(flag));
            let size = LayoutStyle {
                width: Dimension::Dp(300.0),
                height: Dimension::Dp(40.0),
                ..LayoutStyle::default()
            };
            cx.canvas(size, move |p| {
                let style = TextStyle::new(16.0).with_sensitive(flag.get());
                p.text("hunter2", (0.0, 0.0), &style, INK);
            })
        }
    });
    app.set_viewport(400, 400, 1.0);
    app.frame(0).expect("first frame");
    assert_eq!(
        app.text_painter_mut().cached_paragraphs(),
        1,
        "kept while plain"
    );
    let flag = sensitive.get().expect("built");
    app.update(|| flag.set(true));
    app.frame(SECOND_NS).expect("drawn again");
    assert_eq!(
        app.text_painter_mut().cached_paragraphs(),
        0,
        "nothing of it kept"
    );
}

#[test]
fn a_field_built_secret_forgets_nothing() {
    // It was never laid out plain, so a content it replaces before its first layout (one
    // bullet, then two) is not forgotten: a plain text showing that same bullet keeps its
    // paragraph.
    let log: Log = std::rc::Rc::default();
    let made = std::rc::Rc::new(std::cell::Cell::new(None));
    let m = made.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let note = cx.text(|| "\u{2022}".into(), style);
            let masked = InputKind::Secret { revealed: false };
            let f = field(cx, EditBuffer::new("x"), masked, TOP_B, "f", &log);
            m.set(Some(f.buffer));
            cx.set_children(root, &[note, f.id]);
            root
        }
    });
    let buffer = made.get().expect("built");
    app.update(move || buffer.set(EditBuffer::new("xy")));
    app.set_viewport((400.0 * SCALE) as u32, (800.0 * SCALE) as u32, SCALE);
    app.frame(0).expect("first frame");
    assert_eq!(
        app.text_painter_mut().cached_paragraphs(),
        1,
        "the note's bullet stays"
    );
}
