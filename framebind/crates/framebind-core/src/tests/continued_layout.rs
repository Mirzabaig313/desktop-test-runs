//! A frame whose layout still moves after its 3 rounds asks for the next one, which goes on
//! from there: at most 8 such frames for one change from outside, then rest.
//!
//! `layout_feedback_is_bounded` counts the frames from the first one, all at one time; these
//! tests count them after other changes, 16 ms apart, and also beside a layout that reads the
//! frame time, which every frame changes.

use std::cell::Cell;
use std::rc::Rc;

use super::{painter, sized, slot, take};
use crate::{Align, App, BuildCx, LayoutStyle, Signal, after, frame_time, signal, ui_channel};

/// How many frames one change from outside may buy a layout that never settles.
const CONTINUED: u32 = 8;

/// The time from one frame to the next.
const STEP_NS: i64 = 16_000_000;

/// What the box below the bar reads in its layout besides the height a test sets.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Reads {
    Nothing,
    /// [`frame_time`]: each frame changes the box's width, and so the layout.
    FrameTime,
}

/// An app with a bar 10 dp wider than its last layout (up to `widest`) and, below it, a box
/// whose height a test sets.
struct Feedback {
    app: App,
    /// The time of the last frame.
    now: i64,
    /// How often the bar's layout binding ran: once for each round that moved it.
    runs: Rc<Cell<u32>>,
    other: Signal<f32>,
    reads: Reads,
}

fn feedback(widest: f32, reads: Reads) -> Feedback {
    let (runs, other) = (Rc::new(Cell::new(0)), slot::<Signal<f32>>());
    let (r, o) = (Rc::clone(&runs), other.clone());
    let mut app = App::new(painter(), move || {
        let height = signal(10.0_f32);
        o.set(Some(height));
        move |cx: &mut BuildCx| {
            let (root, bar, below) = (cx.element(), cx.element(), cx.element());
            let frame = cx.frame_signal(bar);
            cx.bind_layout(bar, move || {
                r.set(r.get() + 1);
                LayoutStyle {
                    align_self: Some(Align::Start),
                    shrink: 0.0,
                    ..sized((frame.get().w + 10.0).min(widest), 10.0)
                }
            });
            let time = frame_time();
            cx.bind_layout(below, move || {
                let step = match reads {
                    Reads::Nothing => 0,
                    Reads::FrameTime => time.get() / STEP_NS,
                };
                sized(10.0 + step as f32, height.get())
            });
            cx.set_children(root, &[bar, below]);
            root
        }
    });
    app.set_viewport(1000, 100, 1.0);
    Feedback {
        app,
        now: 0,
        runs,
        other: take(&other),
        reads,
    }
}

impl Feedback {
    /// Changes the layout from outside the feedback.
    fn change(&mut self, height: f32) {
        let other = self.other;
        self.app.update(|| other.set(height));
    }

    /// The frame [`STEP_NS`] after the last one, if one is drawn: whether it was cut, and
    /// whether it asks for the next.
    fn next(&mut self) -> Option<(bool, bool)> {
        self.now += STEP_NS;
        let drawn = self.app.frame(self.now)?;
        Some((drawn.effects_capped, drawn.wants_next))
    }

    /// [`Feedback::next`], which must be drawn.
    fn frame(&mut self) -> (bool, bool) {
        self.next().expect("a frame is drawn")
    }

    /// Draws from here until no frame is wanted and returns how many were drawn. Fails past 40,
    /// so an app that never rests does not hang the test.
    fn frames_to_rest(&mut self) -> u32 {
        for drawn in 1..=40 {
            if !self.frame().1 {
                self.assert_rests();
                return drawn;
            }
        }
        panic!("the layout keeps the app awake");
    }

    /// No later frame is asked for either, and one that comes anyway draws nothing, unless the
    /// layout reads the frame time, which that frame changes.
    fn assert_rests(&mut self) {
        assert_eq!(self.app.next_deadline_ns(), None);
        if self.reads == Reads::Nothing {
            assert_eq!(self.next(), None);
        }
    }
}

#[test]
fn slow_layout_settles_in_continued_frames() {
    for reads in [Reads::Nothing, Reads::FrameTime] {
        // 15 rounds to reach 160 dp: the first layout gives 10, so 5 frames of 3 rounds.
        let mut f = feedback(160.0, reads);
        for k in 1..=5 {
            assert_eq!(f.frame(), (true, true), "{reads:?}: frame {k} goes on");
        }
        // The sixth finds the last layout's frame and settles on it.
        assert_eq!(f.frame(), (false, false), "{reads:?}");
        f.assert_rests();
    }
}

#[test]
fn frame_time_reader_starts_no_fresh_count() {
    // Each continued frame writes the frame time, so the reader dirties the layout in it: no
    // change from outside, or the layout draws forever.
    let mut f = feedback(f32::MAX, Reads::FrameTime);
    assert_eq!(f.frames_to_rest(), 1 + CONTINUED);
}

#[test]
fn outside_change_starts_a_fresh_count() {
    for reads in [Reads::Nothing, Reads::FrameTime] {
        let mut f = feedback(f32::MAX, reads);
        assert_eq!(f.frames_to_rest(), 1 + CONTINUED, "{reads:?}");
        // After the limit, and again after that one's.
        for height in [20.0, 30.0] {
            f.change(height);
            assert_eq!(f.frames_to_rest(), 1 + CONTINUED, "{reads:?}");
        }
        // Part of the way through, too: 3 of the 8 are used up then, and the count starts again.
        f.change(40.0);
        for _ in 0..4 {
            assert_eq!(f.frame(), (true, true), "{reads:?}");
        }
        f.change(50.0);
        assert_eq!(f.frames_to_rest(), 1 + CONTINUED, "{reads:?}");
    }
}

#[test]
fn outside_changes_use_up_no_continued_frames() {
    for reads in [Reads::Nothing, Reads::FrameTime] {
        // As a long fling does: something else changes the layout in each of 20 frames.
        let mut f = feedback(f32::MAX, reads);
        for k in 0..20_u8 {
            f.change(20.0 + f32::from(k));
            assert_eq!(f.frame(), (true, true), "{reads:?}: frame {k}");
        }
        assert_eq!(f.frames_to_rest(), CONTINUED, "{reads:?}");
    }
}

#[test]
fn due_timer_starts_a_fresh_count() {
    // The timer fires inside a continued frame, which nothing dirtied before it.
    let mut f = feedback(f32::MAX, Reads::Nothing);
    for _ in 0..4 {
        assert_eq!(f.frame(), (true, true));
    }
    let other = f.other;
    f.app.update(|| {
        after(0.0, move || other.set(20.0));
    });
    assert_eq!(f.frames_to_rest(), 1 + CONTINUED);
}

#[test]
fn delivered_value_starts_a_fresh_count() {
    // The value waits for the next frame's delivery: nothing else asks for that frame.
    let mut f = feedback(f32::MAX, Reads::Nothing);
    for _ in 0..4 {
        assert_eq!(f.frame(), (true, true));
    }
    let (other, sent) = (f.other, Rc::new(Cell::new(false)));
    let s = Rc::clone(&sent);
    f.app.update(|| {
        let tx = ui_channel(move |height: f32| other.set(height));
        s.set(tx.send(20.0).is_ok());
    });
    assert!(sent.get());
    assert_eq!(f.frames_to_rest(), 1 + CONTINUED);
}

#[test]
fn paint_only_frame_continues_no_layout() {
    let mut f = feedback(f32::MAX, Reads::Nothing);
    f.frames_to_rest();
    let (runs, passes) = (f.runs.get(), f.app.layout_passes());
    for _ in 0..3 {
        f.app.repaint_all();
        assert_eq!(f.frame(), (false, false), "painted, not cut, and at rest");
        f.assert_rests();
    }
    assert_eq!((f.runs.get(), f.app.layout_passes()), (runs, passes));
}
