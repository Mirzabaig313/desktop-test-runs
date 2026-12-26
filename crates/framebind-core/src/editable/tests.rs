//! The editable text element: what it paints, where its queries land, and what it relayouts.

use crate::testing;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use framebind_layout::{Edges, LayoutStyle, Offsets, Position};
use framebind_render::color::{Rgba, to_linear_premul};
use framebind_render::geometry::Size;
use framebind_render::instances::QuadInstance;
use framebind_render::scene::{Batch, Kind};
use framebind_render::testing::reference::{Image, ReferenceAtlases, render};
use framebind_text::wrap::CaretBox;
use framebind_text::{EditBuffer, Font, TextLayout, TextPainter, TextStyle};

use super::SELECTION_RECTS;
use crate::element::wipes;
use crate::{
    App, BuildCx, Dimension, EditColors, EditGeometry, Editable, Scope, Signal, create_scope,
    effect, signal,
};

const FONT: &[u8] = include_bytes!("../../../framebind-text/tests/fixtures/MPLUS1p-Regular.ttf");

const INK: Rgba = Rgba(20, 20, 20, 255);
const CARET: Rgba = Rgba(0, 90, 200, 255);
const SELECTION: Rgba = Rgba(0, 90, 200, 0x55);
const COMPOSING: Rgba = Rgba(200, 0, 0, 255);

/// The viewport scale every test runs at, so dp and px differ.
const SCALE: f32 = 2.0;
/// The editor's border box is at (20, 30) dp, 300 dp wide, with 4 dp of padding.
const AT: (f32, f32) = (20.0, 30.0);
const PAD: f32 = 4.0;

fn painter() -> TextPainter {
    TextPainter::new(Font::from_bytes(FONT.to_vec(), 0).expect("fixture font parses"))
}

fn style() -> TextStyle {
    TextStyle::new(16.0).with_line_height(1.25)
}

/// `text` laid out as the editor lays it out, in physical px.
fn reference(text: &str) -> TextLayout {
    painter().layout(
        text,
        &style().with_size(16.0 * SCALE).with_editable(true),
        None,
    )
}

fn lin(c: Rgba) -> [f32; 4] {
    to_linear_premul(c)
}

fn batch(kind: Kind, s: u32, e: u32) -> Batch {
    Batch { kind, range: s..e }
}

/// Where the content box starts, in physical px.
fn origin_px() -> (f32, f32) {
    ((AT.0 + PAD) * SCALE, (AT.1 + PAD) * SCALE)
}

/// A caret's x in the editor's local dp.
fn local_x(c: CaretBox) -> f32 {
    PAD + c.x / SCALE
}

struct Editor {
    app: App,
    buffer: Signal<EditBuffer>,
    masked: Signal<bool>,
    caret_visible: Signal<bool>,
    /// The colour the editor paints its caret in.
    caret_color: Signal<Rgba>,
    editable: Editable,
    /// The scope the editor was built in; disposing it removes the editor.
    scope: Scope,
}

/// An editor over `buffer` in a 400 × 800 dp viewport at [`SCALE`]. Nothing is painted yet.
fn editor(buffer: EditBuffer, masked: bool) -> Editor {
    editor_styled(buffer, masked, style)
}

/// [`editor`] with its text in `style`.
fn editor_styled(buffer: EditBuffer, masked: bool, style: fn() -> TextStyle) -> Editor {
    let out = Rc::new(Cell::new(None));
    let o = out.clone();
    let app = App::new(painter(), move || {
        let buffer = signal(buffer);
        let masked = signal(masked);
        let caret_visible = signal(true);
        let caret_color = signal(CARET);
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let scope = create_scope(None);
            let (text, editable) = scope.run(|| {
                let text = cx.text(String::new, move || (style(), INK));
                cx.bind_layout(text, || LayoutStyle {
                    position: Position::Absolute,
                    inset: Offsets {
                        start: Some(AT.0),
                        top: Some(AT.1),
                        ..Offsets::default()
                    },
                    width: Dimension::Dp(300.0),
                    padding: Edges::all(PAD),
                    ..LayoutStyle::default()
                });
                let editable = cx.editable(
                    text,
                    buffer,
                    move || masked.get(),
                    move || caret_visible.get(),
                    move || EditColors {
                        caret: caret_color.get(),
                        selection: SELECTION,
                        composing: COMPOSING,
                    },
                );
                (text, editable)
            });
            assert_eq!(editable.id(), text);
            o.set(Some((
                buffer,
                masked,
                caret_visible,
                caret_color,
                editable,
                scope,
            )));
            cx.set_children(root, &[text]);
            root
        }
    });
    let (buffer, masked, caret_visible, caret_color, editable, scope) = out.get().expect("built");
    let mut app = app;
    app.set_viewport((400.0 * SCALE) as u32, (800.0 * SCALE) as u32, SCALE);
    Editor {
        app,
        buffer,
        masked,
        caret_visible,
        caret_color,
        editable,
        scope,
    }
}

impl Editor {
    fn edit(&mut self, f: impl FnOnce(&mut EditBuffer) + 'static) {
        let buffer = self.buffer;
        self.app.update(move || buffer.update(f));
    }

    fn quads(&mut self) -> Vec<[f32; 4]> {
        let frame = self.app.frame(0).expect("a frame");
        testing::instances(&frame.scene)
            .quads
            .iter()
            .map(|q| q.bounds)
            .collect()
    }
}

#[test]
fn editable_paints_caret_and_selection_quads() {
    let text = "hello world";
    let laid = reference(text);
    let (ox, oy) = origin_px();
    let mut ed = editor(EditBuffer::new(text), false);
    ed.edit(|b| b.select(0, 5));
    let frame = ed.app.frame(0).expect("first frame");
    let i = testing::instances(&frame.scene);
    // The selection behind the glyphs, the caret above them.
    let glyphs = i.glyphs.len() as u32;
    assert_eq!(glyphs, 10, "one glyph per letter");
    assert_eq!(
        frame.scene.batches(),
        [
            batch(Kind::Quad, 0, 1),
            batch(Kind::Glyph, 0, glyphs),
            batch(Kind::Quad, 1, 2),
        ]
    );
    let (start, end) = (laid.caret(0), laid.caret(5));
    let sel = i.quads[0];
    assert_eq!(sel.fill, lin(SELECTION));
    assert_eq!(
        sel.bounds,
        [ox + start.x, oy + start.top, end.x - start.x, laid.line_px]
    );
    let caret = i.quads[1];
    assert_eq!(caret.fill, lin(CARET));
    assert_eq!(
        caret.bounds,
        [ox + end.x, oy + end.top, 2.0 * SCALE, end.bottom - end.top]
    );

    // A composing word gets a 1 dp underline at the bottom of its line, above the glyphs and
    // under the caret.
    ed.edit(|b| {
        b.set_caret(11);
        b.set_composing_region_utf16(6, 11);
    });
    let frame = ed.app.frame(0).expect("repaint");
    let i = testing::instances(&frame.scene);
    assert_eq!(i.quads.len(), 2, "underline and caret, no selection");
    let (word, end) = (laid.caret(6), laid.caret(11));
    assert_eq!(i.quads[0].fill, lin(COMPOSING));
    assert_eq!(
        i.quads[0].bounds,
        [ox + word.x, oy + word.bottom - SCALE, end.x - word.x, SCALE]
    );
    assert_eq!(i.quads[1].fill, lin(CARET));
    assert_eq!(i.quads[1].bounds[0], ox + end.x);

    // While the caret is hidden only the underline shows.
    let visible = ed.caret_visible;
    ed.app.update(move || visible.set(false));
    assert_eq!(ed.quads().len(), 1);

    // An empty editor still shows its caret.
    ed.app.update(move || visible.set(true));
    ed.edit(|b| b.set_text(""));
    let quads = ed.quads();
    assert_eq!(quads.len(), 1);
    assert_eq!(quads[0][0], ox);
    assert_eq!(quads[0][3], reference("").line_px);
}

#[test]
fn composing_underline_paints_over_the_glyphs() {
    // Lines half as tall as the type, so the underline at a line's bottom crosses the glyphs
    // (the scene keeps the order only where things overlap).
    let tight = || style().with_line_height(0.5);
    let mut ed = editor_styled(EditBuffer::new("gypsy"), false, tight);
    let visible = ed.caret_visible;
    ed.app.update(move || visible.set(false));
    ed.edit(|b| b.set_composing_region_utf16(0, 5));
    let frame = ed.app.frame(0).expect("first frame");
    let glyphs = testing::instances(&frame.scene).glyphs.len() as u32;
    assert_eq!(glyphs, 5);
    assert_eq!(
        frame.scene.batches(),
        [batch(Kind::Glyph, 0, glyphs), batch(Kind::Quad, 0, 1)],
        "the underline after the glyphs"
    );
}

#[test]
fn masked_editable_paints_bullets_and_maps_offsets() {
    // Three graphemes, the second two chars long: real boundaries 0, 1, 4 and 5.
    let real = "ae\u{301}z";
    let mut buffer = EditBuffer::new_secret();
    buffer.insert(real);
    let mut ed = editor(buffer, true);
    let bullets = reference("\u{2022}\u{2022}\u{2022}");
    let frame = ed.app.frame(0).expect("first frame");
    let i = testing::instances(&frame.scene);
    assert_eq!(i.glyphs.len(), 3, "one bullet per grapheme");
    // The caret is at the real end (5), drawn after the third bullet (masked byte 9).
    assert_eq!(i.quads.len(), 1);
    assert_eq!(i.quads[0].bounds[0], origin_px().0 + bullets.caret(9).x);

    let editable = ed.editable;
    let y = PAD + bullets.line_px / SCALE / 2.0;
    // Between the first and second bullet, and just past the middle of the second.
    let first = local_x(bullets.caret(3));
    let second = (local_x(bullets.caret(3)) + local_x(bullets.caret(6))) / 2.0 + 0.5;
    assert_eq!(ed.app.update(|| editable.offset_at(first, y)), Some(1));
    assert_eq!(ed.app.update(|| editable.offset_at(second, y)), Some(4));
    // Every offset in and out is the real text's.
    assert_eq!(ed.app.update(|| editable.line_edge(1, true)), Some(5));
    assert_eq!(ed.app.update(|| editable.line_edge(4, false)), Some(0));

    // Revealed, the same point lands on the same real offset in the real text's layout.
    let masked = ed.masked;
    ed.app.update(move || masked.set(false));
    let plain = reference(real);
    ed.app.frame(0).expect("relayout");
    let x = (local_x(plain.caret(1)) + local_x(plain.caret(4))) / 2.0 + 0.5;
    assert_eq!(ed.app.update(|| editable.offset_at(x, y)), Some(4));
}

#[test]
fn masked_selection_and_composition_land_on_their_bullets() {
    // Real boundaries 0, 1, 4 and 5; bullets at 0, 3, 6 and 9.
    let mut buffer = EditBuffer::new_secret();
    buffer.insert("ae\u{301}z");
    let mut ed = editor(buffer, true);
    let visible = ed.caret_visible;
    ed.app.update(move || visible.set(false));
    // The selection from its end back to inside the second grapheme (rounded down), and the
    // composition on the first grapheme (UTF-16 units 0..1).
    ed.edit(|b| {
        b.select(5, 1);
        b.set_composing_region_utf16(0, 1);
    });
    let bullets = reference("\u{2022}\u{2022}\u{2022}");
    let (ox, oy) = origin_px();
    let frame = ed.app.frame(0).expect("first frame");
    let quads = &testing::instances(&frame.scene).quads;
    assert_eq!(quads.len(), 2, "the selection and the underline");
    let (from, to) = (bullets.caret(3), bullets.caret(9));
    assert_eq!(quads[0].fill, lin(SELECTION));
    assert_eq!(quads[0].bounds[0], ox + from.x);
    assert_eq!(quads[0].bounds[2], to.x - from.x);
    let (c0, c1) = (bullets.caret(0), bullets.caret(3));
    assert_eq!(quads[1].fill, lin(COMPOSING));
    assert_eq!(
        quads[1].bounds,
        [ox + c0.x, oy + c0.bottom - SCALE, c1.x - c0.x, SCALE]
    );
}

#[test]
fn selection_change_does_not_relayout() {
    let mut ed = editor(EditBuffer::new("hello world"), false);
    ed.app.frame(0).expect("first frame");
    let (measured, passes) = (ed.app.measure_calls(), ed.app.layout_passes());
    let work = ed.app.edit_content_work();

    ed.edit(|b| b.select(0, 5));
    assert_eq!(ed.quads().len(), 2, "repainted with the selection");
    let visible = ed.caret_visible;
    ed.app.update(move || visible.set(false));
    assert_eq!(ed.quads().len(), 1, "repainted without the caret");
    ed.edit(|b| b.set_composing_region_utf16(0, 5));
    assert_eq!(ed.quads().len(), 2, "repainted with the underline");
    assert_eq!(ed.app.measure_calls(), measured, "no text measured");
    assert_eq!(ed.app.layout_passes(), passes, "no layout");
    assert_eq!(
        ed.app.edit_content_work(),
        work,
        "the content is not even compared"
    );

    // An edit relayouts.
    ed.edit(|b| b.insert("!"));
    ed.app.frame(0).expect("relayout");
    assert!(ed.app.measure_calls() > measured);
    assert_eq!(ed.app.edit_content_work(), work + 1);

    // Masked, a selection change does not rebuild the bullets either.
    let mut secret = EditBuffer::new_secret();
    secret.insert("hunter2");
    let mut ed = editor(secret, true);
    ed.app.frame(0).expect("first frame");
    let work = ed.app.edit_content_work();
    ed.edit(|b| b.select(0, 3));
    ed.app.frame(0).expect("repaint");
    assert_eq!(ed.app.edit_content_work(), work);
}

#[test]
fn a_new_buffer_in_the_signal_replaces_the_content() {
    // Both new buffers are fresh, with no edits: their revisions must still differ, or the
    // content would keep the first text.
    let mut ed = editor(EditBuffer::new("abc"), false);
    ed.app.frame(0).expect("first frame");
    let (buffer, id) = (ed.buffer, ed.editable.id());
    ed.app.update(move || buffer.set(EditBuffer::new("xyz")));
    assert_eq!(ed.app.text_content(id).as_deref(), Some("xyz"));
}

#[test]
fn a_new_buffer_with_the_same_text_is_the_painted_one() {
    // The content does not change, so nothing is laid out again: the paint's layout is of
    // the new buffer's text already, and queries must know it without waiting for a paint.
    let mut ed = editor(EditBuffer::new("abc"), false);
    ed.app.frame(0).expect("first frame");
    let (buffer, editable) = (ed.buffer, ed.editable);
    let old = ed.app.update(move || buffer.with(EditBuffer::revision));
    assert_eq!(ed.app.update(|| editable.painted_revision()), Some(old));
    let new = ed.app.update(move || {
        buffer.set(EditBuffer::new("abc"));
        buffer.with(EditBuffer::revision)
    });
    assert_ne!(new, old);
    assert_eq!(ed.app.update(|| editable.painted_revision()), Some(new));
    // Nothing shows differently, so nothing repaints, and the geometry is stamped for the
    // new buffer at once (a handle placed by it is not hidden waiting for a paint).
    let geometry = editable.geometry();
    assert!(
        ed.app
            .update(move || buffer.with(|b| geometry.get_untracked().is_for(b)))
    );
    assert!(ed.app.frame(0).is_none(), "no repaint");
}

#[test]
fn with_text_calls_outside_the_borrow_and_wipes_a_secret_copy() {
    let mut ed = editor(EditBuffer::new("plain"), false);
    let (buffer, editable) = (ed.buffer, ed.editable);
    let w = wipes();
    // The handler may change the buffer: no borrow of it is held.
    let seen = ed.app.update(move || {
        editable.with_text(|t| {
            buffer.update(|b| b.insert("!"));
            t.to_owned()
        })
    });
    assert_eq!(seen.as_deref(), Some("plain"));
    assert_eq!(wipes(), w, "a plain copy is not wiped");

    let mut secret = EditBuffer::new_secret();
    secret.insert("hunter2");
    let mut ed = editor(secret, true);
    let editable = ed.editable;
    let w = wipes();
    let len = ed.app.update(move || editable.with_text(str::len));
    assert_eq!(len, Some(7));
    assert_eq!(wipes(), w + 1, "the secret's copy is wiped after the call");
}

#[test]
fn a_paint_lays_out_the_selection_once() {
    let mut ed = editor(EditBuffer::new("hello world"), false);
    ed.app.frame(0).expect("first frame");
    ed.edit(|b| b.select(0, 5));
    let before = SELECTION_RECTS.with(Cell::get);
    ed.app.frame(0).expect("repaint");
    assert_eq!(SELECTION_RECTS.with(Cell::get) - before, 1);
}

#[test]
fn a_second_editable_replaces_the_first() {
    type Parts = (Signal<EditBuffer>, Signal<EditBuffer>, Editable, Editable);
    let out: Rc<Cell<Option<Parts>>> = Rc::new(Cell::new(None));
    let o = out.clone();
    let mut app = App::new(painter(), move || {
        let first = signal(EditBuffer::new("first"));
        let second = signal(EditBuffer::new("second"));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let text = cx.text(String::new, || (style(), INK));
            cx.bind_layout(text, || LayoutStyle {
                width: Dimension::Dp(300.0),
                ..LayoutStyle::default()
            });
            let colors = || EditColors {
                caret: CARET,
                selection: SELECTION,
                composing: COMPOSING,
            };
            let one = cx.editable(text, first, || false, || true, colors);
            let two = cx.editable(text, second, || false, || true, colors);
            assert_eq!(cx.tree.borrow().edited.len(), 1, "listed once");
            o.set(Some((first, second, one, two)));
            cx.set_children(root, &[text]);
            root
        }
    });
    app.set_viewport((400.0 * SCALE) as u32, (800.0 * SCALE) as u32, SCALE);
    app.frame(0).expect("first frame");
    let (first, second, one, two) = out.get().expect("built");
    let id = two.id();
    assert_eq!(app.text_content(id).as_deref(), Some("second"));
    let selections = |app: &mut App| {
        app.repaint_all();
        let frame = app.frame(0).expect("a frame");
        let quads = &testing::instances(&frame.scene).quads;
        quads.iter().filter(|q| q.fill == lin(SELECTION)).count()
    };
    assert_eq!(selections(&mut app), 0);

    // The first editor's buffer changes: nothing of it reaches the element any more.
    app.update(move || {
        first.update(|b| {
            b.set_text("changed");
            b.select(0, 3);
        })
    });
    assert_eq!(app.text_content(id).as_deref(), Some("second"));
    assert_eq!(selections(&mut app), 0, "the first editor's selection");
    assert_eq!(app.update(|| one.offset_at(PAD, PAD)), None);

    // The second one's does.
    app.update(move || second.update(|b| b.select(0, 3)));
    assert_eq!(selections(&mut app), 1);
    assert_eq!(app.update(|| two.offset_at(0.0, 1.0)), Some(0));
}

#[test]
fn with_text_wipes_a_secret_copy_when_f_panics() {
    let mut secret = EditBuffer::new_secret();
    secret.insert("hunter2");
    let mut ed = editor(secret, true);
    let editable = ed.editable;
    let w = wipes();
    let panicked = ed.app.update(move || {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            editable.with_text(|_| panic!("the handler fails"))
        }))
        .is_err()
    });
    assert!(panicked);
    assert_eq!(wipes(), w + 1, "the copy is wiped on the way out");
}

#[test]
fn empty_editable_with_auto_width_paints_its_caret() {
    // In a row, an empty text is measured 0 wide: it still gets the caret's width, paints
    // its caret and publishes its geometry.
    let out = Rc::new(Cell::new(None));
    let o = out.clone();
    let mut app = App::new(painter(), move || {
        let buffer = signal(EditBuffer::new(""));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_layout(root, || LayoutStyle {
                direction: framebind_layout::Direction::Row,
                ..LayoutStyle::default()
            });
            let text = cx.text(String::new, || (style(), INK));
            let colors = || EditColors {
                caret: CARET,
                selection: SELECTION,
                composing: COMPOSING,
            };
            o.set(Some(cx.editable(text, buffer, || false, || true, colors)));
            cx.set_children(root, &[text]);
            root
        }
    });
    app.set_viewport((400.0 * SCALE) as u32, (800.0 * SCALE) as u32, SCALE);
    let frame = app.frame(0).expect("first frame");
    let carets: Vec<[f32; 4]> = testing::instances(&frame.scene)
        .quads
        .iter()
        .filter(|q| q.fill == lin(CARET))
        .map(|q| q.bounds)
        .collect();
    assert_eq!(carets.len(), 1, "the caret");
    assert_eq!(carets[0][3], reference("").line_px);
    let editable = out.get().expect("built");
    let g = app.update(move || editable.geometry().get_untracked());
    assert_eq!(g.line_height, reference("").line_px / SCALE, "{g:?}");
}

#[test]
fn squeezed_editable_with_text_paints_nothing() {
    // Squeezed to no width, an editor with text is not laid out a grapheme per line at the
    // caret's width: like any text in an empty box, it paints nothing.
    let out = Rc::new(Cell::new(None));
    let o = out.clone();
    let mut app = App::new(painter(), move || {
        let buffer = signal(EditBuffer::new("hello world"));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_layout(root, || LayoutStyle {
                direction: framebind_layout::Direction::Row,
                ..LayoutStyle::default()
            });
            let text = cx.text(String::new, || (style(), INK));
            cx.bind_layout(text, || LayoutStyle {
                width: Dimension::Dp(0.0),
                shrink: 1.0,
                ..LayoutStyle::default()
            });
            let colors = || EditColors {
                caret: CARET,
                selection: SELECTION,
                composing: COMPOSING,
            };
            o.set(Some(cx.editable(text, buffer, || false, || true, colors)));
            cx.set_children(root, &[text]);
            root
        }
    });
    app.set_viewport((400.0 * SCALE) as u32, (800.0 * SCALE) as u32, SCALE);
    let frame = app.frame(0).expect("first frame");
    assert_eq!(
        testing::instances(&frame.scene).glyphs.len(),
        0,
        "no glyphs"
    );
}

#[test]
fn wipe_runs_in_a_thread_local_destructor() {
    // A secret's content dropped while its thread ends, in a thread-local's destructor that
    // runs after the wipe counter's own, is still wiped, and the counter does not panic there.
    struct Held {
        text: String,
        report: std::sync::mpsc::Sender<(bool, bool, bool)>,
    }
    impl Drop for Held {
        fn drop(&mut self) {
            let gone = crate::element::wipe_counter_gone();
            let text = &mut self.text;
            let quiet = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                crate::element::wipe(text);
            }))
            .is_ok();
            let _ = self.report.send((gone, quiet, self.text.is_empty()));
        }
    }
    thread_local! {
        static HELD: RefCell<Option<Held>> = const { RefCell::new(None) };
    }
    let (report, reports) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        // The holder first, the counter after: thread-locals are torn down in the reverse
        // order they were first used, so the counter goes first.
        HELD.with(|h| {
            *h.borrow_mut() = Some(Held {
                text: "hunter2".to_owned(),
                report,
            });
        });
        let _ = wipes();
    })
    .join()
    .expect("the thread ends");
    let (gone, quiet, wiped) = reports.recv().expect("the holder was dropped");
    assert!(gone, "the counter went first, the case under test");
    assert!(quiet, "the wipe does not panic there");
    assert!(wiped, "and the text is wiped");
}

#[test]
fn revealed_secret_copy_is_wiped_on_every_path() {
    let mut secret = EditBuffer::new_secret();
    secret.insert("hunter2");
    let mut ed = editor(secret, true);
    ed.app.frame(0).expect("first frame");
    let id = ed.editable.id();
    let content = |ed: &Editor| ed.app.text_content(id);
    let bullets = |n| Some("\u{2022}".repeat(n));
    assert_eq!(content(&ed), bullets(7));
    let w = wipes();

    let masked = ed.masked;
    ed.app.update(move || masked.set(false));
    assert_eq!(content(&ed).as_deref(), Some("hunter2"));
    assert_eq!(wipes(), w + 1, "the bullets it replaced");
    ed.edit(|b| b.insert("!"));
    assert_eq!(content(&ed).as_deref(), Some("hunter2!"));
    assert_eq!(wipes(), w + 2, "the old plaintext, on an edit");
    ed.app.update(move || masked.set(true));
    assert_eq!(content(&ed), bullets(8));
    assert_eq!(wipes(), w + 3, "the plaintext, when masked again");
    ed.app.update(move || masked.set(false));
    assert_eq!(wipes(), w + 4);
    let scope = ed.scope;
    ed.app.update(move || scope.dispose());
    assert_eq!(content(&ed), None);
    assert_eq!(wipes(), w + 5, "the plaintext, when the element goes");

    // A plain buffer's text is not a secret: nothing to wipe.
    let mut ed = editor(EditBuffer::new("hello"), false);
    ed.app.frame(0).expect("first frame");
    let w = wipes();
    ed.edit(|b| b.insert("!"));
    let scope = ed.scope;
    ed.app.update(move || scope.dispose());
    assert_eq!(wipes(), w);
}

#[test]
fn stale_layout_offsets_snap_to_the_new_text() {
    let old = "ae\u{301}z";
    let laid = reference(old);
    let mut ed = editor(EditBuffer::new(old), false);
    ed.app.frame(0).expect("first frame");
    let editable = ed.editable;
    let y = PAD + laid.line_px / SCALE / 2.0;
    let (x1, x4) = (local_x(laid.caret(1)), local_x(laid.caret(4)));
    assert_eq!(ed.app.update(|| editable.offset_at(x4, y)), Some(4));

    // Edited and not painted yet: the old layout's stops 1 and 4 fall inside the new text's
    // graphemes ("e" + U+0301 at 0..3, then a 3-byte euro sign), and snap down.
    ed.edit(|b| b.set_text("e\u{301}\u{20ac}"));
    assert_eq!(ed.app.update(|| editable.offset_at(x1, y)), Some(0));
    assert_eq!(ed.app.update(|| editable.offset_at(x4, y)), Some(3));
    // The old line's end (5) is inside the euro sign too.
    assert_eq!(ed.app.update(|| editable.line_edge(4, true)), Some(3));

    // Painted, the new layout answers directly.
    ed.app.frame(0).expect("relayout");
    let new = reference("e\u{301}\u{20ac}");
    let x3 = local_x(new.caret(3));
    assert_eq!(ed.app.update(|| editable.offset_at(x3, y)), Some(3));
}

#[test]
fn geometry_signal_follows_caret() {
    let text = "hello world";
    let laid = reference(text);
    let mut ed = editor(EditBuffer::new(text), false);
    let geometry = ed.editable.geometry();
    let seen = Rc::new(RefCell::new(Vec::<EditGeometry>::new()));
    let s = seen.clone();
    ed.app
        .update(move || effect(move || s.borrow_mut().push(geometry.get())));
    assert_eq!(
        *seen.borrow(),
        [EditGeometry::default()],
        "before the first paint"
    );

    let caret_at = |c: CaretBox| {
        [
            local_x(c),
            PAD + c.top / SCALE,
            2.0,
            (c.bottom - c.top) / SCALE,
        ]
    };
    let bottom = |c: CaretBox| (local_x(c), PAD + c.bottom / SCALE);
    ed.app.frame(0).expect("first frame");
    let end = laid.caret(11);
    let last_stop = laid.lines[0].carets.last().expect("stops").1;
    let width = laid.width.max(last_stop) / SCALE;
    let buffer = ed.buffer;
    let revision = ed.app.update(move || buffer.with(EditBuffer::revision));
    assert_eq!(
        seen.borrow().last(),
        Some(&EditGeometry {
            caret: caret_at(end),
            selection_start: bottom(end),
            selection_end: bottom(end),
            selection_bounds: None,
            content_width: width,
            window_origin: AT,
            zoom: 1.0,
            window_width: 400.0,
            scroller: None,
            line_height: laid.line_px / SCALE,
            revision,
            selection: (11, 11),
        })
    );
    let current = |ed: &mut Editor| {
        let g = *seen.borrow().last().expect("written");
        ed.app.update(move || buffer.with(|b| g.is_for(b)))
    };
    assert!(current(&mut ed));

    // A selection change: the geometry is of the old one until the next paint.
    ed.edit(|b| b.select(0, 5));
    assert!(!current(&mut ed), "a frame behind the buffer");
    ed.app.frame(0).expect("repaint");
    assert!(current(&mut ed));
    let (start, end) = (laid.caret(0), laid.caret(5));
    let g = *seen.borrow().last().expect("written");
    assert_eq!(g.selection, (0, 5));
    assert_eq!(g.caret, caret_at(end), "the caret is the moving end");
    assert_eq!(
        (g.selection_start, g.selection_end),
        (bottom(start), bottom(end))
    );
    assert_eq!(
        g.selection_bounds,
        Some([
            local_x(start),
            PAD,
            (end.x - start.x) / SCALE,
            laid.line_px / SCALE
        ])
    );
    assert_eq!(seen.borrow().len(), 3);

    // A repaint that moves nothing writes nothing.
    let visible = ed.caret_visible;
    ed.app.update(move || visible.set(false));
    ed.app.frame(0).expect("repaint");
    assert_eq!(seen.borrow().len(), 3);
}

#[test]
fn line_motion_keeps_goal_x() {
    let text = "abcdefgh\nab\nabcdefgh";
    let laid = reference(text);
    let mut ed = editor(EditBuffer::new(text), false);
    ed.app.frame(0).expect("first frame");
    let editable = ed.editable;
    let goal = local_x(laid.caret(6));

    // Down onto the short line lands at its end and keeps the goal.
    let (byte, kept) = ed
        .app
        .update(|| editable.line_motion(6, 1, None))
        .expect("painted");
    assert_eq!((byte, kept), (11, goal));
    // Down again with that goal comes back to the same x on the long line.
    let (byte, kept) = ed
        .app
        .update(|| editable.line_motion(byte, 1, Some(kept)))
        .expect("painted");
    assert_eq!((byte, kept), (18, goal));
    assert_eq!(local_x(laid.caret(18)), goal);
    // Two lines at once land there too, and back up returns to the start.
    assert_eq!(
        ed.app.update(|| editable.line_motion(6, 2, None)),
        Some((18, goal))
    );
    assert_eq!(
        ed.app.update(|| editable.line_motion(18, -2, Some(goal))),
        Some((6, goal))
    );
    // Past the first or last line: the start or the end of the text, as Android does.
    assert_eq!(
        ed.app.update(|| editable.line_motion(6, -1, None)),
        Some((0, goal))
    );
    assert_eq!(
        ed.app.update(|| editable.line_motion(6, 3, None)),
        Some((text.len(), goal))
    );
    // Home and End stay on the line, before its hard break.
    assert_eq!(ed.app.update(|| editable.line_edge(10, false)), Some(9));
    assert_eq!(ed.app.update(|| editable.line_edge(10, true)), Some(11));
}

#[test]
fn on_text_is_the_glyphs_extent_of_each_line() {
    // A line with text, an empty line, and a last line with a trailing space.
    let text = "hi\n\nyo ";
    let laid = reference(text);
    let mut ed = editor(EditBuffer::new(text), false);
    let editable = ed.editable;
    assert_eq!(
        ed.app.update(|| editable.on_text(PAD + 1.0, PAD + 1.0)),
        None
    );
    ed.app.frame(0).expect("first frame");
    let line = |n: f32| PAD + (n + 0.5) * laid.line_px / SCALE;
    let on = |app: &mut App, x: f32, y: f32| app.update(|| editable.on_text(x, y));
    let mid = |a: usize, b: usize| (local_x(laid.caret(a)) + local_x(laid.caret(b))) / 2.0;
    assert_eq!(
        on(&mut ed.app, mid(0, 2), line(0.0)),
        Some(true),
        "on \"hi\""
    );
    assert_eq!(
        on(&mut ed.app, mid(5, 6), line(2.0)),
        Some(true),
        "on \"yo\""
    );
    // Right of a line's last glyph, its trailing space included.
    let past = |end: usize| local_x(laid.caret(end)) + 2.0;
    assert_eq!(on(&mut ed.app, past(2), line(0.0)), Some(false));
    assert_eq!(
        on(&mut ed.app, past(6), line(2.0)),
        Some(false),
        "the space"
    );
    // Left of the text, an empty line, and above the first or below the last line.
    assert_eq!(on(&mut ed.app, PAD - 2.0, line(0.0)), Some(false));
    assert_eq!(on(&mut ed.app, PAD + 1.0, line(1.0)), Some(false));
    assert_eq!(on(&mut ed.app, mid(0, 2), PAD - 2.0), Some(false));
    assert_eq!(on(&mut ed.app, mid(5, 6), line(3.0)), Some(false));
}

#[test]
fn offset_at_before_first_paint_is_none() {
    let mut ed = editor(EditBuffer::new("hello"), false);
    let editable = ed.editable;
    let ask = |app: &mut App| {
        app.update(|| {
            (
                editable.offset_at(5.0, 5.0),
                editable.line_motion(0, 1, None),
                editable.line_edge(0, true),
            )
        })
    };
    assert_eq!(ask(&mut ed.app), (None, None, None));

    ed.app.frame(0).expect("first frame");
    let (offset, motion, edge) = ask(&mut ed.app);
    assert_eq!(offset, Some(0));
    assert_eq!(motion, Some((5, motion.expect("painted").1)));
    assert_eq!(edge, Some(5));

    // Gone with its element.
    let scope = ed.scope;
    ed.app.update(move || scope.dispose());
    assert_eq!(ask(&mut ed.app), (None, None, None));
    ed.app.frame(0).expect("repaint without it");
}

#[test]
fn editor_geometry_and_marks_print_no_position() {
    // No caret, selection or handle position, no text width and no byte offset (rule 7).
    let geometry = EditGeometry {
        caret: [11.0, 12.0, 2.0, 20.0],
        selection_start: (3.0, 4.0),
        selection_end: (5.0, 6.0),
        selection_bounds: Some([1.0, 2.0, 3.0, 4.0]),
        content_width: 77.0,
        window_origin: (8.0, 9.0),
        zoom: 1.0,
        window_width: 400.0,
        scroller: Some([0.0, 0.0, 400.0, 300.0]),
        line_height: 20.0,
        revision: 6,
        selection: (2, 5),
    };
    assert_eq!(
        format!("{geometry:?}"),
        "EditGeometry { line_height: 20.0, window_width: 400.0, revision: 6, .. }"
    );
    let colors = EditColors::new(CARET, SELECTION, COMPOSING);
    let marks = super::EditMarks {
        selection: 2..5,
        caret: 5,
        composing: Some(1..3),
        caret_visible: true,
        colors,
        revision: 6,
        real: (2, 5),
    };
    assert_eq!(
        format!("{marks:?}"),
        format!("EditMarks {{ caret_visible: true, colors: {colors:?}, revision: 6, .. }}")
    );
}

/// The caret's colour while it is in the off half of a blink.
const CARET_OFF: Rgba = Rgba(CARET.0, CARET.1, CARET.2, 0);

/// One frame of `ed`: its batches in draw order, its quads, and the image the reference
/// renderer draws from it (no glyph atlas, so only the quads show).
fn caret_frame(ed: &mut Editor) -> (Vec<Batch>, Vec<QuadInstance>, Image) {
    let frame = ed.app.frame(0).expect("a frame");
    let surface = Size {
        w: (400.0 * SCALE) as u32,
        h: (800.0 * SCALE) as u32,
    };
    let image = render(&frame.scene, frame.clear, surface, &ReferenceAtlases::new()).image;
    let quads = testing::instances(&frame.scene).quads.to_vec();
    (frame.scene.batches(), quads, image)
}

#[test]
fn a_hidden_caret_keeps_its_draw_position() {
    // The caret at the end of the text (clear of the glyphs, so it joins the quad batch) and
    // inside it (over a glyph, so it starts a layer): in both the off half of the blink pushes
    // the quad where the on half does, so nothing drawn after it moves.
    for at in [11, 5] {
        let mut ed = editor(EditBuffer::new("hello world"), false);
        ed.edit(move |b| b.set_caret(at));
        let (shown_batches, shown, _) = caret_frame(&mut ed);
        let color = ed.caret_color;
        ed.app.update(move || color.set(CARET_OFF));
        let (hidden_batches, hidden, _) = caret_frame(&mut ed);
        assert_eq!(shown.len(), 1, "the caret at {at}");
        assert_eq!(hidden.len(), 1, "the hidden caret at {at} is still pushed");
        assert_eq!(hidden_batches, shown_batches, "the same draw order at {at}");
        assert_eq!(hidden[0].bounds, shown[0].bounds, "the same place at {at}");
        assert_eq!(shown[0].fill, lin(CARET));
        assert_eq!(hidden[0].fill, [0.0; 4], "premultiplied alpha 0 at {at}");
    }
}

#[test]
fn a_hidden_caret_changes_no_pixel() {
    let mut ed = editor(EditBuffer::new("hello world"), false);
    let visible = ed.caret_visible;
    ed.app.update(move || visible.set(false));
    let (_, none, without) = caret_frame(&mut ed);
    assert!(none.is_empty(), "the editor with no caret pushes none");
    let (color, visible) = (ed.caret_color, ed.caret_visible);
    ed.app.update(move || {
        color.set(CARET_OFF);
        visible.set(true);
    });
    let (_, hidden, off) = caret_frame(&mut ed);
    assert_eq!(hidden.len(), 1, "a quad is pushed");
    assert!(off == without, "the image is the one with no caret");
    let color = ed.caret_color;
    ed.app.update(move || color.set(CARET));
    let (_, _, on) = caret_frame(&mut ed);
    assert!(on != without, "a shown caret changes the image");
}

#[test]
fn an_editor_without_its_caret_pushes_none() {
    // The widget reports the caret as not shown for an unfocused field and for a selection:
    // an off-half colour changes nothing there.
    let mut ed = editor(EditBuffer::new("hello world"), false);
    let (color, visible) = (ed.caret_color, ed.caret_visible);
    ed.app.update(move || visible.set(false));
    assert!(ed.quads().is_empty());
    ed.app.update(move || color.set(CARET_OFF));
    assert!(ed.quads().is_empty());
}

#[test]
fn the_kept_geometry_list_is_given_back_under_memory_pressure() {
    // Each paint refills one kept list with the editors' geometry; the lists are emptied and
    // given back with the text caches.
    let mut ed = editor(EditBuffer::new("abc"), false);
    ed.app.frame(0).expect("the first paint");
    assert!(ed.app.kept_frame_room() > 0, "kept between paints");
    ed.app.clear_text_caches();
    assert_eq!(ed.app.kept_frame_room(), 0, "given back");
}
