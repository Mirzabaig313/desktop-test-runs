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
    // Kept for the frame at FRAME_NS; the frame that runs is a deadline frame of another time.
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
    // The same frame time again (a second frame of the same vsync) finds it taken.
    let (_, again) = draw(&mut host, &probe, 1);
    assert_eq!(again.desired_present_ns, None);
}

/// Rule 11: keeping a time and handing it to the frame adds no heap operation on the UI
/// thread to a steady frame (the app of `a_steady_canvas_touches_the_heap_on_neither_thread`,
/// repainted in every frame).
#[test]
fn steady_frames_with_kept_times_stay_off_the_heap() {
    use super::frames::{Drive, STEADY_FRAMES, canvas_config};
    let _serial = heap::exclusive();
    heap::mark(heap::Role::Ui);
    let (mut host, _) = host_with(canvas_config(
        false,
        Drive::Invalidate,
        Rc::new(Cell::new(0)),
    ));
    assert!(host.config(DENSITY, 1.0, 0, false));
    let (mut fake, probe) = FakeBackend::new();
    fake.recycles = true;
    host.attach(Box::new(fake), SIZE);
    host.set_frame_stats_logged(false);
    let slot = host.vsync_slot();
    // Warm up: the scenes start coming back and the statistics window fills.
    let warm_up = framebind_host::statistics::WINDOW as i64 + 3;
    for n in 0..warm_up {
        host.core.app.repaint_all();
        draw(&mut host, &probe, n);
    }
    let mut ui_ops = 0;
    for n in warm_up..warm_up + STEADY_FRAMES {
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
