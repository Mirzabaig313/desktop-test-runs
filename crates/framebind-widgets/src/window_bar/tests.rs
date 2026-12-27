//! The window bar: shown only where the app draws the frame, its buttons by the layout and what
//! the window manager offers, the restore name, the backdrop look, the requests it queues, and
//! the component contract in both densities.

use std::cell::Cell;
use std::rc::Rc;

use accesskit::Role;
use framebind_core::testing;
use framebind_core::{ButtonLayout, Density, Edges, WindowFrame, WindowRequest};
use framebind_render::color::to_linear_premul;
use framebind_test::{Finder, TestApp, heap};

use crate::{column, default_theme, text, window_bar};

/// The bar's height the Linux host sets, in dp.
const BAR_DP: f32 = 47.0;

/// A window frame the app draws, with `layout`.
fn own_frame(layout: &str) -> WindowFrame {
    let mut frame = WindowFrame::default();
    frame.app_draws_frame = true;
    frame.buttons = ButtonLayout::parse(layout);
    frame
}

/// An app with a body and the bar, with `frame` and the bar's inset, settled; and a count of
/// the root's builds.
fn bar_app(frame: WindowFrame) -> (TestApp, Rc<Cell<u32>>) {
    let builds = Rc::new(Cell::new(0));
    let counted = Rc::clone(&builds);
    let mut app = TestApp::new(move || {
        counted.set(counted.get() + 1);
        column((text("Body"), window_bar("Notes")))
    });
    app.app_mut().set_safe_area(Edges {
        top: BAR_DP,
        ..Edges::default()
    });
    app.app_mut().set_window_frame(frame);
    app.settle();
    (app, builds)
}

fn button(name: &str) -> Finder {
    Finder::label(name).and_role(Role::Button)
}

#[test]
fn the_bar_shows_only_where_the_app_draws_the_frame() {
    let (mut app, _) = bar_app(WindowFrame::default());
    assert!(!app.shows(&button("Close")), "a phone or a server frame");
    app.app_mut().set_window_frame(own_frame("appmenu:close"));
    app.settle();
    assert!(app.shows(&button("Close")));
    let mut full = own_frame("appmenu:close");
    full.fullscreen = true;
    app.app_mut().set_window_frame(full);
    app.settle();
    assert!(!app.shows(&button("Close")), "full screen");
}

#[test]
fn unoffered_buttons_are_hidden() {
    let mut frame = own_frame(":minimize,maximize,close");
    frame.can_minimize = false;
    let (mut app, _) = bar_app(frame);
    assert!(!app.shows(&button("Minimize")));
    assert!(app.shows(&button("Maximize")));
    assert!(app.shows(&button("Close")));
    frame.can_maximize = false;
    frame.can_minimize = true;
    app.app_mut().set_window_frame(frame);
    app.settle();
    assert!(app.shows(&button("Minimize")));
    assert!(!app.shows(&button("Maximize")));
}

#[test]
fn the_buttons_are_placed_by_the_layout() {
    let (mut app, _) = bar_app(own_frame("close:minimize,maximize"));
    let x = |app: &mut TestApp, name: &str| app.node(&button(name)).middle_dp().0;
    let close = x(&mut app, "Close");
    let minimize = x(&mut app, "Minimize");
    let maximize = x(&mut app, "Maximize");
    let title = app.node(&Finder::label("Notes")).middle_dp().0;
    assert!(close < title && title < minimize && minimize < maximize);
    let y = app.node(&button("Close")).middle_dp().1;
    assert!(y < BAR_DP, "in the bar: {y}");
}

#[test]
fn the_maximise_button_is_named_restore_while_maximised() {
    let mut frame = own_frame(":maximize,close");
    let (mut app, _) = bar_app(frame);
    assert!(app.shows(&button("Maximize")));
    frame.maximized = true;
    app.app_mut().set_window_frame(frame);
    app.settle();
    assert!(app.shows(&button("Restore")));
    assert!(!app.shows(&button("Maximize")));
}

/// The fills of the last frame.
fn fills(app: &TestApp) -> Vec<[f32; 4]> {
    testing::instances(app.scene())
        .quads
        .iter()
        .map(|q| q.fill)
        .collect()
}

#[test]
fn the_backdrop_look_while_not_activated() {
    let colors = default_theme(false).colors;
    let mut frame = own_frame("appmenu:close");
    frame.activated = true;
    let (mut app, _) = bar_app(frame);
    assert!(fills(&app).contains(&to_linear_premul(colors.surface)));
    frame.activated = false;
    app.app_mut().set_window_frame(frame);
    app.settle();
    let backdrop = fills(&app);
    assert!(backdrop.contains(&to_linear_premul(colors.background)));
    assert!(!backdrop.contains(&to_linear_premul(colors.surface)));
}

#[test]
fn the_bar_queues_the_window_requests() {
    let (mut app, _) = bar_app(own_frame(":minimize,maximize,close"));
    app.tap(&button("Minimize"));
    app.tap(&button("Maximize"));
    app.tap(&button("Close"));
    app.drag((300.0, 20.0), (360.0, 30.0), 4);
    app.secondary_click(&Finder::label("Notes"));
    let requests = app.app_mut().take_window_requests();
    assert_eq!(
        requests[..4],
        [
            WindowRequest::Minimize,
            WindowRequest::ToggleMaximize,
            WindowRequest::Close,
            WindowRequest::Move,
        ]
    );
    assert!(matches!(
        requests[4..],
        [WindowRequest::ShowWindowMenu { .. }]
    ));
}

#[test]
fn requests_make_no_heap_operation_at_rest() {
    let (mut app, _) = bar_app(own_frame(":minimize,maximize,close"));
    app.tap(&button("Close"));
    assert_eq!(app.app_mut().take_window_requests(), [WindowRequest::Close]);
    app.settle();
    let (taken, ops) = heap::count(|| app.app_mut().take_window_requests());
    assert!(taken.is_empty());
    assert_eq!(ops, 0, "an empty pull");
    let (_, frame_ops) = heap::count(|| app.frame());
    assert_eq!(frame_ops, 0, "a frame at rest");
    app.assert_at_rest();
}

#[test]
fn the_bar_follows_density_and_dark_without_a_rebuild() {
    let (mut app, builds) = bar_app(own_frame(":minimize,maximize,close"));
    for (density, drawn) in [(Density::Touch, 44.0), (Density::Compact, 32.0)] {
        app.app_mut().set_density(density);
        app.settle();
        for name in ["Minimize", "Maximize", "Close"] {
            let b = app.node(&button(name)).bounds_dp;
            let (w, h) = ((b.x1 - b.x0) as f32, (b.y1 - b.y0) as f32);
            assert!(w >= drawn && h >= drawn, "{density:?}: {name} is {w} x {h}");
        }
    }
    app.app_mut().set_system_dark(true);
    app.settle();
    let dark = default_theme(true).colors;
    assert!(fills(&app).contains(&to_linear_premul(dark.surface)));
    assert_eq!(builds.get(), 1, "no rebuild of the root");
}

#[test]
fn the_app_names_the_buttons() {
    let mut frame = own_frame(":minimize,maximize,close");
    let mut app = TestApp::new(|| {
        window_bar("Notizen")
            .minimize_name("Minimieren")
            .maximize_name("Maximieren")
            .restore_name("Wiederherstellen")
            .close_name("Schließen")
    });
    app.app_mut().set_safe_area(Edges {
        top: BAR_DP,
        ..Edges::default()
    });
    app.app_mut().set_window_frame(frame);
    app.settle();
    for name in ["Minimieren", "Maximieren", "Schließen"] {
        assert!(app.shows(&button(name)), "{name}");
    }
    assert!(!app.shows(&button("Close")));
    frame.maximized = true;
    app.app_mut().set_window_frame(frame);
    app.settle();
    assert!(app.shows(&button("Wiederherstellen")));
    let group = app.node(&Finder::label("Notizen"));
    assert_eq!(
        group.role,
        Role::GenericContainer,
        "the bar is a group named by the title"
    );
}

/// At font scale 2 in the compact density, in dark mode, the bar keeps the host's inset as its
/// height (the content below starts there), and every button stays inside it.
#[test]
fn large_text_compact_and_dark_keep_the_bar_whole() {
    let (mut app, builds) = bar_app(own_frame(":minimize,maximize,close"));
    app.app_mut().set_density(Density::Compact);
    app.app_mut().set_system_dark(true);
    app.app_mut().set_font_scale(2.0);
    app.settle();
    for name in ["Minimize", "Maximize", "Close"] {
        let b = app.node(&button(name)).bounds_dp;
        assert!(
            b.y0 >= 0.0 && b.y1 <= f64::from(BAR_DP) + 0.5,
            "{name}: {b:?}"
        );
    }
    let bar = app.node(&Finder::label("Notes")).bounds_dp;
    assert!((bar.y1 - bar.y0 - f64::from(BAR_DP)).abs() < 0.5, "{bar:?}");
    assert_eq!(builds.get(), 1, "no rebuild of the root");
}
