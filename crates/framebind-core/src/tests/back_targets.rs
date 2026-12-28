//! The list of back handlers stays as long as the live handlers.

use std::rc::Rc;

use crate::{App, BackEvent, BuildCx, signal};

use super::{BackLog, back_target, painter, slot};

/// Each build registers two handlers on new elements, as a navigator and a dialog do.
#[test]
fn rebuilding_handlers_keeps_the_list_bounded() {
    let log: BackLog = Rc::default();
    let l = log.clone();
    let rebuild = slot::<crate::Signal<u32>>();
    let r = rebuild.clone();
    let mut app = App::new(painter(), move || {
        let n = signal(0_u32);
        r.set(Some(n));
        let on = signal(true);
        let l = l.clone();
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.on_back(root, on, |_| true);
            let l = l.clone();
            cx.bind_children(root, move |cx| {
                n.get();
                vec![
                    back_target(cx, "navigator", on, true, &l),
                    back_target(cx, "dialog", on, true, &l),
                ]
            });
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("frame");
    assert_eq!(app.back_target_count(), 3, "the root's and the build's two");

    let n = rebuild.get().expect("built");
    for i in 1..=200 {
        app.update(|| n.set(i));
        assert!(
            app.back_target_count() <= 3,
            "build {i}: {}",
            app.back_target_count()
        );
    }
    // The latest registered gets the event.
    log.borrow_mut().clear();
    assert!(app.back(BackEvent::Invoked));
    assert_eq!(*log.borrow(), [("dialog", BackEvent::Invoked)]);
}
