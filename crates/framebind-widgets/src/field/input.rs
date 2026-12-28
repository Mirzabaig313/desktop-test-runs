//! The field's text input: the keyboard, the filters, the menu actions and the change handler.

use framebind_core::{
    AutofillHint, BuildCx, Capitalize, EditBuffer, EditFilter, Editable, ElementId, EnterAction,
    InputConfig, InputKind, MenuAction, Signal, TextInputConfig, clipboard_copy, clipboard_cut,
    clipboard_paste, effect, untrack,
};

use super::autofill::check_hint;
use super::{AcceptChar, ChangeHandler, Parts, TextField, edit, is_read_only, read};

impl TextField {
    /// Whether the user can copy and cut. True by default. When false, the menu, the shortcuts and
    /// the software keyboard copy and cut nothing, a shown secret included. Selecting, typing and
    /// pasting still work.
    pub fn allow_copy(mut self, allowed: bool) -> Self {
        self.copy_allowed = allowed;
        self
    }

    /// Takes only the characters for which `f` returns true, from typing, pasting and the software
    /// keyboard. Text that the app writes to the buffer is not filtered. `f` runs before
    /// [`max_chars`](TextField::max_chars) cuts the rest.
    ///
    /// A line break reaches `f` as `'\n'` or `'\r'` in a [multiline](TextField::multiline) field,
    /// and as the space it becomes in a one-line field.
    pub fn accept(mut self, f: impl Fn(char) -> bool + 'static) -> Self {
        self.accept = Some(Box::new(f));
        self
    }

    /// Takes at most `n` characters, counted as grapheme clusters: a letter with its accent is one.
    /// A longer paste is cut to the room left. Text that the app writes to the buffer is not cut.
    pub fn max_chars(mut self, n: usize) -> Self {
        self.max_chars = Some(n);
        self
    }
}

/// A one-line field turns a line break into a space only after the insertion, so `accept` is asked
/// about the space.
pub(super) fn set_filter(
    cx: &mut BuildCx,
    field: ElementId,
    accept: Option<AcceptChar>,
    max_chars: Option<usize>,
    multiline: bool,
) {
    if accept.is_none() && max_chars.is_none() {
        return;
    }
    let mut filter = EditFilter::new();
    if let Some(accept) = accept {
        filter = filter.with_accept(move |c| {
            let seen = if !multiline && matches!(c, '\n' | '\r') {
                ' '
            } else {
                c
            };
            accept(seen)
        });
    }
    if let Some(n) = max_chars {
        filter = filter.with_max_chars(n);
    }
    cx.set_edit_filter(field, filter);
}

/// Calls `on_change` after each change of the text. A one-line field replaces its line breaks
/// first.
pub(super) fn notify_changes(p: Parts, editable: Editable, mut on_change: Option<ChangeHandler>) {
    let Parts {
        buffer,
        multiline,
        secret,
        ..
    } = p;
    let mut seen: Option<u64> = None;
    effect(move || {
        let revision = read(buffer, EditBuffer::revision);
        if seen == Some(revision) {
            return;
        }
        if !multiline && read(buffer, |b| b.text().contains(['\n', '\r'])) {
            // This change runs the effect again. Only a secret buffer wipes the text it replaces,
            // so a secret field's buffer turns secret first.
            edit(buffer, |b| {
                if secret {
                    b.make_secret();
                }
                b.collapse_line_breaks();
            });
            return;
        }
        let first = seen.is_none();
        seen = Some(revision);
        if let Some(f) = on_change.as_mut().filter(|_| !first) {
            // A copy, so `f` may change the buffer.
            editable.with_text(|t| untrack(|| f(t)));
        }
    });
}

/// `takes` is the kind of a plain one-line field, and the hint.
pub(super) fn connect_text_input(
    cx: &mut BuildCx,
    p: Parts,
    editable: Editable,
    takes: (InputKind, Option<AutofillHint>),
    capitalize: Option<Capitalize>,
    action: Option<(EnterAction, Box<dyn FnMut()>)>,
) {
    let Parts {
        field,
        buffer,
        secret,
        multiline,
        revealed,
        copy_allowed,
        read_only,
        ..
    } = p;
    let (enter, on_action) = match action {
        Some((a, mut f)) => (
            a,
            Some(Box::new(move |_: EnterAction| f()) as Box<dyn FnMut(EnterAction)>),
        ),
        None => (EnterAction::Default, None),
    };
    let (kind, hint) = takes;
    let field_kind = move |revealed: bool| {
        if secret {
            InputKind::Secret { revealed }
        } else if multiline {
            InputKind::Multiline
        } else {
            kind
        }
    };
    check_hint(p, field_kind(false), hint);
    let mut config = TextInputConfig::new(editable, buffer, move || {
        let config = InputConfig::new(
            field_kind(secret && revealed.get()),
            enter,
            !secret,
            match (capitalize, kind) {
                _ if secret => Capitalize::None,
                (Some(c), _) => c,
                (None, InputKind::Text) => Capitalize::Sentences,
                (None, _) => Capitalize::None,
            },
        )
        .with_read_only(is_read_only(read_only))
        .with_copy_allowed(copy_allowed);
        match hint {
            Some(hint) => config.with_autofill(hint),
            None => config,
        }
    })
    .with_on_menu(move |m| {
        let read_only = untrack(|| is_read_only(read_only));
        menu(m, buffer, secret, revealed, copy_allowed, read_only);
    });
    // `with_on_action` would box it again.
    config.on_action = on_action;
    cx.text_input(field, config);
}

/// Runs a menu action. The field's menu, the software keyboard's and the shortcuts all come through
/// here, so the rules for secrets hold for each of them.
pub(crate) fn menu(
    m: MenuAction,
    buffer: Signal<EditBuffer>,
    secret: bool,
    revealed: Signal<bool>,
    copy_allowed: bool,
    read_only: bool,
) {
    if !buffer.is_alive() {
        return;
    }
    if read_only && matches!(m, MenuAction::Cut | MenuAction::Paste) {
        return;
    }
    if !copy_allowed && matches!(m, MenuAction::Copy | MenuAction::Cut) {
        return;
    }
    match m {
        MenuAction::Copy => read(buffer, |b| {
            let secret = secret || b.is_secret();
            if !b.selection().is_empty() && !(secret && !revealed.get_untracked()) {
                clipboard_copy(b.selected_text(), secret);
            }
        }),
        MenuAction::Cut => {
            if secret || read(buffer, EditBuffer::is_secret) {
                return;
            }
            // The text goes once the platform has it on the clipboard.
            clipboard_cut(buffer);
        }
        MenuAction::Paste => clipboard_paste(),
        MenuAction::SelectAll => edit(buffer, EditBuffer::select_all),
    }
}
