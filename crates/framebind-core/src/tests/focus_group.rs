//! Focus groups ([`BuildCx::set_focus_group`]): a group is one Tab stop, entered at its selected
//! member, and the arrow keys move inside it.

use std::cell::Cell;
use std::rc::Rc;

use super::{FRAME_NS, painter, sized, slot, take};
use crate::{
    App, BuildCx, ElementId, Env, Key, KeyEvent, LayoutStyle, Modifiers, Role, ScrollStep,
    Semantics, Signal, Transform, Visual, signal,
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

/// Where the focus group of [`scrolled`] is: around the scroller, or the scroller itself.
#[derive(Clone, Copy, Debug)]
enum GroupAt {
    Around,
    Scroller,
}

/// [`app`] with the members in a scroller 60 dp tall that shows the first of them and half of the
/// next, pages by 60 dp and brings a focused member into view. Also how often it paged, and how far
/// down it is.
fn scrolled(at: GroupAt, selected: Option<usize>) -> (App, Built, Rc<Cell<u32>>, Rc<Cell<f32>>) {
    let (pages, shown) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0.0)));
    let made = slot::<(Env, [ElementId; 5], Signal<Option<usize>>)>();
    let (m, p, at_dp) = (made.clone(), pages.clone(), shown.clone());
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let (selected, offset) = (signal(selected), signal(0.0_f32));
            let (root, around, scroller) = (cx.element(), cx.element(), cx.element());
            let content = cx.element();
            cx.bind_layout(scroller, || sized(100.0, 60.0));
            cx.bind_visual(scroller, || Visual::default().clip(true));
            cx.bind_transform(scroller, move || {
                at_dp.set(offset.get());
                Transform::translate(0.0, -offset.get())
            });
            cx.on_scroll_page(scroller, move |step| {
                let by = if step == ScrollStep::Forward {
                    60.0
                } else {
                    -60.0
                };
                let now = offset.get_untracked();
                let to = (now + by).clamp(0.0, 60.0);
                offset.set(to);
                p.set(p.get() + u32::from(to != now));
                to != now
            });
            cx.on_reveal(scroller, move |top, bottom| {
                let now = offset.get_untracked();
                let to = now + top.min(0.0) + (bottom - 60.0).max(0.0);
                offset.set(to.clamp(0.0, 60.0));
            });
            let before = tappable(cx, None);
            let ms = [0, 1, 2].map(|i| tappable(cx, Some((i, selected))));
            for e in ms {
                cx.bind_layout(e, || LayoutStyle {
                    shrink: 0.0,
                    ..sized(100.0, 40.0)
                });
            }
            cx.set_children(content, &ms);
            cx.bind_layout(content, || LayoutStyle {
                shrink: 0.0,
                ..LayoutStyle::default()
            });
            cx.set_children(scroller, &[content]);
            cx.set_children(around, &[scroller]);
            let group = match at {
                GroupAt::Around => around,
                GroupAt::Scroller => scroller,
            };
            cx.set_focus_group(group, true);
            let after = tappable(cx, None);
            cx.set_children(root, &[before, around, after]);
            let all = [before, ms[0], ms[1], ms[2], after];
            m.set(Some((cx.env(), all, selected)));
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
    (app, built, pages, shown)
}

#[test]
fn tab_leaves_a_scrolled_group_in_one_step() {
    for at in [GroupAt::Around, GroupAt::Scroller] {
        let (mut app, b, pages, _) = scrolled(at, None);
        let [m0, ..] = b.members;
        focus_on(&mut app, &b, m0);
        assert!(press(&mut app, Key::Tab, Modifiers::default()));
        app.frame(FRAME_NS);
        assert_eq!(focus(&mut app, &b), Some(b.after), "{at:?}");
        assert_eq!(pages.get(), 0, "{at:?}: it paged nothing");
        focus_on(&mut app, &b, m0);
        assert!(press(&mut app, Key::Tab, SHIFT));
        assert_eq!(focus(&mut app, &b), Some(b.before), "{at:?}: and back");
    }
}

#[test]
fn tab_enters_at_a_member_out_of_view() {
    for at in [GroupAt::Around, GroupAt::Scroller] {
        for (from_after, mods) in [(false, Modifiers::default()), (true, SHIFT)] {
            let (mut app, b, _, shown) = scrolled(at, Some(2));
            let last = b.members[2];
            let start = if from_after { b.after } else { b.before };
            focus_on(&mut app, &b, start);
            assert!(press(&mut app, Key::Tab, mods));
            assert_eq!(focus(&mut app, &b), Some(last), "{at:?}");
            for i in 1..4 {
                app.frame(i * FRAME_NS);
            }
            assert_eq!(shown.get(), 60.0, "{at:?}: brought into view");
            assert!(press(&mut app, Key::Tab, Modifiers::default()));
            assert_eq!(focus(&mut app, &b), Some(b.after), "{at:?}: one step out");
        }
    }
}

#[test]
fn arrow_reaches_a_member_out_of_view() {
    for at in [GroupAt::Around, GroupAt::Scroller] {
        let (mut app, b, pages, shown) = scrolled(at, None);
        let [m0, m1, m2] = b.members;
        // The first two show at the top, and the last two at the end.
        focus_on(&mut app, &b, m1);
        for (key, to, dp) in [
            (Key::Down, m2, 60.0),
            (Key::Up, m1, 24.0),
            (Key::Up, m0, 0.0),
        ] {
            assert!(press(&mut app, key, Modifiers::default()), "{at:?} {key:?}");
            assert_eq!(focus(&mut app, &b), Some(to), "{at:?} {key:?}");
            for i in 1..4 {
                app.frame(i * FRAME_NS);
            }
            assert!(
                (shown.get() - dp).abs() <= 20.0,
                "{at:?} {key:?}: {}",
                shown.get()
            );
        }
        assert!(!press(&mut app, Key::Up, Modifiers::default()), "the end");
        assert_eq!(pages.get(), 0);
    }
}

#[test]
fn member_no_scroller_shows_is_not_entered() {
    // The chosen member lies past the edge of a box that cuts it and scrolls nothing. A page that
    // scrolls around that box moves the box, and the member stays cut.
    for page_scrolls in [false, true] {
        let made = slot::<(Env, [ElementId; 3])>();
        let m = made.clone();
        let mut app = App::new(painter(), move || {
            move |cx: &mut BuildCx| {
                let selected = signal(Some(1));
                let (root, group) = (cx.element(), cx.element());
                let before = tappable(cx, None);
                let ms = [0, 1].map(|i| tappable(cx, Some((i, selected))));
                cx.set_children(group, &ms);
                for e in ms {
                    cx.bind_layout(e, || LayoutStyle {
                        shrink: 0.0,
                        ..sized(100.0, 40.0)
                    });
                }
                cx.bind_layout(group, || sized(100.0, 40.0));
                cx.bind_visual(group, || Visual::default().clip(true));
                cx.set_focus_group(group, true);
                cx.set_children(root, &[before, group]);
                if page_scrolls {
                    cx.on_reveal(root, |_, _| {});
                }
                m.set(Some((cx.env(), [before, ms[0], ms[1]])));
                root
            }
        });
        app.set_viewport(400, 400, 1.0);
        app.frame(0).expect("first frame");
        let (env, [before, first, _]) = take(&made);
        app.update(|| env.focus.set(Some(before)));
        assert!(press(&mut app, Key::Tab, Modifiers::default()));
        let now = app.update(|| env.focus.get_untracked());
        assert_eq!(now, Some(first), "the page scrolls: {page_scrolls}");
        assert!(!press(&mut app, Key::Down, Modifiers::default()), "an end");
    }
}

/// A group in a box that its page has scrolled out of view: an arrow goes on to the next member, which
/// the page's scroller can show, unless the box covers the window, which no scroller moves.
#[test]
fn arrow_finds_no_member_in_a_window_cover_out_of_view() {
    for covers in [false, true] {
        let made = slot::<(Env, [ElementId; 2])>();
        let m = made.clone();
        let mut app = App::new(painter(), move || {
            move |cx: &mut BuildCx| {
                let selected = signal(None);
                let (page, above) = (cx.element(), cx.element());
                let (around, group) = (cx.element(), cx.element());
                cx.bind_layout(page, || sized(400.0, 200.0));
                cx.bind_visual(page, || Visual::default().clip(true));
                cx.on_reveal(page, |_, _| {});
                for (e, height) in [(above, 300.0), (around, 100.0)] {
                    cx.bind_layout(e, move || LayoutStyle {
                        shrink: 0.0,
                        ..sized(400.0, height)
                    });
                }
                cx.bind_visual(around, || Visual::default().clip(true));
                cx.set_covers_window(group, covers);
                cx.set_focus_group(group, true);
                let ms = [0, 1].map(|i| tappable(cx, Some((i, selected))));
                cx.set_children(group, &ms);
                cx.set_children(around, &[group]);
                cx.set_children(page, &[above, around]);
                m.set(Some((cx.env(), ms)));
                page
            }
        });
        app.set_viewport(400, 400, 1.0);
        app.frame(0).expect("first frame");
        let (env, [first, second]) = take(&made);
        app.update(|| env.focus.set(Some(first)));
        press(&mut app, Key::Down, Modifiers::default());
        let now = app.update(|| env.focus.get_untracked());
        assert_eq!(now == Some(second), !covers, "covers: {covers}");
    }
}

#[test]
fn arrow_behind_a_modal_enters_it() {
    // The focus stays on a member that a scroller could show more of, when a modal comes over it.
    let made = slot::<(Env, Signal<bool>, [ElementId; 2])>();
    let m = made.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let (shown, selected) = (signal(false), signal(None));
            let (root, list, modal) = (cx.element(), cx.element(), cx.element());
            let ms = [0, 1].map(|i| tappable(cx, Some((i, selected))));
            for e in ms {
                cx.bind_layout(e, || LayoutStyle {
                    shrink: 0.0,
                    ..sized(100.0, 40.0)
                });
            }
            cx.bind_layout(list, || sized(100.0, 40.0));
            cx.bind_visual(list, || Visual::default().clip(true));
            cx.on_reveal(list, |_, _| {});
            cx.set_children(list, &ms);
            cx.set_focus_group(list, true);
            let inside = tappable(cx, None);
            cx.set_children(modal, &[inside]);
            cx.bind_semantics(modal, move || Semantics {
                modal: shown.get(),
                ..Semantics::default()
            });
            cx.set_children(root, &[list, modal]);
            m.set(Some((cx.env(), shown, [ms[0], inside])));
            root
        }
    });
    app.set_viewport(400, 400, 1.0);
    app.frame(0).expect("first frame");
    let (env, shown, [member, inside]) = take(&made);
    app.update(|| shown.set(true));
    app.frame(FRAME_NS);
    for key in [Key::Down, Key::Up] {
        app.update(|| env.focus.set(Some(member)));
        assert!(press(&mut app, key, Modifiers::default()), "{key:?}");
        let now = app.update(|| env.focus.get_untracked());
        assert_eq!(now, Some(inside), "{key:?}: into the modal, not behind it");
    }
}

#[test]
fn tab_that_paged_enters_at_the_chosen_member() {
    // A page 60 dp tall shows its first control alone; the group under it has its chosen member out
    // of view in a scroller of its own.
    let made = slot::<(Env, ElementId, ElementId)>();
    let m = made.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let (selected, paged) = (signal(Some(1)), signal(0.0_f32));
            let (root, page, list) = (cx.element(), cx.element(), cx.element());
            for e in [page, list] {
                cx.bind_visual(e, || Visual::default().clip(true));
                cx.bind_layout(e, || LayoutStyle {
                    shrink: 0.0,
                    ..sized(100.0, 60.0)
                });
            }
            cx.bind_transform(page, move || Transform::translate(0.0, -paged.get()));
            cx.on_scroll_page(page, move |_| {
                let moves = paged.get_untracked() == 0.0;
                paged.set(60.0);
                moves
            });
            cx.on_reveal(list, |_, _| {});
            let first = tappable(cx, None);
            let ms = [0, 1].map(|i| tappable(cx, Some((i, selected))));
            for e in [first, ms[0], ms[1]] {
                cx.bind_layout(e, || LayoutStyle {
                    shrink: 0.0,
                    ..sized(100.0, 60.0)
                });
            }
            cx.set_children(list, &ms);
            cx.set_focus_group(list, true);
            cx.set_children(page, &[first, list]);
            cx.set_children(root, &[page]);
            m.set(Some((cx.env(), first, ms[1])));
            root
        }
    });
    app.set_viewport(400, 400, 1.0);
    app.frame(0).expect("first frame");
    let (env, first, chosen) = take(&made);
    app.update(|| env.focus.set(Some(first)));
    assert!(press(&mut app, Key::Tab, Modifiers::default()));
    let now = app.update(|| env.focus.get_untracked());
    assert_eq!(now, Some(first), "it paged");
    app.frame(FRAME_NS);
    assert_eq!(app.update(|| env.focus.get_untracked()), Some(chosen));
}
