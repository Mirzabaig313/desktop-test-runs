use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{
    BuildCx, Density, Dimension, Key, KeyEvent, LayoutStyle, Modifiers, PointerEvent, PointerPhase,
    Rgba, Signal, View, Visual, signal,
};
use framebind_render::instances::QuadInstance;
use framebind_test::accesskit::Role;
use framebind_test::{FRAME_NS, Finder, TestApp, TestAppConfig, heap};

use super::super::bar::{FADE_HOLD_MS, FADE_STEP_MS, FADE_STEPS};
use crate::{
    DEFAULT_LOOK, DEFAULT_SCROLL_BAR_STYLE, Look, LookInput, ScrollBar, ScrollBarStyle, Theme,
    column, scroll_view, set_look, theme_override, virtual_list,
};

/// In dp, at a scale of 1.
const WIDTH: f32 = 400.0;
const HEIGHT: f32 = 600.0;
/// In dp.
const CONTENT: f32 = 2_000.0;
const RANGE: f32 = CONTENT - HEIGHT;
/// The viewport less the 48 dp that a page keeps.
const PAGE: f32 = HEIGHT - 48.0;
/// The Soft look's bar at `Compact`.
const SOFT: ScrollBarStyle = ScrollBarStyle::new(8.0, 2.0, 24.0);
/// The middle of the thumb, from the window's left.
const THUMB_X: f32 = WIDTH - SOFT.inset - SOFT.thickness / 2.0;
const FILL: Rgba = Rgba(220, 220, 220, 255);
const MS: i64 = 1_000_000;

/// With the default bar, which fades, in place of the look's.
fn fading(_: LookInput, theme: Theme) -> Theme {
    theme.with_controls(theme.controls.with_scroll_bar(DEFAULT_SCROLL_BAR_STYLE))
}

const FADING_LOOK: Look = Look::new(fading_look);

fn fading_look(input: LookInput) -> Theme {
    fading(input, DEFAULT_LOOK.theme(input))
}

/// The width that a bar which stays takes beside the content.
const GUTTER: f32 = SOFT.thickness + 2.0 * SOFT.inset;

fn block(length: Signal<f32>) -> impl View + 'static {
    move |cx: &mut BuildCx| {
        let e = cx.element();
        cx.bind_layout(e, move || LayoutStyle {
            height: Dimension::Dp(length.get()),
            shrink: 0.0,
            ..LayoutStyle::default()
        });
        cx.bind_visual(e, || Visual::default().background(FILL));
        e
    }
}

struct Page {
    app: TestApp,
    offset: Signal<f32>,
    length: Signal<f32>,
}

#[derive(Clone, Copy)]
struct Setup {
    bar: ScrollBar,
    density: Density,
    /// Uses the default bar, which fades, in place of Soft's.
    fades: bool,
}

const COMPACT: Setup = Setup {
    bar: ScrollBar::Look,
    density: Density::Compact,
    fades: false,
};

/// The offset and the content's length.
type Made = (Signal<f32>, Signal<f32>);

fn page(setup: Setup) -> Page {
    let made: Rc<Cell<Option<Made>>> = Rc::default();
    let out = Rc::clone(&made);
    let config = TestAppConfig {
        width_px: WIDTH as u32,
        height_px: HEIGHT as u32,
        scale: 1.0,
        ..TestAppConfig::default()
    };
    let mut app = TestApp::from_config(config, move || {
        let (offset, length) = (signal(0.0_f32), signal(CONTENT));
        out.set(Some((offset, length)));
        let view = scroll_view((block(length),))
            .offset(offset)
            .scroll_bar(setup.bar);
        move |cx: &mut BuildCx| {
            if setup.fades {
                theme_override(fading, view).build(cx)
            } else {
                view.build(cx)
            }
        }
    });
    app.app_mut().set_density(setup.density);
    app.settle();
    let (offset, length) = made.take().expect("built");
    Page {
        app,
        offset,
        length,
    }
}

impl Page {
    fn offset(&mut self) -> f32 {
        let offset = self.offset;
        self.app.update(|| offset.get_untracked())
    }

    fn jump(&mut self, to: f32) {
        let offset = self.offset;
        self.app.update(|| offset.set(to));
        self.app.settle();
    }

    fn thumbs(&self, style: ScrollBarStyle) -> Vec<(f32, f32, f32)> {
        thumbs(&self.app, style)
    }

    /// The top and the length of the one thumb of the Soft bar, in dp.
    fn thumb(&self) -> (f32, f32) {
        let thumbs = self.thumbs(SOFT);
        assert_eq!(thumbs.len(), 1, "one thumb: {thumbs:?}");
        (thumbs[0].0, thumbs[0].1)
    }

    fn touch(&mut self, phase: PointerPhase, (x, y): (f32, f32)) {
        let at = self.app.now_ns();
        self.app
            .app_mut()
            .pointer(PointerEvent::touch(phase, 0, x, y, at));
    }
}

/// The top, the length and the alpha of each thumb, in dp.
fn thumbs(app: &TestApp, style: ScrollBarStyle) -> Vec<(f32, f32, f32)> {
    let x = WIDTH - style.inset - style.thickness;
    quads(app)
        .into_iter()
        .filter(|q| close(q.bounds[2], style.thickness) && close(q.bounds[0], x))
        .map(|q| (q.bounds[1], q.bounds[3], q.fill[3]))
        .collect()
}

fn quads(app: &TestApp) -> Vec<QuadInstance> {
    framebind_core::testing::instances(app.scene()).quads
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() <= 0.05
}

/// The Soft thumb's length and travel in this window.
fn soft_thumb() -> (f32, f32) {
    let track = HEIGHT - 2.0 * SOFT.inset;
    let length = track * HEIGHT / CONTENT;
    (length, track - length)
}

#[test]
fn a_thumb_drag_scrolls_the_view() {
    let mut p = page(COMPACT);
    let (length, travel) = soft_thumb();
    let (top, drawn) = p.thumb();
    assert!(
        close(top, SOFT.inset) && close(drawn, length),
        "{top}, {drawn}"
    );
    // A quarter of the travel.
    let from = (THUMB_X, SOFT.inset + length / 2.0);
    let to = (from.0, from.1 + travel / 4.0);
    p.app.drag(from, to, 8);
    p.app.settle();
    let offset = p.offset();
    assert!((offset - RANGE / 4.0).abs() < 0.5, "{offset}");
    let (top, _) = p.thumb();
    assert!((top - (SOFT.inset + travel / 4.0)).abs() < 0.5, "{top}");
    // Beside the thumb the drag pulls the content, back towards the start.
    p.app.drag((THUMB_X, 500.0), (THUMB_X, 560.0), 8);
    p.app.settle();
    assert!(p.offset() < offset, "{} after {offset}", p.offset());
}

/// In the strip at the window's edge the drag is the thumb's, and over the row the content's. A
/// thumb dragged down scrolls forward, and content dragged down scrolls back.
#[test]
fn a_drag_beside_the_thumb_finds_its_owner() {
    let drag_from = |x: f32| {
        let mut p = page(COMPACT);
        p.jump(RANGE / 2.0);
        let (top, length) = p.thumb();
        let y = top + length / 2.0;
        p.app.drag((x, y), (x, y + 40.0), 8);
        p.app.settle();
        p.offset() - RANGE / 2.0
    };
    let edge = drag_from(WIDTH - 1.0);
    assert!(edge > 0.0, "in the strip's inset: the thumb's ({edge})");
    let row = drag_from(WIDTH - GUTTER - 6.0);
    assert!(row < 0.0, "on the row's edge: the content's ({row})");
}

#[test]
fn a_wheel_over_the_bar_scrolls() {
    let mut p = page(COMPACT);
    p.app.wheel((THUMB_X, 300.0), (0.0, -40.0));
    p.app.settle();
    assert!(p.offset() > 0.0, "{}", p.offset());
}

#[test]
fn a_lasting_bar_leaves_the_rows_whole() {
    let row_width = |app: &TestApp| -> Vec<f32> {
        quads(app)
            .into_iter()
            .filter(|q| close(q.bounds[3], CONTENT))
            .map(|q| q.bounds[2])
            .collect()
    };
    let (mut app, taps) = tapped_page(COMPACT);
    assert_eq!(thumbs(&app, SOFT).len(), 1, "the bar shows");
    assert_eq!(
        row_width(&app),
        vec![WIDTH - GUTTER],
        "the row ends where the bar's room starts"
    );
    let (fading_app, _) = tapped_page(Setup {
        fades: true,
        ..COMPACT
    });
    assert_eq!(row_width(&fading_app), vec![WIDTH], "under a fading bar");
    app.tap_at(WIDTH - GUTTER - 6.0, 300.0);
    app.settle();
    assert_eq!(taps.get(), 1, "the row's last 12 dp are the row's");
}

#[test]
fn a_track_click_pages_the_view() {
    let mut p = page(COMPACT);
    p.app.tap_at(THUMB_X, 500.0);
    p.app.settle();
    assert_eq!(p.offset(), PAGE, "below the thumb: a page forward");
    let (top, _) = p.thumb();
    p.app.tap_at(THUMB_X, top + 2.0);
    p.app.settle();
    assert_eq!(p.offset(), PAGE, "on the thumb: no page");
    p.app.tap_at(THUMB_X, top - 10.0);
    p.app.settle();
    assert_eq!(p.offset(), 0.0, "above the thumb: a page back");
}

#[test]
fn the_bar_shows_only_at_compact() {
    let mut touch = page(Setup {
        density: Density::Touch,
        ..COMPACT
    });
    // At `Touch` the look has the default bar, which would show while the view scrolls.
    touch.app.wheel((200.0, 300.0), (0.0, -40.0));
    touch.app.settle();
    let touch_style = crate::TOUCH_CONTROLS.scroll_bar;
    assert!(touch.offset() > 0.0, "the step scrolled");
    assert!(touch.thumbs(touch_style).is_empty(), "no bar at Touch");
    assert!(touch.thumbs(SOFT).is_empty(), "no bar at Touch");
    touch.app.app_mut().set_density(Density::Compact);
    touch.app.settle();
    assert_eq!(touch.thumbs(SOFT).len(), 1, "a bar at Compact");
    let length = touch.length;
    touch.app.update(|| length.set(HEIGHT));
    touch.app.settle();
    assert!(touch.thumbs(SOFT).is_empty(), "nothing to scroll");
    let always = page(Setup {
        bar: ScrollBar::Always,
        density: Density::Touch,
        ..COMPACT
    });
    assert_eq!(always.thumbs(touch_style).len(), 1, "Always at Touch");
    let never = page(Setup {
        bar: ScrollBar::Never,
        ..COMPACT
    });
    assert!(never.thumbs(SOFT).is_empty(), "Never at Compact");
}

#[test]
fn the_bar_follows_a_long_content_change() {
    let mut p = page(COMPACT);
    p.jump(RANGE);
    let (length, travel) = soft_thumb();
    let (top, drawn) = p.thumb();
    assert!(
        close(top, SOFT.inset + travel) && close(drawn, length),
        "{top}, {drawn}"
    );
    // Ten times the content gives the shortest thumb.
    let long = CONTENT * 10.0;
    let l = p.length;
    p.app.update(|| l.set(long));
    p.app.settle();
    let track = HEIGHT - 2.0 * SOFT.inset;
    let travel = track - SOFT.min_thumb;
    let want = SOFT.inset + travel * RANGE / (long - HEIGHT);
    let (top, drawn) = p.thumb();
    assert_eq!(drawn, SOFT.min_thumb);
    assert!((top - want).abs() < 0.05, "{top} against {want}");
}

#[test]
fn the_bar_fades_and_then_rests() {
    let mut p = page(Setup {
        fades: true,
        ..COMPACT
    });
    let style = DEFAULT_SCROLL_BAR_STYLE;
    assert!(p.thumbs(style).is_empty(), "no bar before a scroll");
    let stepped = p.app.now_ns();
    p.app.wheel((200.0, 300.0), (0.0, -40.0));
    p.app.settle();
    let alpha = |p: &Page| p.thumbs(style).first().map_or(0.0, |t| t.2);
    let full = alpha(&p);
    assert!(full > 0.0, "the bar shows after a step");
    let end = p.app.app().next_deadline_ns().expect("the hold's end");
    let hold = i64::from(FADE_HOLD_MS) * MS;
    assert!(
        end - stepped >= hold && end - stepped <= hold + FRAME_NS,
        "{end}"
    );
    let before = end - p.app.now_ns() - FRAME_NS - MS;
    p.app
        .advance_ms(u32::try_from(before / MS).expect("a short wait"));
    p.app.frame();
    assert_eq!(alpha(&p), full, "held");
    // Then it fades in steps of one frame each, and asks for no frame between them.
    p.app.advance_ms(1);
    let mut seen = Vec::new();
    let step_ns = i64::from(FADE_STEP_MS) * MS;
    for step in 0..FADE_STEPS {
        let stepped = p.app.now_ns() + FRAME_NS;
        assert!(p.app.frame(), "step {step} draws");
        seen.push(alpha(&p));
        if step + 1 < FADE_STEPS {
            assert!(
                !p.app.frame(),
                "nothing drawn between steps {step} and {}",
                step + 1
            );
            let wake = p.app.app().next_deadline_ns().expect("the next step");
            assert_eq!(wake - stepped, step_ns, "the next step's wake time");
        }
        p.app.advance_ms(FADE_STEP_MS);
    }
    let falling = seen.windows(2).all(|w| w[1] < w[0]);
    assert!(falling && seen[0] < full, "{seen:?}");
    assert_eq!(seen.last(), Some(&0.0), "{seen:?}");
    p.app.settle();
    p.app.assert_at_rest();
}

#[test]
fn a_bar_is_hidden_from_accessibility() {
    let mut shown = page(COMPACT);
    let mut never = page(Setup {
        bar: ScrollBar::Never,
        ..COMPACT
    });
    assert_eq!(shown.thumbs(SOFT).len(), 1, "the bar shows");
    assert_eq!(
        shown.app.tree().nodes.len(),
        never.app.tree().nodes.len(),
        "no node for the bar"
    );
}

#[test]
fn a_hidden_bar_ignores_theme_changes() {
    let mut p = page(Setup {
        density: Density::Touch,
        ..COMPACT
    });
    let before = p.app.counts().live_reactive_nodes;
    p.app.app_mut().set_system_dark(true);
    p.app.frame();
    p.app.app_mut().set_font_scale(2.0);
    p.app.frame();
    assert_eq!(p.app.counts().live_reactive_nodes, before);
}

#[test]
fn a_density_switch_makes_no_node() {
    let mut p = page(Setup {
        density: Density::Touch,
        ..COMPACT
    });
    let counts = |p: &Page| {
        let c = p.app.counts();
        (c.live_reactive_nodes, c.live_elements)
    };
    let touch = counts(&p);
    let mut compact = None;
    for _ in 0..3 {
        p.app.app_mut().set_density(Density::Compact);
        p.app.settle();
        assert_eq!(p.thumbs(SOFT).len(), 1, "the bar shows");
        let now = counts(&p);
        assert_eq!(now.1, touch.1 + 3, "the bar's three elements");
        assert_eq!(*compact.get_or_insert(now), now, "steady at Compact");
        p.app.app_mut().set_density(Density::Touch);
        p.app.settle();
        assert_eq!(counts(&p), touch, "back to the Touch counts");
    }
}

#[test]
fn a_hidden_bar_builds_nothing() {
    let counts = |bar: ScrollBar| {
        let p = page(Setup {
            bar,
            density: Density::Touch,
            fades: false,
        });
        p.app.counts()
    };
    let (look, never) = (counts(ScrollBar::Look), counts(ScrollBar::Never));
    assert_eq!(look.live_elements, never.live_elements);
    assert_eq!(look.layout_nodes, never.layout_nodes);
    assert_eq!(
        look.live_reactive_nodes - never.live_reactive_nodes,
        LAZY_BINDING_NODES
    );
}

/// The nodes of the binding that builds the bar when the density changes.
const LAZY_BINDING_NODES: usize = 3;

#[test]
fn a_switch_to_compact_draws_the_thumb_in_place() {
    let mut p = page(Setup {
        density: Density::Touch,
        ..COMPACT
    });
    p.jump(RANGE / 2.0);
    p.app.app_mut().set_density(Density::Compact);
    p.app.settle();
    let (_, travel) = soft_thumb();
    let (top, _) = p.thumb();
    assert!(close(top, SOFT.inset + travel / 2.0), "{top}");
    let mut fades = page(Setup {
        density: Density::Touch,
        fades: true,
        ..COMPACT
    });
    fades.jump(RANGE / 2.0);
    fades.app.app_mut().set_density(Density::Compact);
    fades.app.settle();
    assert!(
        fades.thumbs(DEFAULT_SCROLL_BAR_STYLE).is_empty(),
        "no bar before it moves"
    );
    fades.app.assert_at_rest();
}

#[test]
fn a_look_switch_rebuilds_nothing() {
    let mut p = page(COMPACT);
    let before = p.app.counts();
    assert_eq!(p.thumbs(SOFT).len(), 1, "the bar stays");
    p.app.update(|| set_look(FADING_LOOK));
    p.app.settle();
    assert!(
        p.thumbs(DEFAULT_SCROLL_BAR_STYLE).is_empty(),
        "it fades, and has not moved"
    );
    p.app.wheel((200.0, 300.0), (0.0, -40.0));
    p.app.settle();
    assert_eq!(
        p.thumbs(DEFAULT_SCROLL_BAR_STYLE).len(),
        1,
        "it shows once the view moves"
    );
    // A rebuilt bar would start from a fade at rest.
    p.app.app_mut().set_system_dark(true);
    p.app.settle();
    p.app.update(|| set_look(FADING_LOOK));
    p.app.settle();
    let shown = p.thumbs(DEFAULT_SCROLL_BAR_STYLE).len();
    assert_eq!(shown, 1, "still shown after the theme changes");
    p.app.app_mut().set_system_dark(false);
    p.app.update(|| set_look(DEFAULT_LOOK));
    p.app.settle();
    assert_eq!(p.thumbs(SOFT).len(), 1, "it stays again");
    let after = p.app.counts();
    assert_eq!(after.live_elements, before.live_elements);
    assert_eq!(after.live_reactive_nodes, before.live_reactive_nodes);
}

#[test]
fn a_switch_to_touch_ends_a_thumb_drag() {
    let mut p = page(Setup {
        density: Density::Touch,
        ..COMPACT
    });
    let touch = p.app.counts();
    p.app.app_mut().set_density(Density::Compact);
    p.app.settle();
    let (length, _) = soft_thumb();
    let mut y = SOFT.inset + length / 2.0;
    p.touch(PointerPhase::Down, (THUMB_X, y));
    for _ in 0..4 {
        y += 10.0;
        p.touch(PointerPhase::Move, (THUMB_X, y));
        p.app.frame();
    }
    let dragged = p.offset();
    assert!(dragged > 0.0, "the thumb drag moved the view");
    p.app.app_mut().set_density(Density::Touch);
    p.app.settle();
    p.touch(PointerPhase::Move, (THUMB_X, y + 40.0));
    p.touch(PointerPhase::Up, (THUMB_X, y + 40.0));
    p.app.settle();
    assert_eq!(p.offset(), dragged, "the dropped bar moves nothing");
    p.app.assert_at_rest();
    assert_eq!(
        p.app.counts().live_reactive_nodes,
        touch.live_reactive_nodes
    );
    assert_eq!(p.app.counts().live_elements, touch.live_elements);
}

#[test]
fn a_switch_to_touch_ends_a_fade() {
    let mut p = page(Setup {
        density: Density::Touch,
        fades: true,
        ..COMPACT
    });
    let touch = p.app.counts();
    p.app.app_mut().set_density(Density::Compact);
    p.app.settle();
    p.app.wheel((200.0, 300.0), (0.0, -40.0));
    p.app.settle();
    assert_eq!(p.thumbs(DEFAULT_SCROLL_BAR_STYLE).len(), 1, "it shows");
    p.app.app_mut().set_density(Density::Touch);
    p.app.settle();
    p.app.assert_at_rest();
    assert_eq!(p.app.app().next_deadline_ns(), None, "no wake time left");
    assert_eq!(
        p.app.counts().live_reactive_nodes,
        touch.live_reactive_nodes
    );
}

#[test]
fn a_fading_bar_wakes_without_a_layout() {
    let mut p = page(Setup {
        fades: true,
        ..COMPACT
    });
    let style = DEFAULT_SCROLL_BAR_STYLE;
    let passes = |p: &Page| p.app.counts().layout_passes;
    let before = passes(&p);
    for _ in 0..2 {
        p.app.wheel((200.0, 300.0), (0.0, -40.0));
        p.app.settle();
        assert_eq!(p.thumbs(style).len(), 1, "it shows");
        for _ in 0..=FADE_STEPS {
            p.app.advance_ms(FADE_HOLD_MS);
            p.app.frame();
        }
        p.app.settle();
        assert!(p.thumbs(style).is_empty(), "it faded out");
    }
    assert_eq!(passes(&p), before);
}

#[test]
fn tab_skips_the_bar() {
    // The view is the one Tab stop: the bar's click handler does not make the bar one.
    let mut shown = page(COMPACT);
    assert_eq!(shown.thumbs(SOFT).len(), 1, "the bar shows");
    let view = shown.app.node(&Finder::role(Role::ScrollView)).id;
    let tab = KeyEvent::new(Key::Tab, Modifiers::default());
    assert!(shown.app.app_mut().key_event(tab));
    shown.app.settle();
    assert_eq!(shown.app.tree().focus, view);
}

#[test]
fn no_frame_while_the_bar_rests() {
    let mut stays = page(COMPACT);
    stays.app.wheel((200.0, 300.0), (0.0, -40.0));
    stays.app.settle();
    stays.app.assert_at_rest();
    // Only a wake time during the hold.
    let mut fades = page(Setup {
        fades: true,
        ..COMPACT
    });
    fades.app.wheel((200.0, 300.0), (0.0, -40.0));
    fades.app.settle();
    assert!(!fades.app.frame(), "no frame during the hold");
    let now = fades.app.now_ns();
    let wake = fades.app.app().next_deadline_ns().expect("the hold's end");
    assert!(wake > now, "{wake} after {now}");
}

#[test]
fn a_long_list_draws_the_shortest_thumb() {
    let config = TestAppConfig {
        width_px: WIDTH as u32,
        height_px: HEIGHT as u32,
        scale: 1.0,
        ..TestAppConfig::default()
    };
    let mut app = TestApp::from_config(config, || {
        column((virtual_list(
            || 10_000,
            50.0,
            |i| crate::list_row(format!("Row {i}")),
        ),))
        .grow(1.0)
    });
    app.app_mut().set_density(Density::Compact);
    app.settle();
    let drawn = thumbs(&app, SOFT);
    assert_eq!(drawn.len(), 1, "{drawn:?}");
    assert_eq!(
        drawn[0].1, SOFT.min_thumb,
        "10,000 rows: the shortest thumb"
    );
}

#[test]
fn bar_thumb_drag_allocates_nothing() {
    let mut p = page(COMPACT);
    let (length, _) = soft_thumb();
    let mut y = SOFT.inset + length / 2.0;
    p.touch(PointerPhase::Down, (THUMB_X, y));
    let mut ops = Vec::new();
    for n in 0..16 {
        // The first move passes the slop and claims the pan.
        y += if n == 0 { 20.0 } else { 1.0 };
        let app = &mut p;
        let (_, event) = heap::count(|| app.touch(PointerPhase::Move, (THUMB_X, y)));
        let (_, frame) = heap::count(|| app.app.frame());
        if n >= 6 {
            ops.push((event, frame));
        }
    }
    assert_eq!(ops, vec![(0, 0); 10], "{ops:?}");
    assert!(p.offset() > 0.0, "the drag moved the view");
}

#[test]
fn a_step_under_a_fading_bar_allocates_nothing() {
    let mut p = page(Setup {
        fades: true,
        ..COMPACT
    });
    let mut ops = Vec::new();
    for n in 0..14 {
        let at = p.app.now_ns();
        let event = framebind_core::ScrollInput::new(
            200.0,
            300.0,
            0.0,
            -1.0,
            at,
            framebind_core::ScrollInputPhase::Step,
        );
        let app = &mut p.app;
        let (_, step) = heap::count(|| app.app_mut().scroll_input(event));
        let (_, frame) = heap::count(|| app.frame());
        if n >= 4 {
            ops.push((step, frame));
        }
    }
    assert_eq!(ops, vec![(0, 0); 10], "{ops:?}");
    assert_eq!(p.thumbs(DEFAULT_SCROLL_BAR_STYLE).len(), 1, "it shows");
}

/// One block of 2,000 dp that counts its taps.
fn tapped_page(setup: Setup) -> (TestApp, Rc<Cell<u32>>) {
    let taps: Rc<Cell<u32>> = Rc::default();
    let count = Rc::clone(&taps);
    let config = TestAppConfig {
        width_px: WIDTH as u32,
        height_px: HEIGHT as u32,
        scale: 1.0,
        ..TestAppConfig::default()
    };
    let mut app = TestApp::from_config(config, move || {
        let row = move |cx: &mut BuildCx| {
            let e = cx.element();
            cx.bind_layout(e, || LayoutStyle {
                height: Dimension::Dp(CONTENT),
                shrink: 0.0,
                ..LayoutStyle::default()
            });
            cx.bind_visual(e, || Visual::default().background(FILL));
            let count = Rc::clone(&count);
            cx.on_tap(e, move || count.set(count.get() + 1));
            e
        };
        let view = scroll_view((row,)).scroll_bar(setup.bar);
        move |cx: &mut BuildCx| {
            if setup.fades {
                theme_override(fading, view).build(cx)
            } else {
                view.build(cx)
            }
        }
    });
    app.app_mut().set_density(setup.density);
    app.settle();
    (app, taps)
}

#[test]
fn a_tap_at_a_hidden_bar_reaches_the_row() {
    let (mut app, taps) = tapped_page(Setup {
        density: Density::Touch,
        ..COMPACT
    });
    app.tap_at(THUMB_X, 300.0);
    app.settle();
    assert_eq!(taps.get(), 1, "at Touch");
    // A fading bar that does not show lets the tap through.
    let (mut app, taps) = tapped_page(Setup {
        fades: true,
        ..COMPACT
    });
    app.tap_at(THUMB_X, 300.0);
    app.settle();
    assert_eq!(taps.get(), 1, "under a faded bar");
    app.wheel((200.0, 300.0), (0.0, -40.0));
    app.settle();
    assert_eq!(thumbs(&app, DEFAULT_SCROLL_BAR_STYLE).len(), 1, "it shows");
    app.tap_at(THUMB_X, 500.0);
    app.settle();
    assert_eq!(taps.get(), 1, "the shown bar took it");
}

#[test]
fn a_horizontal_view_has_its_bar_at_the_bottom() {
    let made: Rc<Cell<Option<Signal<f32>>>> = Rc::default();
    let out = Rc::clone(&made);
    let config = TestAppConfig {
        width_px: WIDTH as u32,
        height_px: HEIGHT as u32,
        scale: 1.0,
        ..TestAppConfig::default()
    };
    let mut app = TestApp::from_config(config, move || {
        let offset = signal(0.0_f32);
        out.set(Some(offset));
        let strip = |cx: &mut BuildCx| {
            let e = cx.element();
            cx.bind_layout(e, || LayoutStyle {
                width: Dimension::Dp(CONTENT),
                shrink: 0.0,
                ..LayoutStyle::default()
            });
            cx.bind_visual(e, || Visual::default().background(FILL));
            e
        };
        scroll_view((strip,)).horizontal().offset(offset)
    });
    app.app_mut().set_density(Density::Compact);
    app.settle();
    let offset = made.take().expect("built");
    // The thumb is `thickness` tall, `inset` above the window's bottom.
    let y = HEIGHT - SOFT.inset - SOFT.thickness;
    let bottom = |app: &TestApp| -> Vec<(f32, f32)> {
        quads(app)
            .into_iter()
            .filter(|q| close(q.bounds[3], SOFT.thickness) && close(q.bounds[1], y))
            .map(|q| (q.bounds[0], q.bounds[2]))
            .collect()
    };
    let track = WIDTH - 2.0 * SOFT.inset;
    let length = track * WIDTH / CONTENT;
    let travel = track - length;
    let drawn = bottom(&app);
    assert_eq!(drawn.len(), 1, "{drawn:?}");
    // The bar takes its room under the content.
    let block: Vec<f32> = quads(&app)
        .into_iter()
        .filter(|q| close(q.bounds[2], CONTENT))
        .map(|q| q.bounds[3])
        .collect();
    assert_eq!(block, vec![HEIGHT - GUTTER], "the content's height");
    assert!(
        close(drawn[0].0, SOFT.inset) && close(drawn[0].1, length),
        "{drawn:?}"
    );
    // A quarter of the travel scrolls a quarter of the range.
    let from = (SOFT.inset + length / 2.0, y + SOFT.thickness / 2.0);
    app.drag(from, (from.0 + travel / 4.0, from.1), 8);
    app.settle();
    let moved = app.update(|| offset.get_untracked());
    let range = CONTENT - WIDTH;
    assert!((moved - range / 4.0).abs() < 0.5, "{moved}");
}

#[test]
fn the_pointer_holds_a_fading_bar() {
    let mut p = page(Setup {
        fades: true,
        ..COMPACT
    });
    let style = DEFAULT_SCROLL_BAR_STYLE;
    p.app.wheel((200.0, 300.0), (0.0, -40.0));
    p.app.settle();
    let alpha = |p: &Page| p.thumbs(style).first().map_or(0.0, |t| t.2);
    let full = alpha(&p);
    assert!(full > 0.0, "the bar shows after a step");
    let (top, length) = {
        let t = p.thumbs(style)[0];
        (t.0, t.1)
    };
    p.app.hover(THUMB_X, top + length / 2.0);
    p.app.settle();
    p.app
        .advance_ms(FADE_HOLD_MS + u32::from(FADE_STEPS) * FADE_STEP_MS);
    p.app.frame();
    assert_eq!(alpha(&p), full, "held under the pointer");
    p.app.assert_at_rest();
    // Leaving restarts the hold.
    let left = p.app.now_ns();
    p.app.hover(200.0, 300.0);
    assert!(!p.app.frame(), "no frame after the leave");
    let end = p.app.app().next_deadline_ns().expect("the hold's end");
    let hold = i64::from(FADE_HOLD_MS) * MS;
    assert!(
        end - left >= hold && end - left <= hold + FRAME_NS,
        "{}",
        end - left
    );
    p.app.settle();
    assert_eq!(alpha(&p), full, "held after leaving, until the hold ends");
    for _ in 0..=FADE_STEPS {
        p.app.advance_ms(FADE_HOLD_MS);
        p.app.frame();
    }
    assert_eq!(alpha(&p), 0.0, "gone");
    p.app.settle();
    p.app.assert_at_rest();
}

/// A leave has no time, so the hold counts from the next frame.
#[test]
fn a_hover_end_lets_the_bar_fade() {
    let mut p = page(Setup {
        fades: true,
        ..COMPACT
    });
    let style = DEFAULT_SCROLL_BAR_STYLE;
    p.app.wheel((200.0, 300.0), (0.0, -40.0));
    p.app.settle();
    let t = p.thumbs(style)[0];
    p.app.hover(THUMB_X, t.0 + t.1 / 2.0);
    p.app.settle();
    p.app.app_mut().hover_end();
    for _ in 0..=FADE_STEPS {
        p.app.advance_ms(FADE_HOLD_MS);
        p.app.frame();
    }
    assert!(p.thumbs(style).is_empty(), "gone");
    p.app.settle();
    p.app.assert_at_rest();
}

#[test]
fn a_chip_row_draws_no_bar() {
    let tapped = Rc::new(Cell::new(false));
    let seen = Rc::clone(&tapped);
    let config = TestAppConfig {
        width_px: WIDTH as u32,
        height_px: HEIGHT as u32,
        scale: 1.0,
        ..TestAppConfig::default()
    };
    let mut app = TestApp::from_config(config, move || {
        let chips = (0..crate::MAX_CHIPS).map(move |i| {
            let seen = Rc::clone(&seen);
            crate::chip(format!("Filter {i}")).on_tap(move || seen.set(true))
        });
        column((crate::chip_row(chips),))
    });
    app.app_mut().set_density(Density::Compact);
    app.settle();
    let bars = quads(&app)
        .into_iter()
        .filter(|q| close(q.bounds[3], SOFT.thickness) && close(q.radii[0], SOFT.thickness / 2.0))
        .count();
    assert_eq!(bars, 0, "no bar over the chips");
    // Low on the first chip, where a bar would lie.
    let chip = app.node(&Finder::label("Filter 0")).bounds_dp;
    app.tap_at((chip.x0 + 10.0) as f32, (chip.y1 - 3.0) as f32);
    app.settle();
    assert!(tapped.get(), "the chip took the tap");
}
