//! The window's requests: what a drag area and a window button queue, the pull's order and
//! bound, and the window's state ([`Env::window_frame`]) written only on a change.

use std::cell::Cell;
use std::rc::Rc;

use super::{CARD, down, filled, mv, painter, placed, slot, take, up};
use crate::window_request::window_queue;
use crate::{
    App, BuildCx, ButtonLayout, Env, MAX_WINDOW_REQUESTS, PointerButton, PointerKind, WindowButton,
    WindowFrame, WindowRequest, effect,
};

/// A 400 by 300 dp window with a bar along its top, 400 by 47 dp (0 by 0 when `hidden`), that
/// is a drag area, and a close button in the bar at (350, 0), 47 by 47 dp.
fn window(hidden: bool) -> (App, Env) {
    let made = slot::<Env>();
    let given = made.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            given.set(Some(cx.env()));
            let root = cx.element();
            let bar = cx.element();
            let (w, h) = if hidden { (0.0, 0.0) } else { (400.0, 47.0) };
            cx.bind_layout(bar, move || placed(0.0, 0.0, w, h));
            cx.bind_visual(bar, || filled(CARD));
            cx.window_drag_area(bar);
            let close = cx.element();
            cx.bind_layout(close, || placed(350.0, 0.0, 47.0, 47.0));
            cx.bind_visual(close, || filled(CARD));
            cx.window_button(close, WindowRequest::Close);
            cx.set_children(bar, &[close]);
            cx.set_children(root, &[bar]);
            root
        }
    });
    app.set_viewport(400, 300, 1.0);
    app.frame(0).expect("the first frame");
    (app, take(&made))
}

fn tap(app: &mut App, (x, y): (f32, f32)) {
    app.pointer(down(0, x, y));
    app.pointer(up(0, x, y));
}

fn secondary_click(app: &mut App, (x, y): (f32, f32)) {
    for event in [down(0, x, y), up(0, x, y)] {
        app.pointer(
            event
                .with_kind(PointerKind::Mouse)
                .with_button(PointerButton::Secondary),
        );
    }
}

#[test]
fn a_drag_on_the_bar_queues_a_move() {
    let (mut app, _) = window(false);
    app.pointer(down(0, 100.0, 20.0));
    assert!(app.take_window_requests().is_empty(), "a press alone");
    app.pointer(mv(0, 130.0, 22.0));
    // Taken with the press still held, as a host takes it.
    assert_eq!(app.take_window_requests(), vec![WindowRequest::Move]);
    app.pointer(mv(0, 160.0, 22.0));
    app.pointer(up(0, 160.0, 22.0));
    assert!(app.take_window_requests().is_empty(), "one move per drag");
}

#[test]
fn the_close_button_queues_close() {
    let (mut app, _) = window(false);
    tap(&mut app, (370.0, 20.0));
    assert_eq!(app.take_window_requests(), vec![WindowRequest::Close]);
}

#[test]
fn requests_drain_in_order() {
    let (mut app, _) = window(false);
    tap(&mut app, (100.0, 20.0));
    tap(&mut app, (100.0, 20.0));
    tap(&mut app, (370.0, 20.0));
    secondary_click(&mut app, (50.0, 10.0));
    assert_eq!(
        app.take_window_requests(),
        vec![
            WindowRequest::ToggleMaximize,
            WindowRequest::Close,
            WindowRequest::ShowWindowMenu {
                x_dp: 50.0,
                y_dp: 10.0
            },
        ]
    );
    assert!(app.take_window_requests().is_empty());
}

#[test]
fn a_request_from_a_hidden_bar_is_not_queued() {
    let (mut app, _) = window(true);
    tap(&mut app, (100.0, 20.0));
    tap(&mut app, (100.0, 20.0));
    app.pointer(down(0, 100.0, 20.0));
    app.pointer(mv(0, 140.0, 20.0));
    app.pointer(up(0, 140.0, 20.0));
    secondary_click(&mut app, (50.0, 10.0));
    assert!(app.take_window_requests().is_empty());
}

#[test]
fn the_queue_is_bounded() {
    let (mut app, _) = window(false);
    let extra = 3;
    app.update(|| {
        for i in 0..MAX_WINDOW_REQUESTS + extra {
            window_queue().push(WindowRequest::ShowWindowMenu {
                x_dp: i as f32,
                y_dp: 0.0,
            });
        }
    });
    let taken = app.take_window_requests();
    assert_eq!(taken.len(), MAX_WINDOW_REQUESTS);
    assert_eq!(
        taken[0],
        WindowRequest::ShowWindowMenu {
            x_dp: extra as f32,
            y_dp: 0.0
        },
        "the oldest dropped"
    );
}

#[test]
fn the_window_frame_is_written_only_on_a_change() {
    let (mut app, env) = window(false);
    let runs = Rc::new(Cell::new(0));
    let counted = Rc::clone(&runs);
    app.update(|| {
        effect(move || {
            env.window_frame.with(|_| ());
            counted.set(counted.get() + 1);
        });
    });
    let start = runs.get();
    app.set_window_frame(WindowFrame::default());
    assert_eq!(runs.get(), start, "the start value again");
    let frame = WindowFrame {
        app_draws_frame: true,
        maximized: true,
        ..WindowFrame::default()
    };
    app.set_window_frame(frame);
    assert_eq!(runs.get(), start + 1);
    app.set_window_frame(frame);
    assert_eq!(runs.get(), start + 1, "the same frame again");
    assert_eq!(app.update(|| env.window_frame.get_untracked()), frame);
}

#[test]
fn a_gnome_button_layout_is_read() {
    use WindowButton::{Close, Maximize, Minimize};
    assert_eq!(
        ButtonLayout::parse("appmenu:close"),
        ButtonLayout::CLOSE_ONLY
    );
    let both = ButtonLayout::parse("close,maximize:minimize");
    assert_eq!(both.start, [Some(Close), Some(Maximize), None]);
    assert_eq!(both.end, [Some(Minimize), None, None]);
    let odd = ButtonLayout::parse("icon,close,close:spacer,minimize,maximize,close");
    assert_eq!(
        odd.start,
        [Some(Close), None, None],
        "a name twice counts once"
    );
    assert_eq!(odd.end, [Some(Minimize), Some(Maximize), None]);
    let no_colon = ButtonLayout::parse("minimize");
    assert_eq!(no_colon.start, [Some(Minimize), None, None]);
    assert_eq!(no_colon.end, [None; 3]);
}

#[test]
fn a_window_button_refuses_what_needs_a_press() {
    let made = slot::<Env>();
    let given = made.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            given.set(Some(cx.env()));
            let root = cx.element();
            let kinds = [
                WindowRequest::Move,
                WindowRequest::Resize {
                    edge: crate::ResizeEdge::Left,
                },
                WindowRequest::ShowWindowMenu {
                    x_dp: 1.0,
                    y_dp: 1.0,
                },
            ];
            let kids: Vec<_> = kinds
                .into_iter()
                .enumerate()
                .map(|(i, request)| {
                    let e = cx.element();
                    let x = i as f32 * 100.0;
                    cx.bind_layout(e, move || placed(x, 0.0, 50.0, 50.0));
                    cx.bind_visual(e, || filled(CARD));
                    cx.window_button(e, request);
                    e
                })
                .collect();
            cx.set_children(root, &kids);
            root
        }
    });
    app.set_viewport(400, 300, 1.0);
    app.frame(0).expect("the first frame");
    let _ = take(&made);
    for x in [25.0, 125.0, 225.0] {
        tap(&mut app, (x, 25.0));
    }
    assert!(app.take_window_requests().is_empty());
}
