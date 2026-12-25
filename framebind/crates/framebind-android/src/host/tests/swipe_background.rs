//! The heap cost of a swipe row's background (`SwipeRow::background`, D-VIEW-10): its canvas
//! repaints off the heap at rest and while the content is held off its place, and the row rests
//! without frames once it is back.

use super::frames::STEADY_FRAMES;
use super::*;
use crate::test_support::heap;
use framebind_core::{Dimension, LayoutStyle, Visual};
use framebind_widgets::{ColorRole, SwipeEdge, swipe_row};

/// A screen in the theme's background with one swipe row of 100 dp at its top, backed in
/// Danger on both edges.
fn backed_row() -> AppConfig {
    AppConfig::new(|| {
        |cx: &mut BuildCx| -> ElementId {
            // The page's colour, so the row's (Surface) is not the clear colour.
            let root = cx.element();
            cx.bind_visual(root, || {
                Visual::default().background(default_theme(false).colors.background)
            });
            let content = |cx: &mut BuildCx| {
                let r = cx.element();
                cx.bind_layout(r, || LayoutStyle {
                    height: Dimension::Dp(100.0),
                    ..LayoutStyle::default()
                });
                cx.bind_visual(r, || {
                    Visual::default().background(default_theme(false).colors.surface)
                });
                r
            };
            let row = swipe_row(content)
                .on_swipe(SwipeEdge::End, || {})
                .background(SwipeEdge::Start, ColorRole::Danger)
                .background(SwipeEdge::End, ColorRole::Danger)
                .build(cx);
            cx.set_children(root, &[row]);
            root
        }
    })
}

/// The one Danger background `d` shows, checked against the moved content's quad: from the
/// row's edge to 1 px under the content's edge, the row's height. `None` when none shows.
fn checked_strip(d: &Drawn) -> Option<[f32; 4]> {
    let colors = default_theme(false).colors;
    let red = filled(d, colors.danger);
    let content = filled(d, colors.surface);
    assert_eq!(content.len(), 1, "{content:?}");
    let c = content[0];
    if c[0] == 0.0 {
        assert!(red.is_empty(), "no background at rest: {red:?}");
        return None;
    }
    assert_eq!(red.len(), 1, "{red:?}");
    let r = red[0];
    let (left, right) = if c[0] > 0.0 {
        (0.0, c[0] + 1.0)
    } else {
        (c[0] + c[2] - 1.0, SIZE.w as f32)
    };
    let near = |a: f32, b: f32| (a - b).abs() < 1e-3;
    assert!(
        near(r[0], left) && near(r[0] + r[2], right),
        "{r:?} for {c:?}"
    );
    assert!(
        near(r[1], c[1]) && near(r[3], c[3]),
        "the row's height: {r:?} {c:?}"
    );
    Some(r)
}

/// The UI thread's heap operations over [`STEADY_FRAMES`] invalidated frames from frame
/// `first`, after a warm-up, skipping a frame in which the host wrote its statistics line.
/// Each frame shows the exact strip ([`checked_strip`]); one when `held`, none otherwise.
fn steady_heap(
    host: &mut Host,
    probe: &Probe,
    log: &Mutex<Vec<String>>,
    first: i64,
    held: bool,
) -> u64 {
    let logged = || log.lock().expect("log lock").len();
    let warm_up = framebind_host::statistics::WINDOW as i64 + 3;
    let (mut ui, mut counted) = (0, 0);
    for n in first..first + warm_up + STEADY_FRAMES {
        let before = logged();
        let (ops, _) = heap::measure(|| {
            host.core.app.repaint_all();
            host.frame(n * FRAME_NS);
        });
        let d = probe.drawn.recv_timeout(WAIT).expect("frame drawn");
        assert_eq!(checked_strip(&d).is_some(), held, "frame {n}");
        if n >= first + warm_up && logged() == before {
            ui += ops;
            counted += 1;
        }
    }
    assert!(counted >= STEADY_FRAMES - 3, "{counted} frames counted");
    ui
}

/// One window of steady frames from `n`: down at x 540 px, past the slop, held `dx` px
/// away; then let go, and frames until the row rests. Returns the held window's heap
/// operations and the next frame number.
fn held_window(
    host: &mut Host,
    probe: &Probe,
    log: &Mutex<Vec<String>>,
    n: i64,
    dx: f32,
) -> (u64, i64) {
    let y = 50.0 * DENSITY;
    let step = dx.signum() * 30.0;
    host.touch(PointerSample::new(
        ACTION_DOWN,
        0,
        TOOL_TYPE_FINGER,
        540.0,
        y,
        n * FRAME_NS,
    ));
    host.touch(PointerSample::new(
        ACTION_MOVE,
        0,
        TOOL_TYPE_FINGER,
        540.0 + step,
        y,
        (n + 1) * FRAME_NS,
    ));
    host.touch(PointerSample::new(
        ACTION_MOVE,
        0,
        TOOL_TYPE_FINGER,
        540.0 + dx,
        y,
        (n + 2) * FRAME_NS,
    ));
    let ops = steady_heap(host, probe, log, n + 3, true);
    let mut n = n + 3 + framebind_host::statistics::WINDOW as i64 + 3 + STEADY_FRAMES;
    // Let go short of the threshold: it springs back, and then nothing is asked for.
    host.touch(PointerSample::new(
        ACTION_UP,
        0,
        TOOL_TYPE_FINGER,
        540.0 + dx,
        y,
        n * FRAME_NS,
    ));
    loop {
        let submitted = host.submitted_frames();
        let wanted = host.frame(n * FRAME_NS);
        // A packet submitted while another is pending replaces it, so each spring frame's
        // record is read before the next frame: none is left in the channel for the
        // repainted frame's `draw` below to read in its place.
        if host.submitted_frames() != submitted {
            probe.drawn.recv_timeout(WAIT).expect("frame drawn");
        }
        if !wanted {
            break;
        }
        n += 1;
        assert!(n < 3_000, "the row never came to rest");
    }
    host.core.app.repaint_all();
    let (_, d) = draw(host, probe, n + 1);
    assert_eq!(checked_strip(&d), None, "no background back at rest");
    assert!(!host.frame((n + 2) * FRAME_NS), "no frame at rest");
    (ops, n + 3)
}

#[test]
fn swipe_background_allocates_nothing_and_rests_idle() {
    let _serial = heap::exclusive();
    heap::mark(heap::Role::Ui);
    let (mut host, log_lines) = host_with(backed_row());
    assert!(host.config(DENSITY, 1.0, 0, false));
    let (mut fake, probe) = FakeBackend::new();
    fake.recycles = true;
    host.attach(Box::new(fake), SIZE);
    // At rest, as every List row is: the canvas runs each paint and pushes nothing.
    let at_rest = steady_heap(&mut host, &probe, &log_lines, 0, false);
    assert_eq!(
        at_rest, 0,
        "UI-thread heap operations, a background at rest"
    );
    let n = framebind_host::statistics::WINDOW as i64 + 3 + STEADY_FRAMES;
    // Towards the end (its handler's edge), then towards the start (it only resists there).
    let (end, n) = held_window(&mut host, &probe, &log_lines, n, 200.0);
    assert_eq!(end, 0, "UI-thread heap operations, held towards the end");
    let (start, _) = held_window(&mut host, &probe, &log_lines, n, -200.0);
    assert_eq!(
        start, 0,
        "UI-thread heap operations, held towards the start"
    );
}
