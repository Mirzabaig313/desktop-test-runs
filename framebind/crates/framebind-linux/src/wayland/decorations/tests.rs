//! The window's own frame on a compositor without server-side decorations: who draws it, the
//! top inset, the window's states and the compositor's capabilities, the press a request takes
//! its serial from, the requests on the toplevel, and the resize edges.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{BuildCx, Edges, Signal};
use framebind_host::AppConfig;
use framebind_host::driver::testing::FRAME_NS;
use framebind_host::host::viewport::Viewport;
use framebind_host::testing::heap;

use super::*;
use crate::shell_input::seat::SeatEvents;
use crate::test_support::fixture_of;
use crate::wayland::cursor::SHAPE_DEFAULT;
use crate::wayland::pointer::PointerSignal;
use crate::wayland::seat::Devices;

/// `zxdg_toplevel_decoration_v1.mode`'s `client_side`.
const MODE_CLIENT_SIDE: u32 = 1;
const BTN_RIGHT: u32 = 0x111;

/// A window of 800 by 600 surface units at 1 px per dp.
const VIEWPORT: Viewport = Viewport {
    width_px: 800,
    height_px: 600,
    scale: 1.0,
};

/// The states array as the compositor sends it.
fn states(of: &[u32]) -> Vec<u8> {
    of.iter().flat_map(|state| state.to_ne_bytes()).collect()
}

/// A window on a compositor that offers server-side decorations and answered `mode`, applied.
fn answered(mode: u32) -> Decorations {
    let mut decorations = Decorations::new(true);
    decorations.mode_answered(mode);
    decorations.apply();
    decorations
}

/// A window that draws its own frame, applied, with `of` as its states.
fn own_frame_with(of: &[u32]) -> Decorations {
    let mut decorations = Decorations::new(false);
    decorations.states_configured(&states(of));
    decorations.apply();
    decorations
}

/// A window that draws its own frame, with the primary button held from a press of `serial`.
fn pressed(serial: u32) -> Decorations {
    let mut decorations = own_frame_with(&[]);
    decorations.seat_event(SeatSerial::Press {
        serial,
        button: BTN_LEFT,
    });
    decorations
}

#[test]
fn no_manager_means_the_window_draws_its_frame() {
    let mut decorations = Decorations::new(false);
    decorations.apply();
    assert!(decorations.draws_own_frame());
}

#[test]
fn a_server_side_answer_means_the_servers_frame() {
    assert!(!answered(MODE_SERVER_SIDE).draws_own_frame());
    assert!(answered(MODE_CLIENT_SIDE).draws_own_frame());
    assert!(answered(7).draws_own_frame(), "an unknown mode");
}

#[test]
fn the_mode_applies_at_the_surface_configure() {
    let mut decorations = Decorations::new(true);
    decorations.mode_answered(MODE_SERVER_SIDE);
    assert!(decorations.draws_own_frame(), "before the configure ends");
    assert!(decorations.apply(), "the first is told");
    assert!(!decorations.draws_own_frame());
    assert_eq!(decorations.mode_line(), "decorations=server");
    assert!(!decorations.apply(), "nothing changed");
    decorations.mode_answered(MODE_CLIENT_SIDE);
    assert!(decorations.apply(), "a change is told");
    assert_eq!(decorations.mode_line(), "decorations=client");
}

#[test]
fn the_first_configure_tells_the_mode() {
    let mut decorations = Decorations::new(false);
    assert!(decorations.apply());
    assert_eq!(decorations.mode_line(), "decorations=client");
    assert!(!decorations.apply());
}

#[test]
fn a_mode_without_the_manager_is_ignored() {
    let mut decorations = Decorations::new(false);
    decorations.mode_answered(MODE_SERVER_SIDE);
    decorations.apply();
    assert!(decorations.draws_own_frame());
}

#[test]
fn with_server_decorations_no_inset_is_set() {
    let decorations = answered(MODE_SERVER_SIDE);
    assert_eq!(decorations.top_inset_px(1.0), 0);
    assert_eq!(decorations.top_inset_px(2.0), 0);
}

#[test]
fn without_them_the_inset_is_the_bar_height() {
    let decorations = own_frame_with(&[]);
    assert_eq!(decorations.top_inset_px(1.0), 47);
    assert_eq!(decorations.top_inset_px(1.5), 71, "47 dp at 1.5, rounded");
    assert_eq!(decorations.top_inset_px(2.0), 94);
    assert_eq!(own_frame_with(&[STATE_MAXIMIZED]).top_inset_px(1.0), 47);
}

#[test]
fn a_fullscreen_window_has_no_inset() {
    assert_eq!(own_frame_with(&[STATE_FULLSCREEN]).top_inset_px(1.0), 0);
}

#[test]
fn a_scale_out_of_range_gives_no_inset() {
    let decorations = own_frame_with(&[]);
    assert_eq!(decorations.top_inset_px(f32::NAN), 0);
    assert_eq!(decorations.top_inset_px(-1.0), 0);
    assert_eq!(decorations.top_inset_px(f32::INFINITY), 0);
}

#[test]
fn states_read_maximized_fullscreen_and_tiled() {
    let read = WindowStates::of(&states(&[1, 2, 4, 5, 8, 9, 3, 10, 13]));
    assert!(read.maximized && read.fullscreen && read.activated);
    assert!(read.constrained_left && read.constrained_bottom);
    assert!(!read.constrained_right && !read.constrained_top);
    assert!(!WindowStates::of(&states(&[1])).activated);
    assert!(read.tiled_left && read.tiled_bottom);
    assert!(!read.tiled_right && !read.tiled_top);
    assert_eq!(WindowStates::of(&[]), WindowStates::default());
    assert_eq!(WindowStates::of(&[1, 0, 0]), WindowStates::default());
}

#[test]
fn absent_capabilities_offer_every_action() {
    let decorations = pressed(5);
    assert_eq!(
        decorations.call_for(WindowAction::Minimize),
        Some(ToplevelCall::SetMinimized)
    );
    assert_eq!(
        decorations.call_for(WindowAction::ToggleMaximize),
        Some(ToplevelCall::SetMaximized)
    );
}

#[test]
fn capabilities_hide_what_the_compositor_lacks() {
    let mut decorations = pressed(5);
    // `window_menu` and `fullscreen` only.
    decorations.capabilities_sent(&states(&[1, 3]));
    decorations.apply();
    assert_eq!(decorations.call_for(WindowAction::Minimize), None);
    assert_eq!(decorations.call_for(WindowAction::ToggleMaximize), None);
    assert!(
        decorations
            .call_for(WindowAction::WindowMenu { x: 1.0, y: 2.0 })
            .is_some()
    );
    decorations.capabilities_sent(&states(&[4, 2]));
    decorations.apply();
    assert_eq!(
        decorations.call_for(WindowAction::WindowMenu { x: 1.0, y: 2.0 }),
        None
    );
    assert!(decorations.call_for(WindowAction::Minimize).is_some());
}

#[test]
fn a_press_serial_is_a_buttons_a_touchs_or_a_keys() {
    // The seat's last press, which a copy names, is read from the same events as the frame's.
    let button = SeatSerial::Press {
        serial: 1,
        button: BTN_LEFT,
    };
    assert_eq!(button.press(), Some(1));
    assert_eq!(SeatSerial::TouchDown { serial: 2, id: 0 }.press(), Some(2));
    assert_eq!(SeatSerial::Key { serial: 3 }.press(), Some(3));
    let ends = [
        SeatSerial::Release { button: BTN_LEFT },
        SeatSerial::TouchUp { id: 0 },
        SeatSerial::TouchCancel,
        SeatSerial::Enter,
        SeatSerial::Leave,
    ];
    for end in ends {
        assert_eq!(end.press(), None, "{end:?}");
    }
    // A key's press starts no move: the button's serial stays the one a move takes.
    let mut decorations = pressed(41);
    decorations.seat_event(SeatSerial::Key { serial: 44 });
    assert_eq!(
        decorations.call_for(WindowAction::Move),
        Some(ToplevelCall::Move { serial: 41 })
    );
}

#[test]
fn a_routed_press_reaches_the_last_press_and_the_frame() {
    let mut last = None;
    let mut decorations = own_frame_with(&[]);
    decorations.pointer_at(Some((400.0, 300.0)));
    let press = SeatSerial::Press {
        serial: 5,
        button: BTN_LEFT,
    };
    let frame = Some((&mut decorations, Some(VIEWPORT)));
    assert_eq!(
        route_serial(press, &mut last, frame),
        None,
        "inside: the app's"
    );
    assert_eq!(last, Some(5));
    assert_eq!(
        decorations.call_for(WindowAction::Move),
        Some(ToplevelCall::Move { serial: 5 })
    );
    // A key's press is the last one, which a copy names; the frame holds no request for it.
    let key = SeatSerial::Key { serial: 6 };
    assert_eq!(
        route_serial(key, &mut last, Some((&mut decorations, None))),
        None
    );
    assert_eq!(last, Some(6));
    assert_eq!(
        decorations.call_for(WindowAction::Move),
        Some(ToplevelCall::Move { serial: 5 })
    );
    // An end lets go in the frame and keeps the last press.
    let release = SeatSerial::Release { button: BTN_LEFT };
    assert_eq!(
        route_serial(release, &mut last, Some((&mut decorations, None))),
        None
    );
    assert_eq!(last, Some(6));
    assert_eq!(decorations.call_for(WindowAction::Move), None);
    // A press for no window of the process is still the last.
    let touch = SeatSerial::TouchDown { serial: 7, id: 0 };
    assert_eq!(route_serial(touch, &mut last, None), None);
    assert_eq!(last, Some(7));
}

#[test]
fn a_routed_edge_press_comes_back_as_the_resize() {
    let mut last = None;
    let mut decorations = own_frame_with(&[]);
    decorations.pointer_at(Some((0.0, 300.0)));
    let press = SeatSerial::Press {
        serial: 77,
        button: BTN_LEFT,
    };
    assert_eq!(
        route_serial(press, &mut last, Some((&mut decorations, Some(VIEWPORT)))),
        Some(ToplevelCall::Resize {
            serial: 77,
            edge: ResizeEdge::Left,
        })
    );
    assert_eq!(last, Some(77));
}

#[test]
fn a_move_uses_the_press_serial() {
    let mut decorations = pressed(41);
    // Presses with serials of their own come and end after it.
    decorations.seat_event(SeatSerial::TouchDown { serial: 42, id: 0 });
    decorations.seat_event(SeatSerial::TouchUp { id: 0 });
    decorations.seat_event(SeatSerial::Press {
        serial: 43,
        button: BTN_RIGHT,
    });
    decorations.seat_event(SeatSerial::Release { button: BTN_RIGHT });
    assert_eq!(
        decorations.call_for(WindowAction::Move),
        Some(ToplevelCall::Move { serial: 41 })
    );
    let menu = decorations.call_for(WindowAction::WindowMenu { x: 0.0, y: 0.0 });
    assert_eq!(
        menu.map(|call| matches!(call, ToplevelCall::WindowMenu { serial: 41, .. })),
        Some(true)
    );
}

#[test]
fn a_drag_takes_the_primary_press_serial() {
    let mut decorations = pressed(41);
    decorations.seat_event(SeatSerial::Press {
        serial: 50,
        button: BTN_RIGHT,
    });
    assert_eq!(
        decorations.call_for(WindowAction::Move),
        Some(ToplevelCall::Move { serial: 41 }),
        "the secondary press is newer"
    );
    assert_eq!(
        decorations.call_for(WindowAction::Resize(ResizeEdge::Top)),
        Some(ToplevelCall::Resize {
            serial: 41,
            edge: ResizeEdge::Top,
        })
    );
    assert_eq!(
        decorations.call_for(WindowAction::WindowMenu { x: 0.0, y: 0.0 }),
        Some(ToplevelCall::WindowMenu {
            serial: 50,
            x: 0,
            y: 0,
        }),
        "the menu takes any button"
    );
    decorations.seat_event(SeatSerial::Release { button: BTN_LEFT });
    assert_eq!(decorations.call_for(WindowAction::Move), None, "no drag");
}

#[test]
fn a_move_without_a_held_press_is_dropped() {
    let mut decorations = pressed(41);
    decorations.seat_event(SeatSerial::Release { button: BTN_LEFT });
    assert_eq!(decorations.call_for(WindowAction::Move), None);
    let mut decorations = pressed(41);
    decorations.seat_event(SeatSerial::Leave);
    assert_eq!(decorations.call_for(WindowAction::Move), None, "a leave");
    let mut decorations = pressed(41);
    decorations.seat_event(SeatSerial::Enter);
    assert_eq!(decorations.call_for(WindowAction::Move), None, "an enter");
    assert_eq!(own_frame_with(&[]).call_for(WindowAction::Move), None);
}

#[test]
fn the_held_presses_are_bounded() {
    let mut decorations = own_frame_with(&[]);
    let count = u32::try_from(MAX_HELD_PRESSES).expect("a few") + 1;
    for serial in 0..count {
        decorations.seat_event(SeatSerial::TouchDown {
            serial,
            id: serial as i32,
        });
    }
    // Every touch but the first, which was dropped, ends from the newest.
    for id in (1..count).rev() {
        let held = decorations.call_for(WindowAction::Move);
        assert_eq!(held, Some(ToplevelCall::Move { serial: id }));
        decorations.seat_event(SeatSerial::TouchUp { id: id as i32 });
    }
    assert_eq!(
        decorations.call_for(WindowAction::Move),
        None,
        "the oldest is gone"
    );
}

#[test]
fn a_touch_down_serial_moves_too() {
    let mut decorations = own_frame_with(&[]);
    decorations.seat_event(SeatSerial::TouchDown { serial: 9, id: 3 });
    assert_eq!(
        decorations.call_for(WindowAction::Move),
        Some(ToplevelCall::Move { serial: 9 })
    );
    decorations.seat_event(SeatSerial::TouchUp { id: 4 });
    assert!(
        decorations.call_for(WindowAction::Move).is_some(),
        "another touch"
    );
    decorations.seat_event(SeatSerial::TouchUp { id: 3 });
    assert_eq!(decorations.call_for(WindowAction::Move), None);
    decorations.seat_event(SeatSerial::TouchDown { serial: 10, id: 1 });
    decorations.seat_event(SeatSerial::TouchCancel);
    assert_eq!(decorations.call_for(WindowAction::Move), None, "a cancel");
}

#[test]
fn a_fullscreen_window_does_not_move() {
    let mut decorations = own_frame_with(&[STATE_FULLSCREEN]);
    decorations.seat_event(SeatSerial::Press {
        serial: 1,
        button: BTN_LEFT,
    });
    assert_eq!(decorations.call_for(WindowAction::Move), None);
}

#[test]
fn maximize_toggles_with_the_window_state() {
    let mut decorations = pressed(1);
    assert_eq!(
        decorations.call_for(WindowAction::ToggleMaximize),
        Some(ToplevelCall::SetMaximized)
    );
    decorations.states_configured(&states(&[STATE_MAXIMIZED]));
    assert_eq!(
        decorations.call_for(WindowAction::ToggleMaximize),
        Some(ToplevelCall::SetMaximized),
        "the state applies at the surface configure"
    );
    decorations.apply();
    assert_eq!(
        decorations.call_for(WindowAction::ToggleMaximize),
        Some(ToplevelCall::UnsetMaximized)
    );
}

#[test]
fn a_maximized_window_is_not_resized() {
    let mut decorations = pressed(1);
    assert_eq!(
        decorations.call_for(WindowAction::Resize(ResizeEdge::Left)),
        Some(ToplevelCall::Resize {
            serial: 1,
            edge: ResizeEdge::Left,
        })
    );
    decorations.states_configured(&states(&[STATE_MAXIMIZED]));
    decorations.apply();
    assert_eq!(
        decorations.call_for(WindowAction::Resize(ResizeEdge::Left)),
        None
    );
}

#[test]
fn the_window_menu_opens_at_the_press() {
    let mut decorations = own_frame_with(&[]);
    decorations.seat_event(SeatSerial::Press {
        serial: 12,
        button: BTN_RIGHT,
    });
    assert_eq!(
        decorations.call_for(WindowAction::WindowMenu { x: 30.4, y: 20.6 }),
        Some(ToplevelCall::WindowMenu {
            serial: 12,
            x: 30,
            y: 21,
        })
    );
    assert_eq!(
        decorations.call_for(WindowAction::WindowMenu {
            x: f32::NAN,
            y: 1.0
        }),
        None,
        "a position that is not finite"
    );
}

#[test]
fn close_needs_no_press() {
    assert_eq!(
        own_frame_with(&[]).call_for(WindowAction::Close),
        Some(ToplevelCall::Close)
    );
    assert_eq!(
        answered(MODE_SERVER_SIDE).call_for(WindowAction::Close),
        Some(ToplevelCall::Close)
    );
}

#[test]
fn resize_edges_have_their_protocol_values() {
    for (edge, value) in [
        (ResizeEdge::Top, 1),
        (ResizeEdge::Bottom, 2),
        (ResizeEdge::Left, 4),
        (ResizeEdge::TopLeft, 5),
        (ResizeEdge::BottomLeft, 6),
        (ResizeEdge::Right, 8),
        (ResizeEdge::TopRight, 9),
        (ResizeEdge::BottomRight, 10),
    ] {
        assert_eq!(edge.protocol_value(), value, "{edge:?}");
    }
}

/// The edge under the pointer at `x`, `y` of a window drawn by `decorations`.
fn edge_at(decorations: &mut Decorations, x: f64, y: f64) -> Option<ResizeEdge> {
    decorations.pointer_at(Some((x, y)));
    decorations.edge(Some(VIEWPORT))
}

#[test]
fn edges_lie_on_the_border_and_corners() {
    let mut decorations = own_frame_with(&[]);
    for (x, y, edge) in [
        (400.0, 0.0, Some(ResizeEdge::Top)),
        (400.0, 5.9, Some(ResizeEdge::Top)),
        (400.0, 6.0, None),
        (400.0, 599.0, Some(ResizeEdge::Bottom)),
        (0.0, 300.0, Some(ResizeEdge::Left)),
        (799.5, 300.0, Some(ResizeEdge::Right)),
        (2.0, 20.0, Some(ResizeEdge::TopLeft)),
        (20.0, 2.0, Some(ResizeEdge::TopLeft)),
        (30.0, 2.0, Some(ResizeEdge::Top)),
        (797.0, 590.0, Some(ResizeEdge::BottomRight)),
        (790.0, 597.0, Some(ResizeEdge::BottomRight)),
        (3.0, 590.0, Some(ResizeEdge::BottomLeft)),
        (797.0, 3.0, Some(ResizeEdge::TopRight)),
        (400.0, 300.0, None),
        (-1.0, 300.0, None),
        (800.0, 300.0, None),
        (f64::NAN, 300.0, None),
    ] {
        assert_eq!(edge_at(&mut decorations, x, y), edge, "at {x}, {y}");
    }
}

#[test]
fn edges_follow_the_scale() {
    let mut decorations = own_frame_with(&[]);
    decorations.pointer_at(Some((399.0, 299.0)));
    // 800 by 600 px at 2 px per dp: 400 by 300 surface units.
    let viewport = Viewport {
        scale: 2.0,
        ..VIEWPORT
    };
    assert_eq!(
        decorations.edge(Some(viewport)),
        Some(ResizeEdge::BottomRight)
    );
}

#[test]
fn no_edge_where_the_window_does_not_resize() {
    let mut decorations = answered(MODE_SERVER_SIDE);
    assert_eq!(edge_at(&mut decorations, 0.0, 300.0), None, "server-side");
    for state in [STATE_MAXIMIZED, STATE_FULLSCREEN] {
        let mut decorations = own_frame_with(&[state]);
        assert_eq!(edge_at(&mut decorations, 0.0, 300.0), None, "state {state}");
    }
    let mut decorations = own_frame_with(&[]);
    decorations.pointer_at(None);
    assert_eq!(decorations.edge(Some(VIEWPORT)), None, "no pointer");
    assert_eq!(
        edge_at(&mut decorations, 0.0, 300.0),
        Some(ResizeEdge::Left)
    );
    assert_eq!(decorations.edge(None), None, "no size yet");
}

#[test]
fn a_constrained_side_has_no_edge() {
    let constrained = [STATE_CONSTRAINED_RIGHT, STATE_CONSTRAINED_BOTTOM];
    let mut decorations = own_frame_with(&constrained);
    assert_eq!(edge_at(&mut decorations, 799.0, 300.0), None);
    assert_eq!(edge_at(&mut decorations, 400.0, 599.0), None);
    assert_eq!(edge_at(&mut decorations, 797.0, 3.0), Some(ResizeEdge::Top));
    assert_eq!(
        edge_at(&mut decorations, 0.0, 300.0),
        Some(ResizeEdge::Left)
    );
}

#[test]
fn a_tiled_side_has_no_edge() {
    let mut decorations = own_frame_with(&[STATE_TILED_LEFT, STATE_TILED_TOP]);
    assert_eq!(edge_at(&mut decorations, 0.0, 300.0), None);
    assert_eq!(edge_at(&mut decorations, 400.0, 0.0), None);
    assert_eq!(
        edge_at(&mut decorations, 2.0, 2.0),
        None,
        "the corner of two"
    );
    assert_eq!(
        edge_at(&mut decorations, 2.0, 597.0),
        Some(ResizeEdge::Bottom)
    );
    assert_eq!(
        edge_at(&mut decorations, 799.0, 300.0),
        Some(ResizeEdge::Right)
    );
}

#[test]
fn each_edge_has_its_cursor_shape() {
    for (edge, shape) in [
        (ResizeEdge::Right, 18),
        (ResizeEdge::Top, 19),
        (ResizeEdge::TopRight, 20),
        (ResizeEdge::TopLeft, 21),
        (ResizeEdge::Bottom, 22),
        (ResizeEdge::BottomRight, 23),
        (ResizeEdge::BottomLeft, 24),
        (ResizeEdge::Left, 25),
    ] {
        assert_eq!(edge.cursor_shape(), shape, "{edge:?}");
    }
}

#[test]
fn an_edge_press_resizes_with_its_serial() {
    let mut decorations = own_frame_with(&[]);
    decorations.pointer_at(Some((0.0, 300.0)));
    let press = SeatSerial::Press {
        serial: 77,
        button: BTN_LEFT,
    };
    assert_eq!(
        decorations.press_on_edge(press, Some(VIEWPORT)),
        Some(ToplevelCall::Resize {
            serial: 77,
            edge: ResizeEdge::Left,
        })
    );
    decorations.seat_event(SeatSerial::Release { button: BTN_LEFT });
    // A touch held gives a drag's serial, which the secondary press must not take.
    decorations.seat_event(SeatSerial::TouchDown { serial: 70, id: 0 });
    let right = SeatSerial::Press {
        serial: 78,
        button: BTN_RIGHT,
    };
    assert_eq!(
        decorations.press_on_edge(right, Some(VIEWPORT)),
        None,
        "not the primary"
    );
    decorations.seat_event(SeatSerial::Release { button: BTN_RIGHT });
    decorations.seat_event(SeatSerial::TouchUp { id: 0 });
    decorations.pointer_at(Some((400.0, 300.0)));
    let inside = SeatSerial::Press {
        serial: 79,
        button: BTN_LEFT,
    };
    assert_eq!(decorations.press_on_edge(inside, Some(VIEWPORT)), None);
    assert_eq!(
        decorations.call_for(WindowAction::Move),
        Some(ToplevelCall::Move { serial: 79 }),
        "every press is kept"
    );
}

#[test]
fn no_edge_while_a_button_is_held() {
    let mut decorations = own_frame_with(&[]);
    decorations.seat_event(SeatSerial::Press {
        serial: 1,
        button: BTN_LEFT,
    });
    // A drag of the app's reaches the border.
    assert_eq!(edge_at(&mut decorations, 0.0, 300.0), None);
    let press = SeatSerial::Press {
        serial: 2,
        button: BTN_LEFT,
    };
    assert_eq!(decorations.press_on_edge(press, Some(VIEWPORT)), None);
    decorations.seat_event(SeatSerial::Release { button: BTN_LEFT });
    assert_eq!(
        edge_at(&mut decorations, 0.0, 300.0),
        Some(ResizeEdge::Left)
    );
    decorations.seat_event(SeatSerial::TouchDown { serial: 3, id: 0 });
    assert_eq!(
        edge_at(&mut decorations, 0.0, 300.0),
        Some(ResizeEdge::Left),
        "a touch"
    );
}

#[test]
fn a_lost_device_lets_go_of_its_presses() {
    let mut decorations = own_frame_with(&[]);
    decorations.seat_event(SeatSerial::TouchDown { serial: 1, id: 0 });
    decorations.seat_event(SeatSerial::Press {
        serial: 2,
        button: BTN_LEFT,
    });
    decorations.pointer_at(Some((0.0, 300.0)));
    let no_pointer = Devices {
        pointer: false,
        keyboard: true,
        touch: true,
    };
    decorations.devices(no_pointer);
    assert_eq!(
        decorations.call_for(WindowAction::Move),
        Some(ToplevelCall::Move { serial: 1 }),
        "the touch stays"
    );
    assert_eq!(decorations.edge(Some(VIEWPORT)), None, "no pointer");
    decorations.devices(Devices::default());
    assert_eq!(decorations.call_for(WindowAction::Move), None);
}

#[test]
fn the_seat_path_makes_no_heap_operation() {
    let mut decorations = own_frame_with(&[]);
    let configure = states(&[STATE_MAXIMIZED, STATE_TILED_LEFT]);
    let _serial = heap::exclusive();
    let ops = heap::ops_here(|| {
        for step in 0..100_u32 {
            decorations.pointer_at(Some((f64::from(step), 3.0)));
            let edge = decorations.edge(Some(VIEWPORT));
            let press = SeatSerial::Press {
                serial: step,
                button: BTN_LEFT,
            };
            let call = decorations.press_on_edge(press, Some(VIEWPORT));
            decorations.seat_event(SeatSerial::Release { button: BTN_LEFT });
            std::hint::black_box((edge, call));
        }
        decorations.states_configured(&configure);
        decorations.apply();
        std::hint::black_box(decorations.top_inset_px(1.0));
    });
    assert_eq!(ops, 0);
}

/// A driver of an app whose root keeps `Env::safe_area`, and that signal.
fn inset_fixture() -> (crate::test_support::Fixture, Signal<Edges>) {
    let seen: Rc<Cell<Option<Signal<Edges>>>> = Rc::default();
    let kept = Rc::clone(&seen);
    let config = AppConfig::new(move || {
        let kept = Rc::clone(&kept);
        move |cx: &mut BuildCx| {
            kept.set(Some(cx.env().safe_area));
            cx.element()
        }
    });
    let fixture = fixture_of(config);
    let area = seen.get().expect("the root was built");
    (fixture, area)
}

#[test]
fn the_inset_reaches_the_apps_safe_area() {
    let (mut fixture, area) = inset_fixture();
    let core = &mut fixture.driver.core;
    let own = own_frame_with(&[]);
    assert!(own.set_inset(core), "a change");
    assert!(!own.set_inset(core), "the same inset again");
    let top = core.app_mut().update(|| area.get_untracked().top);
    assert!((top - HEADER_BAR_HEIGHT_DP).abs() < 1e-3, "{top}");
    assert!(answered(MODE_SERVER_SIDE).set_inset(core));
    let after = core.app_mut().update(|| area.get_untracked());
    assert_eq!(after, Edges::ZERO);
}

#[test]
fn a_configure_lets_go_of_a_stale_edge_cursor() {
    let mut fixture = fixture_of(AppConfig::new(|| |cx: &mut BuildCx| cx.element()));
    let driver = &mut fixture.driver;
    let enter = PointerSignal::Enter {
        serial: 7,
        x: 0.0,
        y: 300.0,
    };
    driver.pointer(enter, FRAME_NS * 300);
    driver.pointer(PointerSignal::Frame, FRAME_NS * 300);
    let mut decorations = own_frame_with(&[]);
    decorations.pointer_at(Some((0.0, 300.0)));
    let held = decorations.edge_cursor(driver);
    assert_eq!(held.map(|change| change.shape), Some(25), "the left edge");
    // Maximised with the pointer still: the edge is gone, and so is its cursor.
    decorations.states_configured(&states(&[STATE_MAXIMIZED]));
    decorations.apply();
    let after = decorations.edge_cursor(driver);
    assert_eq!(after.map(|change| change.shape), Some(SHAPE_DEFAULT));
}

// ---- the app's window requests and the window's state ---------------------------------------

#[test]
fn a_request_is_drained_while_the_press_is_held() {
    let mut decorations = pressed(21);
    assert_eq!(
        decorations.call_for_request(WindowRequest::Move, Some(21)),
        Some(ToplevelCall::Move { serial: 21 })
    );
    assert_eq!(
        decorations.call_for_request(
            WindowRequest::Resize {
                edge: CoreEdge::BottomRight
            },
            Some(21)
        ),
        Some(ToplevelCall::Resize {
            serial: 21,
            edge: ResizeEdge::BottomRight
        })
    );
    decorations.seat_event(SeatSerial::Release { button: BTN_LEFT });
    assert_eq!(
        decorations.call_for_request(WindowRequest::Move, Some(21)),
        None,
        "the seat's last press is no held press"
    );
}

#[test]
fn a_window_menu_after_the_release_takes_the_last_press() {
    let decorations = own_frame_with(&[]);
    assert_eq!(
        decorations.call_for_request(
            WindowRequest::ShowWindowMenu {
                x_dp: 4.0,
                y_dp: 9.6
            },
            Some(33)
        ),
        Some(ToplevelCall::WindowMenu {
            serial: 33,
            x: 4,
            y: 10
        })
    );
    assert_eq!(
        decorations.call_for_request(
            WindowRequest::ShowWindowMenu {
                x_dp: 4.0,
                y_dp: 9.6
            },
            None
        ),
        None
    );
}

#[test]
fn requests_without_a_press_map_to_the_toplevel() {
    let decorations = own_frame_with(&[STATE_MAXIMIZED]);
    let call = |request| decorations.call_for_request(request, None);
    assert_eq!(
        call(WindowRequest::Minimize),
        Some(ToplevelCall::SetMinimized)
    );
    assert_eq!(
        call(WindowRequest::ToggleMaximize),
        Some(ToplevelCall::UnsetMaximized)
    );
    assert_eq!(call(WindowRequest::Close), Some(ToplevelCall::Close));
}

#[test]
fn the_window_frame_follows_the_states_and_capabilities() {
    let mut decorations = Decorations::new(false);
    decorations.states_configured(&states(&[STATE_MAXIMIZED, STATE_TILED_LEFT]));
    // `window_menu` and `minimize`, no `maximize`.
    decorations.capabilities_sent(&states(&[1, 4]));
    decorations.apply();
    let layout = ButtonLayout::parse("close:minimize");
    let frame = decorations.window_frame(layout);
    assert!(frame.app_draws_frame && frame.maximized && frame.tiled);
    assert!(!frame.activated && !frame.fullscreen);
    assert!(frame.can_show_menu && frame.can_minimize && !frame.can_maximize);
    assert_eq!(frame.buttons, layout);
    decorations.states_configured(&states(&[STATE_ACTIVATED]));
    decorations.apply();
    assert!(decorations.window_frame(layout).activated);
    let served = answered(MODE_SERVER_SIDE);
    assert!(!served.window_frame(layout).app_draws_frame);
}
