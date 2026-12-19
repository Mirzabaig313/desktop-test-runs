//! App-level shortcuts ([`BuildCx::on_shortcut`]): a key with its exact modifiers runs a
//! handler on an element that is shown, after the framework and a focused field have declined
//! the key.

use std::cell::Cell;
use std::rc::Rc;

use super::{INK, body, painter, placed, sized, slot, take};
use crate::{
    App, BuildCx, Capitalize, EditColors, ElementId, EnterAction, Env, InputConfig, InputKind, Key,
    KeyEvent, Modifiers, Role, Semantics, Signal, TextInputConfig, signal,
};
use framebind_text::EditBuffer;

const CTRL_META: Modifiers = Modifiers {
    shift: false,
    ctrl: true,
    alt: false,
    meta: true,
};
const CTRL: Modifiers = Modifiers {
    shift: false,
    ctrl: true,
    alt: false,
    meta: false,
};
const NONE: Modifiers = Modifiers {
    shift: false,
    ctrl: false,
    alt: false,
    meta: false,
};

/// How often each handler ran.
#[derive(Default)]
struct Runs {
    /// Control-Meta-S on `target`.
    s: Cell<u32>,
    /// Control-Meta-S on `later`, built after `target` and hidden while `hidden`.
    s_later: Cell<u32>,
    /// Control-A on `plain`.
    a: Cell<u32>,
    /// Plain Down on `plain`.
    down: Cell<u32>,
    /// Control-Meta-M on `inside`, in a box that is modal while `modal`.
    m: Cell<u32>,
    /// Control-Meta-U on `loose`, which is never attached.
    u: Cell<u32>,
    /// The field's menu actions.
    menu: Cell<u32>,
}

struct Built {
    app: App,
    env: Env,
    runs: Rc<Runs>,
    hidden: Signal<bool>,
    modal: Signal<bool>,
    /// The tappable `plain` box and the text field.
    plain: ElementId,
    field: ElementId,
}

fn count(cell: &Rc<Runs>, f: fn(&Runs) -> &Cell<u32>) -> impl FnMut() + 'static {
    let runs = Rc::clone(cell);
    move || f(&runs).set(f(&runs).get() + 1)
}

fn tappable(cx: &mut BuildCx, hidden: Option<Signal<bool>>) -> ElementId {
    let e = cx.element();
    cx.bind_layout(e, || sized(100.0, 40.0));
    cx.on_tap(e, || {});
    cx.bind_semantics(e, move || Semantics {
        role: Role::Button,
        label: Some("Box".to_owned()),
        hidden: hidden.is_some_and(|h| h.get()),
        ..Semantics::default()
    });
    e
}

fn field(cx: &mut BuildCx, runs: &Rc<Runs>) -> ElementId {
    let buffer = signal(EditBuffer::new("text"));
    let text = cx.text(String::new, body);
    cx.bind_layout(text, || placed(0.0, 300.0, 300.0, 40.0));
    let editable = cx.editable(
        text,
        buffer,
        || false,
        || true,
        || EditColors {
            caret: INK,
            selection: INK,
            composing: INK,
        },
    );
    let mut menu = count(runs, |r| &r.menu);
    cx.text_input(
        text,
        TextInputConfig {
            editable,
            buffer,
            input_config: Box::new(|| InputConfig {
                kind: InputKind::Text,
                action: EnterAction::Done,
                suggestions: true,
                capitalize: Capitalize::Sentences,
                read_only: false,
                copy_allowed: true,
            }),
            on_action: None,
            on_menu: Some(Box::new(move |_| menu())),
        },
    );
    text
}

/// A column of `target`, `later`, `plain`, a box holding `inside` that is modal while `modal`,
/// and a text field. `loose` is built but never attached.
fn built() -> Built {
    let runs = Rc::new(Runs::default());
    let made = slot::<(Env, Signal<bool>, Signal<bool>, [ElementId; 2])>();
    let (m, r) = (made.clone(), Rc::clone(&runs));
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let (hidden, modal) = (signal(false), signal(false));
            let root = cx.element();
            let target = tappable(cx, None);
            cx.on_shortcut(target, Key::Char('s'), CTRL_META, count(&r, |x| &x.s));
            let later = tappable(cx, Some(hidden));
            cx.on_shortcut(later, Key::Char('s'), CTRL_META, count(&r, |x| &x.s_later));
            let plain = tappable(cx, None);
            cx.on_shortcut(plain, Key::Char('a'), CTRL, count(&r, |x| &x.a));
            cx.on_shortcut(plain, Key::Down, NONE, count(&r, |x| &x.down));
            let inside = tappable(cx, None);
            cx.on_shortcut(inside, Key::Char('m'), CTRL_META, count(&r, |x| &x.m));
            let boxed = cx.element();
            cx.set_children(boxed, &[inside]);
            cx.bind_semantics(boxed, move || Semantics {
                role: Role::Dialog,
                modal: modal.get(),
                ..Semantics::default()
            });
            let loose = tappable(cx, None);
            cx.on_shortcut(loose, Key::Char('u'), CTRL_META, count(&r, |x| &x.u));
            let field = field(cx, &r);
            cx.set_children(root, &[target, later, plain, boxed, field]);
            m.set(Some((cx.env(), hidden, modal, [plain, field])));
            root
        }
    });
    app.set_viewport(400, 400, 1.0);
    app.frame(0).expect("first frame");
    let (env, hidden, modal, [plain, field]) = take(&made);
    Built {
        app,
        env,
        runs,
        hidden,
        modal,
        plain,
        field,
    }
}

fn press(b: &mut Built, key: Key, mods: Modifiers) -> bool {
    b.app.key_event(KeyEvent::new(key, mods))
}

#[test]
fn bound_shortcut_runs_and_is_handled() {
    let mut b = built();
    assert!(press(&mut b, Key::Char('s'), CTRL_META));
    // The binding built last of the key runs, and only it.
    assert_eq!((b.runs.s.get(), b.runs.s_later.get()), (0, 1));
    // The focus does not matter.
    let plain = b.plain;
    let env = b.env;
    b.app.update(|| env.focus.set(Some(plain)));
    assert!(press(&mut b, Key::Char('s'), CTRL_META));
    assert_eq!(b.runs.s_later.get(), 2);
}

#[test]
fn shortcut_needs_its_exact_modifiers() {
    let mut b = built();
    let wrong = [
        (Key::Char('s'), CTRL),
        (Key::Char('s'), NONE),
        (
            Key::Char('s'),
            Modifiers {
                shift: true,
                ..CTRL_META
            },
        ),
        (
            Key::Char('s'),
            Modifiers {
                alt: true,
                ..CTRL_META
            },
        ),
        (Key::Char('t'), CTRL_META),
    ];
    for (key, mods) in wrong {
        assert!(!press(&mut b, key, mods), "{key:?} with {mods:?}");
    }
    assert_eq!((b.runs.s.get(), b.runs.s_later.get()), (0, 0));
}

#[test]
fn hidden_element_runs_no_shortcut() {
    let mut b = built();
    assert!(!press(&mut b, Key::Char('u'), CTRL_META), "never painted");
    assert_eq!(b.runs.u.get(), 0);
    // `later` is built last, so it runs; hidden, it gives the key to `target`.
    let hidden = b.hidden;
    b.app.update(|| hidden.set(true));
    assert!(press(&mut b, Key::Char('s'), CTRL_META));
    assert_eq!((b.runs.s.get(), b.runs.s_later.get()), (1, 0));
}

#[test]
fn focused_field_keeps_its_own_keys() {
    let mut b = built();
    let (env, field) = (b.env, b.field);
    b.app.update(|| env.focus.set(Some(field)));
    // Control-A is the field's own (select all); a shortcut on it does not run.
    assert!(press(&mut b, Key::Char('a'), CTRL));
    assert_eq!((b.runs.menu.get(), b.runs.a.get()), (1, 0));
    // A key the field does not take reaches the shortcut.
    assert!(press(&mut b, Key::Char('s'), CTRL_META));
    assert_eq!(b.runs.s_later.get(), 1);
}

#[test]
fn modal_blocks_shortcuts_outside_it() {
    let mut b = built();
    let modal = b.modal;
    b.app.update(|| modal.set(true));
    let _ = b.app.frame(1);
    assert!(
        !press(&mut b, Key::Char('s'), CTRL_META),
        "outside the modal"
    );
    assert_eq!((b.runs.s.get(), b.runs.s_later.get()), (0, 0));
    assert!(press(&mut b, Key::Char('m'), CTRL_META), "inside it");
    assert_eq!(b.runs.m.get(), 1);
}

#[test]
fn unbound_key_stays_unhandled() {
    let mut b = built();
    assert!(!press(&mut b, Key::Char('q'), CTRL_META));
    assert!(!press(&mut b, Key::Escape, NONE));
}

#[test]
fn framework_keys_beat_shortcuts() {
    let mut b = built();
    let (env, plain) = (b.env, b.plain);
    b.app.update(|| env.focus.set(Some(plain)));
    // Down moves the focus; the shortcut bound on plain Down never sees it.
    assert!(press(&mut b, Key::Down, NONE));
    assert_eq!(b.runs.down.get(), 0);
}

#[test]
fn repeat_runs_nothing_and_is_handled() {
    let mut b = built();
    let held = KeyEvent::new(Key::Char('s'), CTRL_META).with_repeat(true);
    assert!(b.app.key_event(held));
    assert_eq!((b.runs.s.get(), b.runs.s_later.get()), (0, 0));
}

#[test]
fn has_shortcut_follows_the_bound_and_shown() {
    let mut b = built();
    let s = Key::Char('s');
    assert!(b.app.has_shortcut(s, CTRL_META));
    assert!(!b.app.has_shortcut(s, CTRL), "its exact modifiers");
    assert!(!b.app.has_shortcut(Key::Char('q'), CTRL_META), "not bound");
    assert!(
        !b.app.has_shortcut(Key::Char('u'), CTRL_META),
        "never painted"
    );
    assert!(b.app.has_shortcut(Key::Char('m'), CTRL_META));
    let modal = b.modal;
    b.app.update(|| modal.set(true));
    let _ = b.app.frame(1);
    assert!(!b.app.has_shortcut(s, CTRL_META), "behind the modal");
    assert!(b.app.has_shortcut(Key::Char('m'), CTRL_META), "inside it");
    assert_eq!(
        (b.runs.s.get(), b.runs.s_later.get(), b.runs.m.get()),
        (0, 0, 0),
        "asking runs nothing"
    );
}
