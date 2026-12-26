//! The heap cost of a blinking caret: a caret quad is pushed in both halves of the blink, so a
//! repainted frame of either half makes no UI-thread heap operation and draws the quad in the
//! same place.

use super::frames::STEADY_FRAMES;
use super::*;
use crate::test_support::heap;
use framebind_core::{EditColors, TextStyle};
use framebind_render::color::Rgba;

const INK: Rgba = Rgba(20, 20, 20, 255);
const CARET: Rgba = Rgba(0, 90, 200, 255);

/// The signals the test drives: whether the caret is in its on half.
type Blink = Rc<Cell<Option<Signal<bool>>>>;

/// One editor over "hello" whose caret is shown always and drawn in `CARET` while the signal
/// handed out through `made` is true, and transparent while it is false.
fn blinking_config(made: Blink) -> AppConfig {
    AppConfig::new(move || {
        move |cx: &mut BuildCx| -> ElementId {
            let buffer = signal(EditBuffer::new("hello"));
            let on = signal(true);
            made.set(Some(on));
            let text = cx.text(String::new, || (TextStyle::new(16.0), INK));
            let colors = move || {
                let alpha = if on.get() { CARET.3 } else { 0 };
                EditColors::new(Rgba(CARET.0, CARET.1, CARET.2, alpha), INK, INK)
            };
            cx.editable(text, buffer, || false, || true, colors);
            text
        }
    })
}

/// The UI thread's heap operations of one write of the colour's signal: the write boxes its new
/// value (and frees the old one), and the editor's marks effect runs again, off the heap. It
/// belongs to the signal machinery, as `CARET_MOVE_OPS` of a caret move does; the paint of
/// either half adds none. Measured and pinned (10 before effect reruns kept their lists' room,
/// 2026-12-17).
const SWITCH_WRITE_OPS: u64 = 0;

/// Draws a repainted frame `n`, returning its UI-thread heap operations, whether it wrote the
/// statistics line, and what it drew.
fn repainted(
    host: &mut Host,
    probe: &Probe,
    log: &Mutex<Vec<String>>,
    n: i64,
) -> (u64, bool, Drawn) {
    let logged = || log.lock().expect("log lock").len();
    let before = logged();
    let (ops, _) = heap::measure(|| {
        host.core.app.repaint_all();
        host.frame(n * FRAME_NS);
    });
    let drawn = probe.drawn.recv_timeout(WAIT).expect("frame drawn");
    (ops, logged() != before, drawn)
}

#[test]
fn a_blinking_caret_allocates_nothing_in_either_half() {
    let _serial = heap::exclusive();
    heap::mark(heap::Role::Ui);
    let made = Rc::new(Cell::new(None));
    let (mut host, log) = host_with(blinking_config(Rc::clone(&made)));
    assert!(host.config(DENSITY, 1.0, 0, false));
    let (mut fake, probe) = FakeBackend::new();
    fake.recycles = true;
    host.attach(Box::new(fake), SIZE);
    let on = made.get().expect("the editor was built");
    // The statistics window fills, the layouts, textures and kept lists are made.
    let warm_up = framebind_host::statistics::WINDOW as i64 + 3;
    let mut n = 0;
    while n < warm_up {
        repainted(&mut host, &probe, &log, n);
        n += 1;
    }
    let mut seen = Vec::new();
    // The first write of the signal grows its subscriber list once: one switch each way is part
    // of the warm-up. The editor starts in the on half.
    for half in [false, true] {
        host.core.app.update(move || on.set(half));
        repainted(&mut host, &probe, &log, n);
        n += 1;
    }
    for half in [false, true, false, true] {
        // The write of the colour's signal, which wakes the editor's effects, then the frame
        // that shows it (nothing made), then the steady frames.
        let (write_ops, _) = heap::measure(|| host.core.app.update(move || on.set(half)));
        assert_eq!(
            write_ops, SWITCH_WRITE_OPS,
            "UI-thread heap operations, the colour's write (on: {half})"
        );
        let (frame_ops, wrote_log, drawn) = repainted(&mut host, &probe, &log, n);
        n += 1;
        if !wrote_log {
            assert_eq!(
                frame_ops, 0,
                "UI-thread heap operations, the switch frame (on: {half})"
            );
        }
        assert_eq!(drawn.quads.len(), 1, "the caret is pushed (on: {half})");
        let alpha = if half { 1.0 } else { 0.0 };
        assert_eq!(drawn.quads[0].1[3], alpha, "the caret's alpha (on: {half})");
        seen.push(drawn.quads[0].0);
        let (mut ops_total, mut counted) = (0, 0);
        for _ in 0..STEADY_FRAMES {
            let (ops, wrote_log, drawn) = repainted(&mut host, &probe, &log, n);
            n += 1;
            assert_eq!(drawn.quads.len(), 1, "one caret quad (on: {half})");
            assert!(!drawn.grew, "a recycled scene (on: {half})");
            if !wrote_log {
                ops_total += ops;
                counted += 1;
            }
        }
        assert!(counted >= STEADY_FRAMES - 3, "{counted} frames counted");
        assert_eq!(
            ops_total, 0,
            "UI-thread heap operations, {counted} repaints (on: {half})"
        );
    }
    assert!(
        seen.windows(2).all(|w| w[0] == w[1]),
        "the caret stays in one place: {seen:?}"
    );
}
