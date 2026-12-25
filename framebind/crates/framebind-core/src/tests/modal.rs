//! P2 Task 6: modal elements ([`Semantics::modal`]) and the progress role, which the first
//! widget group (a dialog, a spinner and a progress bar) needs.

use std::cell::Cell;
use std::rc::Rc;

use accesskit::{Action, ActionRequest, NodeId, TreeId, TreeUpdate};

use super::{painter, sized, slot, take};
use crate::{
    App, BuildCx, ElementId, Env, Key, KeyEvent, Modifiers, Role, Semantics, Signal, signal,
};

/// A 100 × 40 dp tappable box named `name`, counting its taps in `taps`.
fn tappable(cx: &mut BuildCx, name: &'static str, taps: &Rc<Cell<u32>>) -> ElementId {
    let e = cx.element();
    cx.bind_layout(e, || sized(100.0, 40.0));
    let t = Rc::clone(taps);
    cx.on_tap(e, move || t.set(t.get() + 1));
    cx.bind_semantics(e, move || Semantics {
        role: Role::Button,
        label: Some(name.to_owned()),
        ..Semantics::default()
    });
    e
}

struct Built {
    env: Env,
    modal: Signal<bool>,
    hidden: Signal<bool>,
    /// Behind, inside, inside, behind.
    ids: [ElementId; 4],
}

/// A column of `Behind`, a box holding `In 1` and `In 2` that is modal while `modal` (and
/// hidden while `hidden`), and `After`. The taps of `Behind` count in the returned cell.
fn app() -> (App, Built, Rc<Cell<u32>>) {
    let taps = Rc::new(Cell::new(0));
    let t = Rc::clone(&taps);
    let out = slot::<(Env, Signal<bool>, Signal<bool>, [ElementId; 4])>();
    let o = out.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let modal = signal(false);
            let hidden = signal(false);
            let root = cx.element();
            let other = Rc::new(Cell::new(0));
            let behind = tappable(cx, "Behind", &t);
            let one = tappable(cx, "In 1", &other);
            let two = tappable(cx, "In 2", &other);
            let after = tappable(cx, "After", &other);
            let boxed = cx.element();
            cx.set_children(boxed, &[one, two]);
            cx.bind_semantics(boxed, move || Semantics {
                role: Role::Dialog,
                label: Some("Box".to_owned()),
                modal: modal.get(),
                hidden: hidden.get(),
                ..Semantics::default()
            });
            cx.set_children(root, &[behind, boxed, after]);
            o.set(Some((cx.env(), modal, hidden, [behind, one, two, after])));
            root
        }
    });
    app.set_viewport(400, 400, 1.0);
    app.frame(0).expect("first frame");
    let (env, modal, hidden, ids) = take(&out);
    (
        app,
        Built {
            env,
            modal,
            hidden,
            ids,
        },
        taps,
    )
}

fn buttons(u: &TreeUpdate) -> Vec<&str> {
    u.nodes
        .iter()
        .filter(|(_, n)| n.role() == accesskit::Role::Button)
        .filter_map(|(_, n)| n.label())
        .collect()
}

fn node(u: &TreeUpdate, label: &str) -> NodeId {
    u.nodes
        .iter()
        .find(|(_, n)| n.label() == Some(label))
        .map(|(id, _)| *id)
        .expect("in the tree")
}

/// Where Tab takes the focus from where it is, `n` times.
fn tabs(app: &mut App, env: Env, n: usize) -> Vec<Option<ElementId>> {
    (0..n)
        .map(|_| {
            assert!(app.key_event(KeyEvent::new(Key::Tab, Modifiers::default())));
            app.update(|| env.focus.get_untracked())
        })
        .collect()
}

#[test]
fn a_shown_modal_leaves_everything_behind_it_out_of_the_tree_and_the_focus_order() {
    let (mut app, b, taps) = app();
    let [behind, one, two, after] = b.ids;
    let u = app.accessibility_tree();
    assert_eq!(buttons(&u), ["Behind", "In 1", "In 2", "After"]);
    let behind_node = node(&u, "Behind");
    assert_eq!(
        tabs(&mut app, b.env, 4),
        [Some(behind), Some(one), Some(two), Some(after)]
    );

    app.update(|| b.modal.set(true));
    app.frame(0);
    let u = app.accessibility_tree();
    assert_eq!(buttons(&u), ["In 1", "In 2"], "nothing behind it is read");
    let dialog = node(&u, "Box");
    let (_, dialog_node) = u.nodes.iter().find(|(id, _)| *id == dialog).expect("node");
    assert!(dialog_node.is_modal(), "the platform hears it is modal");
    assert!(
        u.nodes[0].1.children().contains(&dialog),
        "hangs under the root, its ancestors being behind it"
    );
    // From `After` (behind, still focused) Tab goes in, and then never leaves.
    assert_eq!(
        tabs(&mut app, b.env, 4),
        [Some(one), Some(two), Some(one), Some(two)]
    );
    assert!(app.key_event(KeyEvent::new(
        Key::Tab,
        Modifiers {
            shift: true,
            ..Modifiers::default()
        }
    )));
    assert_eq!(app.update(|| b.env.focus.get_untracked()), Some(one));
    // A service cannot act on what it was given before.
    assert!(!app.accessibility_action(ActionRequest {
        action: Action::Click,
        target_tree: TreeId::ROOT,
        target_node: behind_node,
        data: None,
    }));
    // Nor can a key click reach it.
    app.update(|| b.env.focus.set(Some(behind)));
    assert!(!app.key_event(KeyEvent::new(Key::Enter, Modifiers::default())));
    assert_eq!(taps.get(), 0);

    // A hidden modal is not shown, so it holds nothing back.
    app.update(|| b.hidden.set(true));
    app.frame(0);
    let u = app.accessibility_tree();
    assert_eq!(buttons(&u), ["Behind", "After"]);
    assert!(app.key_event(KeyEvent::new(Key::Enter, Modifiers::default())));
    assert_eq!(taps.get(), 1);

    // Off again: everything is back.
    app.update(|| {
        b.hidden.set(false);
        b.modal.set(false);
    });
    app.frame(0);
    let u = app.accessibility_tree();
    assert_eq!(buttons(&u), ["Behind", "In 1", "In 2", "After"]);
    assert!(u.nodes.iter().all(|(_, n)| !n.is_modal()));
}

#[test]
fn the_progress_role_reaches_the_platform() {
    let mut app = App::new(painter(), || {
        |cx: &mut BuildCx| {
            let e = cx.element();
            cx.bind_layout(e, || sized(40.0, 40.0));
            cx.bind_semantics(e, || Semantics {
                role: Role::ProgressIndicator,
                label: Some("Loading".to_owned()),
                value: Some("40%".to_owned()),
                ..Semantics::default()
            });
            e
        }
    });
    app.set_viewport(400, 400, 1.0);
    app.frame(0).expect("frame");
    let u = app.accessibility_tree();
    let found: Vec<_> = u
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == accesskit::Role::ProgressIndicator)
        .map(|(_, n)| (n.label(), n.value()))
        .collect();
    assert_eq!(found, [(Some("Loading"), Some("40%"))]);
}

/// Fix round 1 (Important 1): the focus left on a row of a pageable scroller behind a modal
/// that has just shown. Tab (and an arrow) go into the modal; the scroller behind it does not
/// page.
#[test]
fn tab_from_a_pageable_scroller_behind_a_modal_enters_it() {
    let pages = Rc::new(Cell::new(0));
    let p = Rc::clone(&pages);
    let out = slot::<(Env, Signal<bool>, [ElementId; 2])>();
    let o = out.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let modal = signal(false);
            let root = cx.element();
            let other = Rc::new(Cell::new(0));
            let scroller = cx.element();
            cx.bind_layout(scroller, || sized(200.0, 100.0));
            cx.on_scroll_page(scroller, move |_| {
                p.set(p.get() + 1);
                true
            });
            let row = tappable(cx, "Row", &other);
            cx.set_children(scroller, &[row]);
            let one = tappable(cx, "In 1", &other);
            let boxed = cx.element();
            cx.set_children(boxed, &[one]);
            cx.bind_semantics(boxed, move || Semantics {
                role: Role::Dialog,
                label: Some("Box".to_owned()),
                modal: modal.get(),
                ..Semantics::default()
            });
            cx.set_children(root, &[scroller, boxed]);
            o.set(Some((cx.env(), modal, [row, one])));
            root
        }
    });
    app.set_viewport(400, 400, 1.0);
    app.frame(0).expect("first frame");
    let (env, modal, [row, one]) = take(&out);
    app.update(|| modal.set(true));
    app.frame(0);
    for key in [Key::Tab, Key::Down] {
        app.update(|| env.focus.set(Some(row)));
        assert!(
            app.key_event(KeyEvent::new(key, Modifiers::default())),
            "{key:?}"
        );
        assert_eq!(
            app.update(|| env.focus.get_untracked()),
            Some(one),
            "{key:?}"
        );
        assert_eq!(pages.get(), 0, "{key:?}: nothing behind the modal paged");
    }
}

/// `Behind`, then a modal box per entry of `names` (its label and its one button), built as
/// siblings, or (`nested`) each inside the one before it. Also the env and the two buttons.
fn modals(names: [(&'static str, &'static str); 2], nested: bool) -> (App, Env, [ElementId; 2]) {
    let out = slot::<(Env, [ElementId; 2])>();
    let o = out.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let taps = Rc::new(Cell::new(0));
            let behind = tappable(cx, "Behind", &taps);
            let made = names.map(|(name, button)| {
                let b = cx.element();
                let inside = tappable(cx, button, &taps);
                cx.set_children(b, &[inside]);
                cx.bind_semantics(b, move || Semantics {
                    role: Role::Dialog,
                    label: Some(name.to_owned()),
                    modal: true,
                    ..Semantics::default()
                });
                (b, inside)
            });
            let [(first, first_button), (second, _)] = made;
            if nested {
                cx.set_children(first, &[first_button, second]);
                cx.set_children(root, &[behind, first]);
            } else {
                cx.set_children(root, &[behind, first, second]);
            }
            o.set(Some((cx.env(), [first_button, made[1].1])));
            root
        }
    });
    app.set_viewport(400, 600, 1.0);
    app.frame(0).expect("first frame");
    let (env, boxes) = take(&out);
    (app, env, boxes)
}

/// Fix round 1 (Minor 5): of two modals shown at once, the one painted last counts; inside a
/// modal, a nested one narrows it to itself.
#[test]
fn the_last_painted_of_two_modals_counts_and_a_nested_one_narrows_it() {
    for nested in [false, true] {
        let (mut app, env, [_, b]) = modals([("First", "A"), ("Second", "B")], nested);
        let u = app.accessibility_tree();
        assert_eq!(buttons(&u), ["B"], "nested={nested}");
        let dialogs: Vec<_> = u
            .nodes
            .iter()
            .filter(|(_, n)| n.role() == accesskit::Role::Dialog)
            .map(|(_, n)| (n.label(), n.is_modal()))
            .collect();
        assert_eq!(dialogs, [(Some("Second"), true)], "nested={nested}");
        assert_eq!(
            tabs(&mut app, env, 1),
            [Some(b)],
            "nested={nested}: Tab stays in B's box"
        );
        assert!(
            !app.key_event(KeyEvent::new(Key::Tab, Modifiers::default())),
            "nested={nested}: nowhere else to go"
        );
    }
}

/// Fix round 1 (Minor 5): a modal removed, or taken out of the tree, after the paint and
/// before the next build holds nothing back in that build.
#[test]
fn modal_gone_since_paint_holds_nothing_back() {
    /// A modal box holding the button "In".
    fn modal_box(cx: &mut BuildCx) -> ElementId {
        let b = cx.element();
        let inner = tappable(cx, "In", &Rc::new(Cell::new(0)));
        cx.set_children(b, &[inner]);
        cx.bind_semantics(b, || Semantics {
            role: Role::Dialog,
            label: Some("Box".to_owned()),
            modal: true,
            ..Semantics::default()
        });
        b
    }
    for removed in [true, false] {
        let out = slot::<Signal<bool>>();
        let o = out.clone();
        let mut app = App::new(painter(), move || {
            move |cx: &mut BuildCx| {
                let shown = signal(true);
                let root = cx.element();
                let behind = tappable(cx, "Behind", &Rc::new(Cell::new(0)));
                let holder = cx.element();
                // Removed: built in the children binding's run, so it goes with the next
                // run. Detached: built here, so it stays alive out of the tree.
                if removed {
                    cx.bind_children(holder, move |cx| {
                        if shown.get() {
                            vec![modal_box(cx)]
                        } else {
                            Vec::new()
                        }
                    });
                } else {
                    let kept = modal_box(cx);
                    cx.bind_children(
                        holder,
                        move |_| {
                            if shown.get() { vec![kept] } else { Vec::new() }
                        },
                    );
                }
                cx.set_children(root, &[behind, holder]);
                o.set(Some(shown));
                root
            }
        });
        app.set_viewport(400, 400, 1.0);
        app.frame(0).expect("first frame");
        assert_eq!(
            buttons(&app.accessibility_tree()),
            ["In"],
            "removed={removed}"
        );
        let shown = take(&out);
        app.update(|| shown.set(false));
        // No frame: the last paint still had the modal.
        // (A box taken out since the paint is still read until the next paint, as any
        // element is; what matters is that it no longer hides `Behind`.)
        let u = app.accessibility_tree();
        assert!(
            buttons(&u).contains(&"Behind"),
            "removed={removed}: nothing held back: {:?}",
            buttons(&u)
        );
    }
}

/// What [`BuildCx::behind_modal`] says of an element beside the modal one, of one inside it and of
/// the modal one itself, as it is marked, hidden and shown again.
#[test]
fn behind_modal_follows_the_shown_one() {
    type Asks = [Box<dyn Fn() -> bool>; 3];
    let out = slot::<(Signal<bool>, Signal<bool>)>();
    let asks: Rc<std::cell::RefCell<Option<Asks>>> = Rc::default();
    let (o, keep) = (out.clone(), asks.clone());
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let (modal, hidden) = (signal(false), signal(false));
            let taps = Rc::new(Cell::new(0));
            let (root, boxed) = (cx.element(), cx.element());
            let beside = tappable(cx, "Beside", &taps);
            let inside = tappable(cx, "Inside", &taps);
            cx.set_children(boxed, &[inside]);
            cx.bind_semantics(boxed, move || Semantics {
                modal: modal.get(),
                hidden: hidden.get(),
                ..Semantics::default()
            });
            cx.set_children(root, &[beside, boxed]);
            *keep.borrow_mut() = Some([
                Box::new(cx.behind_modal(beside)),
                Box::new(cx.behind_modal(inside)),
                Box::new(cx.behind_modal(boxed)),
            ]);
            o.set(Some((modal, hidden)));
            root
        }
    });
    let (modal, hidden) = take(&out);
    let asks = asks.borrow_mut().take().expect("built");
    let says = |app: &mut App| app.update(|| [0, 1, 2].map(|i| asks[i]()));
    assert_eq!(says(&mut app), [false; 3], "nothing is modal");
    app.update(|| modal.set(true));
    assert_eq!(says(&mut app), [true, false, false], "before any paint");
    app.update(|| hidden.set(true));
    assert_eq!(says(&mut app), [false; 3], "a hidden one holds nothing");
    app.update(|| hidden.set(false));
    assert_eq!(says(&mut app), [true, false, false]);
    drop(app);
    assert!(!asks[0](), "the app is gone");
}
