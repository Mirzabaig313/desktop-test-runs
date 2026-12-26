//! The caret and the selection: the blink, word selection, and one line's line breaks.

use framebind_core::{BuildCx, EditBuffer, EditColors, Editable, Env, Rgba, Signal, after, effect};

use super::{BLINK_MS, Parts, SELECTION_ALPHA, is_read_only, read};

/// Each line break in `b` (`\r\n`, `\r` or `\n`) becomes one space, the selection and the
/// composition moving with the text (see [`EditBuffer::collapse_line_breaks`]).
pub(super) fn strip_newlines(b: &mut EditBuffer) {
    b.collapse_line_breaks();
}

/// Selects the word at `at`, or all of a masked secret, whose words must not show.
pub(super) fn select_word(b: &mut EditBuffer, at: usize, masked: bool) {
    if masked {
        b.select_all();
    } else {
        b.select_word_at(at);
    }
}

/// Extends the selection from the long-pressed `word` to the whole word at `at`, keeping
/// `word` inside it: forwards from its start, or backwards from its end.
pub(super) fn extend_by_word(b: &mut EditBuffer, word: (usize, usize), at: usize, masked: bool) {
    if masked {
        b.select_all();
        return;
    }
    b.select_word_at(at);
    let w = b.selection();
    if w.start < word.0 {
        b.select(word.1, w.start);
    } else {
        b.select(word.0, w.end.max(word.1));
    }
}

/// Toggles `on` every [`BLINK_MS`], for as long as the scope current now lives.
fn blink(on: Signal<bool>) {
    after(BLINK_MS, move || {
        if let Some(shown) = on.try_get_untracked() {
            on.set(!shown);
            blink(on);
        }
    });
}

/// The text's editor: masked while a secret is hidden, the caret drawn while the field has the
/// focus, no selection and no read-only value, and the selection and the composition shown only while focused.
///
/// The blink changes the caret's colour, not whether it is drawn: the caret quad is in every
/// frame of a focused field, transparent in the off half. A quad that came and went would
/// change the draw position of everything after it, and the renderer would see the whole screen
/// change on every blink; a colour change touches only the caret's own bytes.
pub(super) fn attach_editable(cx: &mut BuildCx, parts: Parts) -> Editable {
    let Parts {
        text,
        buffer,
        secret,
        revealed,
        blink_on,
        focused,
        source,
        read_only,
        ..
    } = parts;
    cx.editable(
        text,
        buffer,
        move || secret && !revealed.get(),
        move || {
            focused.get() && !is_read_only(read_only) && read(buffer, |b| b.selection().is_empty())
        },
        move || {
            let theme = source.get();
            let c = theme.colors;
            let p = c.primary;
            let chosen = c.get(theme.controls.accent_fill);
            let caret_alpha = if blink_on.get() { p.3 } else { 0 };
            EditColors::new(
                Rgba(p.0, p.1, p.2, caret_alpha),
                // An unfocused field keeps its selection but does not show it:
                // only the field being edited shows one, as on Android.
                if focused.get() {
                    Rgba(chosen.0, chosen.1, chosen.2, SELECTION_ALPHA)
                } else {
                    Rgba(0, 0, 0, 0)
                },
                // Only the focused field's keyboard composes: a range app code marks on
                // another field is not underlined.
                if focused.get() {
                    c.on_surface
                } else {
                    Rgba(0, 0, 0, 0)
                },
            )
        },
    )
}

/// Whether the app's window has the keyboard: it is the active one, and no sheet or panel over it
/// took the keys. Always true on a host that does not tell, a phone's among them.
pub(super) fn has_keyboard(env: Env) -> bool {
    env.window_active.get() && env.window_focused.get()
}

/// Keeps the caret blinking while the field has one, in a window that has the keyboard. In another
/// the keys go elsewhere, so the caret is hidden and no timer runs, as in AppKit.
pub(super) fn keep_blinking(p: Parts) {
    let Parts {
        buffer,
        blink_on,
        focused,
        read_only,
        env,
        ..
    } = p;
    // The blink: solid on focus and on every change, then 500 ms on, 500 ms off. The
    // timers belong to this run, so the next run (or losing the focus) drops them.
    effect(move || {
        // A read-only field and one with a selection have no caret, so nothing blinks and no timer
        // runs. The buffer is read with no focus too: a focus move then allocates no subscription.
        let is_edited = focused.get() && !is_read_only(read_only);
        let on = read(buffer, |b| b.selection().is_empty()) && is_edited;
        // A field with no caret does not ask, so the window's change repaints nothing in it.
        let hidden = on && !has_keyboard(env);
        if blink_on.get_untracked() == hidden {
            blink_on.set(!hidden);
        }
        if on && !hidden {
            blink(blink_on);
        }
    });
}
