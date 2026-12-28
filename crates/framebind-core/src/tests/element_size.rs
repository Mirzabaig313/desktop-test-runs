//! What an element costs in memory. A long list has thousands, and most only lay out or hold a
//! text.

use std::rc::Rc;

use super::{FRAME_NS, body, painter, sized, slot, take};
use crate::element::Element;
use crate::{App, BuildCx, PointerEvent, PointerPhase};

fn tap(app: &mut App, x: f32, y: f32) {
    for phase in [PointerPhase::Down, PointerPhase::Up] {
        app.pointer(PointerEvent::touch(phase, 0, x, y, FRAME_NS));
    }
}

#[test]
fn an_element_is_small() {
    // A part that few elements have belongs into `Rare`, or into a box of its own.
    assert!(size_of::<Element>() <= 568, "{}", size_of::<Element>());
}

#[test]
fn only_an_element_with_a_handler_holds_the_rare_parts() {
    let (plain, words, button) = (slot(), slot(), slot());
    let mut app = App::new(painter(), {
        let (plain, words, button) = (Rc::clone(&plain), Rc::clone(&words), Rc::clone(&button));
        move || {
            move |cx: &mut BuildCx| {
                let root = cx.element();
                let text = cx.text(|| "Paid".to_owned(), body);
                let tappable = cx.element();
                cx.bind_layout(tappable, || sized(100.0, 40.0));
                cx.on_tap(tappable, || {});
                cx.set_children(root, &[text, tappable]);
                plain.set(Some(root));
                words.set(Some(text));
                button.set(Some(tappable));
                root
            }
        }
    });
    app.set_viewport(400, 400, 1.0);
    app.frame(0);
    assert!(app.has_rare_parts(take(&button)));

    // Input that looks for a handler and finds none makes nothing.
    tap(&mut app, 5.0, 5.0);
    tap(&mut app, 300.0, 300.0);
    app.hover(5.0, 5.0, FRAME_NS);
    app.activate(take(&plain));
    app.frame(FRAME_NS);
    for e in [take(&plain), take(&words)] {
        assert!(!app.has_rare_parts(e));
    }
}
