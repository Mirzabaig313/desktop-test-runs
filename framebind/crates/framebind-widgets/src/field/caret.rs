//! The caret and the selection.

use framebind_core::{BuildCx, EditBuffer, EditColors, Editable, Env, Rgba, Signal, after, effect};

use super::{BLINK_MS, Parts, SELECTION_ALPHA, is_read_only, read};

/// Selects the word at `at`, or all of a masked secret, whose words must not show.
pub(super) fn select_word(b: &mut EditBuffer, at: usize, masked: bool) {
    if masked {
        b.select_all();
    } else {
        b.select_word_at(at);
    }
}

/// Extends the selection from the long-pressed `word` to the whole word at `at`.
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

/// Toggles `on` every [`BLINK_MS`] while the current scope lives.
fn blink(on: Signal<bool>) {
    after(BLINK_MS, move || {
        if let Some(shown) = on.try_get_untracked() {
            on.set(!shown);
            blink(on);
        }
    });
}

/// The text's editor. The caret, the selection and the composition show only while the field has
/// the focus.
///
/// The blink makes the caret transparent and does not remove it. Without its quad everything after
/// it would move in the scene, and the renderer would repaint the whole screen on every blink.
pub(super) fn attach_editable(cx: &mut BuildCx, parts: Parts) -> Editable {
    let Parts {
        text,
        buffer,
        blink_on,
        focused,
        source,
        read_only,
        ..
    } = parts;
    cx.editable(
        text,
        buffer,
        move || parts.is_masked(),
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
                // As on Android.
                if focused.get() {
                    Rgba(chosen.0, chosen.1, chosen.2, SELECTION_ALPHA)
                } else {
                    Rgba(0, 0, 0, 0)
                },
                // Only the focused field's keyboard composes. A range that the app marks elsewhere
                // has no underline.
                if focused.get() {
                    c.on_surface
                } else {
                    Rgba(0, 0, 0, 0)
                },
            )
        },
    )
}

/// Whether the app's window has the keyboard. Always true on a platform that does not report it,
/// such as a phone.
pub(super) fn has_keyboard(env: Env) -> bool {
    env.window_active.get() && env.window_focused.get()
}

/// Blinks the caret while the field has one. In a window without the keyboard the caret is hidden
/// and no timer runs, as in AppKit.
pub(super) fn keep_blinking(p: Parts) {
    let Parts {
        buffer,
        blink_on,
        focused,
        read_only,
        env,
        ..
    } = p;
    // The timers belong to one run of the effect, and the next run drops them.
    effect(move || {
        // The buffer is read without the focus too, so that moving the focus allocates no
        // subscription.
        let is_edited = focused.get() && !is_read_only(read_only);
        let on = read(buffer, |b| b.selection().is_empty()) && is_edited;
        // Without a caret this does not subscribe to the window.
        let hidden = on && !has_keyboard(env);
        if blink_on.get_untracked() == hidden {
            blink_on.set(!hidden);
        }
        if on && !hidden {
            blink(blink_on);
        }
    });
}
