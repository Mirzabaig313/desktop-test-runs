//! Once a pan has started, each further move reaches its handler without touching the heap.

use super::*;
use crate::test_support::heap;
use framebind_core::{Axis, Dimension, LayoutStyle, PanEvent, PanPhase};

/// Lets the velocity tracker's buffer reach its size.
const WARM_UP_MOVES: i64 = 30;
const MEASURED_MOVES: i64 = 20;
/// 125 moves a second, about a 120 Hz touch screen's.
const MOVE_GAP_NS: i64 = 8_000_000;
/// The finger goes down here and moves this far each time.
const DOWN_PX: (f32, f32) = (100.0, 100.0);
const STEP_PX: f32 = 3.0;

/// Counts in a `Cell`, as a signal write could touch the heap itself.
fn pan_target(updates: Rc<Cell<u32>>) -> AppConfig {
    AppConfig::new(move || {
        let updates = Rc::clone(&updates);
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let target = cx.element();
            cx.bind_layout(target, || LayoutStyle {
                width: Dimension::Dp(400.0),
                height: Dimension::Dp(400.0),
                ..LayoutStyle::default()
            });
            let updates = Rc::clone(&updates);
            cx.on_pan(target, Axis::Horizontal, move |e: PanEvent| {
                if e.phase == PanPhase::Update {
                    updates.set(updates.get() + 1);
                }
            });
            cx.set_children(root, &[target]);
            root
        }
    })
}

#[test]
fn a_pan_move_allocates_nothing() {
    let _serial = heap::exclusive();
    heap::mark(heap::Role::Ui);
    let updates = Rc::new(Cell::new(0));
    let (mut host, probe, _) = attached_with(pan_target(Rc::clone(&updates)));
    draw(&mut host, &probe, 0);
    let (x, y) = DOWN_PX;
    let mut now = FRAME_NS;
    host.touch(PointerSample::new(
        ACTION_DOWN,
        0,
        TOOL_TYPE_FINGER,
        x,
        y,
        now,
    ));
    // Past the slop: the pan claims, and every later move is an update.
    let mut at = x + 40.0;
    now += MOVE_GAP_NS;
    host.touch(PointerSample::new(
        ACTION_MOVE,
        0,
        TOOL_TYPE_FINGER,
        at,
        y,
        now,
    ));
    let mut step = |host: &mut Host| {
        at += STEP_PX;
        now += MOVE_GAP_NS;
        host.touch(PointerSample::new(
            ACTION_MOVE,
            0,
            TOOL_TYPE_FINGER,
            at,
            y,
            now,
        ));
    };
    for _ in 0..WARM_UP_MOVES {
        step(&mut host);
    }
    let before = updates.get();
    let (ui, _) = heap::measure(|| {
        for _ in 0..MEASURED_MOVES {
            step(&mut host);
        }
    });
    assert_eq!(
        updates.get() - before,
        MEASURED_MOVES as u32,
        "each move reached the pan's handler"
    );
    assert_eq!(
        ui, 0,
        "UI-thread heap operations over {MEASURED_MOVES} pan moves"
    );
}
