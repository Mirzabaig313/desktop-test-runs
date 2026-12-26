//! `animated_size`: the box's way to its child's size, the first layout, a change during a
//! change, the width, the parent's limits, and reduce motion.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{
    Align, BuildCx, Dimension, Direction, Easing, Edges, ElementId, Env, LayoutStyle, Rgba, Signal,
    SpringConfig, TextStyle, View, signal,
};
use framebind_test::{Finder, TestApp};

use super::{
    A, B, Log, RED, SIZE_SPRING_FRAMES, TWEEN_FRAMES, TWEEN_MS, after_helper, app_with,
    assert_close, boxes, fixed_box,
};
use crate::{AnimatedSize, animated_show, animated_size};

/// Panel A, of a size a test sets, in an `animated_size` with options, before the yellow box.
struct Resized {
    app: TestApp,
    size: Signal<(u32, u32)>,
    env: Env,
    log: Log,
}

impl Resized {
    /// In a column that stretches it, so its width is the column's.
    fn new(options: impl FnOnce(AnimatedSize) -> AnimatedSize) -> Resized {
        Resized::in_layout(LayoutStyle::default(), (100, 100), options)
    }

    fn in_layout(
        layout: LayoutStyle,
        start: (u32, u32),
        options: impl FnOnce(AnimatedSize) -> AnimatedSize,
    ) -> Resized {
        let log = Log::default();
        let mut size = None;
        let (app, env) = app_with(layout, || {
            let size = *size.insert(signal(start));
            options(animated_size(log.resizable(A, move || size.get())))
        });
        let size = size.expect("built");
        Resized {
            app,
            size,
            env,
            log,
        }
    }

    /// Sets the child's size, then draws `frames`.
    fn turn(&mut self, size: (u32, u32), frames: u32) {
        let signal = self.size;
        self.app.update(|| signal.set(size));
        self.app.frames(frames);
    }

    /// The box's height in dp, in a column.
    fn height(&self) -> f32 {
        after_helper(&self.app).1
    }

    /// The box's width in dp, in a row.
    fn width(&self) -> f32 {
        after_helper(&self.app).0
    }

    /// The child's box as drawn, [x, y, w, h] in dp.
    fn child(&self) -> [f32; 4] {
        boxes(&self.app, RED)[0].1
    }
}

/// A tween of [`TWEEN_MS`] along a straight line, for the tests that count frames.
fn linear(size: AnimatedSize) -> AnimatedSize {
    size.easing(Easing::Linear).duration_ms(TWEEN_MS)
}

fn row() -> LayoutStyle {
    LayoutStyle {
        direction: Direction::Row,
        align_items: Align::Start,
        ..LayoutStyle::default()
    }
}

#[test]
fn a_grown_child_grows_the_box_over_time() {
    let mut s = Resized::new(linear);
    s.turn((100, 200), 1);
    assert_eq!(s.height(), 100.0);
    for n in 1..=15_u8 {
        s.app.frame();
        assert_close(s.height(), 100.0 + 100.0 * f32::from(n) / 15.0);
        assert_eq!(s.child(), [0.0, 0.0, 100.0, 200.0], "laid out whole");
    }
    s.app.assert_at_rest();
}

#[test]
fn a_shrunk_child_shrinks_it_and_clips() {
    let mut s = Resized::new(linear);
    s.turn((100, 200), TWEEN_FRAMES);
    s.turn((100, 50), 1);
    assert_eq!(s.height(), 200.0);
    for n in 1..=10_u8 {
        s.app.frame();
        assert_close(s.height(), 200.0 - 150.0 * f32::from(n) / 15.0);
    }
    // A child that is higher again shows, and is hit, in the box only.
    s.turn((100, 200), 1);
    assert_close(s.height(), 90.0);
    s.app.tap_at(5.0, 150.0);
    assert!(s.log.tapped.borrow().is_empty(), "below the box");
    s.app.tap_at(5.0, 80.0);
    assert_eq!(*s.log.tapped.borrow(), ["A"]);
}

#[test]
fn a_resting_box_clips_too() {
    // As Compose's `clipToBounds`: what a child draws outside its own box is cut.
    let (mut app, _) = app_with(LayoutStyle::default(), || {
        animated_size(|cx: &mut BuildCx| -> ElementId {
            let short = fixed_box(cx, RED, 100, 40);
            let tall = Log::default().view(A).build(cx);
            cx.set_children(short, &[tall]);
            short
        })
    });
    let found = app.node(&Finder::label("A"));
    assert_close(found.bounds_dp.height() as f32, 40.0);
}

#[test]
fn the_first_layout_takes_the_size_at_once() {
    let mut s = Resized::new(|size| size);
    assert_eq!((s.height(), s.child()[3]), (100.0, 100.0));
    s.app.assert_at_rest();
}

/// A helper built in a running app takes its size in the frame that first shows it.
#[test]
fn a_later_helper_takes_its_size_at_once() {
    let mut on = None;
    let (mut app, _) = app_with(LayoutStyle::default(), || {
        let on = *on.insert(signal(false));
        move |cx: &mut BuildCx| -> ElementId {
            let e = cx.element();
            cx.bind_children(e, move |cx| {
                let built = on.get();
                let child = built.then(|| animated_size(Log::default().view(A)).build(cx));
                child.into_iter().collect()
            });
            e
        }
    });
    let on = on.expect("built");
    app.update(|| on.set(true));
    app.frame();
    assert_eq!(after_helper(&app).1, 100.0);
    app.assert_at_rest();
}

#[test]
fn a_child_empty_at_first_grows_over_time() {
    let mut s = Resized::in_layout(row(), (0, 0), linear);
    assert_eq!(s.width(), 0.0);
    s.turn((150, 60), 1);
    assert_eq!(s.width(), 0.0, "the first layout was the empty one");
    s.app.frame();
    assert_close(s.width(), 10.0);
}

/// Taking a first size of 0 is no motion, so no frame follows the first one.
#[test]
fn an_empty_first_child_rests_at_once() {
    for options in [linear as fn(AnimatedSize) -> AnimatedSize, |size| size] {
        for layout in [row(), LayoutStyle::default()] {
            let mut s = Resized::in_layout(layout, (0, 0), options);
            s.app.assert_at_rest();
        }
    }
}

#[test]
fn the_default_motion_is_composes_spring() {
    let mut s = Resized::new(|size| size);
    s.turn((100, 200), 10);
    // 150 ms of a critically damped spring of stiffness 400: 1 - (1 + 20 t) e^(-20 t).
    assert_close(s.height(), 180.085);
    s.app.frames(SIZE_SPRING_FRAMES - 11);
    let before = s.height();
    assert!(before < 200.0 - 1.0 / 2.75, "{before} is over 1 px away");
    assert!(s.app.frame());
    assert_eq!(s.height(), 200.0);
    s.app.assert_at_rest();
}

#[test]
fn a_change_under_a_px_is_immediate() {
    let mut size = None;
    let (mut app, _) = app_with(LayoutStyle::default(), || {
        let height = *size.insert(signal(100.0));
        animated_size(move |cx: &mut BuildCx| -> ElementId {
            let e = cx.element();
            cx.bind_layout(e, move || LayoutStyle {
                height: Dimension::Dp(height.get()),
                ..LayoutStyle::default()
            });
            e
        })
    });
    let size = size.expect("built");
    app.update(|| size.set(100.3));
    app.frame();
    assert_close(after_helper(&app).1, 100.3);
    app.assert_at_rest();
}

#[test]
fn a_change_during_a_change_retargets() {
    // A tween starts its whole length again from where it is. The frame that lays the new child
    // out has taken its step towards the old size before.
    let mut s = Resized::new(linear);
    s.turn((100, 250), 8);
    s.turn((100, 30), 1);
    assert_close(s.height(), 180.0);
    s.app.frame();
    assert_close(s.height(), 170.0);
    s.app.settle();
    assert_eq!(s.height(), 30.0);

    // The spring keeps its speed: it still grows for a frame after the child shrank.
    let mut s = Resized::new(|size| size);
    s.turn((100, 200), 5);
    s.turn((100, 50), 1);
    let before = s.height();
    s.app.frame();
    assert!(s.height() > before, "{} is not over {before}", s.height());
    s.app.settle();
    assert_eq!(s.height(), 50.0);
}

#[test]
fn a_spring_passes_its_target_and_comes_back() {
    // Fast on its way to 600, then told to stop at what it is about to reach. A step is about
    // 25 dp there, so in some of these runs a frame shows the target itself, and goes on.
    for ahead in 30..60 {
        let mut s = Resized::new(|size| size);
        s.turn((100, 600), 5);
        let target = s.height() as u32 + ahead;
        s.turn((100, target), 1);
        let mut highest: f32 = 0.0;
        while s.app.frame() {
            highest = highest.max(s.height());
        }
        assert!(highest > target as f32 + 5.0, "{highest} against {target}");
        assert_eq!(s.height(), target as f32);
    }
}

#[test]
fn a_change_undone_before_a_frame_rests() {
    let mut s = Resized::new(|size| size);
    s.turn((100, 200), 0);
    s.turn((100, 100), 1);
    assert_eq!(s.height(), 100.0);
    s.app.assert_at_rest();
}

#[test]
fn an_app_spring_replaces_the_default() {
    let bouncy = SpringConfig::new(400.0, 0.4);
    let mut s = Resized::new(|size| size.spring(bouncy));
    s.turn((100, 200), 1);
    let mut highest: f32 = 0.0;
    while s.app.frame() {
        highest = highest.max(s.height());
    }
    assert!(highest > 220.0, "it bounces: {highest}");
    assert_eq!(s.height(), 200.0);
}

/// Core replaces or clamps what is not a spring, and the box ends at the child's size.
#[test]
fn a_hostile_spring_still_ends() {
    let odd = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -3.0, 0.0];
    let springs = odd
        .iter()
        .flat_map(|&bad| [(bad, 1.0), (400.0, bad), (bad, bad)]);
    for (stiffness, ratio) in springs {
        let mut s = Resized::new(|size| size.spring(SpringConfig::new(stiffness, ratio)));
        s.turn((100, 200), 1);
        s.app.settle_within(2_000);
        assert_eq!(s.height(), 200.0, "{stiffness} {ratio}");
    }
}

#[test]
fn the_later_of_spring_and_tween_counts() {
    let bouncy = SpringConfig::new(400.0, 0.4);
    let mut s = Resized::new(|size| linear(size.spring(bouncy)));
    s.turn((100, 250), 9);
    assert_close(s.height(), 180.0);
    let mut s = Resized::new(|size| linear(size).spring(SpringConfig::new(400.0, 1.0)));
    s.turn((100, 200), 10);
    assert_close(s.height(), 180.085);
}

#[test]
fn a_duration_or_curve_makes_a_tween() {
    // 300 ms is Compose's own length for a tween.
    let mut s = Resized::new(|size| size.easing(Easing::Linear));
    s.turn((100, 200), 10);
    assert_close(s.height(), 150.0);
    let mut s = Resized::new(|size| size.duration_ms(500));
    s.turn((100, 200), 16);
    assert_close(
        s.height(),
        100.0 + 100.0 * Easing::FastOutSlowIn.ease(15.0 / 30.0),
    );
}

#[test]
fn a_zero_duration_resizes_at_once() {
    let mut s = Resized::new(|size| size.duration_ms(0));
    s.turn((100, 200), 1);
    assert_eq!(s.height(), 200.0);
    s.app.assert_at_rest();
}

#[test]
fn both_sides_move_in_a_row() {
    let mut s = Resized::in_layout(row(), (60, 60), linear);
    s.turn((210, 90), 1);
    assert_eq!(s.width(), 60.0);
    for n in 1..=15_u8 {
        s.app.frame();
        assert_close(s.width(), 60.0 + 150.0 * f32::from(n) / 15.0);
        assert_eq!(s.child(), [0.0, 0.0, 210.0, 90.0], "laid out whole");
    }
    s.app.assert_at_rest();
    s.turn((60, 60), 9);
    assert_close(s.width(), 130.0);
    s.app.tap_at(125.0, 70.0);
    assert!(s.log.tapped.borrow().is_empty(), "the child is 60 wide");
    s.app.settle();
    assert_eq!(s.width(), 60.0);
}

/// A text in an `animated_size` in a row, the width it is drawn at, and its laid-out size.
struct Label {
    app: TestApp,
    text: Signal<&'static str>,
    e: ElementId,
}

impl Label {
    /// The text in so many `animated_size`s, one in the other; with 0 it is bare, to compare with.
    fn new(helpers: u32) -> Label {
        let seen: Rc<Cell<Option<ElementId>>> = Rc::default();
        let (mut text, given) = (None, Rc::clone(&seen));
        let (app, _) = app_with(row(), || {
            let text = *text.insert(signal("Go"));
            let label = move |cx: &mut BuildCx| -> ElementId {
                let black = Rgba(0, 0, 0, 255);
                let e = cx.text(
                    move || text.get().to_owned(),
                    move || (TextStyle::new(16.0), black),
                );
                given.set(Some(e));
                e
            };
            move |cx: &mut BuildCx| -> ElementId {
                match helpers {
                    0 => {
                        let e = cx.element();
                        let label = label.build(cx);
                        cx.set_children(e, &[label]);
                        e
                    }
                    1 => linear(animated_size(label)).build(cx),
                    _ => linear(animated_size(linear(animated_size(label)))).build(cx),
                }
            }
        });
        Label {
            app,
            text: text.expect("built"),
            e: seen.get().expect("built"),
        }
    }

    fn turn(&mut self, text: &'static str, frames: u32) {
        let signal = self.text;
        self.app.update(|| signal.set(text));
        self.app.frames(frames);
    }

    /// The laid-out width and height of the text.
    fn laid_out(&self) -> (f32, f32) {
        let frame = self.app.app().layout_of(self.e).expect("alive");
        (frame.w, frame.h)
    }
}

const LONG: &str = "A label that is far too long for one line of the row it lies in, so it wraps";

#[test]
fn a_growing_text_is_laid_out_whole() {
    for text in ["Go on then", LONG] {
        let (mut bare, mut label) = (Label::new(0), Label::new(1));
        bare.turn(text, 1);
        label.turn(text, 1);
        let (width, height) = bare.laid_out();
        for _ in 1..TWEEN_FRAMES {
            assert_close(label.laid_out().0, width);
            assert_close(label.laid_out().1, height);
            assert!(after_helper(&label.app).0 < width);
            label.app.frame();
        }
        assert_close(after_helper(&label.app).0, width);
        label.app.assert_at_rest();
    }
}

#[test]
fn a_changing_text_keeps_its_own_width() {
    let (mut bare, mut label) = (Label::new(0), Label::new(1));
    // Longer, then shorter, than the width on its way: a text held to that width would wrap.
    label.turn("Go on", 5);
    for text in ["Go on then, all of you", "Go then"] {
        bare.turn(text, 1);
        label.turn(text, 1);
        assert_eq!(label.laid_out(), bare.laid_out());
        label.app.frames(5);
        assert_eq!(label.laid_out(), bare.laid_out());
    }
    label.app.settle();
    assert_close(after_helper(&label.app).0, after_helper(&bare.app).0);
}

#[test]
fn a_text_that_gets_long_wraps_at_once() {
    let (mut bare, mut label) = (Label::new(0), Label::new(1));
    label.turn("Go on", 5);
    bare.turn(LONG, 1);
    label.turn(LONG, 1);
    let mut widest: f32 = 0.0;
    loop {
        assert_eq!(label.laid_out(), bare.laid_out());
        widest = widest.max(after_helper(&label.app).0);
        if !label.app.frame() {
            break;
        }
    }
    assert_close(widest, after_helper(&bare.app).0);
    assert_close(after_helper(&label.app).0, widest);
}

/// The row decides the width of a text that wraps, so one that replaces it on the way is found
/// when the box gets there.
#[test]
fn a_text_after_a_wrapped_one_settles() {
    let (mut bare, mut label) = (Label::new(0), Label::new(1));
    label.turn(LONG, 5);
    label.turn("Go on then", 1);
    bare.turn("Go on then", 1);
    label.app.settle();
    assert_eq!(label.laid_out(), bare.laid_out());
    assert_close(after_helper(&label.app).0, after_helper(&bare.app).0);
    label.app.assert_at_rest();
}

#[test]
fn the_parents_width_reaches_the_child() {
    let mut width = None;
    let seen: Rc<Cell<Option<[ElementId; 2]>>> = Rc::default();
    let given = Rc::clone(&seen);
    let (mut app, _) = app_with(row(), || {
        let width = *width.insert(signal(200.0));
        move |cx: &mut BuildCx| -> ElementId {
            let column = cx.element();
            cx.bind_layout(column, move || LayoutStyle {
                width: Dimension::Dp(width.get()),
                ..LayoutStyle::default()
            });
            // As wide as the column lets it be.
            let child = cx.element();
            let built = move |_: &mut BuildCx| -> ElementId { child };
            let sized = linear(animated_size(built)).build(cx);
            cx.set_children(column, &[sized]);
            given.set(Some([sized, child]));
            column
        }
    });
    let (width, [sized, child]) = (width.expect("built"), seen.get().expect("built"));
    let laid_out = |app: &TestApp, e| app.app().layout_of(e).map(|frame| frame.w);
    for (to, from) in [(300.0, 200.0), (120.0, 300.0)] {
        app.update(|| width.set(to));
        app.frame();
        assert_eq!(laid_out(&app, child), Some(to), "the child at once");
        assert_eq!(laid_out(&app, sized), Some(from), "the box over time");
        app.settle();
        assert_eq!(laid_out(&app, sized), Some(to));
    }
}

/// One frame of an app: how often it laid out, and whether it ran out of rounds for that.
#[derive(Debug, PartialEq)]
struct Rounds {
    passes: u64,
    capped: bool,
}

/// Draws up to `most` frames, until none is wanted, and gives what each one took.
fn rounds(app: &mut TestApp, most: usize) -> Vec<Rounds> {
    let mut drawn = Vec::new();
    while drawn.len() < most {
        let before = app.counts().layout_passes;
        app.advance_ms(16);
        let now = app.now_ns();
        let Some(frame) = app.app_mut().frame(now) else {
            break;
        };
        let capped = frame.effects_capped;
        let passes = app.counts().layout_passes - before;
        drawn.push(Rounds { passes, capped });
    }
    // The harness has not seen those frames: it draws the last one again.
    app.app_mut().repaint_all();
    app.frame();
    drawn
}

/// The number of frames until the app rests, or what went wrong on the way: a frame whose layout
/// ran out of rounds, or no rest after `most` frames.
fn frames_in_rounds(app: &mut TestApp, most: usize) -> Result<usize, String> {
    let drawn = rounds(app, most + 1);
    if let Some(n) = drawn.iter().position(|frame| frame.capped) {
        return Err(format!("frame {n} ran out of layout rounds"));
    }
    if drawn.len() > most {
        return Err(format!("still moving after {most} frames"));
    }
    Ok(drawn.len())
}

fn settle_in_rounds(app: &mut TestApp) {
    frames_in_rounds(app, 120).expect("it settles");
}

/// A pill in a row: an icon and an `animated_size` around a box of a width a test sets, with a
/// gap and a padding. With `limit` the pill is that much narrower than its content.
struct Pill {
    app: TestApp,
    width: Signal<f32>,
}

impl Pill {
    const PADDING: f32 = 24.0;
    const ICON: u32 = 24;
    const GAP: f32 = 8.0;

    fn new(limit: Option<f32>) -> Pill {
        let mut made = None;
        let (app, _) = app_with(row(), || {
            let width = *made.insert(signal(40.0_f32));
            move |cx: &mut BuildCx| -> ElementId {
                let pill = cx.element();
                cx.bind_layout(pill, move || LayoutStyle {
                    direction: Direction::Row,
                    gap: Pill::GAP,
                    padding: Edges::all(Pill::PADDING),
                    width: limit.map_or(Dimension::Auto, |short| {
                        let content = Pill::ICON as f32 + Pill::GAP + width.get();
                        Dimension::Dp(2.0 * Pill::PADDING + content - short)
                    }),
                    ..LayoutStyle::default()
                });
                let icon = fixed_box(cx, RED, Pill::ICON, Pill::ICON);
                let text = move |cx: &mut BuildCx| -> ElementId {
                    let e = cx.element();
                    cx.bind_layout(e, move || LayoutStyle {
                        width: Dimension::Dp(width.get()),
                        height: Dimension::Dp(20.8),
                        ..LayoutStyle::default()
                    });
                    e
                };
                let text = linear(animated_size(text)).build(cx);
                cx.set_children(pill, &[icon, text]);
                pill
            }
        });
        Pill {
            app,
            width: made.expect("built"),
        }
    }

    fn rests_at(&mut self, width: f32) -> Result<(), String> {
        let signal = self.width;
        self.app.update(|| signal.set(width));
        // One more than the tests that draw at 60 Hz need: a frame is 16 ms here.
        frames_in_rounds(&mut self.app, TWEEN_FRAMES as usize + 1)
            .map(drop)
            .map_err(|why| format!("{width}: {why}"))
    }
}

/// The widths found with and without a hold differ by rounding here: a padded row turns its
/// content's width into its own and back.
#[test]
fn a_fractional_width_comes_to_rest() {
    let mut wrong = Vec::new();
    let widths = (0..400_u16).map(|n| 41.0 + f32::from(n) * 0.731_37);
    for width in std::iter::once(59.683_388).chain(widths) {
        wrong.extend(Pill::new(None).rests_at(width).err());
    }
    assert!(wrong.is_empty(), "{} of 401: {wrong:#?}", wrong.len());
}

/// The box is on its way to a wider content when it gets the width it is to end at, so it goes to
/// the width measured in the row, and finds the other one when it arrives. (Each wider content
/// fits the pill: one that does not holds the box at the pill's width until it is there.)
#[test]
fn a_fractional_width_on_the_way_rests() {
    let mut wrong = Vec::new();
    for n in 0..300_u16 {
        let width = 41.0 + f32::from(n) * 0.731_37;
        let mut pill = Pill::new(None);
        let signal = pill.width;
        pill.app.update(|| signal.set(width + 20.0));
        pill.app.frames(5);
        wrong.extend(pill.rests_at(width).err());
    }
    assert!(wrong.is_empty(), "{} of 300: {wrong:#?}", wrong.len());
}

#[test]
fn a_row_short_by_a_hair_rests() {
    let mut wrong = Vec::new();
    for short in [0.000_02, 0.001_5, 0.005, 0.009, 0.011, 0.5] {
        for width in [59.683_388, 90.0, 130.25] {
            wrong.extend(Pill::new(Some(short)).rests_at(width).err());
        }
    }
    assert!(wrong.is_empty(), "{} of 18: {wrong:#?}", wrong.len());
}

/// A box in a box in a row, and a child shown in both.
#[test]
fn nested_helpers_settle_in_each_frame() {
    let mut made = None;
    let (mut app, _) = app_with(row(), || {
        let (on, size) = *made.insert((signal(false), signal((50, 50))));
        let inner = move |cx: &mut BuildCx| -> ElementId {
            let column = cx.element();
            let panel = Log::default().resizable(A, move || size.get()).build(cx);
            let extra = animated_show(move || on.get(), || Log::default().view(B)).build(cx);
            cx.set_children(column, &[panel, extra]);
            column
        };
        animated_size(animated_size(inner))
    });
    let (on, size) = made.expect("built");
    for (shows, to, width) in [(true, (80, 70), 100.0), (false, (160, 40), 160.0)] {
        app.update(|| {
            on.set(shows);
            size.set(to);
        });
        settle_in_rounds(&mut app);
        assert_eq!(after_helper(&app).0, width);
    }
}

/// A box in a row around a panel and a second box in a row, whose panel has a size of its own.
struct Nested {
    app: TestApp,
    outer: Signal<(u32, u32)>,
    inner: Signal<(u32, u32)>,
}

impl Nested {
    /// The inner box takes [`TWEEN_MS`], the outer one `outer_ms`.
    fn new(outer_ms: u32) -> Nested {
        let mut made = None;
        let (app, _) = app_with(row(), || {
            let (outer, inner) = *made.insert((signal((40, 40)), signal((40, 40))));
            let content = move |cx: &mut BuildCx| -> ElementId {
                let line = cx.element();
                cx.bind_layout(line, row);
                let panel = Log::default().resizable(A, move || outer.get());
                let panel = panel.build(cx);
                let boxed = Log::default().resizable(B, move || inner.get());
                let boxed = linear(animated_size(boxed)).build(cx);
                cx.set_children(line, &[panel, boxed]);
                line
            };
            linear(animated_size(content)).duration_ms(outer_ms)
        });
        let (outer, inner) = made.expect("built");
        Nested { app, outer, inner }
    }
}

fn passes(drawn: &[Rounds]) -> Vec<u64> {
    assert!(drawn.iter().all(|frame| !frame.capped), "{drawn:?}");
    drawn.iter().map(|frame| frame.passes).collect()
}

/// The outer box finds the inner one's new width in the change's own frame, and then travels with
/// it. Only one that arrives first, and follows a growing width from there, has to ask for the
/// parent's room in each frame.
#[test]
fn a_nested_box_takes_three_rounds_at_most() {
    let mut n = Nested::new(TWEEN_MS);
    let inner = n.inner;
    n.app.update(|| inner.set((140, 40)));
    let drawn = passes(&rounds(&mut n.app, 200));
    assert_eq!((drawn[0], drawn[1..].iter().max()), (3, Some(&1)));

    let mut n = Nested::new(60);
    let inner = n.inner;
    n.app.update(|| inner.set((140, 40)));
    let drawn = passes(&rounds(&mut n.app, 200));
    assert_eq!(drawn[..5], [3, 1, 1, 1, 2]);
    assert_eq!(drawn[5..17], [3; 12], "the inner one grows on");
    assert_eq!(drawn[17..], [1; 4]);
    // A width that shrinks fits wherever the wider one did.
    n.app.update(|| inner.set((40, 40)));
    let drawn = passes(&rounds(&mut n.app, 200));
    assert_eq!(drawn[..5], [3, 1, 1, 1, 2]);
    assert_eq!(drawn[5..].iter().max(), Some(&1));
}

/// The inner box is found narrower, and then drawn at the width it starts from: the outer one has
/// seen that width fit.
#[test]
fn an_inner_box_shrinks_in_its_rounds() {
    let mut n = Nested::new(TWEEN_MS);
    let (outer, inner) = (n.outer, n.inner);
    n.app.update(|| outer.set((80, 40)));
    assert_eq!(passes(&rounds(&mut n.app, 4)), [2, 1, 1, 1]);
    n.app.update(|| inner.set((10, 40)));
    assert_eq!(passes(&rounds(&mut n.app, 4)), [2, 1, 1, 1]);
    n.app.settle();
    assert_eq!(after_helper(&n.app).0, 90.0);
}

#[test]
fn a_wrapping_text_settles_in_two_boxes() {
    let (mut bare, mut label) = (Label::new(0), Label::new(2));
    for text in [LONG, "Go", "Go on then, all of you", LONG, "Go on", LONG] {
        let signal = label.text;
        label.app.update(|| signal.set(text));
        passes(&rounds(&mut label.app, 5));
    }
    passes(&rounds(&mut label.app, 200));
    bare.turn(LONG, 1);
    assert_eq!(label.laid_out(), bare.laid_out());
    assert_close(after_helper(&label.app).0, after_helper(&bare.app).0);
    label.app.assert_at_rest();
}

#[test]
fn reduce_motion_resizes_at_once() {
    let mut s = Resized::in_layout(row(), (60, 60), |size| size);
    let choice = s.env.reduce_motion_override;
    s.app.update(|| choice.set(Some(true)));
    s.app.settle();
    s.turn((210, 90), 1);
    assert_eq!((s.width(), s.child()[3]), (210.0, 90.0));
    s.app.assert_at_rest();
}

#[test]
fn reduce_motion_ends_a_running_resize() {
    let mut s = Resized::new(linear);
    s.turn((100, 200), 5);
    let choice = s.env.reduce_motion_override;
    s.app.update(|| choice.set(Some(true)));
    s.app.frame();
    assert_eq!(s.height(), 200.0);
    s.app.assert_at_rest();
}

#[test]
fn animated_size_at_rest_wants_no_frame() {
    let mut s = Resized::new(|size| size);
    s.app.assert_steady();
}

#[test]
fn a_moving_frame_lays_out_once() {
    let first_and_rest = |app: &mut TestApp| {
        let drawn = passes(&rounds(app, 200));
        (drawn[0], drawn[1..].iter().all(|passes| *passes == 1))
    };
    // A height: in the frame that finds it too, since the box holds its own at rest.
    let mut s = Resized::new(linear);
    s.turn((100, 200), 0);
    assert_eq!(first_and_rest(&mut s.app), (1, true));
    // A width is found in a box that holds none.
    let mut s = Resized::in_layout(row(), (60, 60), linear);
    s.turn((210, 90), 0);
    assert_eq!(first_and_rest(&mut s.app), (2, true));
    // And once more where the row decides it.
    let mut label = Label::new(1);
    label.turn(LONG, 0);
    assert_eq!(first_and_rest(&mut label.app), (3, true));
    // So does a text that gets too long for the row on its way, which is all the rounds core has.
    let mut label = Label::new(1);
    label.turn("Go on", 5);
    label.turn(LONG, 0);
    assert_eq!(first_and_rest(&mut label.app), (3, true));
}

#[test]
fn a_settled_resize_runs_no_layout() {
    for layout in [LayoutStyle::default(), row()] {
        let mut s = Resized::in_layout(layout, (100, 100), |size| size);
        for size in [(140, 200), (60, 80), (140, 200)] {
            s.turn(size, 1);
            s.app.settle();
            let after = s.app.counts();
            s.app.assert_steady();
            let now = s.app.counts();
            assert_eq!(now.layout_passes, after.layout_passes);
            assert_eq!(now.measure_calls, after.measure_calls);
        }
    }
}
