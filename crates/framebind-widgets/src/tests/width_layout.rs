//! `width_layout`: a child built for the window's width class, built again only when the class
//! changes.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use framebind_core::testing::{self, AppCounts};
use framebind_core::{
    App, BuildCx, ElementId, Env, Key, KeyEvent, Modifiers, View, WidthClass, after, effect, memo,
    on_cleanup, signal,
};
use framebind_test::{Finder, TestApp, TestAppConfig, heap};

use super::{FRAME, Slot, app_at, frame_of, probe};
use crate::{Flex, button, column, default_theme, row, show_when, text, width_layout};

/// What a test sees of the children `width_layout` builds.
#[derive(Default)]
struct Builds {
    /// How many times `make` ran.
    count: Cell<u32>,
    /// The class the last child was built for.
    class: Cell<Option<WidthClass>>,
    /// The element of the last child's first button, "One".
    one: Slot,
}

/// Two buttons that take the focus, "One" (recorded in `one`) and "Two": side by side when
/// `wide`, one under the other when not.
fn pair(wide: bool, one: &Slot) -> Flex {
    let first = probe(button("One").on_tap(|| {}), one);
    let second = button("Two").on_tap(|| {});
    if wide {
        row((first, second))
    } else {
        column((first, second))
    }
}

/// `pair`, side by side from `Medium` on, in a `width_layout`. Counts each build in `builds`.
fn two_buttons(builds: &Rc<Builds>) -> impl View + 'static + use<> {
    let builds = Rc::clone(builds);
    width_layout(move |class| {
        builds.count.set(builds.count.get() + 1);
        builds.class.set(Some(class));
        pair(class >= WidthClass::Medium, &builds.one)
    })
}

/// A test app `width` dp wide at a scale of 1, over `root`, with the `Env` its build saw.
fn at_width<V: View + 'static>(width: u32, root: impl FnOnce() -> V + 'static) -> (TestApp, Env) {
    let seen = Rc::new(Cell::new(None));
    let s = Rc::clone(&seen);
    let config = TestAppConfig {
        width_px: width,
        height_px: 800,
        scale: 1.0,
        ..TestAppConfig::default()
    };
    let app = TestApp::from_config(config, move || {
        let view = root();
        move |cx: &mut BuildCx| {
            s.set(Some(cx.env()));
            view.build(cx)
        }
    });
    (app, seen.get().expect("the root was built"))
}

/// Gives the window `width` dp and draws a frame.
fn resize(app: &mut TestApp, width: u32) {
    app.app_mut().set_viewport(width, 800, 1.0);
    app.frame();
}

#[test]
fn the_child_matches_the_starting_class() {
    let cases = [
        (320, WidthClass::Compact),
        (700, WidthClass::Medium),
        (1000, WidthClass::Expanded),
        (1300, WidthClass::Large),
        (1700, WidthClass::ExtraLarge),
    ];
    for (width, class) in cases {
        let builds = Rc::new(Builds::default());
        let b = Rc::clone(&builds);
        let (mut app, _) = at_width(width, move || two_buttons(&b));
        // The class the last build saw: the first build sees 0 by 0, which is compact, so a
        // wider window builds a second time once the host sizes it.
        assert_eq!(builds.class.get(), Some(class), "{width} dp");
        let one = app.node(&Finder::label("One")).bounds_dp;
        let two = app.node(&Finder::label("Two")).bounds_dp;
        if class >= WidthClass::Medium {
            assert_eq!(two.y0, one.y0, "{width} dp: side by side");
        } else {
            assert!(two.y0 >= one.y1, "{width} dp: one under the other");
        }
    }
}

#[test]
fn crossing_600_dp_rebuilds_once() {
    let builds = Rc::new(Builds::default());
    let b = Rc::clone(&builds);
    let (mut app, _) = at_width(599, move || two_buttons(&b));
    let start = builds.count.get();
    assert_eq!(builds.class.get(), Some(WidthClass::Compact));
    resize(&mut app, 600);
    assert_eq!(builds.count.get(), start + 1, "600 dp is medium");
    assert_eq!(builds.class.get(), Some(WidthClass::Medium));
    resize(&mut app, 599);
    assert_eq!(builds.count.get(), start + 2, "and back");
    assert_eq!(builds.class.get(), Some(WidthClass::Compact));
    app.frame();
    assert_eq!(builds.count.get(), start + 2, "once for each crossing");
}

#[test]
fn a_resize_within_a_class_rebuilds_nothing() {
    let builds = Rc::new(Builds::default());
    let b = Rc::clone(&builds);
    let (mut app, _) = at_width(320, move || two_buttons(&b));
    let start = builds.count.get();
    let nodes = app.counts().live_reactive_nodes;
    for width in [400, 599, 360] {
        resize(&mut app, width);
    }
    assert_eq!(builds.count.get(), start, "compact throughout");
    assert_eq!(app.counts().live_reactive_nodes, nodes, "nothing was made");
    resize(&mut app, 900);
    let start = builds.count.get();
    for width in [1000, 1199, 840] {
        resize(&mut app, width);
    }
    assert_eq!(builds.count.get(), start, "expanded throughout");
}

#[test]
fn a_signal_read_in_make_rebuilds_nothing() {
    let builds = Rc::new(Cell::new(0));
    let made = Rc::new(Cell::new(None));
    let (b, m) = (Rc::clone(&builds), Rc::clone(&made));
    let (mut app, _) = at_width(320, move || {
        let n = signal(1_u32);
        m.set(Some(n));
        width_layout(move |_| {
            b.set(b.get() + 1);
            text(format!("Built at {}", n.get()))
        })
    });
    let n = made.get().expect("the root was built");
    let start = builds.get();
    app.update(|| n.set(2));
    app.frame();
    assert_eq!(builds.get(), start, "make's own reads are not followed");
    resize(&mut app, 700);
    assert_eq!(builds.get(), start + 1, "the class still is");
}

/// The recipe of the building guide before `width_layout`: a memo of the width class read by
/// `bind_children`, with the same pair.
fn by_hand() -> impl View + 'static {
    move |cx: &mut BuildCx| -> ElementId {
        let size = cx.env().window_size;
        let class = memo(move || size.get().width_class());
        let e = cx.element();
        cx.bind_children(e, move |cx| {
            let wide = class.get() >= WidthClass::Medium;
            vec![pair(wide, &Slot::default()).build(cx)]
        });
        e
    }
}

/// The heap operations of a resize to `width` dp and the frame after it.
fn resize_cost(app: &mut App, ns: &mut i64, width: u32) -> u64 {
    *ns += FRAME;
    let now = *ns;
    let ((), ops) = heap::count(|| {
        app.set_viewport(width, 800, 1.0);
        app.frame(now);
    });
    ops
}

/// Warms `app` up with three rounds of resizes between `a` and `b` dp, so the buffers a resize
/// fills have grown, then returns the heap operations of one more resize to `b`.
fn warm_cost(app: &mut App, a: u32, b: u32) -> u64 {
    let mut ns = FRAME;
    for _ in 0..3 {
        resize_cost(app, &mut ns, b);
        resize_cost(app, &mut ns, a);
    }
    resize_cost(app, &mut ns, b)
}

/// What a memo of the width class, read by a children binding, adds to a resize of `pair` in
/// a plain column: the memo's new value, a box of its own and the old one's free, though the
/// class stays. The write's walk to the memo and the binding, the binding queued and the memo
/// checked again touch no heap (14 before the runtime kept its lists' room, 2026-12-17).
const SIZE_MEMO_OPS: u64 = 2;

#[test]
fn a_within_class_resize_costs_the_recipes_memo() {
    for (from, to, wide) in [(320, 500, false), (900, 1100, true)] {
        let mut built = app_at(from, 1.0, || two_buttons(&Rc::new(Builds::default())));
        let ours = warm_cost(&mut built, from, to);
        let mut hand = app_at(from, 1.0, by_hand);
        assert_eq!(ours, warm_cost(&mut hand, from, to), "{from} to {to} dp");
        let mut bare = app_at(from, 1.0, move || column((pair(wide, &Slot::default()),)));
        let bare = warm_cost(&mut bare, from, to);
        assert_eq!(ours - bare, SIZE_MEMO_OPS, "{from} to {to} dp");
    }
}

/// The heap operations of a change from compact to medium with `two_buttons`: the old column's
/// disposal and the new row's build (363 before the runtime kept its lists' room, 2026-12-17).
const CLASS_CHANGE_OPS: u64 = 341;

#[test]
fn a_class_change_costs_at_most_the_recipe() {
    let mut built = app_at(320, 1.0, || two_buttons(&Rc::new(Builds::default())));
    let ours = warm_cost(&mut built, 320, 700);
    let mut hand = app_at(320, 1.0, by_hand);
    let theirs = warm_cost(&mut hand, 320, 700);
    assert_eq!(ours, CLASS_CHANGE_OPS, "compact to medium");
    assert!(ours <= theirs, "{ours} against the recipe's {theirs}");
}

#[test]
fn a_removed_focus_moves_as_core_says() {
    let builds = Rc::new(Builds::default());
    let b = Rc::clone(&builds);
    let after = Slot::default();
    let a = after.clone();
    let (mut app, env) = at_width(320, move || {
        column((two_buttons(&b), probe(button("After").on_tap(|| {}), &a)))
    });
    let focus = env.focus;
    let tab = KeyEvent::new(Key::Tab, Modifiers::default());
    let focused = |app: &mut TestApp| app.update(|| focus.get_untracked());

    app.app_mut().key_event(tab);
    let one = builds.one.get();
    assert_eq!(focused(&mut app), one, "Tab reaches the first button");
    resize(&mut app, 500);
    assert_eq!(focused(&mut app), one, "a resize within the class keeps it");

    resize(&mut app, 700);
    assert_ne!(builds.one.get(), one, "the child was built again");
    assert_eq!(focused(&mut app), None, "the removed button's focus goes");
    let tree = app.tree();
    let root = tree.tree.as_ref().expect("a full tree").root;
    assert_eq!(
        tree.focus, root,
        "a screen reader's focus goes to the window"
    );
    app.app_mut().key_event(tab);
    assert_eq!(
        focused(&mut app),
        builds.one.get(),
        "Tab starts again at the new child's first button"
    );

    let after = after.get();
    app.update(|| focus.set(after));
    resize(&mut app, 320);
    assert_eq!(
        focused(&mut app),
        after,
        "a focus outside the builder stays"
    );
}

#[test]
fn the_builder_node_is_a_plain_box() {
    // The builder's box is a plain column, which every plain box is in the tree: a generic
    // container with no role or label of its own. So the tree is the one of the same child in
    // a plain column, and in a `show_when` that holds.
    let (mut built, _) = at_width(320, || column((two_buttons(&Rc::new(Builds::default())),)));
    let (mut bare, _) = at_width(320, || column((column((pair(false, &Slot::default()),)),)));
    let (mut shown, _) = at_width(320, || {
        column((show_when(|| true, || pair(false, &Slot::default())),))
    });
    let nodes = |app: &mut TestApp| {
        let tree = app.tree();
        tree.nodes
            .iter()
            .map(|(_, n)| (n.role(), n.label().map(str::to_owned)))
            .collect::<Vec<_>>()
    };
    let ours = nodes(&mut built);
    assert_eq!(ours, nodes(&mut bare), "as a plain column");
    assert_eq!(ours, nodes(&mut shown), "as show_when's box");
}

/// The colours of the glyphs of a repainted frame.
fn glyph_colors(app: &mut TestApp) -> Vec<[f32; 4]> {
    app.app_mut().repaint_all();
    app.frame();
    testing::instances(app.scene())
        .glyphs
        .iter()
        .map(|g| g.color)
        .collect()
}

#[test]
fn dark_mode_reaches_the_child_without_rebuild() {
    let builds = Rc::new(Cell::new(0));
    let b = Rc::clone(&builds);
    let (mut app, _) = at_width(320, move || {
        width_layout(move |_| {
            b.set(b.get() + 1);
            text("Dark or light")
        })
    });
    let start = builds.get();
    let token = |dark: bool| super::premul(default_theme(dark).colors.on_surface);
    let light = glyph_colors(&mut app);
    assert!(!light.is_empty());
    assert!(light.iter().all(|c| *c == token(false)), "the light role");
    app.app_mut().set_system_dark(true);
    app.frame();
    let dark = glyph_colors(&mut app);
    assert!(dark.iter().all(|c| *c == token(true)), "the dark role");
    assert_eq!(builds.get(), start, "without a rebuild");
}

// Bold text is not tested here: `App::set_font_weight_adjustment` writes the tree and no `Env`
// signal, so no builder can rebuild on it.
#[test]
fn font_scale_reaches_the_child_without_rebuild() {
    let builds = Rc::new(Cell::new(0));
    let slot = Slot::default();
    let (b, s) = (Rc::clone(&builds), slot.clone());
    let (mut app, _) = at_width(320, move || {
        width_layout(move |_| {
            b.set(b.get() + 1);
            probe(text("Scaled"), &s)
        })
    });
    let start = builds.get();
    let before = frame_of(app.app(), &slot).h;
    app.app_mut().set_font_scale(2.0);
    app.frame();
    assert!(frame_of(app.app(), &slot).h > before, "the text grows");
    assert_eq!(builds.get(), start, "without a rebuild");
}

#[test]
fn grow_fills_the_parent() {
    let slot = Slot::default();
    let s = slot.clone();
    let app = app_at(320, 1.0, move || {
        let child = move |_| probe(column((text("Fill"),)).grow(1.0), &s);
        column((width_layout(child).grow(1.0),)).grow(1.0)
    });
    assert_eq!(frame_of(&app, &slot).h, 800.0, "the child fills the window");

    let slot = Slot::default();
    let s = slot.clone();
    let app = app_at(320, 1.0, move || {
        let child = move |_| probe(column((text("Fill"),)).grow(1.0), &s);
        column((width_layout(child),)).grow(1.0)
    });
    let h = frame_of(&app, &slot).h;
    assert!(h < 100.0, "without it, as tall as the text: {h}");
}

#[test]
fn width_layout_at_rest_wants_no_frame() {
    let builds = Rc::new(Builds::default());
    let b = Rc::clone(&builds);
    let (mut app, _) = at_width(320, move || two_buttons(&b));
    app.assert_steady();
    let layouts = AppCounts::of(app.app()).layout_passes;
    resize(&mut app, 700);
    assert!(AppCounts::of(app.app()).layout_passes > layouts);
    app.settle();
    app.assert_steady();
}

/// A child that reads the window size in an effect of its own and records, on each run, the
/// class it was built for and the width it saw.
fn size_watcher(class: WidthClass, seen: Rc<RefCell<Vec<(WidthClass, f32)>>>) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let size = cx.env().window_size;
        effect(move || seen.borrow_mut().push((class, size.get().width)));
        text("Watcher").build(cx)
    }
}

#[test]
fn a_class_change_reaches_no_old_child() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let s = Rc::clone(&seen);
    let (mut app, _) = at_width(500, move || {
        width_layout(move |class| size_watcher(class, Rc::clone(&s)))
    });
    for width in [700, 500, 700] {
        resize(&mut app, width);
    }
    let seen = seen.borrow();
    let strays: Vec<_> = seen
        .iter()
        .filter(|(class, width)| class_of(*width) != *class)
        .collect();
    assert!(
        strays.is_empty(),
        "an old child saw a width outside its class: {strays:?}"
    );
    assert!(seen.len() >= 4, "each child ran: {seen:?}");
}

/// The width class of a window `width` dp wide.
fn class_of(width: f32) -> WidthClass {
    framebind_core::WindowSize::new(width, 800.0).width_class()
}

/// What a test sees of the children `timed_child` builds.
#[derive(Default)]
struct Life {
    /// How many children's scopes were disposed.
    cleanups: Cell<u32>,
    /// The build numbers of the children whose timer fired.
    fired: RefCell<Vec<u32>>,
}

/// A text that counts its scope's disposal and starts a timer of one second that records
/// `build` when it fires.
fn timed_child(build: u32, life: Rc<Life>) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let l = Rc::clone(&life);
        on_cleanup(move || l.cleanups.set(l.cleanups.get() + 1));
        after(1_000, move || life.fired.borrow_mut().push(build));
        text("Timed").build(cx)
    }
}

#[test]
fn a_class_change_disposes_the_old_child() {
    let life = Rc::new(Life::default());
    let builds = Rc::new(Cell::new(0));
    let (l, b) = (Rc::clone(&life), Rc::clone(&builds));
    let (mut app, _) = at_width(320, move || {
        width_layout(move |_| {
            b.set(b.get() + 1);
            timed_child(b.get(), Rc::clone(&l))
        })
    });
    let (start, nodes) = (builds.get(), app.counts().live_reactive_nodes);
    let cleanups = life.cleanups.get();
    resize(&mut app, 700);
    resize(&mut app, 320);
    assert_eq!(builds.get(), start + 2);
    assert_eq!(
        life.cleanups.get(),
        cleanups + 2,
        "one disposal per crossing"
    );
    assert_eq!(
        app.counts().live_reactive_nodes,
        nodes,
        "nothing left behind"
    );
    app.advance_ms(2_000);
    app.settle();
    assert_eq!(
        *life.fired.borrow(),
        [builds.get()],
        "only the last child's timer"
    );
}

#[test]
fn a_hidden_builder_leaves_no_live_node() {
    let made = Rc::new(Cell::new(None));
    let m = Rc::clone(&made);
    let (mut app, _) = at_width(320, move || {
        let shown = signal(false);
        m.set(Some(shown));
        column((show_when(
            move || shown.get(),
            || two_buttons(&Rc::new(Builds::default())),
        ),))
    });
    let shown = made.get().expect("the root was built");
    let turn = |app: &mut TestApp, on: bool| {
        app.update(|| shown.set(on));
        app.frame();
        app.counts().live_reactive_nodes
    };
    // The first show leaves one node that a bare child in `show_when` leaves too (52 to 53 with
    // `pair` alone): the count to come back to is the one after a first show and hide.
    turn(&mut app, true);
    let nodes = turn(&mut app, false);
    assert!(turn(&mut app, true) > nodes, "the builder is there");
    resize(&mut app, 700);
    assert_eq!(
        turn(&mut app, false),
        nodes,
        "its memo, binding and child went"
    );
}
