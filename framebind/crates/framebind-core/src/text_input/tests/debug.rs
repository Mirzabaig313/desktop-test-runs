//! What the keyboard's types print with `Debug` (rule 7): never a position in the text, and a
//! length only where the type knows the text is not a secret.

use framebind_text::EditBuffer;

use super::config;
use crate::text_input::{Goal, Reported};
use crate::{ImeEdit, ImeSelection, InputKind, PlatformRequest};

const SELECTION: ImeSelection = ImeSelection {
    start: 3,
    end: 7,
    composing: Some((1, 2)),
};

#[test]
fn what_cannot_know_its_text_prints_no_length() {
    // A selection or an edit from the keyboard does not know whether its field is a secret.
    assert_eq!(format!("{SELECTION:?}"), "ImeSelection { .. }");
    let commit = ImeEdit::Commit {
        text: "hunter2".into(),
        cursor: 1,
    };
    assert_eq!(format!("{commit:?}"), "Commit { .. }");
    let compose = ImeEdit::Compose {
        text: "hun".into(),
        cursor: -1,
    };
    assert_eq!(format!("{compose:?}"), "Compose { .. }");
    let region = ImeEdit::ComposeRegion { start: 2, end: 5 };
    assert_eq!(format!("{region:?}"), "ComposeRegion { .. }");
    let select = ImeEdit::SetSelection { start: 2, end: 5 };
    assert_eq!(format!("{select:?}"), "SetSelection { .. }");
    let delete = ImeEdit::DeleteSurrounding {
        before: 3,
        after: 1,
    };
    assert_eq!(format!("{delete:?}"), "DeleteSurrounding { .. }");
    let delete = ImeEdit::DeleteSurroundingCodePoints {
        before: 3,
        after: 1,
    };
    assert_eq!(format!("{delete:?}"), "DeleteSurroundingCodePoints { .. }");
    assert_eq!(
        format!("{:?}", PlatformRequest::SelectionChanged(SELECTION)),
        "SelectionChanged(ImeSelection { .. })"
    );
    let goal = Goal {
        x: 12.5,
        focus: 3,
        revision: 8,
    };
    assert_eq!(format!("{goal:?}"), "Goal { revision: 8, .. }");
}

#[test]
fn plain_field_prints_lengths_and_secret_none() {
    let start = |kind| PlatformRequest::StartInput {
        config: config(kind),
        selection: SELECTION,
        len_utf16: 9,
        focus_moved: true,
    };
    let plain = format!("{:?}", start(InputKind::Text));
    assert!(
        plain.contains("selection: ImeSelection { .. }, len_utf16: 9"),
        "{plain}"
    );
    let secret = format!("{:?}", start(InputKind::Secret { revealed: true }));
    assert!(
        !secret.contains("len_utf16") && secret.ends_with(".. }"),
        "{secret}"
    );

    let copy = |sensitive| PlatformRequest::Copy {
        text: "hunter2".into(),
        sensitive,
        serial: 4,
    };
    assert_eq!(
        format!("{:?}", copy(false)),
        "Copy { len: 7, sensitive: false, serial: 4 }"
    );
    assert_eq!(
        format!("{:?}", copy(true)),
        "Copy { sensitive: true, serial: 4, .. }"
    );

    let mut b = EditBuffer::new("hunter2");
    b.select(1, 4);
    let reported = Reported::of(config(InputKind::Text), &b);
    assert_eq!(
        format!("{reported:?}"),
        format!(
            "Reported {{ config: {:?}, revision: {}, selection_len: 3, .. }}",
            reported.config,
            b.revision()
        )
    );
    let reported = Reported::of(config(InputKind::Secret { revealed: true }), &b);
    assert_eq!(
        format!("{reported:?}"),
        format!(
            "Reported {{ config: {:?}, revision: {}, .. }}",
            reported.config,
            b.revision()
        )
    );
}
