//! The field's text input: the keyboard's configuration and Enter action, the menu actions,
//! and the change handler.

use framebind_core::{
    BuildCx, Capitalize, EditBuffer, Editable, EnterAction, InputConfig, InputKind, MenuAction,
    Signal, TextInputConfig, clipboard_copy, clipboard_cut, clipboard_paste, effect, untrack,
};

use super::caret::strip_newlines;
use super::{ChangeHandler, Parts, TextField, edit, is_read_only, read};

impl TextField {
    /// Whether the field copies and cuts: `true` by default. With `false` its menu offers
    /// neither Copy nor Cut, and Ctrl+C, Ctrl+X and the software keyboard's Copy and Cut do
    /// nothing, a revealed [`secret_field`](crate::secret_field)'s too: nothing goes to the
    /// clipboard. Selecting, pasting and typing still work. With `true` a secret keeps its own
    /// rules (it never cuts, and copies only while revealed).
    pub fn allow_copy(mut self, allowed: bool) -> Self {
        self.copy_allowed = allowed;
        self
    }
}

/// Calls `on_change` after each change of the text, once a one-line field's text holds no
/// line break (which it replaces first).
pub(super) fn notify_changes(p: Parts, editable: Editable, on_change: Option<ChangeHandler>) {
    let Parts {
        buffer,
        multiline,
        secret,
        ..
    } = p;
    // One line holds no newline, and `on_change` sees each text once it holds none.
    let mut on_change = on_change;
    let mut seen: Option<u64> = None;
    effect(move || {
        let revision = read(buffer, EditBuffer::revision);
        if seen == Some(revision) {
            return;
        }
        if !multiline && read(buffer, |b| b.text().contains(['\n', '\r'])) {
            // Runs again for the new text. A secret field's buffer turns secret first: the
            // collapse rewrites the text, and only a secret buffer wipes the text it replaces.
            edit(buffer, |b| {
                if secret {
                    b.make_secret();
                }
                strip_newlines(b);
            });
            return;
        }
        let first = seen.is_none();
        seen = Some(revision);
        if let Some(f) = on_change.as_mut().filter(|_| !first) {
            // A copy, so `f` runs with no borrow of the buffer held (and may change it).
            editable.with_text(|t| untrack(|| f(t)));
        }
    });
}

/// The field's box as the text input: the keyboard to ask for, the Enter key's action, the
/// capitals, and the menu actions.
pub(super) fn connect_text_input(
    cx: &mut BuildCx,
    p: Parts,
    editable: Editable,
    kind: InputKind,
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
    cx.text_input(
        field,
        TextInputConfig {
            editable,
            buffer,
            input_config: Box::new(move || {
                InputConfig::new(
                    if secret {
                        InputKind::Secret {
                            revealed: revealed.get(),
                        }
                    } else if multiline {
                        InputKind::Multiline
                    } else {
                        kind
                    },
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
            }),
            on_action,
            on_menu: Some(Box::new(move |m| {
                let read_only = untrack(|| is_read_only(read_only));
                menu(m, buffer, secret, revealed, copy_allowed, read_only);
            })),
        },
    );
}

/// A menu action on the field: every one goes through here, from its own menu, the software
/// keyboard's menu and the Ctrl shortcuts. Without `copy_allowed` it never copies or cuts, a
/// revealed secret included. A secret never cuts, and copies (as sensitive) only while
/// revealed. A `read_only` field never cuts or pastes.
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
