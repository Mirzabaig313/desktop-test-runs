//! A blinking caret is a quad in both halves of the blink, so a repainted frame of either half
//! allocates nothing.

use super::frames::STEADY_FRAMES;
use super::*;
use crate::test_support::heap;
use framebind_core::{EditColors, TextStyle};
use framebind_render::color::Rgba;

const INK: Rgba = Rgba(20, 20, 20, 255);
const CARET: Rgba = Rgba(0, 90, 200, 255);

type Blink = Rc<Cell<Option<Signal<bool>>>>;

/// An editor whose caret is drawn in `CARET` while the signal handed out through `made` is true,
/// and transparent while it is false.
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

/// Heap operations of one write of the colour's signal.
const SWITCH_WRITE_OPS: u64 = 0;

/// Draws repainted frame `n`. Returns its heap operations, whether it wrote the statistics line,
/// and what it drew.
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
    let (mut host, probe, log) = recycling_with(blinking_config(Rc::clone(&made)));
    let on = made.get().expect("the editor was built");
    let mut n = 0;
    while n < WARM_UP_FRAMES {
        repainted(&mut host, &probe, &log, n);
        n += 1;
    }
    let mut seen = Vec::new();
    // The first write of the signal grows its subscriber list.
    for half in [false, true] {
        host.core.app.update(move || on.set(half));
        repainted(&mut host, &probe, &log, n);
        n += 1;
    }
    for half in [false, true, false, true] {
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
