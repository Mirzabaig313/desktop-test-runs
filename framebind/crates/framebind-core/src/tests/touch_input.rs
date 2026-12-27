//! [`Env::touch_input`](crate::Env::touch_input): a finger's or a pen's press, against a mouse's and a
//! hardware key.

use std::cell::RefCell;
use std::rc::Rc;

use super::{host_fed_app, painter, placed};
use crate::{
    App, BuildCx, Density, Key, KeyEvent, Modifiers, PointerButton, PointerEvent, PointerKind,
    PointerPhase,
};

#[test]
fn touch_input_follows_the_last_press_or_key() {
    let (mut app, env) = host_fed_app();
    let press = |app: &mut crate::App, kind, button| {
        for phase in [PointerPhase::Down, PointerPhase::Up] {
            let e = PointerEvent::touch(phase, 0, 1.0, 1.0, 0);
            app.pointer(e.with_kind(kind).with_button(button));
        }
        app.update(|| env.touch_input.get_untracked())
    };
    let (primary, secondary) = (PointerButton::Primary, PointerButton::Secondary);
    assert!(app.update(|| env.touch_input.get_untracked()), "at start");
    assert!(!press(&mut app, PointerKind::Mouse, primary));
    assert!(press(&mut app, PointerKind::Touch, primary));
    assert!(!press(&mut app, PointerKind::Mouse, secondary));
    assert!(press(&mut app, PointerKind::Pen, primary));

    let key = KeyEvent::new(Key::Escape, Modifiers::default());
    app.key_event(key.with_soft(true));
    assert!(
        app.update(|| env.touch_input.get_untracked()),
        "a soft key is a finger's"
    );
    app.key_event(key);
    assert!(!app.update(|| env.touch_input.get_untracked()));
}

#[test]
fn an_on_down_handler_reads_the_press_it_is_called_for() {
    let seen: Rc<RefCell<Vec<bool>>> = Rc::default();
    let log = Rc::clone(&seen);
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let touch_input = cx.env().touch_input;
            let root = cx.element();
            cx.bind_layout(root, || placed(0.0, 0.0, 400.0, 800.0));
            cx.on_down(root, move || {
                log.borrow_mut().push(touch_input.get_untracked());
                false
            });
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("the first frame");
    for kind in [PointerKind::Mouse, PointerKind::Touch] {
        for phase in [PointerPhase::Down, PointerPhase::Up] {
            app.pointer(PointerEvent::touch(phase, 0, 1.0, 1.0, 0).with_kind(kind));
        }
    }
    assert_eq!(*seen.borrow(), [false, true]);
}

#[test]
fn touch_input_starts_as_the_density_says() {
    let (mut app, env) = host_fed_app();
    app.set_density(Density::Compact);
    assert!(!app.update(|| env.touch_input.get_untracked()));
    app.set_density(Density::Touch);
    assert!(app.update(|| env.touch_input.get_untracked()));
}

#[test]
fn a_second_pointer_that_starts_no_gesture_changes_nothing() {
    let (mut app, env) = host_fed_app();
    app.pointer(PointerEvent::touch(PointerPhase::Down, 0, 1.0, 1.0, 0));
    let second = PointerEvent::touch(PointerPhase::Down, 1, 1.0, 1.0, 0);
    app.pointer(second.with_kind(PointerKind::Mouse));
    assert!(app.update(|| env.touch_input.get_untracked()));
}
