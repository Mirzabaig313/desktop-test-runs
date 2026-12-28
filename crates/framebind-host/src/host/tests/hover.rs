use super::*;
use framebind_core::{Cursor, Dimension, LayoutStyle, Offsets, Position, Visual};

const BOX_DP: f32 = 100.0;

const INSIDE_PX: f32 = 50.0 * DENSITY;
const OUTSIDE_PX: f32 = 200.0 * DENSITY;

type Seen = Rc<RefCell<Vec<bool>>>;

fn placed_box() -> LayoutStyle {
    LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            start: Some(0.0),
            top: Some(0.0),
            ..Offsets::default()
        },
        width: Dimension::Dp(BOX_DP),
        height: Dimension::Dp(BOX_DP),
        ..LayoutStyle::default()
    }
}

/// The box records its hover, asks for `cursor`, and repaints when the hover changes.
fn hover_host(cursor: Cursor) -> (TestHost, Probe, Seen) {
    let seen = Seen::default();
    let recorded = Rc::clone(&seen);
    let config = AppConfig::new(move || {
        let recorded = Rc::clone(&recorded);
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let lit = signal(false);
            let item = cx.element();
            cx.bind_layout(item, placed_box);
            cx.bind_visual(item, move || {
                Visual::default().background(if lit.get() {
                    framebind_core::Rgba(10, 200, 10, 255)
                } else {
                    framebind_core::Rgba(200, 10, 10, 255)
                })
            });
            cx.set_cursor(item, cursor);
            cx.on_hover_change(item, move |inside| {
                recorded.borrow_mut().push(inside);
                lit.set(inside);
            });
            cx.set_children(root, &[item]);
            root
        }
    });
    let (mut host, probe, _) = attached_with(config);
    draw(&mut host, &probe, 0);
    (host, probe, seen)
}

const T: i64 = 2 * FRAME_NS;

#[test]
fn hover_moves_reach_the_app() {
    let (mut host, probe, seen) = hover_host(Cursor::Default);
    assert!(
        host.core.hover(INSIDE_PX, INSIDE_PX, T),
        "entering repaints"
    );
    assert_eq!(*seen.borrow(), [true]);
    host.core.hover(INSIDE_PX + 1.0, INSIDE_PX, T + 1);
    assert_eq!(*seen.borrow(), [true], "a move inside is no new entry");
    assert!(
        host.core.hover(OUTSIDE_PX, OUTSIDE_PX, T + 2),
        "leaving repaints"
    );
    assert_eq!(*seen.borrow(), [true, false]);
    host.core.hover(INSIDE_PX, INSIDE_PX, T + 3);
    assert!(
        host.core.hover_end(),
        "the pointer leaving the window repaints"
    );
    assert_eq!(*seen.borrow(), [true, false, true, false]);
    draw(&mut host, &probe, 2);
    assert!(
        !host.core.hover_end(),
        "nothing is hovered, so nothing to draw"
    );
    assert_eq!(*seen.borrow(), [true, false, true, false], "and no call");
}

#[test]
fn a_hover_that_repaints_wants_a_frame() {
    let (mut host, probe, _seen) = hover_host(Cursor::Default);
    assert!(!host.core.frame_due, "a drawn host owes none");
    host.core.hover(INSIDE_PX, INSIDE_PX, T);
    assert!(host.core.frame_due, "the host draws the repaint");
    let (wanted, drawn) = draw(&mut host, &probe, 2);
    assert!(!wanted, "the repaint wants no more");
    assert!(!host.core.frame_due, "no frame is owed at rest");
    assert!(host.next_deadline_ns().is_none(), "and no timer is armed");
    assert_eq!(
        filled(&drawn, framebind_core::Rgba(10, 200, 10, 255)).len(),
        1,
        "the box is drawn lit"
    );
}

#[test]
fn hover_time_never_moves_back() {
    let (mut host, _probe, _seen) = hover_host(Cursor::Default);
    let base = 100_000_000_000;
    let mut last = host.core.last_touch_ns();
    // A time, jitter, a clock reset, and no time.
    for (sent, expected) in [
        (base, base),
        (base - 1_000_000_000, base),
        (base - 20_000_000_000, base - 20_000_000_000),
        (0, base - 20_000_000_000),
        (-5, base - 20_000_000_000),
    ] {
        host.core.hover(INSIDE_PX, INSIDE_PX, sent);
        assert_eq!(host.core.last_touch_ns(), expected, "sent {sent}");
        assert_eq!(expected, touch_time(last, sent), "as touch_time says");
        last = host.core.last_touch_ns();
    }
}

#[test]
fn hover_refuses_non_finite_positions() {
    let (mut host, _probe, seen) = hover_host(Cursor::Default);
    host.core.hover(INSIDE_PX, INSIDE_PX, T);
    let before = host.core.last_touch_ns();
    for (x, y) in [
        (f32::NAN, 1.0),
        (1.0, f32::NAN),
        (f32::INFINITY, 1.0),
        (1.0, f32::NEG_INFINITY),
    ] {
        assert!(!host.core.hover(x, y, T + 1_000_000_000), "{x} {y}");
    }
    assert_eq!(
        host.core.last_touch_ns(),
        before,
        "no refused call moves the time"
    );
    assert_eq!(*seen.borrow(), [true], "and none moves the hover");
}

#[test]
fn cursor_follows_the_app() {
    let (mut host, _probe, _seen) = hover_host(Cursor::Text);
    assert_eq!(host.core.cursor(), Cursor::Default, "before any hover");
    host.core.hover(INSIDE_PX, INSIDE_PX, T);
    assert_eq!(host.core.cursor(), Cursor::Text, "over the box");
    host.core.hover(OUTSIDE_PX, OUTSIDE_PX, T + 1);
    assert_eq!(host.core.cursor(), Cursor::Default, "beside it");
    host.core.hover(INSIDE_PX, INSIDE_PX, T + 2);
    host.core.hover_end();
    assert_eq!(
        host.core.cursor(),
        Cursor::Default,
        "the pointer left the window"
    );
}
