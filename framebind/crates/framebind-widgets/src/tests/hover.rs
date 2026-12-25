//! The hover fill and the focus-ring tokens of every widget that can be tapped: which colour each
//! one shows under the pointer, how the fill starts, ends and gives way to a press, the cursor of a
//! text field, and what a hover costs. The tests install a look whose hover, press and ring tokens
//! differ from every other colour and from each other, so a widget that reads another token draws a
//! colour no test expects.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::testing;
use framebind_core::{
    Align, BuildCx, Cursor, Density, EditBuffer, ElementId, Key, KeyEvent, Modifiers, PointerEvent,
    PointerKind, PointerPhase, Rgba, Signal, View, signal,
};
use framebind_render::instances::QuadInstance;
use framebind_test::{Finder, TestApp, TestAppConfig, heap};

use super::{close_to, premul, quads};
use crate::hover::{blended, half_way, over};
use crate::{
    ButtonVariant, ColorRole, Look, LookInput, Material, Materials, SPACE, Theme, button, chip,
    column, default_theme, icon_button, icons, list_row, notice, search_field, secret_field,
    segment, segmented, set_look, show_when, snackbar, snackbar_host, switch, switch_row, tab_bar,
    text_field,
};

const SCALE: f32 = 2.0;

const HOVER: Rgba = Rgba(10, 200, 30, 255);
const SURFACE_PRESSED: Rgba = Rgba(11, 20, 230, 255);
const FILL_PRESSED: Rgba = Rgba(210, 21, 32, 255);
const DANGER_HOVER: Rgba = Rgba(213, 120, 33, 255);
const SWITCH_OFF_HOVER: Rgba = Rgba(14, 122, 134, 255);
const FIELD_BORDER_HOVER: Rgba = Rgba(215, 23, 135, 255);
const FOCUS: Rgba = Rgba(116, 24, 236, 255);
const GAP: Rgba = Rgba(250, 251, 240, 255);
const RING_WIDTH: f32 = 3.0;
const RING_OFFSET: f32 = 4.0;

/// The default look with the colours above, and a ring of another width and offset with a gap. Its
/// `Surface` is the gap's colour.
fn marked_theme(input: LookInput) -> Theme {
    let base = default_theme(input.dark);
    let colors = base
        .colors
        .with_role(ColorRole::Hover, HOVER)
        .with_role(ColorRole::SurfacePressed, SURFACE_PRESSED)
        .with_role(ColorRole::FillPressed, FILL_PRESSED)
        .with_role(ColorRole::DangerHover, DANGER_HOVER)
        .with_role(ColorRole::SwitchOffHover, SWITCH_OFF_HOVER)
        .with_role(ColorRole::FieldBorderHover, FIELD_BORDER_HOVER)
        .with_role(ColorRole::Focus, FOCUS)
        .with_role(ColorRole::Surface, GAP);
    let mut controls = base.controls.with_focus_ring_gap(true);
    controls.focus_ring_width = RING_WIDTH;
    controls.focus_ring_offset = RING_OFFSET;
    // The bar and the search field sit on colours of their own, so a ring's gap tells them apart.
    let mut materials: Materials = base.materials;
    materials.bar = Material::Solid(ColorRole::Separator);
    materials.sheet = Material::Solid(ColorRole::Background);
    controls.search.fill = ColorRole::Fill;
    Theme::new(colors, base.type_scale, base.space, base.radius)
        .with_controls(controls)
        .with_materials(materials)
        .with_levels(base.levels)
}

/// `view` in a column with room around it for a focus ring, at rest in the look above.
fn app<V: View + 'static>(view: impl FnOnce() -> V + 'static) -> TestApp {
    let config = TestAppConfig {
        width_px: 800,
        height_px: 1200,
        scale: SCALE,
        ..TestAppConfig::default()
    };
    let mut app = TestApp::from_config(config, move || column((view(),)).padding(SPACE.xl));
    app.update(|| set_look(Look::new(marked_theme)));
    app.settle();
    app
}

/// How many quads are filled with exactly `color`.
fn filled(app: &TestApp, color: Rgba) -> usize {
    quads(app)
        .iter()
        .filter(|q| (0..4).all(|i| close_to(q.fill[i], premul(color)[i], 1e-4)))
        .count()
}

fn middle(app: &mut TestApp, find: &Finder) -> (f32, f32) {
    app.node(find).middle_dp()
}

/// Moves the pointer to the middle of the node and lets the fill reach its end.
fn hover(app: &mut TestApp, find: &Finder) {
    let (x, y) = middle(app, find);
    app.hover(x, y);
    app.settle();
}

/// The mouse's primary button at the node's middle.
fn mouse(app: &mut TestApp, find: &Finder, phase: PointerPhase) {
    let (x, y) = middle(app, find);
    let now = app.now_ns();
    app.app_mut().pointer(
        PointerEvent::touch(phase, 0, x * SCALE, y * SCALE, now).with_kind(PointerKind::Mouse),
    );
    app.settle();
}

fn plain() -> impl View + 'static {
    button("Go").variant(ButtonVariant::Plain).on_tap(|| {})
}

fn go() -> Finder {
    Finder::label("Go")
}

#[test]
fn hovered_button_shows_the_hover_fill() {
    let mut app = app(plain);
    let (x, y) = middle(&mut app, &go());
    assert_eq!(filled(&app, HOVER), 0, "at rest");
    app.hover(x, y);
    assert!(app.frame(), "the fill starts");
    let alphas: Vec<f32> = quads(&app).iter().map(|q| q.fill[3]).collect();
    assert!(
        alphas.iter().any(|&a| a > 0.0 && a < 1.0),
        "the fill fades in: {alphas:?}"
    );
    app.settle();
    assert_eq!(filled(&app, HOVER), 1, "the fill at its end");
}

#[test]
fn each_button_variant_has_its_hover_fill() {
    let c = marked_theme(LookInput::new(false, Density::Touch, false, false, false)).colors;
    for (variant, want) in [
        (
            ButtonVariant::Filled,
            half_way(Some(c.primary_fill), c.primary_pressed),
        ),
        (ButtonVariant::Tonal, HOVER),
        (ButtonVariant::Plain, HOVER),
        (ButtonVariant::Danger, DANGER_HOVER),
    ] {
        let mut app = app(move || button("Go").variant(variant).on_tap(|| {}));
        assert_eq!(filled(&app, want), 0, "{variant:?} at rest");
        hover(&mut app, &go());
        assert_eq!(filled(&app, want), 1, "{variant:?}");
        let mut app = self::app(move || {
            icon_button(icons::PLUS, "Go")
                .variant(variant)
                .on_tap(|| {})
        });
        hover(&mut app, &go());
        assert_eq!(filled(&app, want), 1, "{variant:?} icon button");
    }
}

/// The default look's dark tonal button rests on `Fill`, which that look draws in the colour of
/// `Hover`: the hover is still seen there, and is not the press.
#[test]
fn a_tonal_button_on_fill_shows_its_hover() {
    let mut app = app(|| button("Go").variant(ButtonVariant::Tonal).on_tap(|| {}));
    app.update(|| set_look(crate::SOFT));
    app.app_mut().set_system_dark(true);
    app.settle();
    let c = default_theme(true).colors;
    assert_eq!(filled(&app, c.fill), 1, "at rest");
    hover(&mut app, &go());
    let want = half_way(Some(c.fill), c.outline);
    assert!(want != c.fill && want != c.outline);
    assert_eq!(filled(&app, want), 1, "hovered");
}

#[test]
fn hover_ends_when_the_pointer_leaves() {
    let mut app = app(plain);
    let rest = quads(&app);
    hover(&mut app, &go());
    assert_eq!(filled(&app, HOVER), 1);
    // Off the button, on nothing.
    app.hover(1.0, 1.0);
    assert!(app.frame(), "the fill fades out");
    assert_eq!(filled(&app, HOVER), 0, "already weaker");
    app.settle();
    assert_eq!(quads(&app).len(), rest.len(), "moved off it");
    hover(&mut app, &go());
    app.hover_end();
    app.settle();
    assert_eq!(quads(&app).len(), rest.len(), "left the window");
    app.assert_at_rest();
}

#[test]
fn hover_fill_yields_to_the_press_fill() {
    let mut app = app(plain);
    hover(&mut app, &go());
    mouse(&mut app, &go(), PointerPhase::Down);
    assert_eq!(filled(&app, SURFACE_PRESSED), 1, "pressed");
    assert_eq!(filled(&app, HOVER), 0);
    mouse(&mut app, &go(), PointerPhase::Up);
    assert_eq!(filled(&app, HOVER), 1, "still under the pointer");
    assert_eq!(filled(&app, SURFACE_PRESSED), 0);
}

#[test]
fn a_tap_by_touch_shows_no_hover() {
    let mut app = app(plain);
    app.tap(&go());
    app.settle();
    assert_eq!(filled(&app, HOVER), 0);
}

#[test]
fn a_disabled_button_shows_no_hover() {
    let keep: Rc<Cell<Option<Signal<bool>>>> = Rc::default();
    let slot = keep.clone();
    let mut app = app(move || {
        move |cx: &mut BuildCx| -> ElementId {
            let on = signal(false);
            slot.set(Some(on));
            button("Go")
                .variant(ButtonVariant::Plain)
                .on_tap(|| {})
                .enabled(on)
                .build(cx)
        }
    });
    hover(&mut app, &go());
    assert_eq!(visible_fills(&app), 0, "disabled");
    // The pointer is still over it when it is enabled.
    let on = keep.get().expect("built");
    app.update(|| on.set(true));
    app.settle();
    assert_eq!(filled(&app, HOVER), 1, "enabled");
    // A button that has nothing to run.
    let mut app = self::app(|| button("Go").variant(ButtonVariant::Plain));
    hover(&mut app, &go());
    assert_eq!(visible_fills(&app), 0, "no tap");
}

/// The quads with a fill that is not clear.
fn visible_fills(app: &TestApp) -> usize {
    quads(app).iter().filter(|q| q.fill[3] > 0.0).count()
}

#[test]
fn every_tappable_widget_shows_its_hover() {
    let c = default_theme(false).colors;
    assert_hover("chip", || chip("Go").on_tap(|| {}), HOVER);
    assert_hover("list row", || list_row("Go").on_tap(|| {}), HOVER);
    assert_hover(
        "chosen list row",
        || list_row("Go").selected(|| true).on_tap(|| {}),
        c.accent_tint_strong,
    );
    assert_hover("switch row", || switch_row("Go").on_change(|_| {}), HOVER);
    assert_hover(
        "switch",
        || switch("Go").on_change(|_| {}),
        SWITCH_OFF_HOVER,
    );
    assert_hover(
        "segment",
        || {
            segmented([segment("Rest"), segment("Go")])
                .selected(|| 0)
                .on_change(|_| {})
        },
        HOVER,
    );
    assert_hover(
        "notice button",
        || notice("Text").button("Go", || {}),
        half_way(None, FILL_PRESSED),
    );
    assert_hover("tab", tabs, HOVER);
}

fn assert_hover<V: View + 'static>(what: &str, view: impl FnOnce() -> V + 'static, want: Rgba) {
    let mut app = app(view);
    let before = filled(&app, want);
    let counts = app.counts();
    hover(&mut app, &go());
    assert_eq!(filled(&app, want), before + 1, "{what}, hovered");
    let after = app.counts();
    assert_eq!(after.measure_calls, counts.measure_calls, "{what}: text");
    assert_eq!(after.layout_passes, counts.layout_passes, "{what}: layout");
    app.hover_end();
    app.settle();
    assert_eq!(filled(&app, want), before, "{what}, left");
    app.assert_at_rest();
}

#[test]
fn a_chosen_chip_and_segment_keep_their_fill() {
    let mut on = app(|| chip("Go").selected(|| true).on_tap(|| {}));
    hover(&mut on, &go());
    assert_eq!(filled(&on, HOVER), 0, "chip");
    assert_eq!(filled(&on, default_theme(false).colors.chip_on), 1, "chip");
    let mut on = app(|| {
        segmented([segment("Go"), segment("Rest")])
            .selected(|| 0)
            .on_change(|_| {})
    });
    hover(&mut on, &go());
    assert_eq!(filled(&on, HOVER), 0, "segment");
}

#[test]
fn a_hovered_segment_reads_in_the_text_colour() {
    let mut app = app(|| {
        segmented([segment("Rest"), segment("Go")])
            .selected(|| 0)
            .on_change(|_| {})
    });
    let in_text = |app: &TestApp| {
        let want = premul(default_theme(false).colors.on_surface);
        testing::instances(app.scene())
            .glyphs
            .iter()
            .filter(|g| g.color == want)
            .count()
    };
    let before = in_text(&app);
    hover(&mut app, &go());
    assert_eq!(in_text(&app), before + "Go".len(), "the hovered label too");
}

#[test]
fn a_hovered_snackbar_action_shows_a_fill() {
    let mut app = app(|| snackbar_host(crate::text("Page")));
    app.update(|| snackbar("Deleted").button("Go", || {}).show());
    app.settle();
    let c = default_theme(false).colors;
    let want = half_way(None, c.on_surface_muted);
    assert_eq!(filled(&app, want), 0);
    hover(&mut app, &go());
    assert_eq!(filled(&app, want), 1);
}

#[test]
fn field_sets_the_text_cursor() {
    let mut app = app(|| {
        |cx: &mut BuildCx| -> ElementId {
            let word = signal(EditBuffer::new("word"));
            let secret = signal(EditBuffer::new_secret());
            column((
                text_field(word).placeholder("Name"),
                secret_field(secret).placeholder("Password"),
                search_field(word),
            ))
            .gap(SPACE.l)
            .build(cx)
        }
    });
    let cursor = |app: &mut TestApp, find: &Finder| {
        hover(app, find);
        app.app().cursor()
    };
    let name = Finder::label("Name");
    assert_eq!(cursor(&mut app, &name), Cursor::Text);
    let secret = Finder::label("Password");
    assert_eq!(cursor(&mut app, &secret), Cursor::Text, "secret field");
    // The buttons inside a field are no text.
    let eye = Finder::label("Show password");
    assert_eq!(cursor(&mut app, &eye), Cursor::Default, "the eye");
    let clear = Finder::label("Clear search");
    assert_eq!(
        cursor(&mut app, &clear),
        Cursor::Default,
        "the clear button"
    );
    app.hover_end();
    assert_eq!(app.app().cursor(), Cursor::Default);
}

#[test]
fn a_hovered_field_strengthens_its_border() {
    let mut app = app(|| {
        |cx: &mut BuildCx| -> ElementId {
            text_field(signal(EditBuffer::new("word")))
                .placeholder("Name")
                .build(cx)
        }
    });
    let edges = |app: &TestApp, color: Rgba| {
        quads(app)
            .iter()
            .filter(|q| q.border == premul(color))
            .count()
    };
    let name = Finder::label("Name");
    assert_eq!(edges(&app, FIELD_BORDER_HOVER), 0);
    hover(&mut app, &name);
    assert_eq!(edges(&app, FIELD_BORDER_HOVER), 1, "hovered");
    app.tap(&name);
    app.settle();
    assert_eq!(edges(&app, FIELD_BORDER_HOVER), 0, "focused");
}

/// The heap operations of a button's whole hover fill: the event that enters it and every frame
/// until the fill rests, 8 writes of a signal that rerun one binding: none, what any such write
/// costs (`hover_heap.rs` in `framebind-test`): each write reuses its box and the rerun touches
/// no heap. Found by running the test once; 80 before effect reruns kept their lists' room
/// (2026-12-17), then 16 before a set reused its box (2026-12-18). Another widget's fill is
/// compared with this one, and the test checks that the fill is drawn.
const BUTTON_HOVER_OPS: u64 = 0;

/// The frames of one 120 ms fill that draw, one every 16.7 ms. The eighth frame brings the strength
/// from 0.99998 to 1, which is the same colour, so it draws nothing.
const FILL_FRAMES: u32 = 7;

/// Draws frames until one does not draw, and shows `seen` each one that did. A fill that never ends
/// fails here in place of hanging.
pub(super) fn draw_to_rest(app: &mut TestApp, mut seen: impl FnMut(&TestApp)) {
    for _ in 0..=2 * FILL_FRAMES {
        if !app.frame() {
            return;
        }
        seen(app);
    }
    panic!("the fill never ends");
}

#[test]
fn hover_states_allocate_nothing_at_rest() {
    let mut app = app(plain);
    let (x, y) = middle(&mut app, &go());
    // Once there and back: the first fill makes what every later one uses again.
    app.hover(x, y);
    app.settle();
    app.hover_end();
    app.settle();
    let nodes = app.counts().live_reactive_nodes;
    let ((), ops) = heap::count(|| {
        app.hover(x, y);
        draw_to_rest(&mut app, |_| {});
    });
    assert_eq!(ops, BUTTON_HOVER_OPS, "the whole fill");
    assert_eq!(filled(&app, HOVER), 1, "the fill is drawn");
    for step in 1..=10_u8 {
        let (drawn, ops) = heap::count(|| {
            app.hover(x + f32::from(step), y);
            app.frame()
        });
        assert!(!drawn, "move {step} draws nothing");
        assert_eq!(ops, 0, "move {step}");
    }
    app.assert_steady();
    assert_eq!(app.counts().live_reactive_nodes, nodes, "no node made");
}

#[test]
fn hover_fill_settles_then_wants_no_frame() {
    let mut app = app(plain);
    let (x, y) = middle(&mut app, &go());
    app.hover(x, y);
    let mut strengths: Vec<f32> = Vec::new();
    draw_to_rest(&mut app, |app| {
        let strongest = quads(app).iter().map(|q| q.fill[3]).fold(0.0, f32::max);
        strengths.push(strongest);
    });
    assert_eq!(strengths.len() as u32, FILL_FRAMES, "{strengths:?}");
    assert!(strengths.is_sorted(), "{strengths:?}");
    assert!(strengths[0] < 1.0, "{strengths:?}");
    assert_eq!(filled(&app, HOVER), 1, "the end value, exactly");
    app.assert_at_rest();
}

#[test]
fn a_pointer_that_passes_moves_the_fill() {
    let mut app = app(|| {
        column((
            button("One").variant(ButtonVariant::Plain).on_tap(|| {}),
            button("Go").variant(ButtonVariant::Plain).on_tap(|| {}),
        ))
        .gap(SPACE.l)
    });
    let (x, y) = middle(&mut app, &Finder::label("One"));
    app.hover(x, y);
    app.frames(2);
    let (x, y) = middle(&mut app, &go());
    app.hover(x, y);
    app.frame();
    let shown = quads(&app).iter().filter(|q| q.fill[3] > 0.0).count();
    assert_eq!(shown, 2, "one fades out while the other fades in");
    app.settle();
    assert_eq!((visible_fills(&app), filled(&app, HOVER)), (1, 1));
}

#[test]
fn removing_a_hovered_button_ends_its_fill() {
    let keep: Rc<Cell<Option<Signal<bool>>>> = Rc::default();
    let slot = keep.clone();
    let mut app = app(move || {
        move |cx: &mut BuildCx| -> ElementId {
            let shown = signal(true);
            slot.set(Some(shown));
            show_when(move || shown.get(), plain).build(cx)
        }
    });
    let (x, y) = middle(&mut app, &go());
    app.hover(x, y);
    app.frames(2);
    let shown = keep.get().expect("built");
    app.update(|| shown.set(false));
    app.settle();
    app.assert_at_rest();
}

/// The ring and the gap the app draws now, as (bounds, border width) in px.
fn ring_and_gap(app: &TestApp, gap: Rgba) -> (Vec<QuadInstance>, Vec<QuadInstance>) {
    let edge = |color: Rgba| -> Vec<QuadInstance> {
        quads(app)
            .into_iter()
            .filter(|q| q.fill[3] == 0.0 && q.border == premul(color) && q.border_width > 0.0)
            .collect()
    };
    (edge(FOCUS), edge(gap))
}

fn assert_ring(what: &str, app: &mut TestApp, find: &Finder, gap: Rgba) {
    let node = app.node(find);
    let width = (node.bounds_dp.x1 - node.bounds_dp.x0) as f32 * SCALE;
    let (ring, band) = ring_and_gap(app, gap);
    assert_eq!((ring.len(), band.len()), (1, 1), "{what}");
    assert_eq!(ring[0].border_width, RING_WIDTH * SCALE, "{what}");
    assert_eq!(band[0].border_width, RING_OFFSET * SCALE, "{what}");
    let grown = width + 2.0 * (RING_WIDTH + RING_OFFSET) * SCALE;
    assert!(
        close_to(ring[0].bounds[2], grown, 0.1),
        "{what}: {} is not {grown}",
        ring[0].bounds[2]
    );
}

fn press_key(app: &mut TestApp, key: Key) {
    app.app_mut()
        .key_event(KeyEvent::new(key, Modifiers::default()));
    app.settle();
}

/// Presses Tab until the node has the focus.
fn focus(app: &mut TestApp, find: &Finder) {
    for _ in 0..6 {
        press_key(app, Key::Tab);
        let wanted = app.node(find).id;
        if app.app_mut().accessibility_tree().focus == wanted {
            return;
        }
    }
    panic!("Tab never reached it");
}

#[test]
fn focus_ring_uses_the_look_tokens() {
    let mut app = app(|| {
        |cx: &mut BuildCx| -> ElementId {
            let secret = signal(EditBuffer::new_secret());
            let word = signal(EditBuffer::new("word"));
            column((
                button("Go").on_tap(|| {}),
                icon_button(icons::PLUS, "Add").on_tap(|| {}),
                secret_field(secret).placeholder("Password"),
                search_field(word),
            ))
            .align(Align::Center)
            .gap(SPACE.xl)
            .build(cx)
        }
    });
    assert!(ring_and_gap(&app, GAP).0.is_empty(), "before a key");
    let fill = default_theme(false).colors.fill;
    for (name, gap) in [
        ("Go", GAP),
        ("Add", GAP),
        ("Show password", GAP),
        ("Clear search", fill),
    ] {
        let find = Finder::label(name);
        focus(&mut app, &find);
        assert_ring(name, &mut app, &find, gap);
    }
}

#[test]
fn a_focused_scroll_view_draws_the_look_ring() {
    let mut app = app(|| {
        let lines: Vec<_> = (0..60).map(|i| crate::text(format!("Line {i}"))).collect();
        crate::scroll_view((column(lines),))
    });
    let find = Finder::role(accesskit::Role::ScrollView);
    focus(&mut app, &find);
    assert_ring(
        "scroll view",
        &mut app,
        &find,
        default_theme(false).colors.background,
    );
}

/// The gap of a focus ring is the colour the control sits on.
#[test]
fn a_ring_gap_takes_the_containers_colour() {
    let c = default_theme(false).colors;
    let mut noticed = app(|| notice("Text").button("Go", || {}));
    focus(&mut noticed, &go());
    assert_ring("notice", &mut noticed, &go(), c.fill);
    let mut asked = dialog_app();
    focus(&mut asked, &go());
    assert_ring("dialog", &mut asked, &go(), c.background);
    let mut tabbed = app(tabs);
    let rest = Finder::label("Rest");
    focus(&mut tabbed, &rest);
    let (ring, gap) = ring_and_gap(&tabbed, c.separator);
    assert_eq!((ring.len(), gap.len()), (1, 1), "tab bar");
}

#[test]
fn the_snackbar_ring_takes_the_bars_colours() {
    let mut app = app(|| snackbar_host(crate::text("Page")));
    app.update(|| snackbar("Deleted").button("Go", || {}).show());
    app.settle();
    focus(&mut app, &go());
    let edge = |color: Rgba, width: f32| {
        quads(&app)
            .iter()
            .filter(|q| q.border == premul(color) && q.border_width == width * SCALE)
            .count()
    };
    assert_eq!(edge(GAP, RING_WIDTH), 1, "the ring in `Surface`");
    let bar = default_theme(false).colors.on_surface;
    assert_eq!(edge(bar, RING_OFFSET), 1, "the gap in the bar's colour");
    assert!(ring_and_gap(&app, bar).0.is_empty(), "none in `Focus`");
}

/// A tab bar of two tabs, the first chosen.
fn tabs() -> impl View + 'static {
    |cx: &mut BuildCx| -> ElementId {
        tab_bar(signal(0_usize))
            .tab("Rest", |t| t.icon(icons::HOUSE))
            .tab("Go", |t| t.icon(icons::PLUS))
            .build(cx)
    }
}

/// An open dialog with the one action "Go", at rest.
fn dialog_app() -> TestApp {
    let keep: Rc<Cell<Option<Signal<bool>>>> = Rc::default();
    let slot = keep.clone();
    let mut app = app(move || {
        move |cx: &mut BuildCx| -> ElementId {
            let open = signal(false);
            slot.set(Some(open));
            crate::dialog(open, "Sure?", crate::text("It goes"))
                .button("Go", || {})
                .build(cx)
        }
    });
    let open = keep.get().expect("built");
    app.update(|| open.set(true));
    app.settle();
    app
}

// ---- menus and dialogs ----

/// A plain button on a sheet goes half way to `FillPressed`: a look may draw the sheet in the
/// colour of `Hover`.
#[test]
fn a_button_on_a_sheet_shows_its_hover() {
    let want = half_way(None, FILL_PRESSED);
    let mut asked = dialog_app();
    hover(&mut asked, &go());
    assert_eq!(filled(&asked, want), 1, "dialog");
    mouse(&mut asked, &go(), PointerPhase::Down);
    assert_eq!(filled(&asked, FILL_PRESSED), 1, "dialog, pressed");
    let mut swiped = app(|| {
        crate::swipe_row(button("Row").on_tap(|| {}))
            .button_label(crate::SwipeEdge::End, "Go")
            .on_swipe(crate::SwipeEdge::End, || {})
    });
    focus(&mut swiped, &Finder::label("Row"));
    press_key(&mut swiped, Key::ContextMenu);
    // The row offers the edge as an action of the same name; the menu's button has the focus.
    let tree = swiped.tree().clone();
    let (x, y) = super::middle(super::bounds(&tree, tree.focus));
    swiped.hover(x, y);
    swiped.settle();
    assert_eq!(filled(&swiped, want), 1, "swipe row menu");
}

#[test]
fn the_selection_menu_hovers_with_the_default_cursor() {
    let mut app = app(|| {
        |cx: &mut BuildCx| -> ElementId {
            text_field(signal(EditBuffer::new("word")))
                .placeholder("Name")
                .multiline(3, None)
                .build(cx)
        }
    });
    let name = Finder::label("Name");
    let b = app.node(&name).bounds_dp;
    let (x, y) = (b.x0 as f32 + 30.0, b.y0 as f32 + 20.0);
    app.tap_at(x, y);
    app.settle();
    let now = app.now_ns();
    let at = |phase, ns| PointerEvent::touch(phase, 0, x * SCALE, y * SCALE, ns);
    app.app_mut().pointer(at(PointerPhase::Down, now));
    app.frames(40);
    let now = app.now_ns();
    app.app_mut().pointer(at(PointerPhase::Up, now));
    app.settle();
    let copy = Finder::label("Copy");
    hover(&mut app, &copy);
    assert_eq!(filled(&app, half_way(None, FILL_PRESSED)), 1, "the hover");
    assert_eq!(app.app().cursor(), Cursor::Default, "a button, not text");
}

// ---- what a hover leaves alone ----

/// Builds the view over an enabled value, which the test holds.
type Gated = fn(&mut BuildCx, Signal<bool>) -> ElementId;

/// Every widget that takes an enabled value, with the node the pointer goes to.
const GATED: [(&str, &str, Gated); 12] = [
    ("button", "Go", |cx, on| {
        button("Go").on_tap(|| {}).enabled(on).build(cx)
    }),
    ("icon button", "Go", |cx, on| {
        icon_button(icons::PLUS, "Go")
            .on_tap(|| {})
            .enabled(on)
            .build(cx)
    }),
    ("chip", "Go", |cx, on| {
        chip("Go").on_tap(|| {}).enabled(on).build(cx)
    }),
    ("list row", "Go", |cx, on| {
        list_row("Go").on_tap(|| {}).enabled(on).build(cx)
    }),
    ("switch", "Go", |cx, on| {
        switch("Go").on_change(|_| {}).enabled(on).build(cx)
    }),
    ("switch row", "Go", |cx, on| {
        switch_row("Go").on_change(|_| {}).enabled(on).build(cx)
    }),
    ("checkbox", "Go", |cx, on| {
        crate::checkbox("Go")
            .on_change(|_| {})
            .enabled(on)
            .build(cx)
    }),
    ("radio", "Go", |cx, on| {
        crate::radio_group([crate::radio("Go")])
            .on_change(|_| {})
            .enabled(on)
            .build(cx)
    }),
    ("slider", "Go", |cx, on| {
        crate::slider("Go").on_change(|_| {}).enabled(on).build(cx)
    }),
    ("segment", "Go", |cx, on| {
        segmented([segment("Rest"), segment("Go")])
            .selected(|| 0)
            .on_change(|_| {})
            .enabled(on)
            .build(cx)
    }),
    ("eye", "Show password", |cx, on| {
        secret_field(signal(EditBuffer::new_secret()))
            .placeholder("Password")
            .enabled(on)
            .build(cx)
    }),
    ("clear button", "Clear search", |cx, on| {
        search_field(signal(EditBuffer::new("word")))
            .enabled(on)
            .build(cx)
    }),
];

/// What the app draws, less its order: the fill and the border of every quad.
fn looks(app: &TestApp) -> Vec<([f32; 4], [f32; 4])> {
    quads(app).iter().map(|q| (q.fill, q.border)).collect()
}

/// The app of one gated widget, and its enabled value, `on` at the start.
fn gated(make: Gated, on: bool) -> (TestApp, Signal<bool>) {
    let keep: Rc<Cell<Option<Signal<bool>>>> = Rc::default();
    let slot = keep.clone();
    let app = app(move || {
        move |cx: &mut BuildCx| -> ElementId {
            let enabled = signal(on);
            slot.set(Some(enabled));
            make(cx, enabled)
        }
    });
    (app, keep.get().expect("built"))
}

#[test]
fn no_disabled_widget_shows_a_hover() {
    for (what, name, make) in GATED {
        let find = Finder::label(name);
        let (mut app, on) = gated(make, false);
        let rest = looks(&app);
        let (x, y) = middle(&mut app, &find);
        app.hover(x, y);
        assert!(
            !app.frame(),
            "{what}: no frame for a hover it does not show"
        );
        assert_eq!(looks(&app), rest, "{what}, disabled");
        app.assert_at_rest();
        app.update(|| on.set(true));
        app.settle();
        let shown = looks(&app);
        app.hover_end();
        app.settle();
        assert_ne!(looks(&app), shown, "{what}: it shows once enabled");
    }
}

#[test]
fn disabling_a_hovered_widget_ends_its_hover() {
    for (what, name, make) in GATED {
        let (mut never, off) = gated(make, true);
        never.update(|| off.set(false));
        never.settle();
        let (mut app, on) = gated(make, true);
        hover(&mut app, &Finder::label(name));
        app.update(|| on.set(false));
        app.settle();
        assert_eq!(looks(&app), looks(&never), "{what}");
        app.hover_end();
        app.assert_at_rest();
    }
}

#[test]
fn a_chosen_part_starts_no_fade() {
    let mut chosen = [
        ("chip", app(|| chip("Go").selected(|| true).on_tap(|| {}))),
        (
            "checkbox",
            app(|| crate::checkbox("Go").toggled(|| true).on_change(|_| {})),
        ),
        (
            "switch",
            app(|| switch("Go").toggled(|| true).on_change(|_| {})),
        ),
        (
            "segment",
            app(|| {
                segmented([segment("Go"), segment("Rest")])
                    .selected(|| 0)
                    .on_change(|_| {})
            }),
        ),
    ];
    for (what, app) in &mut chosen {
        let (x, y) = middle(app, &go());
        app.hover(x, y);
        assert!(!app.frame(), "{what}");
        app.assert_at_rest();
    }
}

#[test]
fn a_disabled_field_shows_the_default_cursor() {
    let (mut app, on) = gated(
        |cx, on| {
            text_field(signal(EditBuffer::new("word")))
                .placeholder("Name")
                .enabled(on)
                .build(cx)
        },
        false,
    );
    let name = Finder::label("Name");
    hover(&mut app, &name);
    assert_eq!(app.app().cursor(), Cursor::Default, "disabled");
    // A field is hit a little past its box, up to the smallest target.
    let b = app.node(&name).bounds_dp;
    let (x, above) = (((b.x0 + b.x1) / 2.0) as f32, b.y0 as f32 - 1.0);
    app.hover(x, above);
    assert_eq!(app.app().cursor(), Cursor::Default, "disabled, above it");
    app.update(|| on.set(true));
    app.settle();
    app.hover(x, above - 0.5);
    assert_eq!(app.app().cursor(), Cursor::Text, "enabled, above it");
    hover(&mut app, &name);
    assert_eq!(app.app().cursor(), Cursor::Text, "enabled");
    app.tap(&name);
    app.settle();
    assert!(app.node(&name).id == app.app_mut().accessibility_tree().focus);
}

#[test]
fn a_fields_cover_has_no_accessibility_node() {
    let nodes = |gated: bool| {
        let mut app = app(move || {
            move |cx: &mut BuildCx| -> ElementId {
                let field = text_field(signal(EditBuffer::new("word"))).placeholder("Name");
                let field = if gated {
                    field.enabled(signal(true))
                } else {
                    field
                };
                field.build(cx)
            }
        });
        app.tree().nodes.len()
    };
    assert_eq!(nodes(true), nodes(false));
}

#[test]
fn a_scroll_moves_the_hover_under_a_still_pointer() {
    let mut app = app(|| {
        let rows: Vec<_> = (0..40)
            .map(|i| {
                button(format!("Row {i}"))
                    .variant(ButtonVariant::Plain)
                    .on_tap(|| {})
            })
            .collect();
        crate::scroll_view((column(rows),))
    });
    let place = |app: &TestApp| -> Vec<f32> {
        quads(app)
            .iter()
            .filter(|q| q.fill == premul(HOVER))
            .map(|q| q.bounds[1])
            .collect()
    };
    let (x, y) = middle(&mut app, &Finder::label("Row 2"));
    app.hover(x, y);
    app.settle();
    let before = place(&app);
    assert_eq!(before.len(), 1);
    let height = default_theme(false).controls.control_height;
    app.wheel((x, y), (0.0, -height * 1.5));
    app.settle();
    let after = place(&app);
    assert_eq!(after.len(), 1, "one row, the one now under the pointer");
    let b = app.node(&Finder::label("Row 4")).bounds_dp;
    let b3 = app.node(&Finder::label("Row 3")).bounds_dp;
    let under = [b, b3]
        .into_iter()
        .find(|b| f64::from(y) >= b.y0 && f64::from(y) < b.y1)
        .expect("a row is under the pointer");
    assert!(close_to(after[0], under.y0 as f32 * SCALE, 0.6));
}

#[test]
fn two_apps_hover_on_their_own() {
    let (mut one, mut two) = (app(plain), app(plain));
    let (x, y) = middle(&mut one, &go());
    middle(&mut two, &go());
    one.hover(x, y);
    two.assert_at_rest();
    assert_eq!(filled(&two, HOVER), 0);
    one.frames(2);
    two.hover(x, y);
    one.settle();
    assert_eq!(filled(&one, HOVER), 1);
    two.settle();
    assert_eq!(filled(&two, HOVER), 1);
    drop(one);
    two.hover_end();
    two.settle();
    assert_eq!(filled(&two, HOVER), 0);
}

#[test]
fn reduced_motion_keeps_the_fade() {
    let mut app = app(plain);
    app.app_mut().set_reduce_motion(true);
    app.settle();
    let (x, y) = middle(&mut app, &go());
    app.hover(x, y);
    let mut frames = 0;
    draw_to_rest(&mut app, |_| frames += 1);
    assert_eq!(frames, FILL_FRAMES, "a change of colour, not of place");
    assert_eq!(filled(&app, HOVER), 1);
}

#[test]
fn a_hover_changes_no_accessibility_node() {
    for (what, name, make) in GATED {
        let (mut app, _) = gated(make, true);
        let before = app.tree().clone();
        hover(&mut app, &Finder::label(name));
        assert_eq!(*app.tree(), before, "{what}");
    }
}

// ---- the colours ----

#[test]
fn a_blend_is_exact_at_both_ends() {
    let (a, b) = (Rgba(79, 70, 229, 255), Rgba(120, 120, 128, 41));
    assert_eq!(blended(Some(a), b, 0.0), Some(a));
    assert_eq!(blended(None, b, 0.0), None, "no fill stays no fill");
    assert_eq!(blended(Some(a), b, 1.0), Some(b));
    assert_eq!(blended(None, b, 1.0), Some(b));
    assert_eq!(half_way(None, Rgba(10, 20, 30, 200)), Rgba(10, 20, 30, 100));
    assert_eq!(
        half_way(Some(Rgba(0, 0, 0, 255)), Rgba(200, 100, 50, 255)),
        Rgba(146, 71, 34, 255),
        "half the light, as the renderer blends"
    );
    assert_eq!(over(b, None), b);
    assert_eq!(
        over(HOVER, Some(a)),
        HOVER,
        "an opaque top hides what is under it"
    );
    assert_eq!(
        over(Rgba(0, 0, 0, 51), Some(Rgba(255, 255, 255, 255))),
        Rgba(231, 231, 231, 255)
    );
}
