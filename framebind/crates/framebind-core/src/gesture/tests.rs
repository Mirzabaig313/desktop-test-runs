//! The gesture arena, driven through an [`App`]: a row inside a list, with recognizers on both.

use crate::testing;
use std::cell::RefCell;
use std::rc::Rc;

use framebind_layout::{Dimension, LayoutStyle, Offsets, Position};
use framebind_text::{Font, TextPainter};

use crate::{
    App, Axis, BuildCx, PanEvent, PanPhase, PointerEvent, PointerPhase, Scope, Visual,
    create_scope, signal,
};
use framebind_render::color::{Rgba, to_linear_premul};

const FONT: &[u8] = include_bytes!("../../../../../website/public/pdf-fonts/MPLUS1p-Regular.ttf");

const MS: i64 = 1_000_000;

type Log = Rc<RefCell<Vec<String>>>;

/// Which recognizers the list and its row get.
#[derive(Clone, Copy, Default)]
struct Setup {
    list_pan: Option<Axis>,
    scrollable: bool,
    /// The list is marked scrollable, then the mark is cleared.
    scrollable_cleared: bool,
    row_pan: Option<Axis>,
    row_long_press: bool,
    /// The row's long press goes on as a drag.
    row_long_press_drag: bool,
    /// The row's colour follows its press, so showing the press draws a frame.
    row_shows_press: bool,
}

struct Fixture {
    app: App,
    log: Log,
    /// Every pan event the list got.
    list_pans: Rc<RefCell<Vec<PanEvent>>>,
    /// Owns the list and its row.
    content: Scope,
    scale: f32,
}

fn placed(x: f32, y: f32, w: f32, h: f32) -> LayoutStyle {
    LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            start: Some(x),
            top: Some(y),
            ..Offsets::default()
        },
        width: Dimension::Dp(w),
        height: Dimension::Dp(h),
        ..LayoutStyle::default()
    }
}

fn filled() -> Visual {
    Visual {
        background: Some(Rgba(200, 200, 200, 255)),
        ..Visual::default()
    }
}

fn log_pan(log: &Log, name: &'static str) -> impl FnMut(PanEvent) + 'static {
    let log = log.clone();
    move |e: PanEvent| {
        log.borrow_mut()
            .push(format!("{name} pan {:?} {} {}", e.phase, e.dx, e.dy));
    }
}

/// A 400 × 800 dp list at the origin with a 400 × 50 dp row at y = 100 dp; the row logs its
/// presses and taps. The first frame, at 0, is drawn.
fn fixture(setup: Setup, scale: f32) -> Fixture {
    let log: Log = Rc::default();
    let list_pans: Rc<RefCell<Vec<PanEvent>>> = Rc::default();
    let content = Rc::new(RefCell::new(None));
    let (l, p, c) = (log.clone(), list_pans.clone(), content.clone());
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let scope = create_scope(None);
            *c.borrow_mut() = Some(scope);
            let list = scope.run(|| {
                let list = cx.element();
                cx.bind_layout(list, || placed(0.0, 0.0, 400.0, 800.0));
                if let Some(axis) = setup.list_pan {
                    let mut log = log_pan(&l, "list");
                    let p = p.clone();
                    cx.on_pan(list, axis, move |e| {
                        p.borrow_mut().push(e);
                        log(e);
                    });
                }
                if setup.scrollable {
                    cx.set_scrollable(list, true);
                }
                if setup.scrollable_cleared {
                    cx.set_scrollable(list, true);
                    cx.set_scrollable(list, false);
                }
                let row = cx.element();
                cx.bind_layout(row, || placed(0.0, 100.0, 400.0, 50.0));
                let pressed = signal(false);
                if setup.row_shows_press {
                    cx.bind_visual(row, move || Visual {
                        background: Some(if pressed.get() {
                            Rgba(100, 100, 100, 255)
                        } else {
                            Rgba(200, 200, 200, 255)
                        }),
                        ..Visual::default()
                    });
                } else {
                    cx.bind_visual(row, filled);
                }
                let rl = l.clone();
                cx.on_press_change(row, move |down| {
                    pressed.set(down);
                    rl.borrow_mut().push(format!("row press {down}"))
                });
                let rl = l.clone();
                cx.on_tap(row, move || rl.borrow_mut().push("row tap".to_owned()));
                if let Some(axis) = setup.row_pan {
                    cx.on_pan(row, axis, log_pan(&l, "row"));
                }
                if setup.row_long_press {
                    let rl = l.clone();
                    cx.on_long_press(row, move || {
                        rl.borrow_mut().push("row long press".to_owned())
                    });
                }
                if setup.row_long_press_drag {
                    let rl = l.clone();
                    cx.on_long_press_drag(row, move |e| {
                        rl.borrow_mut().push(format!(
                            "row drag {:?} {} {} at {} {}",
                            e.phase, e.dx, e.dy, e.x, e.y
                        ))
                    });
                }
                cx.set_children(list, &[row]);
                list
            });
            cx.set_children(root, &[list]);
            root
        }
    });
    app.set_viewport((400.0 * scale) as u32, (800.0 * scale) as u32, scale);
    assert!(app.frame(0).is_some(), "the first frame is drawn");
    let content = content.borrow_mut().take().expect("built");
    Fixture {
        app,
        log,
        list_pans,
        content,
        scale,
    }
}

fn painter() -> TextPainter {
    TextPainter::new(Font::from_bytes(FONT.to_vec(), 0).expect("fixture font parses"))
}

impl Fixture {
    /// Sends a pointer-0 event at `(x, y)` dp, `ms` after the first frame.
    fn at(&mut self, phase: PointerPhase, x: f32, y: f32, ms: i64) -> bool {
        let s = self.scale;
        self.app
            .pointer(PointerEvent::touch(phase, 0, x * s, y * s, ms * MS))
    }

    fn down(&mut self, x: f32, y: f32, ms: i64) -> bool {
        self.at(PointerPhase::Down, x, y, ms)
    }

    fn mv(&mut self, x: f32, y: f32, ms: i64) -> bool {
        self.at(PointerPhase::Move, x, y, ms)
    }

    fn up(&mut self, x: f32, y: f32, ms: i64) -> bool {
        self.at(PointerPhase::Up, x, y, ms)
    }

    fn frame(&mut self, ms: i64) {
        self.app.frame(ms * MS);
    }

    fn entries(&self) -> Vec<String> {
        self.log.borrow().clone()
    }

    fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.log.borrow_mut())
    }
}

fn scroll_list() -> Setup {
    Setup {
        list_pan: Some(Axis::Vertical),
        scrollable: true,
        ..Setup::default()
    }
}

#[test]
fn vertical_drag_on_row_scrolls_not_taps() {
    let mut f = fixture(scroll_list(), 1.0);
    f.down(200.0, 125.0, 0);
    f.mv(200.0, 130.0, 10);
    assert!(f.entries().is_empty(), "5 dp: nothing decided yet");
    f.mv(200.0, 135.0, 20);
    f.mv(201.0, 165.0, 30);
    f.up(201.0, 165.0, 40);
    assert_eq!(
        f.take(),
        [
            "list pan Start 0 10",
            "list pan Update 1 40",
            "list pan End 1 40"
        ],
        "the row never shows a press and never taps"
    );
    f.frame(500);
    assert!(f.entries().is_empty(), "no timer is left behind");
    assert_eq!(f.app.next_deadline_ns(), None);
    assert!(f.app.frame(600 * MS).is_none(), "idle after the gesture");

    // A drag after the delayed press showed: the press ends when the pan claims.
    f.down(200.0, 125.0, 1_000);
    f.frame(1_100);
    f.mv(200.0, 110.0, 1_150);
    f.up(200.0, 110.0, 1_160);
    assert_eq!(
        f.take(),
        [
            "row press true",
            "row press false",
            "list pan Start 0 -15",
            "list pan End 0 -15"
        ]
    );

    // Without `scrollable` the press shows at once, and the claim still rejects it.
    let mut f = fixture(
        Setup {
            list_pan: Some(Axis::Vertical),
            ..Setup::default()
        },
        2.0,
    );
    f.down(200.0, 125.0, 0);
    assert_eq!(f.entries(), ["row press true"]);
    f.mv(200.0, 145.0, 10);
    f.up(200.0, 145.0, 20);
    assert_eq!(
        f.take(),
        [
            "row press true",
            "row press false",
            "list pan Start 0 20",
            "list pan End 0 20"
        ]
    );
}

#[test]
fn tap_inside_scroll_fires_after_release() {
    let mut f = fixture(scroll_list(), 1.0);
    f.down(200.0, 125.0, 0);
    assert!(f.entries().is_empty(), "the press waits");
    f.mv(203.0, 127.0, 10);
    f.up(203.0, 127.0, 30);
    assert_eq!(
        f.take(),
        ["row press true", "row press false", "row tap"],
        "all on the Up, in order"
    );
    assert_eq!(f.app.next_deadline_ns(), None, "the delay timer is gone");
    f.frame(200);
    assert!(f.entries().is_empty());
}

#[test]
fn press_highlight_delayed_inside_scrollable() {
    let mut f = fixture(scroll_list(), 1.0);
    assert!(
        !f.down(200.0, 125.0, 0),
        "the waiting press wants no frames; its timer wakes the host"
    );
    assert_eq!(f.app.next_deadline_ns(), Some(100 * MS));
    f.frame(16);
    f.frame(99);
    assert!(f.entries().is_empty());
    f.frame(100);
    assert_eq!(f.take(), ["row press true"]);
    f.up(200.0, 125.0, 150);
    assert_eq!(f.take(), ["row press false", "row tap"]);

    // Outside a scrollable the press shows at once.
    let mut f = fixture(
        Setup {
            list_pan: Some(Axis::Vertical),
            ..Setup::default()
        },
        1.0,
    );
    f.down(200.0, 125.0, 0);
    assert_eq!(f.take(), ["row press true"]);
    assert_eq!(f.app.next_deadline_ns(), None);
}

#[test]
fn a_cleared_mark_shows_the_press_at_once() {
    let mut f = fixture(
        Setup {
            list_pan: Some(Axis::Vertical),
            scrollable_cleared: true,
            ..Setup::default()
        },
        1.0,
    );
    f.down(200.0, 125.0, 0);
    assert_eq!(f.take(), ["row press true"], "no delay once it is cleared");
    assert_eq!(f.app.next_deadline_ns(), None);
}

/// A press inside a scrollable, held still, asks for no frame while it waits: the host wakes at
/// the delay's end from `next_deadline_ns`, as for a sleeping ticker, and that one frame shows
/// the press. (It used to ask for a frame at every vsync of the delay, all of them identical.)
#[test]
fn a_delayed_press_asks_for_no_frames_while_it_waits() {
    let setup = Setup {
        row_shows_press: true,
        ..scroll_list()
    };
    let mut f = fixture(setup, 1.0);
    assert!(!f.down(200.0, 125.0, 0), "the Down wants no frame");
    assert_eq!(
        f.app.next_deadline_ns(),
        Some(100 * MS),
        "the host wakes then"
    );
    // Every vsync the host might still run (120 Hz, then the last frame within the old
    // 16.7 ms timer lead), each with a resting-finger sample and a jitter inside the slop.
    for ms in [8, 17, 25, 50, 84, 92, 99] {
        assert!(f.app.frame(ms * MS).is_none(), "{ms} ms: nothing to draw");
        assert!(
            !f.mv(200.0, 125.0, ms),
            "{ms} ms: a resting sample wants none"
        );
        assert!(
            !f.mv(200.5, 125.5, ms),
            "{ms} ms: a jitter inside the slop wants none"
        );
        assert!(!f.mv(200.0, 125.0, ms), "{ms} ms: and back");
        assert_eq!(
            f.app.next_deadline_ns(),
            Some(100 * MS),
            "{ms} ms: still pending"
        );
    }
    assert!(f.entries().is_empty(), "the press still waits");
    let drawn = f
        .app
        .frame(100 * MS)
        .expect("the frame at the deadline is drawn");
    assert_eq!(f.take(), ["row press true"], "it shows the press");
    assert!(!drawn.wants_next, "and asks for no next one");
    assert_eq!(f.app.next_deadline_ns(), None, "no other wake-up");
    for ms in [108, 117, 200, 400] {
        assert!(f.app.frame(ms * MS).is_none(), "{ms} ms: the finger rests");
    }
    // Once the press shows, a move inside the slop wants a frame, as before.
    assert!(
        f.mv(200.5, 125.5, 420),
        "a shown press: a move wants a frame"
    );
    assert!(f.app.frame(425 * MS).is_some());
    f.up(200.0, 125.0, 450);
    assert_eq!(f.take(), ["row press false", "row tap"]);
}

/// With no moves at all the gesture asks for nothing (`Arena::active` is false), so the frame at
/// the deadline is drawn only for what the press handler wrote: its scene has the pressed colour.
#[test]
fn frame_at_the_delay_shows_pressed_colour() {
    let setup = Setup {
        row_shows_press: true,
        ..scroll_list()
    };
    let mut f = fixture(setup, 1.0);
    let pressed = to_linear_premul(Rgba(100, 100, 100, 255));
    assert!(!f.down(200.0, 125.0, 0), "the Down wants no frame");
    for ms in [8, 50, 92, 99] {
        assert!(f.app.frame(ms * MS).is_none(), "{ms} ms: nothing to draw");
    }
    let drawn = f
        .app
        .frame(100 * MS)
        .expect("the frame at the deadline is drawn");
    assert_eq!(f.take(), ["row press true"]);
    let quads = testing::instances(&drawn.scene).quads;
    assert!(
        quads.iter().any(|q| q.fill == pressed),
        "the row shows its pressed colour"
    );
    assert!(!drawn.wants_next);
    assert!(f.app.frame(108 * MS).is_none());
}

#[test]
fn a_delayed_press_released_early_still_presses_and_taps() {
    let setup = Setup {
        row_shows_press: true,
        ..scroll_list()
    };
    let mut f = fixture(setup, 1.0);
    assert!(!f.down(200.0, 125.0, 0));
    assert!(f.app.frame(8 * MS).is_none());
    f.up(200.0, 125.0, 30);
    assert_eq!(
        f.take(),
        ["row press true", "row press false", "row tap"],
        "press on, press off and the tap, all on the Up"
    );
    assert_eq!(f.app.next_deadline_ns(), None, "the delay timer is gone");
    f.frame(38);
    for ms in [100, 108, 200] {
        assert!(
            f.app.frame(ms * MS).is_none(),
            "{ms} ms: nothing left to wake for"
        );
    }
    assert!(f.entries().is_empty());
}

#[test]
fn a_scroll_before_the_delay_leaves_no_wake_up() {
    let setup = Setup {
        row_shows_press: true,
        ..scroll_list()
    };
    let mut f = fixture(setup, 1.0);
    assert!(!f.down(200.0, 125.0, 0));
    assert!(f.app.frame(8 * MS).is_none());
    assert!(
        f.mv(200.0, 145.0, 10),
        "the pan claims and its move wants a frame"
    );
    assert_eq!(f.take(), ["list pan Start 0 20"], "no press is shown");
    assert_eq!(
        f.app.next_deadline_ns(),
        None,
        "the press delay is cancelled"
    );
    let drawn = f.app.frame(17 * MS).expect("the move is drawn");
    assert!(!drawn.wants_next);
    for ms in [25, 92, 100, 108] {
        assert!(f.app.frame(ms * MS).is_none(), "{ms} ms: no extra frame");
    }
    f.up(200.0, 145.0, 120);
    assert_eq!(f.take(), ["list pan End 0 20"], "never pressed");
}

#[test]
fn horizontal_swipe_wins_over_vertical_scroll() {
    let setup = Setup {
        row_pan: Some(Axis::Horizontal),
        ..scroll_list()
    };
    let mut f = fixture(setup, 1.0);
    f.down(200.0, 125.0, 0);
    f.mv(212.0, 128.0, 10);
    f.mv(240.0, 131.0, 20);
    f.up(240.0, 131.0, 30);
    assert_eq!(
        f.take(),
        [
            "row pan Start 12 3",
            "row pan Update 40 6",
            "row pan End 40 6"
        ]
    );

    // Mostly vertical: the row's horizontal pan does not match, so the list scrolls.
    f.down(200.0, 125.0, 1_000);
    f.mv(203.0, 137.0, 1_010);
    f.mv(230.0, 160.0, 1_020);
    f.up(230.0, 160.0, 1_030);
    assert_eq!(
        f.take(),
        [
            "list pan Start 3 12",
            "list pan Update 30 35",
            "list pan End 30 35"
        ]
    );
}

#[test]
fn long_press_fires_and_cancels_tap() {
    let setup = Setup {
        row_long_press: true,
        ..Setup::default()
    };
    let mut f = fixture(setup, 1.0);
    f.down(200.0, 125.0, 0);
    assert_eq!(f.take(), ["row press true"]);
    assert_eq!(f.app.next_deadline_ns(), Some(500 * MS));
    f.mv(204.0, 125.0, 100);
    f.frame(499);
    assert!(f.entries().is_empty());
    f.frame(500);
    assert_eq!(f.take(), ["row press false", "row long press"]);
    f.mv(250.0, 125.0, 550);
    f.up(250.0, 125.0, 600);
    assert!(f.entries().is_empty(), "no tap after a long press");

    // Moving past the slop calls the long press off.
    f.down(200.0, 125.0, 1_000);
    f.mv(210.0, 125.0, 1_100);
    assert_eq!(f.app.next_deadline_ns(), None);
    f.frame(1_600);
    f.up(210.0, 125.0, 1_700);
    assert_eq!(f.take(), ["row press true", "row press false"]);

    // A quick tap taps, and no long press follows.
    f.down(200.0, 125.0, 2_000);
    f.up(200.0, 125.0, 2_100);
    f.frame(2_600);
    assert_eq!(f.take(), ["row press true", "row press false", "row tap"]);

    // Inside a scrollable, the long press still fires (after the delayed press showed).
    let mut f = fixture(
        Setup {
            row_long_press: true,
            ..scroll_list()
        },
        1.0,
    );
    f.down(200.0, 125.0, 0);
    f.frame(100);
    f.frame(500);
    f.up(200.0, 125.0, 700);
    assert_eq!(
        f.take(),
        ["row press true", "row press false", "row long press"]
    );
}

#[test]
fn long_press_fires_at_500_ms_not_499() {
    let setup = Setup {
        row_long_press: true,
        ..Setup::default()
    };
    let mut f = fixture(setup, 1.0);
    // Held for 499 ms: a frame at 499 ms leaves the long press waiting, and the lift is a tap.
    f.down(200.0, 125.0, 0);
    f.frame(499);
    assert_eq!(f.take(), ["row press true"], "no long press at 499 ms");
    f.up(200.0, 125.0, 499);
    assert_eq!(f.take(), ["row press false", "row tap"]);

    // Held for 500 ms: the frame at 500 ms fires it, and the lift is no tap.
    f.down(200.0, 125.0, 1_000);
    f.frame(1_499);
    assert_eq!(f.take(), ["row press true"]);
    f.frame(1_500);
    assert_eq!(f.take(), ["row press false", "row long press"]);
    f.up(200.0, 125.0, 1_500);
    assert!(f.entries().is_empty(), "no tap after a long press");
}

#[test]
fn the_gesture_times_are_public_constants() {
    let long_press_ms: u32 = crate::LONG_PRESS_MS;
    let double_tap_ns: i64 = crate::DOUBLE_TAP_NS;
    assert_eq!((long_press_ms, double_tap_ns), (500, 300_000_000));
}

#[test]
fn velocity_from_samples() {
    // At 2 px/dp: 10 px every 10 ms is 500 dp/s down; sideways it stays still.
    let mut f = fixture(scroll_list(), 2.0);
    let s = f.scale;
    for i in 0..=11 {
        let phase = match i {
            0 => PointerPhase::Down,
            11 => PointerPhase::Up,
            _ => PointerPhase::Move,
        };
        let y = 200.0 + 10.0 * i as f32;
        f.app
            .pointer(PointerEvent::touch(phase, 0, 400.0, y, i * 10 * MS));
    }
    let pans = f.list_pans.borrow().clone();
    let end = *pans.last().expect("the pan ended");
    assert_eq!(end.phase, PanPhase::End);
    assert_eq!((end.dx, end.dy), (0.0, 110.0 / s));
    assert!((end.vy - 500.0).abs() < 1e-3, "{end:?}");
    assert_eq!(end.vx, 0.0);
    for e in &pans[..pans.len() - 1] {
        assert_eq!((e.vx, e.vy), (0.0, 0.0), "only End carries a velocity");
    }

    // A finger that stopped before lifting has no velocity left.
    f.down(200.0, 200.0, 1_000);
    f.mv(200.0, 260.0, 1_010);
    f.mv(200.0, 300.0, 1_020);
    f.up(200.0, 300.0, 1_300);
    let end = *f.list_pans.borrow().last().expect("ended");
    assert_eq!((end.phase, end.vy), (PanPhase::End, 0.0));
}

#[test]
fn cancel_mid_pan_sends_pan_cancel() {
    let mut f = fixture(scroll_list(), 1.0);
    f.down(200.0, 125.0, 0);
    f.mv(200.0, 145.0, 10);
    assert!(
        !f.app.pointer(PointerEvent::cancel(20 * MS)),
        "nothing is left in progress"
    );
    f.mv(200.0, 175.0, 30);
    f.up(200.0, 175.0, 40);
    assert_eq!(f.take(), ["list pan Start 0 20", "list pan Cancel 0 20"]);

    // A Down that follows a lost Up cancels the pan in progress.
    f.down(200.0, 125.0, 100);
    f.mv(200.0, 145.0, 110);
    f.down(200.0, 300.0, 120);
    f.up(200.0, 300.0, 130);
    assert_eq!(f.take(), ["list pan Start 0 20", "list pan Cancel 0 20"]);
}

#[test]
fn nested_same_axis_inner_wins() {
    let setup = Setup {
        row_pan: Some(Axis::Vertical),
        ..scroll_list()
    };
    let mut f = fixture(setup, 1.0);
    f.down(200.0, 125.0, 0);
    f.mv(200.0, 140.0, 10);
    f.up(200.0, 140.0, 20);
    assert_eq!(f.take(), ["row pan Start 0 15", "row pan End 0 15"]);

    // Off the row, only the list is on the path.
    f.down(200.0, 400.0, 100);
    f.mv(200.0, 415.0, 110);
    f.up(200.0, 415.0, 120);
    assert_eq!(f.take(), ["list pan Start 0 15", "list pan End 0 15"]);

    // A `Both` pan inside a vertical one wins too.
    let setup = Setup {
        row_pan: Some(Axis::Both),
        ..scroll_list()
    };
    let mut f = fixture(setup, 1.0);
    f.down(200.0, 125.0, 0);
    f.mv(200.0, 140.0, 10);
    assert_eq!(f.take(), ["row pan Start 0 15"]);
}

#[test]
fn second_pointer_during_a_pan_is_ignored() {
    let mut f = fixture(scroll_list(), 1.0);
    f.down(200.0, 125.0, 0);
    f.mv(200.0, 145.0, 10);
    let second = |phase, y: f32, ms: i64| PointerEvent::touch(phase, 1, 300.0, y, ms * MS);
    f.app.pointer(second(PointerPhase::Down, 500.0, 15));
    f.app.pointer(second(PointerPhase::Move, 700.0, 18));
    f.app.pointer(second(PointerPhase::Up, 700.0, 19));
    f.mv(200.0, 155.0, 20);
    f.up(200.0, 155.0, 30);
    assert_eq!(
        f.take(),
        [
            "list pan Start 0 20",
            "list pan Update 0 30",
            "list pan End 0 30"
        ]
    );
}

#[test]
fn pan_element_removed_mid_pan_ends_quietly() {
    let mut f = fixture(scroll_list(), 1.0);
    f.down(200.0, 125.0, 0);
    f.mv(200.0, 145.0, 10);
    assert!(
        f.app.frame(16 * MS).is_some(),
        "a pan in progress wants frames"
    );
    let content = f.content;
    f.app.update(|| content.dispose());
    f.app.frame(32 * MS);
    assert!(!f.mv(200.0, 175.0, 40), "nothing is left to drive");
    f.up(200.0, 175.0, 50);
    assert_eq!(f.take(), ["list pan Start 0 20"]);
    assert!(f.app.frame(100 * MS).is_none());
}

#[test]
fn handlers_may_change_the_tree_mid_gesture() {
    // A pan handler that writes a signal the row's layout reads: the frame after it relayouts,
    // and the gesture carries on with the same elements.
    let log: Log = Rc::default();
    let l = log.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let offset = signal(0.0_f32);
            let root = cx.element();
            cx.bind_layout(root, || placed(0.0, 0.0, 400.0, 800.0));
            cx.set_scrollable(root, true);
            let mut log = log_pan(&l, "root");
            cx.on_pan(root, Axis::Vertical, move |e| {
                offset.set(e.dy);
                log(e);
            });
            let row = cx.element();
            cx.bind_layout(row, move || placed(0.0, 100.0 + offset.get(), 400.0, 50.0));
            cx.bind_visual(row, filled);
            let rl = l.clone();
            cx.on_tap(row, move || rl.borrow_mut().push("row tap".to_owned()));
            cx.set_children(root, &[row]);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0);
    let ev = |phase, y: f32, ms: i64| PointerEvent::touch(phase, 0, 200.0, y, ms * MS);
    app.pointer(ev(PointerPhase::Down, 125.0, 0));
    app.pointer(ev(PointerPhase::Move, 145.0, 10));
    assert_eq!(app.frame(16 * MS).map(|_| ()), Some(()));
    app.pointer(ev(PointerPhase::Move, 165.0, 20));
    app.pointer(ev(PointerPhase::Up, 165.0, 30));
    assert_eq!(
        *log.borrow(),
        [
            "root pan Start 0 20",
            "root pan Update 0 40",
            "root pan End 0 40"
        ]
    );
}

#[test]
fn release_velocity_ignores_the_up_position() {
    // 1000 dp/s down, a Move every 10 ms; the Up comes 8 ms after the last Move, where it was.
    let mut f = fixture(scroll_list(), 1.0);
    f.down(200.0, 200.0, 0);
    for i in 1..=10 {
        f.mv(200.0, 200.0 + 10.0 * i as f32, 10 * i64::from(i));
    }
    f.up(200.0, 300.0, 108);
    let end = *f.list_pans.borrow().last().expect("ended");
    assert_eq!(end.phase, PanPhase::End);
    assert!((end.vy - 1000.0).abs() < 10.0, "{end:?}");
    assert_eq!(end.dy, 100.0);

    // Held still for 50 ms before lifting: the pointer stopped, so no fling.
    f.down(200.0, 200.0, 1_000);
    for i in 1..=10 {
        f.mv(200.0, 200.0 + 10.0 * i as f32, 1_000 + 10 * i64::from(i));
    }
    f.up(200.0, 300.0, 1_150);
    let end = *f.list_pans.borrow().last().expect("ended");
    assert_eq!((end.phase, end.vx, end.vy), (PanPhase::End, 0.0, 0.0));

    // 40 ms is not yet stopped.
    f.down(200.0, 200.0, 2_000);
    for i in 1..=10 {
        f.mv(200.0, 200.0 + 10.0 * i as f32, 2_000 + 10 * i64::from(i));
    }
    f.up(200.0, 300.0, 2_140);
    let end = *f.list_pans.borrow().last().expect("ended");
    assert!((end.vy - 1000.0).abs() < 10.0, "{end:?}");
}

#[test]
fn movement_after_a_long_press_never_pans() {
    let setup = Setup {
        row_long_press: true,
        ..scroll_list()
    };
    let mut f = fixture(setup, 1.0);
    f.down(200.0, 125.0, 0);
    f.frame(100);
    f.frame(500);
    f.mv(200.0, 175.0, 550);
    f.mv(260.0, 300.0, 600);
    f.up(260.0, 300.0, 650);
    assert_eq!(
        f.take(),
        ["row press true", "row press false", "row long press"],
        "no pan Start after the long press won"
    );
}

#[test]
fn long_press_drag_follows_the_pointer() {
    // Inside a vertical scroll list, at 2 px/dp: the row is at y = 100 dp.
    let setup = Setup {
        row_long_press: true,
        row_long_press_drag: true,
        ..scroll_list()
    };
    let mut f = fixture(setup, 2.0);
    f.down(200.0, 125.0, 0);
    f.mv(203.0, 125.0, 100);
    f.frame(100);
    f.frame(500);
    assert_eq!(
        f.take(),
        ["row press true", "row press false", "row long press"],
        "a move within the slop before the long press is not a drag"
    );
    f.mv(200.0, 175.0, 550);
    f.mv(260.0, 300.0, 600);
    f.up(262.0, 302.0, 650);
    assert_eq!(
        f.take(),
        [
            "row drag Update 0 50 at 200 75",
            "row drag Update 60 175 at 260 200",
            "row drag End 62 177 at 262 202",
        ],
        "moves follow the long press, and the list never pans"
    );
    assert!(f.list_pans.borrow().is_empty());

    // A cancel ends the drag.
    f.down(200.0, 125.0, 1_000);
    f.frame(1_500);
    f.mv(200.0, 140.0, 1_550);
    f.app.pointer(PointerEvent::cancel(1_600 * MS));
    assert_eq!(
        f.take(),
        [
            "row press true",
            "row press false",
            "row long press",
            "row drag Update 0 15 at 200 40",
            "row drag Cancel 0 15 at 200 40",
        ]
    );

    // The row removed mid-drag: the drag ends quietly.
    f.down(200.0, 125.0, 2_000);
    f.frame(2_500);
    f.take();
    let content = f.content;
    f.app.update(|| content.dispose());
    f.frame(2_516);
    f.mv(200.0, 180.0, 2_550);
    f.up(200.0, 180.0, 2_600);
    assert!(f.entries().is_empty(), "{:?}", f.entries());
}

#[test]
fn slow_drag_past_the_slop_just_before_500_ms_pans() {
    let setup = Setup {
        row_long_press: true,
        list_pan: Some(Axis::Vertical),
        ..Setup::default()
    };
    let mut f = fixture(setup, 1.0);
    f.down(200.0, 125.0, 0);
    for (y, ms) in [(127.0, 100), (130.0, 300), (132.0, 450)] {
        f.mv(200.0, y, ms);
        f.frame(ms + 10);
    }
    f.mv(200.0, 134.0, 499);
    assert_eq!(
        f.app.next_deadline_ns(),
        None,
        "the long press is called off"
    );
    f.frame(500);
    f.frame(700);
    f.up(200.0, 140.0, 800);
    assert_eq!(
        f.take(),
        [
            "row press true",
            "row press false",
            "list pan Start 0 9",
            "list pan End 0 15"
        ]
    );
}

#[test]
fn exact_diagonal_waits_until_one_axis_dominates() {
    let setup = Setup {
        row_pan: Some(Axis::Horizontal),
        ..scroll_list()
    };
    let mut f = fixture(setup, 1.0);
    f.down(200.0, 125.0, 0);
    f.frame(100);
    assert_eq!(f.take(), ["row press true"]);
    // 45°: past the slop on both axes, but neither dominates.
    f.mv(212.0, 137.0, 110);
    f.mv(230.0, 155.0, 120);
    assert_eq!(
        f.take(),
        ["row press false"],
        "the press is rejected and nothing claims"
    );
    assert!(f.list_pans.borrow().is_empty());
    // Then sideways wins.
    f.mv(250.0, 160.0, 130);
    f.up(250.0, 160.0, 140);
    assert_eq!(f.take(), ["row pan Start 50 35", "row pan End 50 35"]);
}

#[test]
fn panicking_press_release_still_starts_the_pan() {
    let log: Log = Rc::default();
    let l = log.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_layout(root, || placed(0.0, 0.0, 400.0, 800.0));
            cx.on_pan(root, Axis::Vertical, log_pan(&l, "root"));
            let row = cx.element();
            cx.bind_layout(row, || placed(0.0, 100.0, 400.0, 50.0));
            cx.bind_visual(row, filled);
            cx.on_press_change(row, |down| assert!(down, "the release handler fails"));
            cx.set_children(root, &[row]);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0);
    let ev = |phase, y: f32, ms: i64| PointerEvent::touch(phase, 0, 200.0, y, ms * MS);
    app.pointer(ev(PointerPhase::Down, 125.0, 0));
    let claim = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        app.pointer(ev(PointerPhase::Move, 145.0, 10));
    }));
    assert!(claim.is_err(), "the press handler's panic propagates");
    app.pointer(ev(PointerPhase::Move, 165.0, 20));
    app.pointer(ev(PointerPhase::Up, 165.0, 30));
    assert_eq!(
        *log.borrow(),
        [
            "root pan Start 0 20",
            "root pan Update 0 40",
            "root pan End 0 40"
        ]
    );
}

#[test]
fn pan_event_carries_local_position() {
    // A list at (20, 30) dp whose children are translated by (0, -shift), with a row laid out
    // at (0, 100) in it: at shift 40 the row is drawn at (20, 90).
    let pans: Rc<RefCell<Vec<PanEvent>>> = Rc::default();
    let shift = Rc::new(RefCell::new(None));
    let (p, sh) = (pans.clone(), shift.clone());
    let mut app = App::new(painter(), move || {
        let s = signal(40.0_f32);
        *sh.borrow_mut() = Some(s);
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let list = cx.element();
            cx.bind_layout(list, || placed(20.0, 30.0, 300.0, 600.0));
            cx.bind_transform(list, move || crate::Transform::translate(0.0, -s.get()));
            let row = cx.element();
            cx.bind_layout(row, || placed(0.0, 100.0, 300.0, 50.0));
            cx.bind_visual(row, filled);
            cx.on_pan(row, Axis::Horizontal, move |e| p.borrow_mut().push(e));
            cx.set_children(list, &[row]);
            cx.set_children(root, &[list]);
            root
        }
    });
    let shift = shift.borrow_mut().take().expect("built");
    app.set_viewport(800, 1600, 2.0);
    app.frame(0);
    let at =
        |phase, x: f32, y: f32, ms: i64| PointerEvent::touch(phase, 0, x * 2.0, y * 2.0, ms * MS);
    app.pointer(at(PointerPhase::Down, 60.0, 110.0, 0));
    app.pointer(at(PointerPhase::Move, 75.0, 112.0, 10));
    app.pointer(at(PointerPhase::Move, 90.0, 115.0, 20));
    // The row moves up 20 dp under the finger: positions follow where it is drawn now.
    app.update(|| shift.set(60.0));
    app.frame(25 * MS);
    app.pointer(at(PointerPhase::Move, 92.0, 115.0, 30));
    app.pointer(at(PointerPhase::Up, 95.0, 116.0, 40));
    let got: Vec<_> = pans
        .borrow()
        .iter()
        .map(|e| (e.phase, e.x, e.y, e.dx))
        .collect();
    assert_eq!(
        got,
        [
            (PanPhase::Start, 55.0, 22.0, 15.0),
            (PanPhase::Update, 70.0, 25.0, 30.0),
            (PanPhase::Update, 72.0, 45.0, 32.0),
            (PanPhase::End, 75.0, 46.0, 35.0),
        ]
    );
}

#[test]
fn double_tap_fires_within_time_and_slop() {
    // `e` (0..200 dp wide) has every tap handler; `f` (200..400) only `on_tap`. At 2 px/dp.
    let log: Log = Rc::default();
    let l = log.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let e = cx.element();
            cx.bind_layout(e, || placed(0.0, 0.0, 200.0, 800.0));
            cx.bind_visual(e, filled);
            let el = l.clone();
            cx.on_press_change(e, move |down| el.borrow_mut().push(format!("press {down}")));
            let el = l.clone();
            cx.on_tap(e, move || el.borrow_mut().push("tap".to_owned()));
            let el = l.clone();
            cx.on_tap_at(e, move |x, y| {
                el.borrow_mut().push(format!("tap at {x} {y}"))
            });
            let el = l.clone();
            cx.on_double_tap_at(e, move |x, y| {
                el.borrow_mut().push(format!("double at {x} {y}"))
            });
            let f = cx.element();
            cx.bind_layout(f, || placed(200.0, 0.0, 200.0, 800.0));
            cx.bind_visual(f, filled);
            let fl = l.clone();
            cx.on_tap(f, move || fl.borrow_mut().push("f tap".to_owned()));
            cx.set_children(root, &[e, f]);
            root
        }
    });
    app.set_viewport(800, 1600, 2.0);
    app.frame(0);
    let at =
        |phase, x: f32, y: f32, ms: i64| PointerEvent::touch(phase, 0, x * 2.0, y * 2.0, ms * MS);
    let mut tap = |x: f32, y: f32, ms: i64| {
        app.pointer(at(PointerPhase::Down, x, y, ms));
        app.pointer(at(PointerPhase::Up, x, y, ms + 10));
    };
    let take = || std::mem::take(&mut *log.borrow_mut());
    let single = |x: i32, y: i32| {
        [
            "press true".to_owned(),
            "press false".to_owned(),
            "tap".to_owned(),
            format!("tap at {x} {y}"),
        ]
    };

    // The second Down 300 ms after the first Up and 99 dp away: a double tap at the second
    // tap's position, instead of its tap. The press still shows.
    tap(100.0, 100.0, 0);
    assert_eq!(take(), single(100, 100));
    tap(100.0, 199.0, 310);
    assert_eq!(take(), ["press true", "press false", "double at 100 199"]);
    // A third tap starts a new pair.
    tap(100.0, 199.0, 400);
    assert_eq!(take(), single(100, 199));

    // Exactly 100 dp apart: two taps, as Android's `distance² < slop²` has it.
    tap(150.0, 100.0, 500);
    tap(150.0, 200.0, 600);
    assert_eq!(take(), [single(150, 100), single(150, 200)].concat());

    // 301 ms: two taps; the second one can still begin a pair.
    tap(100.0, 100.0, 1_000);
    tap(100.0, 100.0, 1_311);
    assert_eq!(take(), [single(100, 100), single(100, 100)].concat());
    tap(100.0, 100.0, 1_400);
    assert_eq!(take(), ["press true", "press false", "double at 100 100"]);

    // 101 dp apart: two taps.
    tap(50.0, 100.0, 2_000);
    tap(50.0, 201.0, 2_100);
    assert_eq!(take(), [single(50, 100), single(50, 201)].concat());

    // A drag between the taps breaks the pair.
    tap(100.0, 100.0, 3_000);
    app.pointer(at(PointerPhase::Down, 100.0, 100.0, 3_050));
    app.pointer(at(PointerPhase::Move, 100.0, 150.0, 3_060));
    app.pointer(at(PointerPhase::Up, 100.0, 150.0, 3_070));
    let mut tap = |x: f32, y: f32, ms: i64| {
        app.pointer(at(PointerPhase::Down, x, y, ms));
        app.pointer(at(PointerPhase::Up, x, y, ms + 10));
    };
    tap(100.0, 100.0, 3_100);
    assert_eq!(
        take(),
        [
            single(100, 100).to_vec(),
            vec!["press true".to_owned(), "press false".to_owned()],
            single(100, 100).to_vec()
        ]
        .concat()
    );

    // A second tap on another element is its own tap; without a double-tap handler, taps stay
    // taps.
    tap(190.0, 100.0, 4_000);
    tap(210.0, 100.0, 4_100);
    tap(210.0, 100.0, 4_200);
    assert_eq!(
        take(),
        [
            single(190, 100).to_vec(),
            vec!["f tap".to_owned(), "f tap".to_owned()]
        ]
        .concat()
    );
    assert_eq!(app.next_deadline_ns(), None, "no timer is ever started");
}

#[test]
fn cancel_ends_only_its_own_pointer_but_an_app_cancel_ends_all() {
    let mut f = fixture(scroll_list(), 1.0);
    let cancel = |id, ms: i64| PointerEvent::touch(PointerPhase::Cancel, id, 0.0, 0.0, ms * MS);
    f.down(200.0, 125.0, 0);
    f.mv(200.0, 145.0, 10);
    // A second finger's cancel is not the first finger's.
    f.app.pointer(cancel(1, 15));
    f.mv(200.0, 155.0, 20);
    assert_eq!(f.take(), ["list pan Start 0 20", "list pan Update 0 30"]);
    // The first finger's own cancel ends its pan.
    f.app.pointer(cancel(0, 25));
    f.mv(200.0, 165.0, 30);
    assert_eq!(f.take(), ["list pan Cancel 0 30"]);

    // The app-level cancel ends the gesture whatever its pointer id.
    let touch = |phase, y: f32, ms: i64| PointerEvent::touch(phase, 3, 200.0, y, ms * MS);
    f.app.pointer(touch(PointerPhase::Down, 125.0, 100));
    f.app.pointer(touch(PointerPhase::Move, 145.0, 110));
    f.app.pointer(PointerEvent::cancel(120 * MS));
    f.app.pointer(touch(PointerPhase::Move, 175.0, 130));
    f.app.pointer(touch(PointerPhase::Up, 175.0, 140));
    assert_eq!(f.take(), ["list pan Start 0 20", "list pan Cancel 0 20"]);
}

/// Whether a frame drawn at `ms` asks for the next one.
fn wants_next(f: &mut Fixture, ms: i64) -> bool {
    f.app.frame(ms * MS).is_some_and(|d| d.wants_next)
}

#[test]
fn a_resting_finger_wants_no_frames() {
    // A long press that goes on as a drag, then the finger rests.
    let setup = Setup {
        row_long_press: true,
        row_long_press_drag: true,
        ..scroll_list()
    };
    let mut f = fixture(setup, 1.0);
    assert!(
        !f.down(200.0, 125.0, 0),
        "the delayed press wants no frames: its timer wakes the host"
    );
    assert!(
        f.app.frame(16 * MS).is_none(),
        "still delayed, nothing to draw"
    );
    f.frame(100);
    f.frame(500);
    assert_eq!(
        f.take(),
        ["row press true", "row press false", "row long press"]
    );
    assert!(!wants_next(&mut f, 516), "the finger rests: no frames");
    assert!(f.mv(200.0, 135.0, 520), "a move wants a frame");
    assert!(!wants_next(&mut f, 532), "drawn; the finger rests again");
    // A Move to where the finger already is (a sample with no motion) wants none either.
    assert!(!f.mv(200.0, 135.0, 540), "it did not move");
    assert!(f.app.frame(548 * MS).is_none());
    f.up(200.0, 135.0, 560);

    // A pan whose finger stopped.
    let mut f = fixture(scroll_list(), 1.0);
    f.down(200.0, 125.0, 0);
    assert!(f.mv(200.0, 145.0, 10), "the pan claims");
    assert!(!wants_next(&mut f, 16));
    assert!(f.app.frame(32 * MS).is_none(), "nothing moved since");
    assert!(f.mv(200.0, 150.0, 40));
    assert!(f.app.frame(48 * MS).is_some());
}

#[test]
fn pan_moves_never_scan_the_painted_boxes() {
    let mut f = fixture(scroll_list(), 1.0);
    f.down(200.0, 125.0, 0);
    let scans = f.app.placement_scans();
    for i in 1..=100 {
        f.mv(200.0, 125.0 + i as f32, i);
    }
    assert_eq!(f.take().len(), 92, "the pan's Start and its Updates");
    assert_eq!(
        f.app.placement_scans(),
        scans,
        "each Move looks its element up, without a scan"
    );
}

/// `Arena::handle` appends to a list the app hands in empty; a list with actions left in it
/// would run them again, and a debug build refuses it.
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "the arena's action list comes in empty")]
fn the_arena_refuses_an_action_list_that_is_not_empty() {
    let mut out = vec![super::Action::CancelTimers];
    let e = PointerEvent::touch(PointerPhase::Move, 0, 1.0, 1.0, 0);
    super::Arena::default().handle(e, 1.0, 8.0, &mut out, |_, _| {
        super::recognizers::Participants::default()
    });
}
