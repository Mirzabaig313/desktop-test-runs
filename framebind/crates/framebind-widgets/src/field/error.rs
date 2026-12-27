//! The field's error: [`TextField::error`], the line under the box that shows the message, and
//! its announcement.

use framebind_core::{
    BuildCx, Dimension, ElementId, LayoutFrame, LayoutStyle, Memo, Offsets, Position, Signal,
    Urgency, announce, effect, memo, reveal_focus_again, untrack,
};

use super::{Parts, TextField};
use crate::containers::hidden;
use crate::theme::{SPACE, TypeRole};

impl TextField {
    /// A message shown under the field while `message` gives one ("Enter an email address"),
    /// following what `message` reads: in `Danger` caption type, `SPACE.xs` under the box,
    /// from its left edge and wrapping to its width. While it shows, the field takes the
    /// line's height and `SPACE.xs` more room below it, so what follows moves down; with no
    /// message the field looks and lays out as one without an error. The box is still what
    /// the field's build returns, and its border does not change. The room is a margin under
    /// the box: inside a parent of fixed height, a message that appears overflows it. A
    /// focused field's keyboard reveal reaches the bottom of the line, and is asked for again
    /// when the line appears under a focused field.
    ///
    /// To accessibility services the message is the field's error (its description, with the
    /// field marked invalid), read with the field and never as a text of its own; it is
    /// announced once, assertively, when it appears (a message there when the field is built
    /// too) or changes to another message, not when it clears or the same message is set
    /// again; a message that returns after it cleared is announced again. A touch on the line
    /// reaches what is below it, never the field. Showing, changing and clearing it rebuild
    /// nothing.
    ///
    /// The message is the app's text, never the field's: do not put what the user typed in
    /// it, and on a [`secret_field`](crate::secret_field) give nothing that hints at the
    /// secret. The field never reads its own text into it.
    pub fn error(mut self, message: impl Fn() -> Option<String> + 'static) -> Self {
        self.error = Some(Box::new(message));
        self
    }
}

/// The error line the build made: its element, its text's frame and whether it shows a
/// message.
#[derive(Clone, Copy)]
pub(super) struct ErrorLine {
    /// The line, an absolutely placed child of the box.
    pub(super) line: ElementId,
    /// The message's layout frame: its height is the line's.
    pub(super) frame: Signal<LayoutFrame>,
    /// A message shows.
    pub(super) shown: Memo<bool>,
}

/// The line's height while a message shows, in dp: the message's, as last laid out; else 0.
fn line_height(line: ErrorLine) -> f32 {
    if line.shown.get() {
        line.frame.get().h
    } else {
        0.0
    }
}

/// The room the line takes under the box, in dp: its height and `SPACE.xs` while a message
/// shows, else 0. Read inside the box's layout binding.
pub(super) fn room_below(line: Option<ErrorLine>) -> f32 {
    match line {
        Some(l) if l.shown.get() => line_height(l) + SPACE.xs,
        _ => 0.0,
    }
}

/// Makes the line under the box for the app's error `message` and the eye's `notice`, which shows in its
/// place, in `OnSurfaceMuted`, while it gives one: caption type, placed
/// `SPACE.xs` under the box and 0 tall with no message, hidden from accessibility (the box
/// carries the message), passing touches through, and inside the reveal of the focused
/// field's caret (asked for again when the line appears under a focused field); and the
/// effect that announces each new error (the eye announces its own).
pub(super) fn build_error_line(
    cx: &mut BuildCx,
    p: Parts,
    message: Option<Memo<Option<String>>>,
    notice: Option<Memo<Option<String>>>,
) -> ErrorLine {
    let Parts {
        field,
        source,
        focus,
        ..
    } = p;
    let is_notice = move || notice.is_some_and(|n| n.with(Option::is_some));
    let shown = memo(move || is_notice() || message.is_some_and(|m| m.with(Option::is_some)));
    let text = cx.text(
        move || {
            let from = if is_notice() { notice } else { message };
            from.and_then(|m| m.get()).unwrap_or_default()
        },
        move || {
            let t = source.get();
            (
                t.type_scale.get(TypeRole::Caption).text_style(),
                if is_notice() {
                    t.colors.on_surface_muted
                } else {
                    t.colors.danger
                },
            )
        },
    );
    // In the flow of the line and never shrunk, so it takes its own height whatever the
    // line's: the layout gives an absolute child with an auto height no more than the room
    // left in its parent's box, which is none under the box. With no message it is held at 0,
    // as an empty text still lays out one line tall.
    cx.bind_layout(text, move || LayoutStyle {
        shrink: 0.0,
        height: if shown.get() {
            Dimension::Auto
        } else {
            Dimension::Dp(0.0)
        },
        ..LayoutStyle::default()
    });
    let line = cx.element();
    cx.set_children(line, &[text]);
    let error_line = ErrorLine {
        line,
        frame: cx.frame_signal(text),
        shown,
    };
    place_line(cx, field, error_line);
    cx.bind_semantics(line, hidden);
    // A touch on the message reaches what is painted below it, never the field.
    cx.set_pass_through(line, true);
    cx.set_pass_through(text, true);
    if let Some(message) = message {
        announce_each_new(message);
    }
    // The keyboard's reveal of the caret also shows the line, so the keyboard does not
    // cover the message.
    cx.bind_reveal_below(field, move || room_below(Some(error_line)));
    reveal_when_shown(field, focus, shown);
    error_line
}

/// Asks for the focused field's reveal again each time its message appears, so a line that
/// shows under a field already focused (the usual order: typed, then checked) is shown too;
/// the reveal reads the line's room after the next paint lays it out.
fn reveal_when_shown(field: ElementId, focus: Signal<Option<ElementId>>, shown: Memo<bool>) {
    effect(move || {
        if shown.get() && untrack(|| focus.get()) == Some(field) {
            reveal_focus_again();
        }
    });
}

/// The line's layout: `SPACE.xs` under the box, as wide as it, and as tall as the message
/// (0 with none).
fn place_line(cx: &mut BuildCx, field: ElementId, error_line: ErrorLine) {
    let box_frame = cx.frame_signal(field);
    cx.bind_layout(error_line.line, move || LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            start: Some(0.0),
            end: Some(0.0),
            top: Some(box_frame.get().h + SPACE.xs),
            ..Offsets::default()
        },
        ..LayoutStyle::default()
    });
}

/// Announces `message` assertively each time it gives one that differs from the last it
/// announced; a cleared message forgets it, so the same one returning is announced again.
fn announce_each_new(message: Memo<Option<String>>) {
    let mut last: Option<String> = None;
    effect(move || match message.get() {
        Some(m) if last.as_deref() != Some(m.as_str()) => {
            announce(m.clone(), Urgency::Assertive);
            last = Some(m);
        }
        Some(_) => {}
        None => last = None,
    });
}
