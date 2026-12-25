//! Density: the widgets read their sizes from the installed look's `Controls`, so a switch from
//! `Touch` to `Compact` resizes them with no rebuild, and a target never falls below the floor.

use std::cell::Cell;
use std::rc::Rc;

use accesskit::Role;
use framebind_core::{
    App, BuildCx, Density, Dimension, EditBuffer, ElementId, LayoutStyle, View, signal,
};
use framebind_test::{Finder, TestApp};

use super::accessibility::tree;
use super::snackbar::snackbar_app;
use super::{FRAME, Slot, app_at, bounds, frame_of, probe, run_frames};
use crate::{
    ButtonVariant, Controls, DEFAULT_LOOK, Look, LookInput, Theme, ThemeSource, button, column,
    icon_button, icons, secret_field, set_look, snackbar, snackbar_host, text_field, theme_source,
};

const SCALE: f32 = 2.0;

/// The five widgets of one root, with the box of each and the count of the root's builds.
struct Page {
    app: App,
    builds: Rc<Cell<u32>>,
    button: Slot,
    icon_button: Slot,
    field: Slot,
    secret: Slot,
    row: Slot,
}

/// A row an app builds from the look's `row_height`: no widget of the crate has a row height
/// of its own, since `virtual_list` takes its rows' height from the caller.
fn look_row(cx: &mut BuildCx) -> ElementId {
    let source = theme_source(cx);
    let row = cx.element();
    cx.bind_layout(row, move || LayoutStyle {
        min_height: Dimension::Dp(source.get().controls.row_height),
        ..LayoutStyle::default()
    });
    row
}

fn page() -> Page {
    let builds = Rc::new(Cell::new(0));
    let slots: [Slot; 5] = std::array::from_fn(|_| Slot::default());
    let (counted, s) = (Rc::clone(&builds), slots.clone());
    let app = app_at(400, SCALE, move || {
        move |cx: &mut BuildCx| {
            counted.set(counted.get() + 1);
            let (plain, hidden) = (
                signal(EditBuffer::new("name")),
                signal(EditBuffer::new("pw")),
            );
            column((
                probe(button("Save"), &s[0]),
                probe(icon_button(icons::PLUS, "Add"), &s[1]),
                probe(text_field(plain), &s[2]),
                probe(secret_field(hidden), &s[3]),
                probe(look_row, &s[4]),
            ))
            .build(cx)
        }
    });
    let [button, icon_button, field, secret, row] = slots;
    Page {
        app,
        builds,
        button,
        icon_button,
        field,
        secret,
        row,
    }
}

/// The heights of the page's five boxes: button, icon button, field, secret field, row.
fn heights(p: &Page) -> [f32; 5] {
    [&p.button, &p.icon_button, &p.field, &p.secret, &p.row].map(|slot| frame_of(&p.app, slot).h)
}

fn switch_density(app: &mut App, density: Density) {
    app.set_density(density);
    let mut ns = 100 * FRAME;
    run_frames(app, &mut ns, 20);
}

#[test]
fn density_switch_changes_controls_without_rebuild() {
    let mut p = page();
    assert_eq!(heights(&p), [44.0, 44.0, 44.0, 44.0, 56.0], "touch");
    switch_density(&mut p.app, Density::Compact);
    // A button, an icon button and a field are the look's control height; a row the look's row
    // height.
    assert_eq!(heights(&p), [32.0, 32.0, 32.0, 32.0, 32.0], "compact");
    switch_density(&mut p.app, Density::Touch);
    assert_eq!(heights(&p), [44.0, 44.0, 44.0, 44.0, 56.0], "touch again");
    assert_eq!(p.builds.get(), 1, "no rebuild");
}

/// The nodes a finger or a pointer taps, with their boxes in dp.
fn tappable_boxes(app: &mut App) -> Vec<(String, f32, f32)> {
    let u = tree(app);
    let tappable = [Role::Button, Role::TextInput, Role::PasswordInput];
    u.nodes
        .iter()
        .filter(|(_, n)| tappable.contains(&n.role()))
        .map(|(id, n)| {
            let r = bounds(&u, *id);
            let name = format!("{:?} {:?}", n.role(), n.label());
            (name, (r.x1 - r.x0) as f32, (r.y1 - r.y0) as f32)
        })
        .collect()
}

/// A page of every tappable widget, in a snackbar host with an action showing.
fn tappable_page() -> App {
    let mut app = app_at(400, SCALE, || {
        let (plain, hidden) = (
            signal(EditBuffer::new("name")),
            signal(EditBuffer::new("pw")),
        );
        snackbar_host(
            column((
                button("Save"),
                button("Tonal").variant(ButtonVariant::Tonal),
                icon_button(icons::PLUS, "Add"),
                text_field(plain),
                secret_field(hidden),
            ))
            .grow(1.0),
        )
    });
    app.update(|| snackbar("Deleted").button("Undo", || ()).show());
    let mut ns = 0;
    run_frames(&mut app, &mut ns, 5);
    app
}

/// The tap area of each tappable widget is at least the look's target: the drawn box is at least
/// the control height (and the target when that is smaller), and `target_reach.rs` pins the
/// outset that makes up the rest.
#[test]
fn targets_meet_each_density_floor() {
    let mut app = tappable_page();
    for (density, floor, token, drawn) in [
        (Density::Touch, 44.0, 48.0, 44.0),
        (Density::Compact, 24.0, 24.0, 32.0),
    ] {
        switch_density(&mut app, density);
        let min_target = default_min_target(&mut app, density);
        assert!(
            min_target >= floor,
            "{density:?}: the token {min_target} is under {floor}"
        );
        assert_eq!(min_target, token, "{density:?}: the default look's token");
        let boxes = tappable_boxes(&mut app);
        assert!(
            boxes.len() >= 7,
            "{density:?}: every tappable widget is found: {boxes:?}"
        );
        for (name, w, h) in boxes {
            assert!(
                w >= min_target.min(drawn) && h >= drawn,
                "{density:?}: {name} is {w} x {h} dp, under {drawn} drawn"
            );
        }
    }
}

/// The default look's smallest target at `density`.
fn default_min_target(app: &mut App, density: Density) -> f32 {
    app.update(|| {
        crate::DEFAULT_LOOK
            .theme(crate::LookInput::new(false, density, false, false, false))
            .controls
            .min_target
    })
}

/// The boxes of the widgets at `Touch` in Soft, in dp (x, y, width, height): a control is as
/// tall as the 44 dp control height (tapped over 48 dp) and a row 56 dp.
#[test]
fn touch_boxes_are_softs_sizes() {
    let p = page();
    let boxes = [&p.button, &p.icon_button, &p.field, &p.secret, &p.row].map(|slot| {
        let f = frame_of(&p.app, slot);
        [f.x, f.y, f.w, f.h]
    });
    assert_eq!(
        boxes,
        [
            [0.0, 0.0, 400.0, 44.0],
            [0.0, 44.0, 44.0, 44.0],
            [0.0, 88.0, 400.0, 44.0],
            [0.0, 132.0, 400.0, 44.0],
            [0.0, 176.0, 400.0, 56.0],
        ]
    );
    let (mut app, _) = snackbar_app(SCALE);
    app.update(|| snackbar("Deleted").button("Undo", || ()).show());
    let mut ns = 0;
    run_frames(&mut app, &mut ns, 5);
    let boxes = tappable_boxes(&mut app);
    assert_eq!(boxes.len(), 1, "the one action: {boxes:?}");
    let (_, w, h) = &boxes[0];
    assert!((w - 59.985).abs() < 0.01, "the action's width: {w}");
    assert_eq!(*h, 48.0, "the action draws its whole tap area");
}

/// Controls as `DEFAULT_LOOK` makes them, with `min_target` replaced.
fn with_target(base: Theme, min_target: f32) -> Theme {
    let k = base.controls;
    base.with_controls(Controls::new(
        min_target,
        k.control_height,
        k.row_height,
        k.border_width,
        k.separator_width,
        k.focus_ring_width,
        k.focus_ring_offset,
    ))
}

fn tiny_target(_: LookInput, base: Theme) -> Theme {
    with_target(base, 10.0)
}

fn nan_target(_: LookInput, base: Theme) -> Theme {
    with_target(base, f32::NAN)
}

fn infinite_target(_: LookInput, base: Theme) -> Theme {
    with_target(base, f32::INFINITY)
}

fn large_target(_: LookInput, base: Theme) -> Theme {
    with_target(base, 60.0)
}

/// The smallest target the app's `ThemeSource` gives under `look` at `density`.
fn target_under(look: Look, density: Density) -> f32 {
    let given: Rc<Cell<Option<ThemeSource>>> = Rc::default();
    let slot = Rc::clone(&given);
    let mut app = TestApp::new(move || {
        move |cx: &mut BuildCx| -> ElementId {
            slot.set(Some(theme_source(cx)));
            column((button("Go"),)).build(cx)
        }
    });
    app.update(|| set_look(look));
    app.app_mut().set_density(density);
    app.settle();
    let source = given.get().expect("built");
    app.update(|| source.get().controls.min_target)
}

#[test]
fn a_look_cannot_set_a_target_under_the_floor() {
    let floors = [(Density::Touch, 44.0), (Density::Compact, 24.0)];
    for (density, floor) in floors {
        for (name, adjust) in [
            ("10 dp", tiny_target as fn(LookInput, Theme) -> Theme),
            ("NaN", nan_target),
            ("infinite", infinite_target),
        ] {
            let look = DEFAULT_LOOK.with_adjust(adjust);
            assert_eq!(target_under(look, density), floor, "{name}, {density:?}");
        }
        let kept = target_under(DEFAULT_LOOK.with_adjust(large_target), density);
        assert_eq!(kept, 60.0, "a target over the floor is kept, {density:?}");
    }
}

#[test]
fn a_density_switch_leaves_steady_frames_and_rest() {
    let mut app = TestApp::new(|| {
        |cx: &mut BuildCx| {
            let buffer = signal(EditBuffer::new("name"));
            column((button("Go"), text_field(buffer))).build(cx)
        }
    });
    app.settle();
    app.app_mut().set_density(Density::Compact);
    app.settle();
    app.assert_steady();
    app.assert_at_rest();
    app.app_mut().set_density(Density::Touch);
    app.settle();
    app.assert_steady();
    app.assert_at_rest();
}

/// A page of a measured list, a slider and a field lives through a change of density:
/// each takes the new sizes and no row is built again. The list's scroll bar is the only
/// element made: its three elements at `Compact`, none at `Touch`.
#[test]
fn a_list_lives_through_a_density_change() {
    let built = Rc::new(Cell::new(0_u32));
    let count = Rc::clone(&built);
    let mut app = TestApp::new(move || {
        move |cx: &mut BuildCx| {
            let buffer = signal(EditBuffer::new("name"));
            let count = Rc::clone(&count);
            let rows = crate::virtual_list(
                || 4,
                56.0,
                move |index| {
                    count.set(count.get() + 1);
                    crate::list_row(format!("Row {index}"))
                },
            )
            .measured();
            column((
                column((rows,)).grow(1.0),
                crate::slider("Number").value(|| 3.0),
                text_field(buffer),
            ))
            .grow(1.0)
            .build(cx)
        }
    });
    app.settle();
    let tall = |app: &mut TestApp, name: &str| {
        let b = app.node(&Finder::label(name)).bounds_dp;
        (b.y1 - b.y0) as f32
    };
    let (rows, elements) = (built.get(), app.counts().live_elements);
    assert_eq!(rows, 4);
    for density in [Density::Compact, Density::Touch] {
        app.app_mut().set_density(density);
        app.settle();
        let theme = DEFAULT_LOOK.theme(LookInput::new(false, density, false, false, false));
        for index in 0..4 {
            let want = crate::list_row_height(&theme, 1.0, 1);
            let drawn = tall(&mut app, &format!("Row {index}"));
            assert!((drawn - want).abs() < 0.75, "{density:?}: {drawn}, {want}");
        }
        assert!(tall(&mut app, "Number") >= theme.controls.min_target);
        let field = app.node(&Finder::role(Role::TextInput));
        let high = (field.bounds_dp.y1 - field.bounds_dp.y0) as f32;
        let least = theme.controls.control_height;
        assert!(high >= least, "{density:?}: {high}, {least}");
        let kept = |n: &accesskit::Node| n.value() == Some("name");
        let text = app
            .tree()
            .nodes
            .iter()
            .any(|(id, n)| *id == field.id && kept(n));
        assert!(text, "{density:?}: the field keeps its text");
        assert_eq!(built.get(), rows, "{density:?}: no row is built again");
        let bar = if density == Density::Compact { 3 } else { 0 };
        assert_eq!(app.counts().live_elements, elements + bar, "{density:?}");
    }
}
