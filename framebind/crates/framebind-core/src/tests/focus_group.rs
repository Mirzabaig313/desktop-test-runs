//! Focus groups ([`BuildCx::set_focus_group`]): a group is one Tab stop, entered at its selected
//! member, and the arrow keys move inside it.

use super::{painter, sized, slot, take};
use crate::{
    App, BuildCx, ElementId, Env, Key, KeyEvent, Modifiers, Role, Semantics, Signal, signal,
};

const SHIFT: Modifiers = Modifiers {
    shift: true,
    ctrl: false,
    alt: false,
    meta: false,
};

struct Built {
    env: Env,
    before: ElementId,
    /// The group's members.
    members: [ElementId; 3],
    after: ElementId,
    selected: Signal<Option<usize>>,
}

/// A tappable 100 × 40 dp box. A member reports itself as selected through `selected`.
fn tappable(cx: &mut BuildCx, index: Option<(usize, Signal<Option<usize>>)>) -> ElementId {
    marked(cx, index, Mark::Selected)
}

/// How a member says it is the chosen one: a selected button, or a toggled radio.
#[derive(Clone, Copy, PartialEq)]
enum Mark {
    Selected,
    Toggled,
}

/// [`tappable`], with a member that reports itself as chosen by `mark`.
fn marked(
    cx: &mut BuildCx,
    index: Option<(usize, Signal<Option<usize>>)>,
    mark: Mark,
) -> ElementId {
    let e = cx.element();
    cx.bind_layout(e, || sized(100.0, 40.0));
    cx.on_tap(e, || {});
    cx.bind_semantics(e, move || {
        let chosen = index.and_then(|(i, selected)| selected.get().map(|s| s == i));
        let radio = mark == Mark::Toggled && index.is_some();
        Semantics {
            role: if radio { Role::Radio } else { Role::Button },
            label: Some("Item".to_owned()),
            selected: chosen.filter(|_| !radio),
            toggled: chosen.filter(|_| radio),
            ..Semantics::default()
        }
    });
    e
}

/// `before`, a box of three members (a group when `grouped`), `after`; `selected` starts as
/// given.
fn app(grouped: bool, selected: Option<usize>) -> (App, Built) {
    app_marked(grouped, selected, Mark::Selected)
}

/// [`app`] with members that report the chosen one by `mark`.
fn app_marked(grouped: bool, selected: Option<usize>, mark: Mark) -> (App, Built) {
    let made = slot::<(Env, [ElementId; 5], Signal<Option<usize>>)>();
    let m = made.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let selected = signal(selected);
            let root = cx.element();
            let before = tappable(cx, None);
            let ms = [0, 1, 2].map(|i| marked(cx, Some((i, selected)), mark));
            let group = cx.element();
            cx.set_children(group, &ms);
            cx.set_focus_group(group, grouped);
            let after = tappable(cx, None);
            cx.set_children(root, &[before, group, after]);
            m.set(Some((
                cx.env(),
                [before, ms[0], ms[1], ms[2], after],
                selected,
            )));
            root
        }
    });
    app.set_viewport(400, 400, 1.0);
    app.frame(0).expect("first frame");
    let (env, [before, m0, m1, m2, after], selected) = take(&made);
    let built = Built {
        env,
        before,
        members: [m0, m1, m2],
        after,
        selected,
    };
    (app, built)
}

fn press(app: &mut App, key: Key, mods: Modifiers) -> bool {
    app.key_event(KeyEvent::new(key, mods))
}

fn focus(app: &mut App, b: &Built) -> Option<ElementId> {
    let env = b.env;
    app.update(|| env.focus.get_untracked())
}

fn focus_on(app: &mut App, b: &Built, e: ElementId) {
    let env = b.env;
    app.update(|| env.focus.set(Some(e)));
}

/// Where the focus is after each of `n` Tab (or Shift+Tab) presses.
fn tabs(app: &mut App, b: &Built, mods: Modifiers, n: usize) -> Vec<Option<ElementId>> {
    (0..n)
        .map(|_| {
            press(app, Key::Tab, mods);
            focus(app, b)
        })
        .collect()
}

#[test]
fn tab_passes_a_focus_group_in_one_step() {
    let (mut app, b) = app(true, None);
    let [m0, m1, _] = b.members;
    // The group is entered at its first member and left at once.
    assert_eq!(
        tabs(&mut app, &b, Modifiers::default(), 5),
        [
            Some(b.before),
            Some(m0),
            Some(b.after),
            Some(b.before),
            Some(m0)
        ]
    );
    // From a middle member the next Tab leaves the group, not the member's neighbour.
    focus_on(&mut app, &b, m1);
    assert!(press(&mut app, Key::Tab, Modifiers::default()));
    assert_eq!(focus(&mut app, &b), Some(b.after));
}

#[test]
fn tab_enters_a_group_at_its_selected_member() {
    let (mut app, b) = app(true, Some(1));
    let [_, m1, _] = b.members;
    focus_on(&mut app, &b, b.before);
    assert!(press(&mut app, Key::Tab, Modifiers::default()));
    assert_eq!(focus(&mut app, &b), Some(m1));
    // Backwards, from after the group, it enters at the selected member too.
    focus_on(&mut app, &b, b.after);
    assert!(press(&mut app, Key::Tab, SHIFT));
    assert_eq!(focus(&mut app, &b), Some(m1));
    // A change of the selection moves the entry point.
    app.update(|| b.selected.set(Some(2)));
    focus_on(&mut app, &b, b.before);
    press(&mut app, Key::Tab, Modifiers::default());
    assert_eq!(focus(&mut app, &b), Some(b.members[2]));
}

#[test]
fn tab_enters_radios_at_the_chosen_one() {
    let (mut app, b) = app_marked(true, Some(1), Mark::Toggled);
    focus_on(&mut app, &b, b.before);
    assert!(press(&mut app, Key::Tab, Modifiers::default()));
    assert_eq!(focus(&mut app, &b), Some(b.members[1]));
    focus_on(&mut app, &b, b.after);
    assert!(press(&mut app, Key::Tab, SHIFT));
    assert_eq!(focus(&mut app, &b), Some(b.members[1]));
}

#[test]
fn shift_tab_enters_a_group_at_its_last() {
    let (mut app, b) = app(true, None);
    let [_, m1, m2] = b.members;
    focus_on(&mut app, &b, b.after);
    assert!(press(&mut app, Key::Tab, SHIFT));
    assert_eq!(focus(&mut app, &b), Some(m2));
    assert!(press(&mut app, Key::Tab, SHIFT));
    assert_eq!(focus(&mut app, &b), Some(b.before));
    // From a middle member, Shift+Tab leaves the group.
    focus_on(&mut app, &b, m1);
    assert!(press(&mut app, Key::Tab, SHIFT));
    assert_eq!(focus(&mut app, &b), Some(b.before));
}

#[test]
fn arrow_keys_stop_at_a_groups_ends() {
    let (mut app, b) = app(true, None);
    let [m0, m1, m2] = b.members;
    let none = Modifiers::default();
    focus_on(&mut app, &b, m0);
    assert!(!press(&mut app, Key::Up, none), "nothing before the first");
    assert!(!press(&mut app, Key::Left, none));
    assert_eq!(focus(&mut app, &b), Some(m0));
    assert!(press(&mut app, Key::Down, none));
    assert_eq!(focus(&mut app, &b), Some(m1));
    assert!(press(&mut app, Key::Right, none));
    assert_eq!(focus(&mut app, &b), Some(m2));
    assert!(!press(&mut app, Key::Down, none), "nothing after the last");
    assert!(!press(&mut app, Key::Right, none));
    assert_eq!(focus(&mut app, &b), Some(m2));
    assert!(press(&mut app, Key::Up, none));
    assert_eq!(focus(&mut app, &b), Some(m1));
    // From outside, an arrow is the plain linear move.
    focus_on(&mut app, &b, b.before);
    assert!(press(&mut app, Key::Down, none));
    assert_eq!(focus(&mut app, &b), Some(m0));
    focus_on(&mut app, &b, b.after);
    assert!(press(&mut app, Key::Up, none));
    assert_eq!(focus(&mut app, &b), Some(m2));
}

#[test]
fn group_turned_off_restores_every_stop() {
    let (mut app, b) = app(false, Some(1));
    let [m0, m1, m2] = b.members;
    assert_eq!(
        tabs(&mut app, &b, Modifiers::default(), 5),
        [Some(b.before), Some(m0), Some(m1), Some(m2), Some(b.after)]
    );
}

#[test]
fn focus_group_keeps_the_accessibility_order() {
    let tree = |grouped| {
        let (mut app, _) = app(grouped, Some(1));
        format!("{:?}", app.accessibility_tree().nodes)
    };
    assert_eq!(tree(true), tree(false), "the tree does not know the group");
}

#[test]
fn outermost_group_wins_over_a_nested_one() {
    let made = slot::<(Env, [ElementId; 4])>();
    let m = made.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let before = tappable(cx, None);
            let (a, b, c) = (tappable(cx, None), tappable(cx, None), tappable(cx, None));
            let inner = cx.element();
            cx.set_children(inner, &[b, c]);
            cx.set_focus_group(inner, true);
            let outer = cx.element();
            cx.set_children(outer, &[a, inner]);
            cx.set_focus_group(outer, true);
            let after = tappable(cx, None);
            cx.set_children(root, &[before, outer, after]);
            m.set(Some((cx.env(), [before, a, c, after])));
            root
        }
    });
    app.set_viewport(400, 400, 1.0);
    app.frame(0).expect("first frame");
    let (env, [before, a, c, after]) = take(&made);
    app.update(|| env.focus.set(Some(before)));
    // One stop for the outer group: the inner flag splits nothing.
    assert!(press(&mut app, Key::Tab, Modifiers::default()));
    assert_eq!(app.update(|| env.focus.get_untracked()), Some(a));
    assert!(press(&mut app, Key::Tab, Modifiers::default()));
    assert_eq!(app.update(|| env.focus.get_untracked()), Some(after));
    // From a member of the inner group, Tab leaves the outer one.
    app.update(|| env.focus.set(Some(c)));
    assert!(press(&mut app, Key::Tab, Modifiers::default()));
    assert_eq!(app.update(|| env.focus.get_untracked()), Some(after));
}
