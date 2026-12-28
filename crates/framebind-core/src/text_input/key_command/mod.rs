//! What a hardware key does in the focused field.

use std::fmt;

use framebind_text::CaretMotion;

#[cfg(doc)]
use framebind_text::EditBuffer;

use super::{FieldKeyRules, Key, MenuAction, Modifiers};

/// What a key does in the focused field. `Debug` hides the character of an `Insert`.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum KeyCommand {
    /// An [`EditBuffer::move_caret`]. The flag extends the selection, as in the next two.
    Move(CaretMotion, bool),
    /// Down by this many lines, or up when negative.
    Line(i32, bool),
    /// To the end of the line, or to its start when the first flag is false.
    Edge(bool, bool),
    Backspace,
    Delete,
    Insert(char),
    Action,
    Menu(MenuAction),
}

impl fmt::Debug for KeyCommand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            KeyCommand::Move(motion, extend) => {
                f.debug_tuple("Move").field(motion).field(extend).finish()
            }
            KeyCommand::Line(lines, extend) => {
                f.debug_tuple("Line").field(lines).field(extend).finish()
            }
            KeyCommand::Edge(end, extend) => {
                f.debug_tuple("Edge").field(end).field(extend).finish()
            }
            KeyCommand::Backspace => f.write_str("Backspace"),
            KeyCommand::Delete => f.write_str("Delete"),
            KeyCommand::Insert(_) => f.write_str("Insert(_)"),
            KeyCommand::Action => f.write_str("Action"),
            KeyCommand::Menu(action) => f.debug_tuple("Menu").field(action).finish(),
        }
    }
}

/// Maps a key as Android's `ArrowKeyMovementMethod` and `TextView` do. `rules` adds the keys that
/// only some platforms have. `None` for a key the field leaves alone.
pub(crate) fn key_command(
    key: Key,
    mods: Modifiers,
    multiline: bool,
    rules: FieldKeyRules,
) -> Option<KeyCommand> {
    if rules.clipboard_keys
        && let Some(action) = clipboard_key(key, mods)
    {
        return Some(KeyCommand::Menu(action));
    }
    let shift = mods.shift;
    let word = mods.ctrl;
    Some(match key {
        Key::Left if word => KeyCommand::Move(CaretMotion::WordLeft, shift),
        Key::Right if word => KeyCommand::Move(CaretMotion::WordRight, shift),
        Key::Left => KeyCommand::Move(CaretMotion::Left, shift),
        Key::Right => KeyCommand::Move(CaretMotion::Right, shift),
        Key::Up => KeyCommand::Line(-1, shift),
        Key::Down => KeyCommand::Line(1, shift),
        Key::Home if word => KeyCommand::Move(CaretMotion::Start, shift),
        Key::End if word => KeyCommand::Move(CaretMotion::End, shift),
        Key::Home => KeyCommand::Edge(false, shift),
        Key::End => KeyCommand::Edge(true, shift),
        Key::Backspace => KeyCommand::Backspace,
        Key::Delete => KeyCommand::Delete,
        Key::Enter if multiline => KeyCommand::Insert('\n'),
        Key::Enter => KeyCommand::Action,
        Key::Tab
        | Key::Escape
        | Key::ContextMenu
        | Key::PageUp
        | Key::PageDown
        | Key::Insert
        | Key::F(_) => return None,
        // Checked before Ctrl, because Ctrl+Alt with a character is a shortcut of the app.
        Key::Char(_) if mods.alt && rules.alt_shortcuts => return None,
        Key::Char(c) if mods.ctrl => match c.to_ascii_lowercase() {
            'a' => KeyCommand::Menu(MenuAction::SelectAll),
            'c' => KeyCommand::Menu(MenuAction::Copy),
            'x' => KeyCommand::Menu(MenuAction::Cut),
            'v' => KeyCommand::Menu(MenuAction::Paste),
            _ => return None,
        },
        // Meta shortcuts belong to the system.
        Key::Char(_) if mods.meta => return None,
        Key::Char(c) if c.is_control() => return None,
        Key::Char(c) => KeyCommand::Insert(c),
    })
}

/// The clipboard keys with Insert and Delete ([`FieldKeyRules::clipboard_keys`]). They count only
/// with exactly their own modifier.
fn clipboard_key(key: Key, mods: Modifiers) -> Option<MenuAction> {
    let only_shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    let only_ctrl = Modifiers {
        ctrl: true,
        ..Modifiers::default()
    };
    match key {
        Key::Insert if mods == only_shift => Some(MenuAction::Paste),
        Key::Insert if mods == only_ctrl => Some(MenuAction::Copy),
        Key::Delete if mods == only_shift => Some(MenuAction::Cut),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
