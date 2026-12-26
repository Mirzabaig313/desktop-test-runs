//! `PlatformRequest::StartInput::focus_moved`: true only when the focus came to the field, so a
//! host shows the keyboard then and not for a restart on the field that already had it (a
//! keyboard the user closed stays closed).

use super::{TOP_A, TOP_B, fields};
use crate::{EditBuffer, InputKind, PlatformRequest};

fn moved(requests: &[PlatformRequest]) -> Vec<bool> {
    requests
        .iter()
        .filter_map(|r| match r {
            PlatformRequest::StartInput { focus_moved, .. } => Some(*focus_moved),
            _ => None,
        })
        .collect()
}

#[test]
fn a_start_after_the_focus_moved_says_so() {
    let mut f = fields(EditBuffer::new("abc"), InputKind::Text);
    f.tap(TOP_A);
    assert_eq!(moved(&f.app.take_requests()), [true], "focus came to a");
    f.tap(TOP_B);
    assert_eq!(moved(&f.app.take_requests()), [true], "focus moved to b");
}

#[test]
fn a_restart_on_the_same_field_says_the_focus_did_not_move() {
    let mut f = fields(EditBuffer::new("abc"), InputKind::Text);
    f.focus_a();
    // Text changed behind the keyboard's back: the field restarts input.
    f.edit(f.a, |b| b.insert("!"));
    assert_eq!(moved(&f.app.take_requests()), [false], "text changed");
    // Its config changed: it restarts again.
    let kind = f.a.kind;
    f.app.update(move || kind.set(InputKind::Email));
    assert_eq!(moved(&f.app.take_requests()), [false], "config changed");
}
