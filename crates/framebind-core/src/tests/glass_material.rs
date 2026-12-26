//! [`Env::glass_material`]: the glass the app chose, which a look reads.

use std::cell::Cell;
use std::rc::Rc;

use super::{CARD, FRAME_NS, PAGE, filled, painter};
use crate::{App, BuildCx, Env, GlassMaterial};

#[test]
fn chosen_glass_material_repaints_its_readers() {
    let made: Rc<Cell<Option<Env>>> = Rc::default();
    let given = Rc::clone(&made);
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let env = cx.env();
            given.set(Some(env));
            let root = cx.element();
            cx.bind_visual(root, move || {
                let clear = env.glass_material.get() == GlassMaterial::Clear;
                filled(if clear { CARD } else { PAGE })
            });
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    assert!(app.frame(FRAME_NS).is_some(), "the first frame");
    let env = made.get().expect("built");
    let chosen = app.update(|| env.glass_material.get_untracked());
    assert_eq!(chosen, GlassMaterial::Regular, "at start");
    app.update(|| env.glass_material.set(GlassMaterial::Clear));
    assert!(app.frame(FRAME_NS).is_some(), "a choice repaints");
    assert!(app.frame(FRAME_NS).is_none(), "then nothing is asked");
}
