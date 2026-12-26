//! `top_bar`: a title, an optional Back and subtitle, and up to two icon buttons at the end.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use accesskit::Role;
use framebind_core::{Edges, Key, KeyEvent, Modifiers, signal, testing};
use framebind_test::{Finder, TestApp, TestAppConfig, heap};

use super::overlay_traps::warned;
use super::{assert_follows_theme_without_rebuild, glyph_colors, height_of};
use crate::soft::soft_theme;
use crate::{
    ColorRole, Look, LookInput, Navigator, SPACE, Theme, TopBar, TopBarStyle, button, column,
    default_theme, icon, icons, navigator, scaffold, scroll_view, set_look, text, top_bar,
};

/// Which icon button was tapped, in order.
type Taps = Rc<RefCell<Vec<&'static str>>>;

/// A phone 400 × 800 dp at scale 1, so a layout number is dp and a pixel.
fn phone() -> TestAppConfig {
    TestAppConfig {
        width_px: 400,
        height_px: 800,
        scale: 1.0,
        safe_area: Edges::default(),
        ..TestAppConfig::default()
    }
}

/// An app whose root screen has pushed a screen under `make`'s bar, settled; the navigator.
fn app_with(make: impl FnOnce(Navigator, Taps) -> TopBar + 'static) -> (TestApp, Navigator, Taps) {
    let (taps, slot) = (Taps::default(), Rc::new(Cell::new(None)));
    let (shared, made) = (Rc::clone(&taps), slot.clone());
    let mut app = TestApp::from_config(phone(), move || {
        let (nav, screens) = navigator(move |nav| {
            nav.push(move || scaffold((text("Body"),)).top_bar(make(nav, shared)));
            text("Home")
        });
        made.set(Some(nav));
        screens
    });
    app.settle();
    (app, slot.get().expect("built"), taps)
}

/// A bar with a title, Back and two icon buttons that record their taps.
fn full_bar(nav: Navigator, taps: Taps) -> TopBar {
    let (a, b) = (Rc::clone(&taps), taps);
    top_bar("Details")
        .back(nav)
        .icon_button(icons::PLUS, "Add", move || a.borrow_mut().push("Add"))
        .icon_button(icons::TRASH, "Delete", move || {
            b.borrow_mut().push("Delete")
        })
}

fn depth(app: &mut TestApp, nav: Navigator) -> usize {
    app.update(|| nav.depth())
}

fn press(app: &mut TestApp, key: Key) {
    app.app_mut()
        .key_event(KeyEvent::new(key, Modifiers::default()));
    app.frame();
}

#[test]
fn a_top_bar_title_is_a_heading() {
    let (mut app, ..) = app_with(|_, _| top_bar("Details"));
    let title = app.node(&Finder::label("Details"));
    assert_eq!(title.role, Role::Heading);
}

#[test]
fn back_pops_and_is_named_back() {
    let ways: [fn(&mut TestApp); 3] = [
        |app| app.tap(&Finder::label("Back")),
        |app| {
            press(app, Key::Tab);
            press(app, Key::Enter);
        },
        |app| app.accessibility_click(&Finder::label("Back")),
    ];
    for way in ways {
        let (mut app, nav, _) = app_with(full_bar);
        assert_eq!(app.node(&Finder::label("Back")).role, Role::Button);
        assert_eq!(depth(&mut app, nav), 2);
        way(&mut app);
        app.settle();
        assert_eq!(depth(&mut app, nav), 1, "popped once");
    }
}

#[test]
fn on_back_can_take_the_press_and_stop_the_pop() {
    let (calls, takes) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(true)));
    let (count, take) = (Rc::clone(&calls), Rc::clone(&takes));
    let (mut app, nav, _) = app_with(move |nav, _| {
        top_bar("Details").back(nav).on_back(move || {
            count.set(count.get() + 1);
            take.get()
        })
    });
    app.tap(&Finder::label("Back"));
    app.accessibility_click(&Finder::label("Back"));
    press(&mut app, Key::Tab);
    press(&mut app, Key::Enter);
    app.settle();
    assert_eq!(calls.get(), 3, "each way of pressing Back asks the handler");
    assert_eq!(depth(&mut app, nav), 2, "the handler took every press");
    takes.set(false);
    app.tap(&Finder::label("Back"));
    app.settle();
    assert_eq!(calls.get(), 4, "asked again");
    assert_eq!(depth(&mut app, nav), 1, "declined, so the bar pops");
}

#[test]
fn without_back_there_is_no_back_button() {
    let (mut app, ..) = app_with(|_, _| top_bar("Details"));
    assert!(!app.shows(&Finder::label("Back")));
}

#[test]
fn back_lines_up_with_the_content_edge() {
    let (mut app, ..) = app_with(full_bar);
    let back = app.node(&Finder::label("Back")).bounds_dp;
    assert_eq!(
        back.x0,
        f64::from(SPACE.l),
        "the same edge as a padded body"
    );
    assert_eq!(back.y1 - back.y0, 44.0, "drawn at the control height");
    assert_eq!(back.y0, f64::from(SPACE.s), "padded above");
}

#[test]
fn icon_buttons_are_named_buttons_at_the_end() {
    let (mut app, _, taps) = app_with(full_bar);
    let (add, delete) = (
        app.node(&Finder::label("Add")),
        app.node(&Finder::label("Delete")),
    );
    assert_eq!((add.role, delete.role), (Role::Button, Role::Button));
    assert_eq!(
        delete.bounds_dp.x1,
        400.0 - f64::from(SPACE.l),
        "at the end"
    );
    assert_eq!(delete.bounds_dp.x0 - add.bounds_dp.x1, f64::from(SPACE.m));
    assert_eq!(
        delete.bounds_dp.x1 - delete.bounds_dp.x0,
        44.0,
        "44 dp wide"
    );
    app.tap(&Finder::label("Delete"));
    app.accessibility_click(&Finder::label("Add"));
    assert_eq!(*taps.borrow(), ["Delete", "Add"], "each ran once");
}

#[test]
fn a_third_button_is_left_out_and_warns() {
    let (mut app, ..) =
        app_with(|nav, taps| full_bar(nav, taps).icon_button(icons::INFO, "Info", || {}));
    assert_eq!(warned(app.app_mut(), "TopBarButtonsCut"), 1);
    assert!(!app.shows(&Finder::label("Info")), "left out");
    assert!(app.shows(&Finder::label("Add")) && app.shows(&Finder::label("Delete")));
    let (mut two, ..) = app_with(full_bar);
    assert_eq!(
        warned(two.app_mut(), "TopBarButtonsCut"),
        0,
        "two is within it"
    );
}

#[test]
fn a_subtitle_is_a_caption_under_the_title() {
    let (mut app, ..) = app_with(|_, _| top_bar("Details").subtitle("Updated today"));
    let title = app.node(&Finder::label("Details")).bounds_dp;
    let subtitle = app
        .tree()
        .nodes
        .iter()
        .find(|(_, n)| n.value() == Some("Updated today"))
        .and_then(|(_, n)| n.bounds())
        .expect("the subtitle shows");
    assert!(subtitle.y0 >= title.y1, "under the title");
    assert!(
        subtitle.y1 - subtitle.y0 < title.y1 - title.y0,
        "in the smaller caption type"
    );
}

#[test]
fn tab_order_is_back_then_the_buttons() {
    for (tabs, want) in [(2, "Add"), (3, "Delete")] {
        let (mut app, nav, taps) = app_with(full_bar);
        for _ in 0..tabs {
            press(&mut app, Key::Tab);
        }
        press(&mut app, Key::Enter);
        assert_eq!(*taps.borrow(), [want], "{tabs} tabs reach {want}");
        assert_eq!(depth(&mut app, nav), 2, "Back was only passed");
    }
}

#[test]
fn dark_and_font_scale_need_no_rebuild() {
    let mut app = TestApp::from_config(phone(), || {
        top_bar("Details")
            .subtitle("Updated today")
            .icon_button(icons::PLUS, "Add", || {})
    });
    assert_follows_theme_without_rebuild(
        &mut app,
        height_of(Finder::label("Details")),
        &[Finder::label("Details"), Finder::label("Add")],
    );
}

#[test]
fn a_long_title_wraps_between_the_buttons() {
    let (mut app, ..) = app_with(|nav, _| {
        top_bar("A title so long that it needs several lines to fit between the buttons of the bar")
            .back(nav)
            .icon_button(icons::PLUS, "Add", || {})
            .icon_button(icons::TRASH, "Delete", || {})
    });
    let heading = app.node(&Finder::role(Role::Heading)).bounds_dp;
    let (back, add, delete) = (
        app.node(&Finder::label("Back")).bounds_dp,
        app.node(&Finder::label("Add")).bounds_dp,
        app.node(&Finder::label("Delete")).bounds_dp,
    );
    assert!(heading.y1 - heading.y0 > 48.0, "wrapped onto several lines");
    assert!(
        heading.x0 >= back.x1 && heading.x1 <= add.x0,
        "between the buttons"
    );
    assert_eq!(
        delete.x1,
        400.0 - f64::from(SPACE.l),
        "the end button stays on screen"
    );
    for b in [back, add, delete] {
        assert_eq!(
            (b.x1 - b.x0, b.y1 - b.y0),
            (44.0, 44.0),
            "icon buttons keep the control height"
        );
    }
}

#[test]
fn back_is_disabled_on_the_root_screen() {
    let slot = Rc::new(Cell::new(None));
    let made = slot.clone();
    let mut app = TestApp::from_config(phone(), move || {
        let (_, screens) = navigator(move |nav| {
            made.set(Some(nav));
            scaffold((text("Body"),)).top_bar(top_bar("Home").back(nav))
        });
        screens
    });
    app.settle();
    let back = Finder::label("Back");
    assert!(app.node(&back).disabled, "nothing to pop to");
    app.tap(&back);
    press(&mut app, Key::Tab);
    press(&mut app, Key::Enter);
    let nav = slot.get().expect("built");
    assert_eq!(depth(&mut app, nav), 1, "still on the root");
    let (mut pushed, ..) = app_with(full_bar);
    assert!(
        !pushed.node(&back).disabled,
        "enabled once a screen is pushed"
    );
}

#[test]
fn a_top_bar_at_rest_allocates_nothing() {
    let (mut app, ..) = app_with(|nav, taps| full_bar(nav, taps).subtitle("Updated today"));
    // Ten repainted frames count 0 heap operations each (the counting allocator is this test
    // binary's) and leave no frame wanted.
    app.assert_steady();
}

// ---- the large form ----

/// A look that is Soft with a top bar whose two heights, inset and buttons all differ, so a
/// number read from the wrong field shows.
fn tall_bars(input: LookInput) -> Theme {
    let t = soft_theme(input);
    t.with_controls(
        t.controls
            .with_top_bar(TopBarStyle::new(48.0, 90.0, 36.0, 30.0)),
    )
}

/// `bar` above a button named "Below", whose top edge is the bar's bottom edge.
fn above_text(bar: impl FnOnce() -> TopBar + 'static) -> TestApp {
    let mut app = TestApp::from_config(phone(), move || column((bar(), button("Below"))));
    app.settle();
    app
}

fn bottom_of_bar(app: &mut TestApp) -> f64 {
    app.node(&Finder::label("Below")).bounds_dp.y0
}

#[test]
fn large_title_is_a_display_heading() {
    let mut app = above_text(|| top_bar("Gallery").large());
    let title = app.node(&Finder::label("Gallery"));
    assert_eq!(title.role, Role::Heading);
    let style = default_theme(false)
        .type_scale
        .get(crate::TypeRole::Display);
    let display = f64::from(style.size * style.line_height);
    assert_eq!(title.bounds_dp.y1 - title.bounds_dp.y0, display);
    let (mut plain, ..) = app_with(|_, _| top_bar("Gallery"));
    let headline = plain.node(&Finder::label("Gallery")).bounds_dp;
    assert!(display > headline.y1 - headline.y0, "larger than Headline");
}

#[test]
fn large_bar_takes_the_large_height() {
    let mut app = above_text(|| top_bar("Gallery").large());
    assert_eq!(bottom_of_bar(&mut app), 64.0, "Soft's large height");
    app.update(|| set_look(Look::new(tall_bars)));
    app.settle();
    assert_eq!(bottom_of_bar(&mut app), 90.0, "large_height, not height");
    let title = app.node(&Finder::label("Gallery")).bounds_dp;
    assert_eq!(title.x0, 30.0, "title_inset from the edge");
}

#[test]
fn standard_bar_is_unchanged_by_large() {
    let mut plain = above_text(|| top_bar("Details"));
    let before = bottom_of_bar(&mut plain);
    plain.update(|| set_look(Look::new(tall_bars)));
    plain.settle();
    assert_eq!(
        bottom_of_bar(&mut plain),
        before,
        "the look's sizes are not read"
    );
    let title = plain.node(&Finder::label("Details")).bounds_dp;
    assert_eq!(title.x0, f64::from(SPACE.l), "the standard padding");
    let mut large = above_text(|| top_bar("Details").large());
    let headline = large.node(&Finder::label("Details")).bounds_dp;
    assert_ne!(
        headline.y1 - headline.y0,
        title.y1 - title.y0,
        "Display differs"
    );
}

#[test]
fn large_bar_keeps_back_and_buttons_in_order() {
    let (mut app, nav, _) = app_with(|nav, taps| {
        let (a, b) = (Rc::clone(&taps), taps);
        top_bar("Gallery")
            .large()
            .subtitle("9 pages")
            .back(nav)
            .icon_button(icons::PLUS, "Add", move || a.borrow_mut().push("Add"))
            .icon_button(icons::TRASH, "Delete", move || {
                b.borrow_mut().push("Delete")
            })
    });
    let (back, title, add, delete) = (
        app.node(&Finder::label("Back")).bounds_dp,
        app.node(&Finder::label("Gallery")).bounds_dp,
        app.node(&Finder::label("Add")).bounds_dp,
        app.node(&Finder::label("Delete")).bounds_dp,
    );
    assert!(back.x1 <= title.x0 && title.x1 <= add.x0 && add.x1 <= delete.x0);
    assert_eq!(delete.x1, 400.0 - f64::from(SPACE.m), "at the end");
    let subtitle = app
        .tree()
        .nodes
        .iter()
        .any(|(_, n)| n.value() == Some("9 pages"));
    assert!(subtitle, "the subtitle shows");
    app.tap(&Finder::label("Back"));
    app.settle();
    assert_eq!(depth(&mut app, nav), 1, "Back popped");
    let (mut keys, nav, taps) = app_with(|nav, taps| full_bar(nav, taps).large());
    for _ in 0..3 {
        press(&mut keys, Key::Tab);
    }
    press(&mut keys, Key::Enter);
    assert_eq!(*taps.borrow(), ["Delete"], "Tab order: Back, Add, Delete");
    assert_eq!(depth(&mut keys, nav), 2, "Back was only passed");
}

#[test]
fn back_is_a_plain_accent_symbol() {
    let (app, ..) = app_with(|nav, _| top_bar("Gallery").large().back(nav));
    let mut reference = TestApp::from_config(phone(), || {
        icon(icons::ARROW_LEFT).size(24.0).color(ColorRole::Primary)
    });
    reference.settle();
    let arrow = glyph_colors(&reference);
    assert!(!arrow.is_empty());
    let drawn = glyph_colors(&app);
    assert_eq!(
        drawn[..arrow.len()],
        arrow,
        "the arrow is in the accent colour"
    );
    let quads = testing::instances(app.scene()).quads;
    assert_eq!(
        quads.iter().filter(|q| q.fill[3] > 0.0).count(),
        0,
        "no container"
    );
}

/// The top of the tallest glyph the app drew, in dp at scale 1: the large title's.
fn title_top(app: &TestApp) -> f32 {
    let glyphs = testing::instances(app.scene()).glyphs;
    let tallest = glyphs
        .iter()
        .max_by(|a, b| a.bounds[3].total_cmp(&b.bounds[3]));
    tallest.expect("text is drawn").bounds[1]
}

#[test]
fn large_bar_scrolls_inside_scroll_content() {
    let offset = Rc::new(Cell::new(None));
    let slot = offset.clone();
    let mut app = TestApp::from_config(phone(), move || {
        let at = signal(0.0_f32);
        slot.set(Some(at));
        let lines: Vec<_> = (0..60).map(|i| text(format!("Line {i}"))).collect();
        column((scroll_view((top_bar("Gallery").large(), column(lines))).offset(at),))
    });
    app.settle();
    let (at, before) = (offset.get().expect("built"), title_top(&app));
    app.update(|| at.set(20.0));
    app.settle();
    assert_eq!(
        before - title_top(&app),
        20.0,
        "the bar moved with the content"
    );
}

#[test]
fn large_title_follows_theme_without_rebuild() {
    let mut app = TestApp::from_config(phone(), || {
        top_bar("Gallery")
            .large()
            .subtitle("9 pages")
            .icon_button(icons::PLUS, "Add", || {})
    });
    assert_follows_theme_without_rebuild(
        &mut app,
        height_of(Finder::label("Gallery")),
        &[Finder::label("Gallery"), Finder::label("Add")],
    );
}

#[test]
fn look_switch_repaints_the_bar_without_rebuild() {
    let mut app = above_text(|| {
        top_bar("Gallery")
            .large()
            .icon_button(icons::PLUS, "Add", || {})
    });
    let (counts, id) = (app.counts(), app.node(&Finder::label("Gallery")).id);
    app.update(|| set_look(Look::new(tall_bars)));
    app.settle();
    assert_eq!(bottom_of_bar(&mut app), 90.0, "laid out again");
    let now = app.counts();
    assert_eq!(now.live_elements, counts.live_elements);
    assert_eq!(now.live_reactive_nodes, counts.live_reactive_nodes);
    assert_eq!(app.node(&Finder::label("Gallery")).id, id, "not rebuilt");
}

#[test]
fn large_bar_at_rest_wants_no_frame() {
    let mut app = above_text(|| top_bar("Gallery").large().subtitle("9 pages"));
    app.assert_at_rest();
}

#[test]
fn large_bar_steady_frame_allocates_nothing() {
    let (mut app, ..) = app_with(|nav, taps| full_bar(nav, taps).large().subtitle("9 pages"));
    app.assert_steady();
}

/// The heap operations of each frame from a push of a plain screen to the settled frame, under
/// a root screen whose bar is `bar`.
fn push_frames(bar: impl FnOnce(Navigator) -> TopBar + 'static) -> Vec<u64> {
    let slot = Rc::new(Cell::new(None));
    let made = slot.clone();
    let mut app = TestApp::from_config(phone(), move || {
        let (nav, screens) = navigator(move |nav| scaffold((text("Body"),)).top_bar(bar(nav)));
        made.set(Some(nav));
        screens
    });
    app.settle();
    let nav: Navigator = slot.get().expect("built");
    app.update(|| nav.push(|| text("Next")));
    let mut ops = Vec::new();
    loop {
        let (drawn, n) = heap::count(|| app.frame());
        if !drawn {
            return ops;
        }
        ops.push(n);
        assert!(ops.len() < 100, "the push never settles");
    }
}

/// What a push costs, frame by frame, under a root screen with a large bar and Back, which the
/// push enables. The same push under a bar with no Back and no large title makes the
/// operations of `PLAIN_PUSH_OPS`.
///
/// History: the plain push's first frame was 103 and is 102 since `Env` gained the
/// `keyboard_inset` signal (2026-12-11), the only change since the last pass that runs in this
/// test; the one-operation step is not traced further. `LARGE_PUSH_OPS` did not move. On
/// harfrust (2026-12-12) each first frame is 16 fewer, 85 and 86: it lays out one text and
/// shapes one run, 10 and 6 fewer operations with the Latin fixture font. Since each font keeps
/// its shape plans (2026-12-15) the run finds its plan: each first frame is 27 fewer, 58 and 59.
/// Since a run's glyphs go straight into the paragraph's list (2026-12-15), 2 fewer again.
/// Since effect and memo reruns keep their lists' room (2026-12-17), each frame after the first
/// is 38 fewer. Since the letters of a line that are far outside the window are not drawn at their
/// new positions (2026-12-23), the eighth frame is 1 fewer and the eleventh 2.
const LARGE_PUSH_OPS: [u64; 22] = [
    56, 24, 12, 8, 14, 6, 4, 7, 7, 5, 4, 4, 6, 4, 6, 4, 4, 4, 4, 4, 4, 4,
];
const PLAIN_PUSH_OPS: [u64; 22] = [
    57, 22, 16, 7, 13, 6, 4, 4, 8, 4, 4, 4, 4, 4, 6, 4, 4, 4, 4, 4, 4, 4,
];

#[test]
fn back_enable_change_costs_its_pinned_count() {
    let large = push_frames(|nav| top_bar("Gallery").large().back(nav));
    let plain = push_frames(|_| top_bar("Gallery"));
    assert_eq!(plain, PLAIN_PUSH_OPS, "the push alone");
    assert_eq!(large, LARGE_PUSH_OPS, "the push that enables Back");
}
