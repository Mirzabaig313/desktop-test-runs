//! [`TextField::error`], the line under the box that shows it, and its announcement.

use framebind_core::{
    BuildCx, Dimension, ElementId, LayoutFrame, LayoutStyle, Memo, Offsets, Position, Signal,
    Urgency, announce, effect, memo, reveal_focus_again, untrack,
};

use super::{Parts, TextField};
use crate::containers::hidden;
use crate::theme::{SPACE, TypeRole};

impl TextField {
    /// Shows a message under the field while `message` returns one, such as "Enter an email
    /// address". The closure follows the signals it reads.
    ///
    /// The line adds a margin below the field, so what follows moves down. The keyboard keeps the
    /// line of the focused field in view. Screen readers read the message as the field's error, and
    /// announce it when it appears or changes.
    ///
    /// Never put what the user typed into the message, nor anything that hints at a secret.
    pub fn error(mut self, message: impl Fn() -> Option<String> + 'static) -> Self {
        self.error = Some(Box::new(message));
        self
    }
}

#[derive(Clone, Copy)]
pub(super) struct ErrorLine {
    /// An absolute child of the box.
    pub(super) line: ElementId,
    /// As tall as the line.
    pub(super) frame: Signal<LayoutFrame>,
    pub(super) shown: Memo<bool>,
}

/// The message's height as last laid out, or 0 without one.
fn line_height(line: ErrorLine) -> f32 {
    if line.shown.get() {
        line.frame.get().h
    } else {
        0.0
    }
}

/// The room under the box, in dp. Read it inside the box's layout binding.
pub(super) fn room_below(line: Option<ErrorLine>) -> f32 {
    match line {
        Some(l) if l.shown.get() => line_height(l) + SPACE.xs,
        _ => 0.0,
    }
}

/// The line for the app's error `message`. The eye's `notice` shows in its place while there is
/// one. The line is hidden from screen readers, since the box carries the message.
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
    // The layout gives an absolute child with an auto height only the room left in its parent,
    // which is none below the box. So the text sits in the line's flow and never shrinks. Without a
    // message it is held at 0, as an empty text is one line tall.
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
    // Touches on the message reach what is below it, not the field.
    cx.set_pass_through(line, true);
    cx.set_pass_through(text, true);
    if let Some(message) = message {
        announce_each_new(message);
    }
    // The keyboard must not cover the message.
    cx.bind_reveal_below(field, move || room_below(Some(error_line)));
    reveal_when_shown(field, focus, shown);
    error_line
}

/// Reveals the focused field again when its message appears. The reveal reads the line's height
/// after the next layout.
fn reveal_when_shown(field: ElementId, focus: Signal<Option<ElementId>>, shown: Memo<bool>) {
    effect(move || {
        if shown.get() && untrack(|| focus.get()) == Some(field) {
            reveal_focus_again();
        }
    });
}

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

/// Announces each new message. One that was cleared and returns is announced again.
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
