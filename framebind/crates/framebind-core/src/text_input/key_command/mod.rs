//! What a hardware key does in the focused field, as Android's text views map it.

use std::fmt;

use framebind_text::Motion;

// Named only by the doc links.
#[cfg(doc)]
use framebind_text::EditBuffer;

use super::{Key, MenuAction, Modifiers};

/// What a key does in the focused field. `None`: not handled. `Debug` hides the character of
/// an `Insert` (rule 7: it is typed text).
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum KeyCommand {
    /// An [`EditBuffer::move_caret`], extending when the flag is set.
    Move(Motion, bool),
    /// Lines down (up when negative), extending when the flag is set.
    Line(i32, bool),
    /// To the line's start (`false`) or end (`true`), extending when the second flag is set.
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

/// Maps a key to its command, as Android's `ArrowKeyMovementMethod` and `TextView` shortcuts
/// do: Ctrl with the arrows moves by word, with Home/End to the text's ends; Ctrl+A/C/X/V are
/// menu actions; Enter is the action in a one-line field and a newline in a multiline one.
pub(crate) fn key_command(key: Key, mods: Modifiers, multiline: bool) -> Option<KeyCommand> {
    let shift = mods.shift;
    let word = mods.ctrl;
    Some(match key {
        Key::Left if word => KeyCommand::Move(Motion::WordLeft, shift),
        Key::Right if word => KeyCommand::Move(Motion::WordRight, shift),
        Key::Left => KeyCommand::Move(Motion::Left, shift),
        Key::Right => KeyCommand::Move(Motion::Right, shift),
        Key::Up => KeyCommand::Line(-1, shift),
        Key::Down => KeyCommand::Line(1, shift),
        Key::Home if word => KeyCommand::Move(Motion::Start, shift),
        Key::End if word => KeyCommand::Move(Motion::End, shift),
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
        Key::Char(c) if mods.ctrl => match c.to_ascii_lowercase() {
            'a' => KeyCommand::Menu(MenuAction::SelectAll),
            'c' => KeyCommand::Menu(MenuAction::Copy),
            'x' => KeyCommand::Menu(MenuAction::Cut),
            'v' => KeyCommand::Menu(MenuAction::Paste),
            _ => return None,
        },
        // Meta shortcuts are the system's; control characters come as their own keys.
        Key::Char(_) if mods.meta => return None,
        Key::Char(c) if c.is_control() => return None,
        Key::Char(c) => KeyCommand::Insert(c),
    })
}

#[cfg(test)]
mod tests;
