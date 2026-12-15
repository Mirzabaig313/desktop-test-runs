//! The focus ring shows only on an element a user could focus: a focused element whose
//! semantics turn [disabled](crate::Semantics::disabled) loses its ring until it is enabled
//! again.

use crate::testing;
use std::cell::Cell;
use std::rc::Rc;

use framebind_render::instances::QuadInstance;

use super::{SECOND_NS, painter, sized};
use crate::{App, BuildCx, ElementId, Key, KeyEvent, Modifiers, Semantics, Signal, signal};

const NONE: Modifiers = Modifiers {
    shift: false,
    ctrl: false,
    alt: false,
    meta: false,
};

/// The quads that look like a focus ring at scale 1: no fill, a border 2 dp wide.
fn rings(app: &mut App, now: i64) -> Option<Vec<QuadInstance>> {
    let frame = app.frame(now)?;
    Some(
        testing::instances(&frame.scene)
            .quads
            .into_iter()
            .filter(|q| q.fill[3] == 0.0 && (q.border_width - 2.0).abs() < 1e-3)
            .collect(),
    )
}

#[test]
fn a_focused_element_that_turns_disabled_shows_no_ring() {
    let out = Rc::new(Cell::new(None));
    let o = out.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let disabled = signal(false);
            let e = cx.element();
            cx.bind_layout(e, || sized(40.0, 20.0));
            cx.on_tap(e, || {});
            cx.bind_semantics(e, move || Semantics {
                disabled: disabled.get(),
                ..Semantics::default()
            });
            o.set(Some((e, disabled, cx.env().focus)));
            e
        }
    });
    let (e, disabled, focus): (ElementId, Signal<bool>, _) = out.get().expect("built");
    app.set_viewport(400, 600, 1.0);
    assert!(app.frame(0).is_some());

    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    assert_eq!(app.update(move || focus.get_untracked()), Some(e));
    assert_eq!(rings(&mut app, SECOND_NS).expect("a frame").len(), 1);

    // Disabled while it has the focus: the ring goes, in a repaint.
    app.update(move || disabled.set(true));
    let ring = rings(&mut app, 2 * SECOND_NS).expect("the ring's removal repaints");
    assert!(ring.is_empty(), "no ring on a disabled element");

    // Enabled again, still focused and still in key mode: the ring comes back.
    app.update(move || disabled.set(false));
    assert_eq!(app.update(move || focus.get_untracked()), Some(e));
    let ring = rings(&mut app, 3 * SECOND_NS).expect("the ring's return repaints");
    assert_eq!(ring.len(), 1);
}
