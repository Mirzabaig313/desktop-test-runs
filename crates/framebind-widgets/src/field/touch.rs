//! The field's touch and click handlers, and the effects that hide its handles and menu.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{
    BuildCx, EditBuffer, ElementId, PanPhase, Signal, effect, show_keyboard, untrack,
};

use super::caret::{extend_by_word, select_word};
use super::menu::{Controls, Touch};
use super::{Parts, edit, is_masked, is_read_only, read};

pub(super) fn hide_controls(cx: &mut BuildCx, p: Parts, touch: Touch) {
    let Parts {
        field,
        buffer,
        env,
        focused,
        ..
    } = p;
    // The handles and the menu count as inside.
    let (press, inside) = (env.press, cx.within(field));
    effect(move || {
        if !press.get().is_some_and(&inside) {
            Touch::put(touch.menu, false);
        }
    });

    let mut revision = None;
    let mut ends = None;
    effect(move || {
        let (r, now) = read(buffer, |b| (b.revision(), (b.anchor(), b.focus())));
        if revision.is_some_and(|old| old != r) {
            Touch::put(touch.menu, false);
        }
        // A handle that is being dragged stays.
        if ends.replace(now) != Some(now) && !touch.dragging.get_untracked() {
            touch.selected_by(env.touch_input.get_untracked());
        }
        revision = Some(r);
    });
    effect(move || {
        let focused = focused.get();
        // The platform reports the density after the build, and `touch_input` starts from it.
        env.density.with(|_| ());
        // Handles come back only when a finger brought the focus.
        touch.selected_by(env.touch_input.get_untracked());
        if !focused {
            touch.put_caret_handle(false);
            Touch::put(touch.menu, false);
        }
    });
}

pub(super) fn handle_touches(
    cx: &mut BuildCx,
    field: ElementId,
    focus: Signal<Option<ElementId>>,
    c: Controls,
) {
    let Controls {
        buffer,
        editable,
        place,
        focused,
        secret,
        revealed,
        touch,
        ..
    } = c;
    // The core then runs none of the handlers below while the field is disabled.
    if let Some(value) = c.enabled {
        cx.bind_enabled(field, value);
    }
    let masked = move || untrack(|| is_masked(buffer, secret, revealed));
    // Focuses the field. When it already has the focus, brings the keyboard back.
    let take_focus = move || {
        if focused.get_untracked() {
            if !untrack(|| is_read_only(c.read_only)) {
                show_keyboard();
            }
        } else {
            focus.set(Some(field));
        }
    };
    activate_and_tap(cx, field, take_focus, c);
    // On the text this selects a word and shows the menu. Past a line's end or below the lines it
    // places the caret with its handle instead, as Android's `Editor.performLongClick` does. A
    // mouse gets the menu from a right click only. Returns whether it selected a word.
    let select_at = move |x: f32, y: f32, menu_at: Option<(f32, f32)>| {
        let (x, y) = place.to_text(x, y);
        let on_text = editable.on_text(x, y) == Some(true);
        if let Some(at) = editable.offset_at(x, y) {
            if on_text {
                // Reads the buffer, which the edit borrows.
                let masked = masked();
                edit(buffer, |b| select_word(b, at, masked));
            } else {
                edit(buffer, |b| b.set_caret(at));
            }
        }
        // Needed here too: the word may have been selected already, by the other kind of pointer.
        let by_touch = c.touch_input.get_untracked();
        touch.selected_by(by_touch);
        c.show_caret_handle(!on_text);
        if by_touch || menu_at.is_some() {
            touch.open_menu(menu_at);
        } else {
            // The menu of an earlier right click must not stay over another selection.
            Touch::put(touch.menu, false);
        }
        if !on_text {
            touch.touch();
        }
        on_text
    };
    cx.on_double_tap_at(field, move |x, y| {
        select_at(x, y, None);
    });
    open_by_right_click(cx, field, focus, select_at, c);
    cx.on_context_key(field, move || {
        // Before the menu opens, as this can close it.
        touch.selected_by(c.touch_input.get_untracked());
        touch.open_menu_by_key();
    });
    let select_here = move |x, y| select_at(x, y, None);
    select_by_long_press(cx, field, take_focus, select_here, masked, c);
}

/// A right click focuses the field and opens the menu at the pointer. A click inside a visible
/// selection keeps it. Any other selects as `select_at` does, as on a Mac.
fn open_by_right_click(
    cx: &mut BuildCx,
    field: ElementId,
    focus: Signal<Option<ElementId>>,
    select_at: impl Fn(f32, f32, Option<(f32, f32)>) -> bool + 'static,
    c: Controls,
) {
    let Controls {
        buffer,
        editable,
        place,
        focused,
        touch,
        ..
    } = c;
    cx.on_secondary_click_at(field, move |x, y| {
        let had = focused.get_untracked();
        if !had {
            focus.set(Some(field));
        }
        let (text_x, text_y) = place.to_text(x, y);
        let selection = read(buffer, EditBuffer::selection);
        let in_selection = had
            && !selection.is_empty()
            && editable.on_text(text_x, text_y) == Some(true)
            && editable
                .offset_at(text_x, text_y)
                .is_some_and(|at| (selection.start..=selection.end).contains(&at));
        if in_selection {
            touch.selected_by(c.touch_input.get_untracked());
            touch.open_menu(Some((x, y)));
        } else {
            select_at(x, y, Some((x, y)));
        }
    });
}

fn activate_and_tap(
    cx: &mut BuildCx,
    field: ElementId,
    take_focus: impl Fn() + Copy + 'static,
    c: Controls,
) {
    let Controls {
        buffer,
        editable,
        place,
        focused,
        touch,
        ..
    } = c;
    // A screen reader's click has no place. The caret goes to the end when the field takes the
    // focus, and otherwise stays where the reader may have moved it.
    cx.on_activate(field, move || {
        let had = focused.get_untracked();
        take_focus();
        if !had {
            edit(buffer, |b| {
                let end = b.text().len();
                b.set_caret(end);
            });
        }
        Touch::put(touch.menu, false);
    });
    cx.on_tap_at(field, move |x, y| {
        take_focus();
        let (x, y) = place.to_text(x, y);
        if let Some(at) = editable.offset_at(x, y) {
            edit(buffer, |b| b.set_caret(at));
        }
        Touch::put(touch.menu, false);
        c.show_caret_handle(true);
        touch.touch();
    });
}

/// A drag after the long press extends the selection by words, or moves the caret when the press
/// placed one.
fn select_by_long_press(
    cx: &mut BuildCx,
    field: ElementId,
    take_focus: impl Fn() + 'static,
    select_at: impl Fn(f32, f32) -> bool + 'static,
    masked: impl Fn() -> bool + 'static,
    c: Controls,
) {
    let Controls {
        buffer,
        editable,
        place,
        touch,
        ..
    } = c;
    // The word that the long press selected and the drag keeps, or `None` when it placed the caret.
    let word = Rc::new(Cell::new(None));
    let w = Rc::clone(&word);
    cx.on_long_press_at(field, move |x, y| {
        take_focus();
        let selected = select_at(x, y);
        let s = read(buffer, EditBuffer::selection);
        w.set(selected.then_some((s.start, s.end)));
    });
    let mut last = None;
    cx.on_long_press_drag(field, move |e| match e.phase {
        PanPhase::Start | PanPhase::Update => {
            Touch::put(touch.dragging, true);
            let (x, y) = place.to_text(e.x, e.y);
            // Nothing changes until the finger reaches another character.
            let Some(at) = editable.offset_at(x, y).filter(|&at| last != Some(at)) else {
                return;
            };
            last = Some(at);
            match word.get() {
                Some(word) => {
                    // Reads the buffer, which the edit borrows.
                    let masked = masked();
                    edit(buffer, |b| extend_by_word(b, word, at, masked));
                }
                None => edit(buffer, |b| b.set_caret(at)),
            }
        }
        // `End`, `Cancel` and any later phase end the drag.
        _ => {
            last = None;
            Touch::put(touch.dragging, false);
        }
    });
}
