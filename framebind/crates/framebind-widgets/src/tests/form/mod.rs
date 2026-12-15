//! Milestone 2.5 part E: what a sign-in form needs (an enabled switch on a button, …), each
//! against the component contract (`docs/component-contract.md`).

use accesskit::{NodeId, Rect, Role, TreeUpdate};
use framebind_core::testing::AppCounts;
use framebind_core::{App, PointerEvent, PointerPhase, View};

use super::accessibility::{all, tree};
use super::painter;

mod button_enabled;
mod field_copy;
mod field_enabled;
mod field_error;
mod field_focus;
mod field_read_only;
mod field_reveal;
mod field_reveal_label;
mod field_text_values;
mod icon_button_enabled;

const FRAME_NS: i64 = 16_666_667;

/// An app `w` × 800 dp at `scale` over `root`, painted once.
fn app_at<V: View + 'static>(w: u32, scale: f32, root: impl FnOnce() -> V + 'static) -> App {
    let mut app = App::new(painter(), root);
    app.set_viewport((w as f32 * scale) as u32, (800.0 * scale) as u32, scale);
    app.frame(0).expect("first frame");
    app
}

/// A node's bounds.
fn bounds(u: &TreeUpdate, id: NodeId) -> Rect {
    u.nodes
        .iter()
        .find(|(n, _)| *n == id)
        .and_then(|(_, n)| n.bounds())
        .expect("a node with bounds")
}

/// A press and its release at (`x`, `y`), in pixels.
fn tap(app: &mut App, x: f32, y: f32) {
    app.pointer(PointerEvent::touch(PointerPhase::Down, 0, x, y, 0));
    app.pointer(PointerEvent::touch(PointerPhase::Up, 0, x, y, 0));
}

/// The middle of `r`.
fn middle(r: Rect) -> (f32, f32) {
    (((r.x0 + r.x1) / 2.0) as f32, ((r.y0 + r.y1) / 2.0) as f32)
}

/// The middle of the secret field's eye (the one toggle button in the tree), in dp.
fn eye_middle(app: &mut App) -> (f32, f32) {
    let u = tree(app);
    let eye = all(&u, Role::Button)
        .into_iter()
        .find(|(_, n)| n.toggled().is_some())
        .and_then(|(_, n)| n.bounds())
        .expect("the eye");
    middle(eye)
}

/// Taps the middle of the eye, then draws a frame.
fn tap_eye(app: &mut App) {
    let (x, y) = eye_middle(app);
    tap(app, x, y);
    app.frame(FRAME_NS);
}

/// Draws steady frames and asserts that none touched what could allocate: no reactive node
/// made, nothing measured or laid out again, the same scene in the same room (rule 6, the
/// step-pinning way, as `assert_steady` in `examples/widget-pack/src/tests/mod.rs`), and that the
/// app asks for no frame at rest.
fn assert_steady(app: &mut App) {
    let mut now = 0;
    let mut frame = |app: &mut App| {
        now += FRAME_NS;
        app.repaint_all();
        let drawn = app.frame(now).expect("invalidated");
        assert!(!drawn.wants_next, "asks for no next frame");
        let seen = (
            drawn.scene.instance_counts(),
            drawn.scene.instance_capacities(),
        );
        app.recycle_scene(drawn.scene);
        seen
    };
    // Warm up: the first frames lay the text out, subscribe the reads, grow the scene.
    frame(app);
    let seen = frame(app);
    let nodes = AppCounts::of(app).live_reactive_nodes;
    let (measures, layouts) = (
        AppCounts::of(app).measure_calls,
        AppCounts::of(app).layout_passes,
    );
    for _ in 0..10 {
        assert_eq!(frame(app), seen, "the same scene, in the same room");
    }
    assert_eq!(
        AppCounts::of(app).live_reactive_nodes,
        nodes,
        "no reactive node made"
    );
    assert_eq!(
        AppCounts::of(app).measure_calls,
        measures,
        "nothing measured again"
    );
    assert_eq!(
        AppCounts::of(app).layout_passes,
        layouts,
        "nothing laid out again"
    );
    assert!(app.frame(now + FRAME_NS).is_none(), "no frame at rest");
}
