//! A swipe row's background ([`SwipeRow::background`](crate::SwipeRow::background)): painted
//! only while the content is off its place, and only over the strip the content uncovers.

use framebind_core::testing;
use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{
    App, BuildCx, Dimension, ElementId, LayoutStyle, PointerEvent, PointerPhase, Signal, View,
    Visual, signal,
};
use framebind_render::color::to_linear_premul;
use framebind_render::instances::QuadInstance;

use super::{MS, ROW_FILL, painter};
use crate::{ColorRole, SwipeEdge, default_theme, swipe_row};

/// The row's width in dp, the screen's.
const W: f32 = 400.0;
/// The content's height in dp.
const H: f32 = 100.0;

/// A swipe row with an action and a background on both edges: a swipe towards the start shows
/// Danger, one towards the end Primary.
fn backed(cx: &mut BuildCx) -> ElementId {
    let content = |cx: &mut BuildCx| {
        let r = cx.element();
        cx.bind_layout(r, || LayoutStyle {
            height: Dimension::Dp(H),
            ..LayoutStyle::default()
        });
        cx.bind_visual(r, || Visual::default().background(ROW_FILL));
        r
    };
    swipe_row(content)
        .on_swipe(SwipeEdge::Start, || {})
        .on_swipe(SwipeEdge::End, || {})
        .background(SwipeEdge::Start, ColorRole::Danger)
        .background(SwipeEdge::End, ColorRole::Primary)
        .build(cx)
}

/// [`backed`] at the top of a 400 × 800 dp screen at `scale`, its first frame drawn, and a
/// signal that removes the row when set to false.
fn removable_backed_row(scale: f32) -> (App, Signal<bool>) {
    let slot: Rc<Cell<Option<Signal<bool>>>> = Rc::default();
    let s = Rc::clone(&slot);
    let mut app = App::new(painter(), move || {
        let shown = signal(true);
        s.set(Some(shown));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_children(root, move |cx| {
                if shown.get() {
                    vec![backed(cx)]
                } else {
                    Vec::new()
                }
            });
            root
        }
    });
    app.set_viewport((W * scale) as u32, (800.0 * scale) as u32, scale);
    assert!(app.frame(0).is_some(), "the first frame is drawn");
    (app, slot.take().expect("built"))
}

fn backed_row(scale: f32) -> App {
    removable_backed_row(scale).0
}

fn touch(app: &mut App, phase: PointerPhase, x: f32, ms: i64, scale: f32) {
    app.pointer(PointerEvent::touch(
        phase,
        0,
        x * scale,
        50.0 * scale,
        ms * MS,
    ));
}

/// The quads filled with `c`.
fn filled(quads: &[QuadInstance], c: framebind_core::Rgba) -> Vec<QuadInstance> {
    let fill = to_linear_premul(c);
    quads.iter().filter(|q| q.fill == fill).copied().collect()
}

/// What a frame shows of the row, in px: the content's quad (absent once it is wholly outside
/// the row), and the background quads in each edge's colour.
struct Shown {
    content: Option<QuadInstance>,
    start: Vec<QuadInstance>,
    end: Vec<QuadInstance>,
}

fn shown(app: &mut App, ms: i64) -> Shown {
    app.repaint_all();
    let frame = app.frame(ms * MS).expect("invalidated");
    let quads = testing::instances(&frame.scene).quads;
    let colors = default_theme(false).colors;
    let content = filled(&quads, ROW_FILL);
    assert!(content.len() <= 1, "{content:?}");
    Shown {
        content: content.first().copied(),
        start: filled(&quads, colors.danger),
        end: filled(&quads, colors.primary),
    }
}

/// Close enough for px computed from dp in f32.
fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

/// The background covers exactly the strip the content uncovered, plus 1 px under the content's
/// edge (held to the row), in the colour of the edge the content moved towards; none at rest.
fn check_strip(s: &Shown, scale: f32) {
    let row = W * scale;
    let Some(x) = s.content.map(|c| c.bounds[0]) else {
        // Wholly out: one background fills the row.
        let all: Vec<_> = s.start.iter().chain(&s.end).collect();
        assert_eq!(all.len(), 1, "out: one background");
        let b = all[0].bounds;
        assert!(near(b[0], 0.0) && near(b[2], row), "out: {b:?}");
        return;
    };
    if x == 0.0 {
        assert!(
            s.start.is_empty() && s.end.is_empty(),
            "at rest: no background"
        );
        return;
    }
    let (background, other) = if x < 0.0 {
        (&s.start, &s.end)
    } else {
        (&s.end, &s.start)
    };
    assert!(other.is_empty(), "only the edge it moved towards");
    assert_eq!(background.len(), 1, "x={x}");
    let b = background[0].bounds;
    let (left, right) = if x < 0.0 {
        ((row + x - 1.0).max(0.0), row)
    } else {
        (0.0, (x + 1.0).min(row))
    };
    assert!(
        near(b[0], left) && near(b[0] + b[2], right),
        "x={x} background={b:?}"
    );
    assert!(near(b[1], 0.0) && near(b[3], H * scale), "{b:?}");
    assert_eq!(background[0].radii, [0.0; 4]);
}

#[test]
fn no_background_is_painted_at_rest() {
    let mut app = backed_row(1.0);
    let s = shown(&mut app, 0);
    assert_eq!(s.content.map(|c| c.bounds[0]), Some(0.0));
    assert!(s.start.is_empty() && s.end.is_empty());
}

#[test]
fn a_swipe_towards_either_edge_backs_exactly_the_uncovered_strip() {
    for scale in [1.0, 2.625, 3.0] {
        for (to, sign) in [(SwipeEdge::Start, -1.0), (SwipeEdge::End, 1.0)] {
            let mut app = backed_row(scale);
            touch(&mut app, PointerPhase::Down, 200.0, 0, scale);
            for (i, dx) in [10.0, 47.3, 123.7].into_iter().enumerate() {
                let ms = 10 * (i as i64 + 1);
                touch(&mut app, PointerPhase::Move, 200.0 + sign * dx, ms, scale);
                let s = shown(&mut app, ms);
                check_strip(&s, scale);
                if i > 0 {
                    let x = s.content.expect("painted").bounds[0];
                    assert_eq!(x.signum(), sign, "towards {to:?}");
                }
            }
        }
    }
}

/// Frames every 16 ms from `ms` until the row rests, each checked; returns the content's x
/// in each frame (`None` once it is wholly outside the row) and how many background quads of the
/// start's and the end's colour it showed.
fn run_checked(app: &mut App, mut ms: i64, scale: f32) -> Vec<(Option<f32>, usize, usize)> {
    let mut frames = Vec::new();
    for _ in 0..200 {
        ms += 16;
        let more = app.frame(ms * MS).is_some_and(|f| f.wants_next);
        let s = shown(app, ms);
        check_strip(&s, scale);
        frames.push((s.content.map(|c| c.bounds[0]), s.start.len(), s.end.len()));
        if !more {
            return frames;
        }
    }
    panic!("never settled: {frames:?}");
}

#[test]
fn the_background_follows_the_return_spring_and_goes_at_rest() {
    let scale = 2.625;
    let mut app = backed_row(scale);
    touch(&mut app, PointerPhase::Down, 200.0, 0, scale);
    touch(&mut app, PointerPhase::Move, 190.0, 10, scale);
    touch(&mut app, PointerPhase::Move, 150.0, 20, scale);
    // Held still, then released short of 40%: it springs back.
    touch(&mut app, PointerPhase::Up, 150.0, 300, scale);
    let frames = run_checked(&mut app, 300, scale);
    let moving = frames
        .iter()
        .filter(|f| f.0.is_some_and(|x| x < 0.0))
        .count();
    assert!(moving >= 3, "a visible return: {frames:?}");
    assert_eq!(frames.last().map(|f| f.0), Some(Some(0.0)), "{frames:?}");
}

#[test]
fn the_background_fills_the_row_as_a_commit_slides_the_content_out() {
    let scale = 1.0;
    let mut app = backed_row(scale);
    touch(&mut app, PointerPhase::Down, 50.0, 0, scale);
    touch(&mut app, PointerPhase::Move, 60.0, 10, scale);
    touch(&mut app, PointerPhase::Move, 300.0, 20, scale);
    touch(&mut app, PointerPhase::Up, 300.0, 300, scale);
    let frames = run_checked(&mut app, 300, scale);
    // Out of the row: the content is no longer drawn and the end's colour fills the row. Then
    // the handler keeps the row and the content springs back in.
    let out = frames.iter().position(|f| f.0.is_none()).expect("slid out");
    assert_eq!((frames[out].1, frames[out].2), (0, 1), "{frames:?}");
    let sliding = &frames[..out];
    assert!(
        sliding.iter().all(|f| f.0.is_some_and(|x| x > 0.0)),
        "{frames:?}"
    );
    assert!(sliding.windows(2).all(|w| w[1].0 > w[0].0), "{frames:?}");
    assert_eq!(frames.last().map(|f| f.0), Some(Some(0.0)), "{frames:?}");
}

#[test]
fn the_uncovered_strip_is_held_to_the_row() {
    use crate::swipe::uncovered_strip;
    assert_eq!(uncovered_strip(0.0, 400.0, 0.5), None);
    assert_eq!(uncovered_strip(-0.0, 400.0, 0.5), None);
    assert_eq!(uncovered_strip(f32::NAN, 400.0, 0.5), None);
    assert_eq!(uncovered_strip(f32::INFINITY, 400.0, 0.5), None);
    assert_eq!(uncovered_strip(10.0, 0.0, 0.5), None);
    assert_eq!(uncovered_strip(10.0, f32::NAN, 0.5), None);
    assert_eq!(uncovered_strip(10.0, 400.0, 0.5), Some((0.0, 10.5)));
    assert_eq!(uncovered_strip(-10.0, 400.0, 0.5), Some((389.5, 10.5)));
    // Past the row's edge (a commit's last step, or a spring's overshoot): the whole row.
    assert_eq!(uncovered_strip(400.0, 400.0, 0.5), Some((0.0, 400.0)));
    assert_eq!(uncovered_strip(-450.0, 400.0, 0.5), Some((0.0, 400.0)));
}

#[test]
fn removed_backed_row_leaves_no_strip_or_frame() {
    // Removed while held, and removed while it springs back.
    for release_first in [false, true] {
        let (mut app, keep) = removable_backed_row(1.0);
        touch(&mut app, PointerPhase::Down, 200.0, 0, 1.0);
        touch(&mut app, PointerPhase::Move, 210.0, 10, 1.0);
        touch(&mut app, PointerPhase::Move, 120.0, 20, 1.0);
        assert_eq!(
            shown(&mut app, 20).start.len(),
            1,
            "the strip shows while held"
        );
        if release_first {
            touch(&mut app, PointerPhase::Up, 120.0, 300, 1.0);
            let spring = app.frame(316 * MS).expect("the spring runs");
            assert!(spring.wants_next, "still springing back");
        }
        app.update(|| keep.set(false));
        let gone = app.frame(400 * MS).expect("the removal repaints");
        assert!(!gone.wants_next, "nothing moves once the row is gone");
        let quads = testing::instances(&gone.scene).quads;
        let colors = default_theme(false).colors;
        assert!(filled(&quads, colors.danger).is_empty(), "no stale strip");
        assert!(filled(&quads, ROW_FILL).is_empty(), "the row is gone");
        assert!(app.frame(416 * MS).is_none(), "no frame after");
    }
}
