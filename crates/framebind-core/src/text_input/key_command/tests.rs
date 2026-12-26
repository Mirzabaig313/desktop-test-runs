//! `KeyCommand`'s `Debug`: it never shows a typed character (rule 7).

use framebind_text::CaretMotion;

use super::KeyCommand;
use crate::MenuAction;

#[test]
fn debug_hides_the_inserted_character() {
    let shown = format!("{:?}", KeyCommand::Insert('q'));
    assert_eq!(shown, "Insert(_)");
    assert!(!shown.contains('q'), "the character is not shown");
    assert_eq!(format!("{:?}", KeyCommand::Insert('\n')), "Insert(_)");
}

#[test]
fn debug_shows_the_commands_that_hold_no_text() {
    assert_eq!(
        format!("{:?}", KeyCommand::Move(CaretMotion::WordLeft, true)),
        "Move(WordLeft, true)"
    );
    assert_eq!(
        format!("{:?}", KeyCommand::Line(-1, false)),
        "Line(-1, false)"
    );
    assert_eq!(
        format!("{:?}", KeyCommand::Edge(true, false)),
        "Edge(true, false)"
    );
    assert_eq!(format!("{:?}", KeyCommand::Backspace), "Backspace");
    assert_eq!(format!("{:?}", KeyCommand::Delete), "Delete");
    assert_eq!(format!("{:?}", KeyCommand::Action), "Action");
    assert_eq!(
        format!("{:?}", KeyCommand::Menu(MenuAction::Paste)),
        "Menu(Paste)"
    );
}
