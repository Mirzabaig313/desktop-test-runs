//! The vsync callback's kept present time reaches the frame it was kept for, and only that one.

use super::*;
use crate::test_support::heap;

const TIME_NS: u64 = 20_000_000;

#[test]
fn a_kept_time_goes_with_its_frame() {
    let (mut host, probe, _) = attached();
    host.vsync_slot().keep(FRAME_NS, Some(TIME_NS));
    host.frame(FRAME_NS);
    let drawn = probe.drawn.recv_timeout(WAIT).expect("frame drawn");
    assert_eq!(drawn.desired_present_ns, Some(TIME_NS));
}

#[test]
fn a_frame_with_no_kept_time_sends_none() {
    let (mut host, probe, _) = attached();
    let (_, drawn) = draw(&mut host, &probe, 1);
    assert_eq!(drawn.desired_present_ns, None);
}

#[test]
fn a_frame_of_another_time_gets_none() {
    let (mut host, probe, _) = attached();
    // A deadline frame at another time.
    host.vsync_slot().keep(FRAME_NS, Some(TIME_NS));
    let (_, drawn) = draw(&mut host, &probe, 2);
    assert_eq!(drawn.desired_present_ns, None);
}

#[test]
fn a_kept_time_is_sent_once() {
    let (mut host, probe, _) = attached();
    let _ticker = animate(&mut host);
    host.vsync_slot().keep(FRAME_NS, Some(TIME_NS));
    let (_, first) = draw(&mut host, &probe, 1);
    assert_eq!(first.desired_present_ns, Some(TIME_NS));
    // A second frame at the same time finds it taken.
    let (_, again) = draw(&mut host, &probe, 1);
    assert_eq!(again.desired_present_ns, None);
}

#[test]
fn steady_frames_with_kept_times_stay_off_the_heap() {
    use super::frames::{Drive, STEADY_FRAMES, canvas_config};
    let _serial = heap::exclusive();
    heap::mark(heap::Role::Ui);
    let (mut host, probe, _) = recycling_with(canvas_config(
        false,
        Drive::Invalidate,
        Rc::new(Cell::new(0)),
    ));
    host.set_frame_stats_logged(false);
    let slot = host.vsync_slot();
    for n in 0..WARM_UP_FRAMES {
        host.core.app.repaint_all();
        draw(&mut host, &probe, n);
    }
    let mut ui_ops = 0;
    for n in WARM_UP_FRAMES..WARM_UP_FRAMES + STEADY_FRAMES {
        let (ui, _) = heap::measure(|| {
            host.core.app.repaint_all();
            slot.keep(n * FRAME_NS, Some(TIME_NS));
            host.frame(n * FRAME_NS);
        });
        ui_ops += ui;
        let drawn = probe.drawn.recv_timeout(WAIT).expect("frame drawn");
        assert_eq!(drawn.desired_present_ns, Some(TIME_NS), "frame {n}");
    }
    assert_eq!(ui_ops, 0, "UI-thread heap operations");
}
