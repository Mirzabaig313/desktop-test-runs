//! `IconButton::enabled`: the same gate as `Button::enabled` (`BuildCx::bind_enabled`), so a
//! disabled icon button runs nothing on any path and its Enter and Space go to the system.

use std::cell::Cell;
use std::rc::Rc;

use accesskit::{Action, Role};
use framebind_core::{
    App, BuildCx, ElementId, Env, Key, KeyEvent, Modifiers, Signal, View, memo, signal,
};

use super::{app_at, bounds, middle, tap};
use crate::tests::accessibility::{act, labelled, tree};
use crate::tests::{Slot, probe};
use crate::{column, icon_button, icons};

const NONE: Modifiers = Modifiers {
    shift: false,
    ctrl: false,
    alt: false,
    meta: false,
};

/// An app at scale 2 with one icon button "Close" that counts its taps and is enabled while
/// both inputs are true (through a memo).
struct Close {
    app: App,
    b: Signal<bool>,
    env: Env,
    button: ElementId,
    taps: Rc<Cell<u32>>,
}

/// The switch and the env, made inside the root's build.
type Made = Rc<Cell<Option<(Signal<bool>, Env)>>>;

fn close_button() -> Close {
    let taps = Rc::new(Cell::new(0));
    let made: Made = Rc::default();
    let slot = Slot::default();
    let (t, m, s) = (taps.clone(), made.clone(), slot.clone());
    let app = app_at(400, 2.0, move || {
        move |cx: &mut BuildCx| {
            let (a, b) = (signal(true), signal(false));
            m.set(Some((b, cx.env())));
            let ready = memo(move || a.get() && b.get());
            let close = icon_button(icons::X, "Close")
                .on_tap(move || t.set(t.get() + 1))
                .enabled(ready);
            column((probe(close, &s),)).build(cx)
        }
    });
    let (b, env) = made.get().expect("built");
    let button = slot.get().expect("built");
    Close {
        app,
        b,
        env,
        button,
        taps,
    }
}

#[test]
fn an_icon_button_follows_a_memo() {
    let Close {
        mut app, b, taps, ..
    } = close_button();
    let close = labelled(&tree(&mut app), Role::Button, "Close").0;
    assert!(
        labelled(&tree(&mut app), Role::Button, "Close")
            .1
            .is_disabled()
    );
    assert!(!act(&mut app, close, Action::Click));
    app.update(move || b.set(true));
    app.frame(0);
    assert!(act(&mut app, close, Action::Click));
    assert_eq!(taps.get(), 1);
}

#[test]
fn a_disabled_icon_button_leaves_enter_and_space_to_the_system() {
    let Close {
        mut app,
        env,
        button,
        taps,
        ..
    } = close_button();
    let u = tree(&mut app);
    let (x, y) = middle(bounds(&u, labelled(&u, Role::Button, "Close").0));
    tap(&mut app, x * 2.0, y * 2.0);
    assert_eq!(taps.get(), 0, "no tap");
    // The keyboard focus put on it by hand, as an app does through `Env::focus`.
    let focus = env.focus;
    app.update(move || focus.set(Some(button)));
    app.frame(0);
    for k in [Key::Enter, Key::Char(' ')] {
        assert!(
            !app.key_event(KeyEvent::new(k, NONE)),
            "{k:?} goes to the system"
        );
    }
    assert_eq!(taps.get(), 0, "nothing ran");
}
