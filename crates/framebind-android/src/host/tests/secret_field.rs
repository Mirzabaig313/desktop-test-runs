//! The heap cost of a field at rest, secret or plain. A field that dropped its layouts on every
//! change of the buffer would show in the count of a caret move.

use super::frames::STEADY_FRAMES;
use super::*;
use crate::test_support::heap;
use framebind_core::{EditColors, TextInputConfig, TextStyle};
use framebind_render::color::Rgba;

const INK: Rgba = Rgba(20, 20, 20, 255);

/// Heap operations of a caret move and its frame, with nothing laid out again.
const CARET_MOVE_OPS: u64 = 2;

/// Heap operations of the first frame after it, whose paint writes the editor's geometry signal.
const GEOMETRY_WRITE_OPS: u64 = 1;

/// A field over "hunter2", not focused, so no caret blinks.
fn field_config(secret: bool, made: Rc<Cell<Option<Signal<EditBuffer>>>>) -> AppConfig {
    AppConfig::new(move || {
        move |cx: &mut BuildCx| -> ElementId {
            let mut text = if secret {
                EditBuffer::new_secret()
            } else {
                EditBuffer::new("")
            };
            text.insert("hunter2");
            let buffer = signal(text);
            made.set(Some(buffer));
            let text = cx.text(String::new, || (TextStyle::new(16.0), INK));
            let colors = || EditColors::new(INK, INK, INK);
            let editable = cx.editable(text, buffer, || false, || true, colors);
            let kind = if secret {
                InputKind::Secret { revealed: true }
            } else {
                InputKind::Text
            };
            cx.text_input(
                text,
                TextInputConfig::new(editable, buffer, move || {
                    InputConfig::new(kind, EnterAction::Done, false, Capitalize::None)
                }),
            );
            text
        }
    })
}

/// Draws frame `n` repainted. Returns its heap operations and whether it wrote the statistics line.
fn counted_frame(
    host: &mut Host,
    probe: &Probe,
    log: &Mutex<Vec<String>>,
    n: i64,
    change: impl FnOnce(&mut Host),
) -> (u64, bool) {
    let logged = || log.lock().expect("log lock").len();
    let before = logged();
    let (ops, _) = heap::measure(|| {
        change(host);
        host.core.app.repaint_all();
        host.frame(n * FRAME_NS);
    });
    probe.drawn.recv_timeout(WAIT).expect("frame drawn");
    (ops, logged() != before)
}

/// Moves the caret, then repaints [`STEADY_FRAMES`] times, and checks each part's heap operations.
/// Returns the host and the next frame number.
fn caret_then_repaints(secret: bool) -> (Host, i64) {
    let made = Rc::new(Cell::new(None));
    let (mut host, probe, log_lines) = recycling_with(field_config(secret, Rc::clone(&made)));
    let buffer = made.get().expect("the field was built");
    for n in 0..WARM_UP_FRAMES {
        counted_frame(&mut host, &probe, &log_lines, n, |_| {});
    }
    let mut n = WARM_UP_FRAMES;
    let (caret, wrote_log) = counted_frame(&mut host, &probe, &log_lines, n, |host| {
        host.core.app.update(|| buffer.update(|b| b.select(2, 2)));
    });
    assert!(!wrote_log, "the caret's frame wrote no statistics line");
    assert_eq!(
        caret, CARET_MOVE_OPS,
        "UI-thread heap operations, a caret move (secret: {secret})"
    );
    n += 1;
    let (write, wrote_log) = counted_frame(&mut host, &probe, &log_lines, n, |_| {});
    assert!(!wrote_log, "the geometry's frame wrote no statistics line");
    assert_eq!(
        write, GEOMETRY_WRITE_OPS,
        "UI-thread heap operations, the moved caret's geometry (secret: {secret})"
    );
    n += 1;
    let (mut repaints, mut counted) = (0, 0);
    for _ in 0..STEADY_FRAMES {
        let (ops, wrote_log) = counted_frame(&mut host, &probe, &log_lines, n, |_| {});
        if !wrote_log {
            repaints += ops;
            counted += 1;
        }
        n += 1;
    }
    assert!(counted >= STEADY_FRAMES - 3, "{counted} frames counted");
    assert_eq!(
        repaints, 0,
        "UI-thread heap operations, {counted} repaints at rest (secret: {secret})"
    );
    (host, n)
}

#[test]
fn a_revealed_secret_field_moves_its_caret_and_rests_off_the_heap() {
    let _serial = heap::exclusive();
    heap::mark(heap::Role::Ui);
    let (mut host, n) = caret_then_repaints(true);
    assert!(!host.frame(n * FRAME_NS), "no frame at rest");
}

#[test]
fn a_plain_field_moves_its_caret_and_rests_off_the_heap() {
    let _serial = heap::exclusive();
    heap::mark(heap::Role::Ui);
    let (mut host, n) = caret_then_repaints(false);
    assert!(!host.frame(n * FRAME_NS), "no frame at rest");
}
