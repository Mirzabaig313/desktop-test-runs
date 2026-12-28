//! A layout that still moves after its 3 rounds goes on in the next frame: at most 8 such frames
//! for one change from outside.

use std::cell::Cell;
use std::rc::Rc;

use super::{painter, sized, slot, take};
use crate::{Align, App, BuildCx, LayoutStyle, Signal, after, frame_time, signal, ui_channel};

/// The most frames that one change from outside gives a layout that never settles.
const CONTINUED: u32 = 8;

const STEP_NS: i64 = 16_000_000;

/// What the box below the bar reads in its layout, besides its height.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Reads {
    Nothing,
    /// [`frame_time`], which every frame changes.
    FrameTime,
}

/// A bar 10 dp wider than its last layout, up to `widest`, above a box whose height a test sets.
struct Feedback {
    app: App,
    now: i64,
    /// One for each round that moved the bar.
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
    fn change(&mut self, height: f32) {
        let other = self.other;
        self.app.update(|| other.set(height));
    }

    /// Whether the next frame was cut and whether it asks for another; `None` when none is drawn.
    fn next(&mut self) -> Option<(bool, bool)> {
        self.now += STEP_NS;
        let drawn = self.app.frame(self.now)?;
        Some((drawn.effects_capped, drawn.wants_next))
    }

    fn frame(&mut self) -> (bool, bool) {
        self.next().expect("a frame is drawn")
    }

    /// The number of frames until none is wanted.
    fn frames_to_rest(&mut self) -> u32 {
        for drawn in 1..=40 {
            if !self.frame().1 {
                self.assert_rests();
                return drawn;
            }
        }
        panic!("the layout keeps the app awake");
    }

    /// A frame that comes anyway draws nothing, unless the layout reads the frame time.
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
        // 15 rounds to reach 160 dp, as the first layout gives 10: 5 frames of 3 rounds.
        let mut f = feedback(160.0, reads);
        for k in 1..=5 {
            assert_eq!(f.frame(), (true, true), "{reads:?}: frame {k} goes on");
        }
        // The sixth settles.
        assert_eq!(f.frame(), (false, false), "{reads:?}");
        f.assert_rests();
    }
}

#[test]
fn frame_time_reader_starts_no_fresh_count() {
    // The frame time dirties the layout in each continued frame. If that counted as a change from
    // outside, the layout would draw forever.
    let mut f = feedback(f32::MAX, Reads::FrameTime);
    assert_eq!(f.frames_to_rest(), 1 + CONTINUED);
}

#[test]
fn outside_change_starts_a_fresh_count() {
    for reads in [Reads::Nothing, Reads::FrameTime] {
        let mut f = feedback(f32::MAX, reads);
        assert_eq!(f.frames_to_rest(), 1 + CONTINUED, "{reads:?}");
        for height in [20.0, 30.0] {
            f.change(height);
            assert_eq!(f.frames_to_rest(), 1 + CONTINUED, "{reads:?}");
        }
        // With 3 of the 8 used up, the count starts again.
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
        // As a long fling does.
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
    // The timer fires inside a continued frame.
    let mut f = feedback(f32::MAX, Reads::Nothing);
    for _ in 0..4 {
        assert_eq!(f.frame(), (true, true));
    }
    let other = f.other;
    f.app.update(|| {
        after(0, move || other.set(20.0));
    });
    assert_eq!(f.frames_to_rest(), 1 + CONTINUED);
}

#[test]
fn delivered_value_starts_a_fresh_count() {
    // Only the value asks for the next frame.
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
