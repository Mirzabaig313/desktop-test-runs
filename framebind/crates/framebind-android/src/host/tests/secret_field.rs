//! The heap cost of a field at rest, revealed secret or plain: a caret move costs a fixed number
//! of UI-thread heap operations, a forced repaint after it none, and nothing asks for a frame at
//! rest. Once a field's text is a secret, the kind's effect, which runs again on every change of
//! the buffer, drops nothing more; a field that dropped its layouts on every run would lay its
//! text out again on every caret move, and the caret's count would show it.

use super::frames::STEADY_FRAMES;
use super::*;
use crate::test_support::heap;
use framebind_core::{EditColors, TextInputConfig, TextStyle};
use framebind_render::color::Rgba;

const INK: Rgba = Rgba(20, 20, 20, 255);

/// The UI thread's heap operations of a caret moved inside a field and the frame that shows it:
/// the buffer's update and the effects it wakes (the editor's marks, the input's state), with
/// nothing laid out again. Measured and pinned, so a relayout on a caret move changes it (20
/// before effect reruns kept their lists' room, 2026-12-17).
const CARET_MOVE_OPS: u64 = 2;

/// The UI thread's heap operations of the first frame after the caret move: its paint finds the
/// caret's geometry changed, writes it to the editor's geometry signal and flushes. Once, not
/// per frame; measured and pinned.
const GEOMETRY_WRITE_OPS: u64 = 1;

/// One field over a buffer holding "hunter2", not focused (so no caret blinks), its buffer
/// handed out through `made`: a revealed secret field over a secret buffer, or a plain one.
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
                TextInputConfig {
                    editable,
                    buffer,
                    input_config: Box::new(move || {
                        InputConfig::new(kind, EnterAction::Done, false, Capitalize::None)
                    }),
                    on_action: None,
                    on_menu: None,
                },
            );
            text
        }
    })
}

/// Draws frame `n` (invalidated first), returning its UI-thread heap operations and whether it
/// wrote the statistics line.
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

/// A field (see [`field_config`]) warmed up, its caret moved, then [`STEADY_FRAMES`] forced
/// repaints. Checks the caret's UI-thread heap operations against [`CARET_MOVE_OPS`], the
/// first frame after it against [`GEOMETRY_WRITE_OPS`], and the repaints' against 0 (leaving
/// out frames that wrote the statistics line); returns the host and the next frame number.
fn caret_then_repaints(secret: bool) -> (Host, i64) {
    let made = Rc::new(Cell::new(None));
    let (mut host, log_lines) = host_with(field_config(secret, Rc::clone(&made)));
    assert!(host.config(DENSITY, 1.0, 0, false));
    let (mut fake, probe) = FakeBackend::new();
    fake.recycles = true;
    host.attach(Box::new(fake), SIZE);
    let buffer = made.get().expect("the field was built");
    // The statistics window fills, the layouts, textures and kept lists are made.
    let warm_up = framebind_host::statistics::WINDOW as i64 + 3;
    for n in 0..warm_up {
        counted_frame(&mut host, &probe, &log_lines, n, |_| {});
    }
    let mut n = warm_up;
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
