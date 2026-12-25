//! The avatar: a circle with two initials or, selected, a check. Its tree, its drawing in both
//! densities, its initials at a large font scale, and rule 11 at rest and on a change.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use accesskit::Role;
use framebind_core::testing;
use framebind_core::{BuildCx, Density, ElementId, Signal, View, signal};
use framebind_render::instances::QuadInstance;
use framebind_test::{Finder, TestApp, TestAppConfig, heap};

use super::{premul, quads};
use crate::{avatar, column, default_theme, list_row, list_section};

const SCALE: f32 = 2.0;

fn config() -> TestAppConfig {
    TestAppConfig {
        width_px: 800,
        height_px: 1600,
        scale: SCALE,
        ..TestAppConfig::default()
    }
}

/// An avatar "AB" with its selection and its build count.
struct Fixture {
    app: TestApp,
    selected: Signal<bool>,
    builds: Rc<Cell<u32>>,
}

fn fixture() -> Fixture {
    let builds = Rc::new(Cell::new(0));
    let slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let (count, keep) = (builds.clone(), slot.clone());
    let app = TestApp::from_config(config(), move || {
        let selected = signal(false);
        keep.set(Some(selected));
        move |cx: &mut BuildCx| -> ElementId {
            count.set(count.get() + 1);
            column((avatar("AB").selected(move || selected.get()),)).build(cx)
        }
    });
    Fixture {
        app,
        selected: slot.get().expect("built"),
        builds,
    }
}

/// The circle: the quad as wide as the look's avatar, in dp.
fn circle(app: &TestApp, side: f32) -> Option<QuadInstance> {
    quads(app)
        .into_iter()
        .find(|q| q.bounds[2] == side * SCALE && q.bounds[3] == side * SCALE)
}

fn glyph_colors(app: &TestApp) -> Vec<[f32; 4]> {
    testing::instances(app.scene())
        .glyphs
        .iter()
        .map(|g| g.color)
        .collect()
}

// ---- the tree ----

#[test]
fn avatar_in_a_row_is_hidden() {
    let mut app = TestApp::from_config(config(), || {
        column((list_section(
            "People",
            vec![list_row("Ana Brown").leading(avatar("AB"))],
        ),))
    });
    assert_eq!(app.nodes(&Finder::role(Role::Image)).len(), 0, "no image");
    assert_eq!(app.nodes(&Finder::label("AB")).len(), 0, "no initials");
    assert_eq!(app.nodes(&Finder::role(Role::Label)).len(), 0);
    app.node(&Finder::label("Ana Brown").and_role(Role::ListItem));
    let mut alone = TestApp::from_config(config(), || column((avatar("CD"),)));
    assert_eq!(alone.nodes(&Finder::role(Role::Image)).len(), 0);
    assert_eq!(alone.nodes(&Finder::role(Role::Label)).len(), 0);
}

#[test]
fn labelled_avatar_is_a_named_image() {
    let mut app = TestApp::from_config(config(), || {
        column((avatar("AB").label("Ana Brown").selected(|| true),))
    });
    let named = Finder::label("Ana Brown").and_role(Role::Image);
    assert_eq!(app.nodes(&named).len(), 1, "one named image");
    assert_eq!(
        app.nodes(&Finder::label("AB")).len(),
        0,
        "the initials are not read"
    );
    assert_eq!(
        app.nodes(&Finder::role(Role::Image)).len(),
        1,
        "the check is not another"
    );
    assert_eq!(app.nodes(&Finder::role(Role::Label)).len(), 0);
}

// ---- the drawing ----

#[test]
fn avatar_is_a_circle_with_the_looks_size_and_line() {
    for (density, side) in [(Density::Touch, 40.0), (Density::Compact, 22.0)] {
        for dark in [false, true] {
            let mut f = fixture();
            f.app.app_mut().set_density(density);
            f.app.app_mut().set_system_dark(dark);
            f.app.settle();
            let t = theme_at(dark, density);
            assert_eq!(t.controls.list.avatar_size, side);
            let q = circle(&f.app, side).expect("the circle");
            assert_eq!(q.radii, [side / 2.0 * SCALE; 4], "{density:?}: a circle");
            assert_eq!(q.fill, premul(t.colors.fill), "Fill, dark {dark}");
            assert_eq!(q.border, premul(t.colors.separator), "the Separator line");
            assert_eq!(q.border_width, t.controls.separator_width * SCALE);
        }
    }
}

/// The default look's theme at `density`.
fn theme_at(dark: bool, density: Density) -> crate::Theme {
    crate::DEFAULT_LOOK.theme(crate::LookInput::new(dark, density, false, false, false))
}

#[test]
fn initials_are_muted_and_a_check_replaces_them() {
    let mut f = fixture();
    let c = default_theme(false).colors;
    let colors = |f: &Fixture| glyph_colors(&f.app);
    assert!(
        colors(&f).contains(&premul(c.on_surface_muted)),
        "the initials"
    );
    assert!(
        !colors(&f).contains(&premul(c.on_primary)),
        "no check at rest"
    );
    let selected = f.selected;
    f.app.update(|| selected.set(true));
    f.app.settle();
    assert!(colors(&f).contains(&premul(c.on_primary)), "the check");
    assert!(
        !colors(&f).contains(&premul(c.on_surface_muted)),
        "no initials"
    );
}

#[test]
fn selected_avatar_draws_the_check() {
    let mut f = fixture();
    let c = default_theme(false).colors;
    let selected = f.selected;
    let checks = |f: &Fixture| {
        glyph_colors(&f.app)
            .iter()
            .filter(|g| **g == premul(c.on_primary))
            .count()
    };
    assert_eq!(checks(&f), 0, "unselected");
    f.app.update(|| selected.set(true));
    f.app.settle();
    assert_eq!(checks(&f), 1, "selected: one check");
    let q = circle(&f.app, 40.0).expect("the circle");
    assert_eq!(q.fill, premul(c.primary_fill), "PrimaryFill");
    assert_eq!(q.border, premul(c.primary_fill), "and its line");
    f.app.update(|| selected.set(false));
    f.app.settle();
    assert_eq!(checks(&f), 0, "unselected again");
    assert_eq!(circle(&f.app, 40.0).expect("circle").fill, premul(c.fill));
}

#[test]
fn initials_follow_font_scale_without_rebuild() {
    let mut f = fixture();
    let glyph_height = |f: &Fixture| -> f32 {
        testing::instances(f.app.scene())
            .glyphs
            .iter()
            .map(|g| g.bounds[3])
            .fold(0.0, f32::max)
    };
    let plain = glyph_height(&f);
    for font_scale in [2.0, 3.0] {
        f.app.app_mut().set_font_scale(font_scale);
        f.app.settle();
        let q = circle(&f.app, 40.0).expect("the circle stays 40 dp");
        assert_eq!(
            q.bounds[2],
            40.0 * SCALE,
            "fixed by the token at {font_scale}"
        );
        assert!(
            glyph_height(&f) > plain,
            "the initials grow at {font_scale}"
        );
        for g in &testing::instances(f.app.scene()).glyphs {
            let (x0, y0) = (q.bounds[0], q.bounds[1]);
            let (x1, y1) = (x0 + q.bounds[2], y0 + q.bounds[3]);
            assert!(
                g.clip[0] >= x0 - 0.5
                    && g.clip[1] >= y0 - 0.5
                    && g.clip[0] + g.clip[2] <= x1 + 0.5
                    && g.clip[1] + g.clip[3] <= y1 + 0.5,
                "clipped to the circle at {font_scale}: {:?} in {:?}",
                g.clip,
                q.bounds
            );
        }
    }
    assert_eq!(f.builds.get(), 1, "built once");
}

#[test]
fn dark_mode_repaints_the_avatar_without_rebuild() {
    let mut f = fixture();
    let elements = f.app.counts().live_elements;
    f.app.app_mut().set_system_dark(true);
    f.app.settle();
    assert_eq!(
        circle(&f.app, 40.0).expect("the circle").fill,
        premul(default_theme(true).colors.fill)
    );
    f.app.app_mut().set_density(Density::Compact);
    f.app.settle();
    assert!(circle(&f.app, 22.0).is_some(), "the compact size");
    assert_eq!(f.builds.get(), 1, "built once");
    assert_eq!(f.app.counts().live_elements, elements);
}

// ---- rule 11 ----

#[test]
fn avatar_at_rest_wants_no_frame() {
    let mut f = fixture();
    f.app.settle();
    f.app.assert_steady();
    f.app.assert_at_rest();
}

/// The heap operations of the frame after a selection change, both ways. Found by running the
/// test once (35 and 18 before effect and memo reruns kept their lists' room, 2026-12-17).
const SELECT_FRAME_OPS: u64 = 17;
const DESELECT_FRAME_OPS: u64 = 0;

#[test]
fn selection_change_costs_its_pinned_count() {
    let mut f = fixture();
    f.app.settle();
    let selected = f.selected;
    let ops = RefCell::new(Vec::new());
    for next in [true, false] {
        // The change reruns the bindings in `update`, and the frame draws them: both are counted.
        let (drawn, count) = heap::count(|| {
            f.app.update(|| selected.set(next));
            f.app.frame()
        });
        assert!(drawn);
        ops.borrow_mut().push(count);
        f.app.settle();
        f.app.assert_steady();
    }
    assert_eq!(*ops.borrow(), [SELECT_FRAME_OPS, DESELECT_FRAME_OPS]);
}
