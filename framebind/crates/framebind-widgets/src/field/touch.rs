//! The field's touch handlers (tap, double tap, long press and its drag, an accessibility
//! click), and the effects that hide its handles and menu.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{
    BuildCx, EditBuffer, ElementId, PanPhase, Signal, effect, show_keyboard, untrack,
};

use super::caret::{extend_by_word, select_word};
use super::menu::{Controls, Touch};
use super::{Parts, edit, is_read_only, read};

/// Hides the menu on a press outside the field and on an edit, and the handles too when the
/// field loses the focus.
pub(super) fn hide_controls(cx: &mut BuildCx, p: Parts, touch: Touch) {
    let Parts {
        field,
        buffer,
        env,
        focused,
        ..
    } = p;
    // A press outside the field (its handles and menu are in it) hides the menu.
    let (press, inside) = (env.press, cx.within(field));
    effect(move || {
        if !press.get().is_some_and(&inside) {
            Touch::put(touch.menu, false);
        }
    });

    // An edit hides the menu, and losing the focus hides the handles too.
    let mut revision = None;
    effect(move || {
        let r = read(buffer, EditBuffer::revision);
        if revision.is_some_and(|old| old != r) {
            Touch::put(touch.menu, false);
        }
        revision = Some(r);
    });
    effect(move || {
        if !focused.get() {
            Touch::put(touch.caret_handle, false);
            Touch::put(touch.menu, false);
        }
    });
}

/// The field's touch handlers: an accessibility click, a tap, a double tap, a long press and
/// the drag after it.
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
    // While disabled the core runs none of the box's touch handlers and no accessibility
    // click, and ends a long-press drag under way with its `End` alone.
    if let Some(value) = c.enabled {
        cx.bind_enabled(field, value);
    }
    let masked = move || secret && !revealed.get_untracked();
    // Focuses the field, or asks for the keyboard when it already has the focus (a read-only
    // field has none).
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
    // A double tap or a long press on the text selects a word and shows the menu, with no
    // caret handle. Off the text (past a line's end, on an empty line, above or below the
    // lines) it places the caret instead and shows the menu with the caret handle, as
    // Android's `Editor.performLongClick` does. True when it selected a word.
    let select_at = move |x: f32, y: f32| {
        let (x, y) = place.to_text(x, y);
        let on_text = editable.on_text(x, y) == Some(true);
        if let Some(at) = editable.offset_at(x, y) {
            if on_text {
                edit(buffer, |b| select_word(b, at, masked()));
            } else {
                edit(buffer, |b| b.set_caret(at));
            }
        }
        Touch::put(
            touch.caret_handle,
            !on_text && !untrack(|| is_read_only(c.read_only)),
        );
        Touch::put(touch.menu, true);
        if !on_text {
            touch.touch();
        }
        on_text
    };
    cx.on_double_tap_at(field, move |x, y| {
        select_at(x, y);
    });
    select_by_long_press(cx, field, take_focus, select_at, masked, c);
}

/// An accessibility service's click and a tap: each focuses the field (or asks for the
/// keyboard); a tap also puts the caret under the finger and shows the caret handle.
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
    // A service's click: no finger, so the caret goes to the end of the text when the
    // field takes the focus, and stays where it is (perhaps moved by the reader) when it
    // has it.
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
        Touch::put(touch.caret_handle, !untrack(|| is_read_only(c.read_only)));
        touch.touch();
    });
}

/// A long press selects with `select_at`; a drag after it extends the selection word by word,
/// or moves the caret when the press placed one.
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
    // The word the long press selected, which a drag after it keeps selected; `None` when
    // it placed the caret, which a drag then moves.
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
            // Nothing changes until the finger reaches another caret stop.
            let Some(at) = editable.offset_at(x, y).filter(|&at| last != Some(at)) else {
                return;
            };
            last = Some(at);
            match word.get() {
                Some(word) => edit(buffer, |b| extend_by_word(b, word, at, masked())),
                None => edit(buffer, |b| b.set_caret(at)),
            }
        }
        // `End`, `Cancel`, and a phase added later: the drag is over.
        _ => {
            last = None;
            Touch::put(touch.dragging, false);
        }
    });
}
