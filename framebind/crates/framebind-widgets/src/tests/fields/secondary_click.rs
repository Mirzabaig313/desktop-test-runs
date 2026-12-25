//! A mouse's right click on a field: it takes the focus, selects what is under the pointer and
//! opens the field's menu there.

use framebind_core::{
    BuildCx, Dimension, Direction, EditBuffer, ImeEdit, Key, KeyEvent, LayoutStyle, Modifiers,
    Offsets, PointerButton, PointerEvent, PointerKind, PointerPhase, Position, View, signal,
};

use super::{Harness, MS, SCALE, at, fill, gap, harness, page};
use crate::{column, scroll_view, secret_field, text_field};

const TEXT: &str = "hello brave world";
/// The middle of a one-line field at the window's top, in dp.
const MIDDLE: f32 = 24.0;

impl Harness {
    /// A right click at (`x`, `y`) dp, 400 ms after the last event, then two frames (the menu
    /// waits for the geometry of the new selection).
    fn right_click(&mut self, x: f32, y: f32) {
        self.now += 400;
        for phase in [PointerPhase::Down, PointerPhase::Up] {
            let e = PointerEvent::touch(phase, 0, x * SCALE, y * SCALE, self.now * MS);
            self.app.pointer(
                e.with_kind(PointerKind::Mouse)
                    .with_button(PointerButton::Secondary),
            );
        }
        self.frames(2);
    }

    fn select(&mut self, start: usize, end: usize) {
        assert!(self.app.ime_edit(ImeEdit::SetSelection { start, end }));
        self.frames(2);
    }
}

#[test]
fn a_right_click_selects_the_word_under_it() {
    let mut h = harness(400.0, EditBuffer::new(TEXT), text_field);
    let x = at(TEXT, 8);
    h.right_click(x, MIDDLE);
    assert_eq!(h.focused(), h.field.get(), "the field takes the focus");
    assert_eq!(h.selection(), 6..11);
    assert_eq!(h.labels(), ["Cut", "Copy", "Paste", "Select all"]);
}

#[test]
fn the_menu_opens_at_the_pointer() {
    // Room to the right and below: its top left corner is where the click was.
    let mut h = harness(800.0, EditBuffer::new(TEXT), text_field);
    let x = at(TEXT, 8);
    h.right_click(x, MIDDLE);
    let [left, top, ..] = h.menu_box();
    assert!((left - x).abs() < 1.0, "left {left}, clicked {x}");
    assert!((top - MIDDLE).abs() < 1.0, "top {top}");
    // A second click moves it.
    let x = at(TEXT, 2);
    h.right_click(x, MIDDLE + 4.0);
    let [left, top, ..] = h.menu_box();
    assert!((left - x).abs() < 1.0, "left {left}, clicked {x}");
    assert!((top - MIDDLE - 4.0).abs() < 1.0, "top {top}");
}

#[test]
fn the_menu_stays_inside_the_window() {
    let mut h = harness(400.0, EditBuffer::new(TEXT), |b| {
        column((gap(740.0), text_field(b)))
    });
    h.right_click(390.0, 770.0);
    let [left, top, width, height] = h.menu_box();
    assert!(left >= 0.0 && left + width <= 400.5, "{left} + {width}");
    assert!((top + height - 770.0).abs() < 1.0, "it opens upwards");
    assert!(top >= 0.0, "{top}");
}

#[test]
fn a_right_click_in_the_selection_keeps_it() {
    let mut h = harness(400.0, EditBuffer::new(TEXT), text_field);
    h.tap(at(TEXT, 2), MIDDLE, 100);
    h.select(6, 17);
    h.right_click(at(TEXT, 8), MIDDLE);
    assert_eq!(h.selection(), 6..17);
    assert_eq!(h.labels().len(), 4);
    // Left of the menu that is open, which covers what is right of the click.
    h.right_click(at(TEXT, 2), MIDDLE);
    assert_eq!(h.selection(), 0..5, "beside it, the word there");
}

#[test]
fn an_old_selection_goes_with_the_focus_taken() {
    // Nobody sees the selection of a field with no focus, so a click in it starts anew.
    let mut h = harness(400.0, EditBuffer::new(TEXT), |b| {
        b.update(|b| b.select(0, 11));
        text_field(b)
    });
    h.right_click(at(TEXT, 8), MIDDLE);
    assert_eq!(h.selection(), 6..11);
}

#[test]
fn a_right_click_off_the_text_puts_the_caret() {
    let mut h = harness(400.0, EditBuffer::new(TEXT), text_field);
    h.right_click(390.0, MIDDLE);
    assert_eq!(h.selection(), TEXT.len()..TEXT.len());
    assert_eq!(h.labels(), ["Paste", "Select all"]);
}

#[test]
fn a_masked_secret_gives_no_word_away() {
    let mut h = harness(400.0, EditBuffer::new_secret(), secret_field);
    fill(&mut h, "one two three");
    h.right_click(60.0, MIDDLE);
    assert_eq!(h.selection(), 0..13, "its whole text, as a double tap");
    assert_eq!(h.labels(), ["Paste"], "no Cut, no Copy");
}

#[test]
fn a_right_press_alone_opens_nothing() {
    let mut h = harness(400.0, EditBuffer::new(TEXT), text_field);
    let down = PointerEvent::touch(PointerPhase::Down, 0, 100.0, MIDDLE * SCALE, 0);
    h.app.pointer(
        down.with_kind(PointerKind::Mouse)
            .with_button(PointerButton::Secondary),
    );
    h.frames(2);
    assert_eq!(h.focused(), None);
    assert_eq!(h.labels(), Vec::<&str>::new());
}

#[test]
fn a_disabled_field_opens_no_menu() {
    let mut h = harness(400.0, EditBuffer::new(TEXT), |b| {
        text_field(b).enabled(signal(false))
    });
    h.right_click(at(TEXT, 8), MIDDLE);
    assert_eq!(h.focused(), None);
    assert_eq!(h.labels(), Vec::<&str>::new());
}

#[test]
fn a_right_click_on_the_menu_changes_nothing() {
    let mut h = harness(800.0, EditBuffer::new(TEXT), text_field);
    h.right_click(at(TEXT, 8), MIDDLE);
    let before = h.menu_box();
    h.right_click(before[0] + 30.0, before[1] + before[3] / 2.0);
    assert_eq!(h.selection(), 6..11);
    assert_eq!(h.menu_box(), before);
}

#[test]
fn a_touch_opens_the_menu_over_the_text_again() {
    let mut h = harness(800.0, EditBuffer::new(TEXT), |b| {
        column((gap(300.0), text_field(b)))
    });
    let y = 324.0;
    h.right_click(at(TEXT, 2), y);
    let [_, top, ..] = h.menu_box();
    assert!((top - y).abs() < 1.0, "at the pointer: {top}");
    // A tap beside the field closes it, so the finger meets the text.
    h.tap(10.0, 600.0, 400);
    h.hold(at(TEXT, 8), y, 400);
    h.lift(at(TEXT, 8), y);
    let [_, top, _, height] = h.menu_box();
    assert!(top + height < y, "above the selection: {top} + {height}");
}

#[test]
fn an_action_of_the_opened_menu_runs() {
    let mut h = harness(800.0, EditBuffer::new(TEXT), text_field);
    h.right_click(at(TEXT, 8), MIDDLE);
    h.tap_menu("Select all");
    assert_eq!(h.selection(), 0..TEXT.len());
    assert_eq!(h.labels(), Vec::<&str>::new());
}

#[test]
fn a_read_only_field_offers_copy_and_select_all() {
    let mut h = harness(400.0, EditBuffer::new(TEXT), |b| {
        text_field(b).read_only(|| true)
    });
    h.right_click(at(TEXT, 8), MIDDLE);
    assert_eq!(h.selection(), 6..11);
    assert_eq!(h.labels(), ["Copy", "Select all"]);
}

#[test]
fn a_field_scrolled_sideways_selects_what_shows() {
    // A window the whole menu fits in, and a text wider than it.
    const WIDTH: f32 = 400.0;
    const LONG: &str = "one two three four five six seven eight nine ten eleven twelve \
        thirteen fourteen fifteen sixteen";
    let mut h = harness(WIDTH, EditBuffer::new(LONG), text_field);
    h.tap(100.0, MIDDLE, 100);
    h.select(LONG.len(), LONG.len());
    // The end of the text shows: the last word is left of the field's right edge.
    h.right_click(WIDTH - 30.0, MIDDLE);
    let start = LONG.len() - "sixteen".len();
    assert_eq!(h.selection(), start..LONG.len());
    let [left, _, width, _] = h.menu_box();
    assert!(width < WIDTH, "the menu fits: {width}");
    assert!(
        left >= 0.0 && left + width <= WIDTH + 0.5,
        "{left} + {width}"
    );
}

#[test]
fn the_menu_stays_inside_what_shows_of_a_scroller() {
    // The scroller ends 400 dp down, and the field's row ends at its edge.
    let mut p = page();
    let (offset, inset) = (p.offset, p.inset);
    p.h.app.update(move || inset.set(400.0));
    p.h.frames(3);
    p.h.app.update(move || offset.set(350.0));
    p.h.frames(3);
    p.h.right_click(390.0, 374.0);
    let [left, top, width, height] = p.h.menu_box();
    assert!(top + height <= 400.5, "not cut: {top} + {height}");
    assert!(left >= 0.0 && left + width <= 400.5, "{left} + {width}");
}

/// A scroller at (`left`, `top`) dp, `width` by `height`, over a wide and tall content that holds
/// a 400 dp field at its own (200, 300), scrolled so the field starts outside it.
fn field_in_a_small_scroller(left: f32, top: f32, width: f32, height: f32) -> Harness {
    harness(800.0, EditBuffer::new(TEXT), move |b| {
        move |cx: &mut BuildCx| {
            let field = text_field(b).build(cx);
            let place = cx.element();
            cx.bind_layout(place, || LayoutStyle {
                width: Dimension::Dp(400.0),
                shrink: 0.0,
                ..LayoutStyle::default()
            });
            cx.set_children(place, &[field]);
            let scroll = scroll_view((gap(300.0), move |_: &mut BuildCx| place, gap(600.0)))
                .offset(signal(280.0))
                .build(cx);
            let window = cx.element();
            cx.bind_layout(window, move || LayoutStyle {
                position: Position::Absolute,
                inset: Offsets {
                    start: Some(left),
                    top: Some(top),
                    ..Offsets::default()
                },
                direction: Direction::Column,
                width: Dimension::Dp(width),
                height: Dimension::Dp(height),
                ..LayoutStyle::default()
            });
            cx.set_children(window, &[scroll]);
            window
        }
    })
}

#[test]
fn the_menu_stays_below_a_scrollers_top() {
    // 60 dp of room: the menu fits neither below the pointer nor above it.
    let mut h = field_in_a_small_scroller(100.0, 200.0, 600.0, 60.0);
    h.right_click(100.0 + at(TEXT, 8), 200.0 + 20.0 + 24.0);
    assert_eq!(h.labels().len(), 4);
    let [_, top, _, height] = h.menu_box();
    assert!(top >= 199.5, "not above the scroller: {top}");
    assert!(top + height <= 260.5, "nor below it: {top} + {height}");
}

#[test]
fn the_menu_stays_right_of_a_scrollers_left() {
    // Narrower than the menu: its left edge wins.
    let mut h = field_in_a_small_scroller(100.0, 200.0, 160.0, 400.0);
    h.right_click(100.0 + 100.0, 200.0 + 20.0 + 24.0);
    let [left, _, width, _] = h.menu_box();
    assert!(width > 160.0, "wider than the scroller: {width}");
    assert!((left - 100.0).abs() < 1.0, "at the scroller's left: {left}");
}

/// The context-menu key on the focused field, then two frames.
fn context_key(h: &mut Harness) -> bool {
    let taken = h
        .app
        .key_event(KeyEvent::new(Key::ContextMenu, Modifiers::default()));
    h.frames(2);
    taken
}

#[test]
fn the_context_key_opens_the_menu_at_the_caret() {
    let mut h = harness(800.0, EditBuffer::new(TEXT), |b| {
        column((gap(300.0), text_field(b)))
    });
    assert!(!context_key(&mut h), "nobody has the focus");
    h.tap(at(TEXT, 8), 324.0, 100);
    let caret = h.selection();
    assert!(context_key(&mut h));
    assert_eq!(h.labels(), ["Paste", "Select all"]);
    assert_eq!(h.selection(), caret, "it selects nothing");
    let [left, top, width, height] = h.menu_box();
    assert!(top + height < 324.0, "over the caret: {top} + {height}");
    let x = at(TEXT, 8);
    assert!(left <= x && x <= left + width, "{left} + {width} over {x}");
}

#[test]
fn the_context_key_leaves_the_pointers_place() {
    let mut h = harness(800.0, EditBuffer::new(TEXT), |b| {
        column((gap(300.0), text_field(b)))
    });
    h.right_click(at(TEXT, 8), 324.0);
    h.select(0, 5);
    context_key(&mut h);
    let [_, top, _, height] = h.menu_box();
    assert!(top + height < 324.0, "over the selection: {top} + {height}");
    assert_eq!(h.labels(), ["Cut", "Copy", "Paste", "Select all"]);
}

#[test]
fn the_context_key_shows_no_copy_of_a_masked_secret() {
    let mut h = harness(400.0, EditBuffer::new_secret(), secret_field);
    fill(&mut h, "one two three");
    h.tap(60.0, MIDDLE, 100);
    h.select(0, 13);
    assert!(context_key(&mut h));
    assert_eq!(h.labels(), ["Paste"]);
}
