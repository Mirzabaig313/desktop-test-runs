//! Keys a focused element claims ([`BuildCx::on_key`]): the handlers from the focus up are
//! asked in turn, after the focused field's own keys and before the focus moves.

use std::cell::{Cell, RefCell};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

use framebind_render::color::Rgba;

use super::{FRAME_NS, INK, body, lin, painter, placed, sized, slot, take};
use crate::testing;
use crate::{
    App, BuildCx, Capitalize, EditColors, ElementId, EnterAction, Env, FocusHandle, InputConfig,
    InputKind, Key, KeyEvent, Modifiers, Role, Scope, Semantics, Signal, TextInputConfig, Visual,
    create_scope, effect, signal,
};
use framebind_text::EditBuffer;

const NONE: Modifiers = Modifiers {
    shift: false,
    ctrl: false,
    alt: false,
    meta: false,
};
const SHIFT: Modifiers = Modifiers {
    shift: true,
    ..NONE
};
const CTRL: Modifiers = Modifiers { ctrl: true, ..NONE };
const RING: Rgba = Rgba(10, 200, 30, 255);

/// The claims asked, in order: the handler's name, the key and whether it was a repeat.
type Log = Rc<RefCell<Vec<(&'static str, Key, bool)>>>;

/// Whether each handler takes the keys it is asked.
#[derive(Default)]
struct Takes {
    inner: Cell<bool>,
    outer: Cell<bool>,
}

struct Built {
    app: App,
    env: Env,
    log: Log,
    takes: Rc<Takes>,
    /// `inner`'s `Semantics::disabled` and its enabled value.
    disabled: Signal<bool>,
    enabled: Signal<bool>,
    /// Whether the dialog is modal.
    modal: Signal<bool>,
    /// In `inner`, in `outer`: the focus of most tests.
    leaf: ElementId,
    leaf2: ElementId,
    /// The focus group's first member, which claims Right, and its second.
    member: ElementId,
    member2: ElementId,
    /// Inside the dialog, which claims every key.
    in_dialog: ElementId,
    /// A text field inside a box that claims every key.
    field: ElementId,
}

/// A handler that logs its calls under `name` and answers `take`.
fn logging(
    log: &Log,
    name: &'static str,
    take: impl Fn() -> bool + 'static,
) -> impl FnMut(KeyEvent) -> bool + 'static {
    let log = log.clone();
    move |e: KeyEvent| {
        log.borrow_mut().push((name, e.key, e.repeat));
        take()
    }
}

/// A tappable 100 × 40 dp box that draws a ring in `RING` while it shows the focus.
fn tappable(cx: &mut BuildCx) -> ElementId {
    let e = cx.element();
    cx.bind_layout(e, || sized(100.0, 40.0));
    cx.bind_visual(e, || Visual::default().focus_ring(RING));
    cx.on_tap(e, || {});
    cx.bind_semantics(e, || Semantics {
        role: Role::Button,
        label: Some("Box".to_owned()),
        ..Semantics::default()
    });
    e
}

pub(super) fn field(cx: &mut BuildCx, kind: InputKind) -> ElementId {
    let buffer = signal(EditBuffer::new("text"));
    let text = cx.text(String::new, body);
    cx.bind_layout(text, || placed(0.0, 0.0, 300.0, 40.0));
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
    cx.text_input(
        text,
        TextInputConfig {
            editable,
            buffer,
            input_config: Box::new(move || InputConfig {
                kind,
                action: EnterAction::Done,
                suggestions: true,
                capitalize: Capitalize::Sentences,
                read_only: false,
                copy_allowed: true,
            }),
            on_action: None,
            on_menu: None,
        },
    );
    text
}

/// `outer` holding `inner` holding `leaf` and `leaf2`; `inner` and `outer` claim keys as
/// `takes` says. A focus group whose first member claims Right; a dialog that claims every key,
/// modal while `modal`; a field in a box that claims every key.
fn build(cx: &mut BuildCx, log: &Log, takes: &Rc<Takes>) -> (Handles, ElementId) {
    let (disabled, enabled, modal) = (signal(false), signal(true), signal(false));
    let root = cx.element();
    let outer = cx.element();
    let inner = cx.element();
    let (leaf, leaf2) = (tappable(cx), tappable(cx));
    cx.set_children(inner, &[leaf, leaf2]);
    cx.set_children(outer, &[inner]);
    let t = takes.clone();
    cx.on_key(inner, logging(log, "inner", move || t.inner.get()));
    let t = takes.clone();
    cx.on_key(outer, logging(log, "outer", move || t.outer.get()));
    cx.bind_semantics(inner, move || Semantics {
        disabled: disabled.get(),
        ..Semantics::default()
    });
    cx.bind_enabled(inner, enabled);

    let group = cx.element();
    let (member, member2) = (tappable(cx), tappable(cx));
    cx.set_children(group, &[member, member2]);
    cx.set_focus_group(group, true);
    cx.on_key(member, logging(log, "member", || true));

    let dialog = cx.element();
    let in_dialog = tappable(cx);
    cx.set_children(dialog, &[in_dialog]);
    cx.on_key(dialog, logging(log, "dialog", || true));
    cx.bind_semantics(dialog, move || Semantics {
        role: Role::Dialog,
        modal: modal.get(),
        ..Semantics::default()
    });

    let field_box = cx.element();
    cx.bind_layout(field_box, || sized(300.0, 40.0));
    let field = field(cx, InputKind::Text);
    cx.set_children(field_box, &[field]);
    cx.on_key(field_box, logging(log, "field_box", || true));

    cx.set_children(root, &[outer, group, dialog, field_box]);
    let built = Handles {
        env: cx.env(),
        disabled,
        enabled,
        modal,
        ids: [leaf, leaf2, member, member2, in_dialog, field],
    };
    (built, root)
}

/// What [`build`] hands out of the root closure.
#[derive(Clone, Copy)]
struct Handles {
    env: Env,
    disabled: Signal<bool>,
    enabled: Signal<bool>,
    modal: Signal<bool>,
    ids: [ElementId; 6],
}

fn built() -> Built {
    let log: Log = Rc::default();
    let takes = Rc::new(Takes::default());
    takes.inner.set(true);
    takes.outer.set(true);
    let made = slot::<Handles>();
    let (m, l, t) = (made.clone(), log.clone(), takes.clone());
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let (built, root) = build(cx, &l, &t);
            m.set(Some(built));
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(FRAME_NS).expect("first frame");
    let b = take(&made);
    let [leaf, leaf2, member, member2, in_dialog, field] = b.ids;
    Built {
        app,
        env: b.env,
        log,
        takes,
        disabled: b.disabled,
        enabled: b.enabled,
        modal: b.modal,
        leaf,
        leaf2,
        member,
        member2,
        in_dialog,
        field,
    }
}

impl Built {
    fn focus_on(&mut self, e: ElementId) {
        let env = self.env;
        self.app.update(|| env.focus.set(Some(e)));
    }

    fn focus(&mut self) -> Option<ElementId> {
        let env = self.env;
        self.app.update(|| env.focus.get_untracked())
    }

    fn press(&mut self, key: Key, mods: Modifiers) -> bool {
        self.app.key_event(KeyEvent::new(key, mods))
    }

    /// The names of the handlers asked since the last call.
    fn asked(&mut self) -> Vec<&'static str> {
        self.log
            .borrow_mut()
            .drain(..)
            .map(|(name, ..)| name)
            .collect()
    }
}

#[test]
fn a_focused_element_takes_its_claimed_key() {
    let mut b = built();
    let leaf = b.leaf;
    b.focus_on(leaf);
    let taken = b.press(Key::Char('k'), NONE);
    assert!(taken);
    assert_eq!(*b.log.borrow(), [("inner", Key::Char('k'), false)]);
    b.log.borrow_mut().clear();
    // Any modifiers, a page key, and the context-menu key with no context handler reach it.
    for (key, mods) in [
        (Key::Left, CTRL),
        (Key::PageDown, NONE),
        (Key::PageUp, SHIFT),
        (Key::ContextMenu, NONE),
        (Key::Escape, NONE),
    ] {
        assert!(b.press(key, mods), "{key:?} with {mods:?}");
        assert_eq!(b.asked(), ["inner"], "{key:?}");
    }
    // A repeat reaches it as a repeat.
    assert!(
        b.app
            .key_event(KeyEvent::new(Key::Down, NONE).with_repeat(true))
    );
    assert_eq!(*b.log.borrow(), [("inner", Key::Down, true)]);
    assert_eq!(b.focus(), Some(leaf), "the claimed arrow moved nothing");
}

#[test]
fn an_unclaimed_key_moves_the_focus_as_before() {
    let mut b = built();
    b.takes.inner.set(false);
    b.takes.outer.set(false);
    let (leaf, leaf2) = (b.leaf, b.leaf2);
    b.focus_on(leaf);
    assert!(b.press(Key::Down, NONE));
    assert_eq!(b.asked(), ["inner", "outer"]);
    assert_eq!(b.focus(), Some(leaf2));
    // A key that nothing takes stays unhandled.
    assert!(!b.press(Key::Char('k'), NONE));
    assert_eq!(b.asked(), ["inner", "outer"]);
    // Unclaimed, the page keys do nothing.
    assert!(!b.press(Key::PageDown, NONE));
    assert_eq!(b.focus(), Some(leaf2));
}

#[test]
fn the_nearest_claim_from_the_focus_runs_first() {
    let mut b = built();
    let leaf = b.leaf;
    b.focus_on(leaf);
    assert!(b.press(Key::Right, NONE));
    assert_eq!(
        b.asked(),
        ["inner"],
        "outer is not asked once inner took it"
    );
}

#[test]
fn a_refused_key_goes_to_the_next_handler() {
    let mut b = built();
    b.takes.inner.set(false);
    let leaf = b.leaf;
    b.focus_on(leaf);
    assert!(b.press(Key::Down, NONE));
    assert_eq!(b.asked(), ["inner", "outer"]);
    assert_eq!(b.focus(), Some(leaf), "outer took the arrow");
}

#[test]
fn a_field_keeps_its_own_keys() {
    let mut b = built();
    let field = b.field;
    b.focus_on(field);
    assert!(b.press(Key::Left, NONE), "the caret moves");
    assert!(b.press(Key::Char('x'), NONE), "typed");
    // A key the field refuses goes to shortcuts as before, not to a claim around the field:
    // a field's keys (a secret's characters among them) never reach another handler.
    assert!(!b.press(Key::Char('q'), CTRL));
    assert!(!b.press(Key::PageDown, NONE));
    assert!(b.asked().is_empty());
    assert_eq!(b.focus(), Some(field));
}

#[test]
fn tab_is_never_offered_to_a_claim() {
    let mut b = built();
    let leaf = b.leaf;
    for mods in [NONE, SHIFT, CTRL] {
        b.focus_on(leaf);
        b.press(Key::Tab, mods);
        assert!(b.asked().is_empty(), "Tab with {mods:?}");
    }
    b.focus_on(leaf);
    assert!(b.press(Key::Tab, NONE));
    assert_ne!(b.focus(), Some(leaf), "Tab moved the focus");
}

#[test]
fn a_disabled_element_claims_nothing() {
    let mut b = built();
    let leaf = b.leaf;
    b.focus_on(leaf);
    let disabled = b.disabled;
    b.app.update(|| disabled.set(true));
    assert!(b.press(Key::Char('k'), NONE));
    assert_eq!(b.asked(), ["outer"], "disabled: passed over");
    b.app.update(|| disabled.set(false));
    let enabled = b.enabled;
    b.app.update(|| enabled.set(false));
    assert!(b.press(Key::Char('k'), NONE));
    assert_eq!(b.asked(), ["outer"], "its enabled value false: passed over");
    b.app.update(|| enabled.set(true));
    assert!(b.press(Key::Char('k'), NONE));
    assert_eq!(b.asked(), ["inner"]);
}

#[test]
fn an_element_behind_a_modal_claims_nothing() {
    let mut b = built();
    let (leaf, in_dialog) = (b.leaf, b.in_dialog);
    b.focus_on(leaf);
    let modal = b.modal;
    b.app.update(|| modal.set(true));
    b.app.frame(2 * FRAME_NS);
    assert!(!b.press(Key::Char('k'), NONE));
    assert!(b.asked().is_empty(), "behind the modal");
    b.focus_on(in_dialog);
    assert!(b.press(Key::Char('k'), NONE));
    assert_eq!(b.asked(), ["dialog"], "inside it");
}

#[test]
fn a_claimed_arrow_in_a_group_moves_nothing() {
    let mut b = built();
    let (member, member2) = (b.member, b.member2);
    b.focus_on(member);
    assert!(b.press(Key::Right, NONE));
    assert_eq!(b.asked(), ["member"]);
    assert_eq!(b.focus(), Some(member));
    // From the member that claims nothing, the arrow moves as before.
    b.focus_on(member2);
    assert!(b.press(Key::Left, NONE));
    assert!(b.asked().is_empty());
    assert_eq!(b.focus(), Some(member));
}

/// The quads in `RING` of a frame drawn at `now_ns`.
fn rings(app: &mut App, now_ns: i64) -> usize {
    app.repaint_all();
    let frame = app.frame(now_ns).expect("a frame");
    testing::instances(&frame.scene)
        .quads
        .iter()
        .filter(|q| q.border == lin(RING))
        .count()
}

#[test]
fn a_claimed_key_turns_key_mode_on() {
    let mut b = built();
    let leaf = b.leaf;
    b.focus_on(leaf);
    assert_eq!(
        rings(&mut b.app, 2 * FRAME_NS),
        0,
        "a focus set by code shows no ring"
    );
    // A key nothing takes leaves the mode off.
    b.takes.inner.set(false);
    b.takes.outer.set(false);
    assert!(!b.press(Key::Char('k'), NONE));
    assert_eq!(rings(&mut b.app, 3 * FRAME_NS), 0);
    b.takes.inner.set(true);
    assert!(b.press(Key::Char('k'), NONE));
    assert_eq!(
        rings(&mut b.app, 4 * FRAME_NS),
        1,
        "the claimed key showed the ring"
    );
}

/// Disposes a scope when it drops, which removes the scope's element: a drop under the tree's
/// borrow would panic.
struct DisposesOnDrop(Scope, Rc<Cell<bool>>);

impl Drop for DisposesOnDrop {
    fn drop(&mut self) {
        self.0.dispose();
        self.1.set(true);
    }
}

#[test]
fn a_replaced_handler_drops_outside_the_borrow() {
    let log: Log = Rc::default();
    let dropped = Rc::new(Cell::new(false));
    let made = slot::<(Env, ElementId)>();
    let (m, l, d) = (made.clone(), log.clone(), dropped.clone());
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let target = tappable(cx);
            let child = create_scope(None);
            let removed = child.run(|| cx.element());
            cx.set_children(root, &[target, removed]);
            let guard = DisposesOnDrop(child, d.clone());
            let mut first = logging(&l, "first", || true);
            cx.on_key(target, move |e| {
                let _keep = &guard;
                first(e)
            });
            cx.on_key(target, logging(&l, "second", || true));
            m.set(Some((cx.env(), target)));
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(FRAME_NS).expect("first frame");
    let (env, target) = take(&made);
    assert!(
        dropped.get(),
        "the first handler dropped, and its scope went"
    );
    app.update(|| env.focus.set(Some(target)));
    assert!(app.key_event(KeyEvent::new(Key::Char('k'), NONE)));
    assert_eq!(*log.borrow(), [("second", Key::Char('k'), false)]);
}

/// A box that claims keys as `takes` says, with a context-menu handler, around a tappable
/// button that has the focus; shortcuts for Ctrl+S and plain K on the root. Every handler logs
/// its name.
struct Steps {
    app: App,
    log: Log,
    takes: Rc<Cell<bool>>,
}

fn steps() -> Steps {
    let log: Log = Rc::default();
    let takes = Rc::new(Cell::new(true));
    let made = slot::<(Env, ElementId)>();
    let (m, l, t) = (made.clone(), log.clone(), takes.clone());
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let claimant = cx.element();
            let button = tappable(cx);
            let tap_log = l.clone();
            cx.on_tap(button, move || {
                tap_log.borrow_mut().push(("tap", Key::Enter, false))
            });
            cx.set_children(claimant, &[button]);
            cx.set_children(root, &[claimant]);
            let t = t.clone();
            cx.on_key(claimant, logging(&l, "claim", move || t.get()));
            let context_log = l.clone();
            cx.on_context_key(claimant, move || {
                context_log
                    .borrow_mut()
                    .push(("context", Key::ContextMenu, false))
            });
            for (key, mods) in [(Key::Char('s'), CTRL), (Key::Char('k'), NONE)] {
                let shortcut_log = l.clone();
                cx.on_shortcut(root, key, mods, move || {
                    shortcut_log.borrow_mut().push(("shortcut", key, false))
                });
            }
            m.set(Some((cx.env(), button)));
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(FRAME_NS).expect("first frame");
    let (env, button) = take(&made);
    app.update(|| env.focus.set(Some(button)));
    Steps { app, log, takes }
}

impl Steps {
    fn press(&mut self, key: Key, mods: Modifiers) -> bool {
        self.app.key_event(KeyEvent::new(key, mods))
    }

    fn asked(&mut self) -> Vec<&'static str> {
        self.log
            .borrow_mut()
            .drain(..)
            .map(|(name, ..)| name)
            .collect()
    }
}

#[test]
fn a_context_handler_runs_before_a_claim() {
    let mut s = steps();
    assert!(s.press(Key::ContextMenu, NONE));
    assert_eq!(s.asked(), ["context"], "the claim never saw it");
}

#[test]
fn a_claim_takes_enter_before_the_click() {
    let mut s = steps();
    for key in [Key::Enter, Key::Char(' ')] {
        assert!(s.press(key, NONE));
        assert_eq!(s.asked(), ["claim"], "{key:?}: no click");
    }
    s.takes.set(false);
    assert!(s.press(Key::Enter, NONE));
    assert_eq!(s.asked(), ["claim", "tap"], "refused, the button clicks");
}

#[test]
fn a_claimed_key_never_reaches_a_shortcut() {
    let mut s = steps();
    for (key, mods) in [(Key::Char('s'), CTRL), (Key::Char('k'), NONE)] {
        assert!(s.press(key, mods));
        assert_eq!(s.asked(), ["claim"], "{key:?} with {mods:?}");
    }
    s.takes.set(false);
    for (key, mods) in [(Key::Char('s'), CTRL), (Key::Char('k'), NONE)] {
        assert!(s.press(key, mods));
        assert_eq!(
            s.asked(),
            ["claim", "shortcut"],
            "{key:?} with {mods:?}: refused"
        );
    }
}

#[test]
fn a_claim_that_removes_its_element_is_safe() {
    let log: Log = Rc::default();
    let made = slot::<(Env, ElementId)>();
    let (m, l) = (made.clone(), log.clone());
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let outer = cx.element();
            let child = create_scope(None);
            let (inner, leaf) = child.run(|| {
                let inner = cx.element();
                let leaf = tappable(cx);
                cx.set_children(inner, &[leaf]);
                (inner, leaf)
            });
            cx.set_children(outer, &[inner]);
            cx.set_children(root, &[outer]);
            let mut removes = logging(&l, "inner", || false);
            cx.on_key(inner, move |e| {
                child.dispose();
                removes(e)
            });
            cx.on_key(outer, logging(&l, "outer", || true));
            m.set(Some((cx.env(), leaf)));
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(FRAME_NS).expect("first frame");
    let (env, leaf) = take(&made);
    app.update(|| env.focus.set(Some(leaf)));
    assert!(app.key_event(KeyEvent::new(Key::Char('k'), NONE)));
    let asked: Vec<_> = log.borrow().iter().map(|(name, ..)| *name).collect();
    assert_eq!(
        asked,
        ["inner", "outer"],
        "the walk went on from the parent"
    );
    app.frame(2 * FRAME_NS);
}

#[test]
fn a_panicking_claim_is_kept_and_reraised() {
    let fail = Rc::new(Cell::new(true));
    let seen = Rc::new(Cell::new(0_u32));
    let made = slot::<(Env, ElementId)>();
    let (m, f, n) = (made.clone(), fail.clone(), seen.clone());
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let target = tappable(cx);
            cx.set_children(root, &[target]);
            let count = signal(0_u32);
            let n = n.clone();
            effect(move || n.set(count.get()));
            let f = f.clone();
            cx.on_key(target, move |_| {
                count.update(|c| *c += 1);
                assert!(!f.get(), "the claim panics");
                true
            });
            m.set(Some((cx.env(), target)));
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(FRAME_NS).expect("first frame");
    let (env, target) = take(&made);
    app.update(|| env.focus.set(Some(target)));
    let press = KeyEvent::new(Key::Char('k'), NONE);
    let payload = catch_unwind(AssertUnwindSafe(|| app.key_event(press))).expect_err("re-raised");
    assert!(
        payload
            .downcast_ref::<&str>()
            .is_some_and(|m| m.contains("the claim panics"))
    );
    assert_eq!(
        seen.get(),
        1,
        "the flush ran the effect before the panic went on"
    );
    fail.set(false);
    assert!(app.key_event(press), "the handler is kept");
    assert_eq!(seen.get(), 2);
}

/// Two secret fields in a box that claims every key, and an effect that asks for the focus on
/// the field that does not have it at every flush. Each flush ends at its round cap with the
/// focus moved and no keyboard started for the field that has it.
#[test]
fn an_unstarted_field_offers_claims_nothing() {
    let log: Log = Rc::default();
    let made = slot::<Env>();
    let (m, l) = (made.clone(), log.clone());
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let secret = InputKind::Secret { revealed: false };
            let (a, b) = (field(cx, secret), field(cx, secret));
            cx.set_children(root, &[a, b]);
            cx.on_key(root, logging(&l, "root", || true));
            let (to_a, to_b) = (FocusHandle::new(), FocusHandle::new());
            cx.bind_focus_handle(a, &to_a);
            cx.bind_focus_handle(b, &to_b);
            let env = cx.env();
            effect(move || {
                if env.focus.get() == Some(a) {
                    to_b.focus();
                } else {
                    to_a.focus();
                }
            });
            m.set(Some(env));
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(FRAME_NS);
    let env = take(&made);
    assert!(
        app.update(|| env.focus.get_untracked()).is_some(),
        "a field has the focus"
    );
    let started = app
        .take_requests()
        .iter()
        .any(|r| matches!(r, crate::PlatformRequest::StartInput { .. }));
    assert!(!started, "and no keyboard was started for it");
    assert!(!app.key_event(KeyEvent::new(Key::Char('x'), NONE)));
    assert!(!app.key_event(KeyEvent::new(Key::Char('y'), CTRL)));
    assert!(log.borrow().is_empty(), "no character reached the claim");
}
