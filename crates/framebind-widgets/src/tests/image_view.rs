//! The image widget and the avatar's picture: the tree, the placeholder, the size, dark mode,
//! and rule 11 at rest, on an arrival and on an eviction. The screens with the fake decoder are
//! `image_heap`'s.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use accesskit::Role;
use framebind_core::image::MAX_IMAGES;
use framebind_core::testing;
use framebind_core::{
    Align, BuildCx, Dimension, ElementId, Image, ImageState, LayoutStyle, MAX_DP, Signal, View,
    signal,
};
use framebind_test::{Finder, TestApp, TestAppConfig, heap};

use super::image_heap::{Item, Screen, WAIT, screen_with, token_drop_ops};
use super::{premul, quads};
use crate::{ImageView, avatar, default_theme, image, show_when};

const SCALE: f32 = 2.0;

/// The side of a screen's item, in dp (`image_heap`'s squares).
const ITEM_DP: f32 = 64.0;

/// The scale of `image_heap`'s screens (`TestAppConfig::default`).
const SCREEN_SCALE: f32 = 2.75;

/// The heap operations of a widget's picture arriving, beside the delivery's token: the frame
/// that uploads and draws it, and the frame after, in which the placeholder goes. Recorded on
/// 2026-12-19 from a run on that day's tree.
const ARRIVAL_FRAME_OPS: u64 = 3;
const FOLLOW_FRAME_OPS: u64 = 0;

/// The heap operations an eviction adds to the frame whose arrival needs its slot. Recorded on
/// 2026-12-19 from a run on that day's tree.
const EVICTION_OPS: u64 = 1;

fn config() -> TestAppConfig {
    TestAppConfig {
        width_px: 800,
        height_px: 1600,
        scale: SCALE,
        ..TestAppConfig::default()
    }
}

/// Pixels of a 32 px square the fake decoder reads, in one colour.
fn picture() -> Image {
    Image::from_bytes(framebind_test::images::FakeDecoder::encode(
        32,
        32,
        [200, 0, 0, 255],
    ))
    .expect("within the cap")
}

/// A box of `w` by `h` dp holding `view`; returns the box and the view's root.
fn sized(cx: &mut BuildCx, w: f32, h: f32, view: impl View) -> (ElementId, ElementId) {
    let holder = cx.element();
    let id = view.build(cx);
    cx.set_children(holder, &[id]);
    cx.bind_layout(holder, move || LayoutStyle {
        width: Dimension::Dp(w),
        height: Dimension::Dp(h),
        shrink: 0.0,
        ..LayoutStyle::default()
    });
    (holder, id)
}

/// A screen item: a holder `image_heap` places, with `make`'s widget filling it.
fn widget(make: impl Fn(Image) -> ImageView + 'static) -> Item {
    Rc::new(move |cx: &mut BuildCx, picture| {
        let holder = cx.element();
        let id = make(picture).build(cx);
        cx.set_children(holder, &[id]);
        (holder, id)
    })
}

/// The quads of the last frame filled with `fill`, as `[x, y, w, h]` and radii.
fn filled(app: &TestApp, fill: [f32; 4]) -> Vec<([f32; 4], [f32; 4])> {
    quads(app)
        .into_iter()
        .filter(|q| q.fill == fill)
        .map(|q| (q.bounds, q.radii))
        .collect()
}

fn placeholder_fill(dark: bool) -> [f32; 4] {
    premul(default_theme(dark).colors.fill)
}

/// Starts the decode of the first item of `screen` (built hidden) with the decoder's gate
/// closed, and returns the gate once the decode waits on it.
fn reveal_held(screen: &mut Screen) -> framebind_test::images::Gate {
    let gate = screen.decoder.close_gate();
    let reveal = screen.reveal;
    screen.app.update(|| reveal.set(true));
    assert!(screen.app.frame(), "the reveal draws");
    assert!(gate.wait_parked(WAIT), "its decode started");
    gate
}

// ---- the tree ----

#[test]
fn a_labelled_image_is_an_image_with_its_label() {
    let mut app = TestApp::from_config(config(), || {
        |cx: &mut BuildCx| sized(cx, 100.0, 100.0, image(picture()).label("A beach")).0
    });
    let named = Finder::label("A beach").and_role(Role::Image);
    assert_eq!(app.nodes(&named).len(), 1, "one named image");
    assert_eq!(app.nodes(&Finder::role(Role::Image)).len(), 1);
}

#[test]
fn an_unlabelled_image_is_hidden() {
    let mut app = TestApp::from_config(config(), || {
        |cx: &mut BuildCx| sized(cx, 100.0, 100.0, image(picture())).0
    });
    assert_eq!(app.nodes(&Finder::role(Role::Image)).len(), 0, "no image");
}

// ---- the size ----

#[test]
fn aspect_sets_the_height_from_the_width() {
    let id = Rc::new(Cell::new(None));
    let out = Rc::clone(&id);
    let app = TestApp::from_config(config(), move || {
        move |cx: &mut BuildCx| {
            let (holder, e) = sized(cx, 200.0, 400.0, image(picture()).aspect_ratio(2.0));
            out.set(Some(e));
            holder
        }
    });
    let frame = app
        .app()
        .layout_of(id.get().expect("built"))
        .expect("laid out");
    assert_eq!(
        (frame.w, frame.h),
        (200.0, 100.0),
        "as wide as its column, half as tall"
    );
}

#[test]
fn without_a_ratio_it_fills_its_parent() {
    let id = Rc::new(Cell::new(None));
    let out = Rc::clone(&id);
    let app = TestApp::from_config(config(), move || {
        move |cx: &mut BuildCx| {
            let (holder, e) = sized(cx, 120.0, 80.0, image(picture()));
            out.set(Some(e));
            holder
        }
    });
    let frame = app
        .app()
        .layout_of(id.get().expect("built"))
        .expect("laid out");
    assert_eq!((frame.w, frame.h), (120.0, 80.0));
}

#[test]
fn an_image_in_a_centred_column_gets_a_size() {
    // A parent that centres its children: the image still stretches across it, with and
    // without a ratio.
    let ids = Rc::new(Cell::new(None));
    let out = Rc::clone(&ids);
    let app = TestApp::from_config(config(), move || {
        move |cx: &mut BuildCx| {
            let holder = cx.element();
            let plain = image(picture()).build(cx);
            let ratio = image(picture()).aspect_ratio(2.0).build(cx);
            cx.set_children(holder, &[plain, ratio]);
            cx.bind_layout(holder, || LayoutStyle {
                width: Dimension::Dp(200.0),
                height: Dimension::Dp(300.0),
                align_items: Align::Center,
                ..LayoutStyle::default()
            });
            out.set(Some((plain, ratio)));
            holder
        }
    });
    let (plain, ratio) = ids.get().expect("built");
    let size = |e| {
        let f = app.app().layout_of(e).expect("laid out");
        (f.w, f.h)
    };
    assert_eq!(
        size(ratio),
        (200.0, 100.0),
        "as wide as the column, by the ratio"
    );
    assert_eq!(
        size(plain),
        (200.0, 200.0),
        "the column's width and the height left"
    );
}

// ---- the placeholder ----

#[test]
fn the_placeholder_shows_while_loading() {
    let mut screen = screen_with(1, 0, widget(|p| image(p).radius(8.0)));
    let gate = reveal_held(&mut screen);
    let side = ITEM_DP * SCREEN_SCALE;
    let radii = [8.0 * SCREEN_SCALE; 4];
    assert_eq!(screen.state(0), ImageState::Loading);
    assert_eq!(
        filled(&screen.app, placeholder_fill(false)),
        vec![([0.0, 0.0, side, side], radii)],
        "the placeholder, rounded, while it decodes"
    );
    assert_eq!(screen.app.scene().picture_instances().len(), 0);
    gate.open();
    screen.settle(1);
    let pictures: Vec<_> = screen.app.scene().picture_instances().collect();
    assert_eq!(pictures.len(), 1, "the picture");
    assert_eq!(pictures[0].bounds, [0.0, 0.0, side, side]);
    assert_eq!(pictures[0].radii, radii, "rounded as the placeholder was");
    assert_eq!(
        filled(&screen.app, placeholder_fill(false)),
        vec![],
        "no placeholder under the shown picture"
    );
    screen.app.assert_at_rest();
}

#[test]
fn dark_mode_repaints_the_placeholder_without_rebuild() {
    // No decoder: the picture fails, and the placeholder stays.
    let builds = Rc::new(Cell::new(0));
    let count = Rc::clone(&builds);
    let mut app = TestApp::from_config(config(), move || {
        move |cx: &mut BuildCx| {
            count.set(count.get() + 1);
            sized(cx, 100.0, 50.0, image(picture())).0
        }
    });
    let bounds = [0.0, 0.0, 100.0 * SCALE, 50.0 * SCALE];
    assert_eq!(
        filled(&app, placeholder_fill(false)),
        vec![(bounds, [0.0; 4])]
    );
    app.app_mut().set_system_dark(true);
    app.settle();
    assert_eq!(
        filled(&app, placeholder_fill(true)),
        vec![(bounds, [0.0; 4])]
    );
    assert_eq!(builds.get(), 1, "no rebuild");
}

#[test]
fn circle_stores_the_largest_radius() {
    let mut screen = screen_with(1, 1, widget(|p| image(p).circle()));
    screen.settle(1);
    let pictures: Vec<_> = screen.app.scene().picture_instances().collect();
    assert_eq!(pictures.len(), 1);
    // The renderer limits each radius to half the shorter side.
    assert_eq!(pictures[0].radii, [MAX_DP * SCREEN_SCALE; 4]);
}

#[test]
fn on_state_reports_each_new_state() {
    let seen: Rc<RefCell<Vec<ImageState>>> = Rc::default();
    let out = Rc::clone(&seen);
    let mut screen = screen_with(
        1,
        1,
        widget(move |p| {
            let out = Rc::clone(&out);
            image(p).on_state(move |state| out.borrow_mut().push(state))
        }),
    );
    screen.settle(1);
    assert_eq!(*seen.borrow(), vec![ImageState::Shown]);
}

// ---- the avatar ----

/// Where `avatar_item` leaves its two signals: whether the avatar is built, and its selection.
type AvatarSignals = Rc<Cell<Option<(Signal<bool>, Signal<bool>)>>>;

/// An avatar "AB" with `picture`, built once `shown` reads true, and its selection.
fn avatar_item(signals: AvatarSignals) -> Item {
    Rc::new(move |cx: &mut BuildCx, picture| {
        // The avatar keeps its size in a holder of none, so it is built late to hold its decode.
        let (shown, on) = (signal(false), signal(false));
        signals.set(Some((shown, on)));
        let view = show_when(
            move || shown.get(),
            move || {
                avatar("AB")
                    .picture(picture.clone())
                    .selected(move || on.get())
            },
        );
        let holder = cx.element();
        let id = view.build(cx);
        cx.set_children(holder, &[id]);
        // The avatar's image element is inside it and not reachable from here, so the screen's
        // state for this item is a memo of the holder, which stays `Loading`: the avatar test
        // waits on the scene's pictures instead.
        (holder, holder)
    })
}

fn glyph_alphas(app: &TestApp) -> Vec<f32> {
    testing::instances(app.scene())
        .glyphs
        .iter()
        .map(|g| g.color[3])
        .collect()
}

#[test]
fn the_avatar_shows_initials_until_the_picture() {
    let signals = Rc::new(Cell::new(None));
    let mut screen = screen_with(1, 1, avatar_item(Rc::clone(&signals)));
    let (shown, selected) = signals.get().expect("built");
    let gate = screen.decoder.close_gate();
    screen.app.update(|| shown.set(true));
    assert!(screen.app.frame(), "the avatar draws");
    assert!(gate.wait_parked(WAIT), "its decode started");
    assert!(
        glyph_alphas(&screen.app).iter().any(|&a| a > 0.0),
        "the initials while it decodes"
    );
    assert_eq!(screen.app.scene().picture_instances().len(), 0);
    gate.open();
    screen.settle_until(|s| s.app.scene().picture_instances().len() == 1);
    screen.app.settle();
    let pictures: Vec<_> = screen.app.scene().picture_instances().collect();
    // Round by the same rule as `ImageView::circle`.
    assert_eq!(
        pictures[0].radii,
        [MAX_DP * SCREEN_SCALE; 4],
        "a round picture"
    );
    assert!(
        glyph_alphas(&screen.app).iter().all(|&a| a == 0.0),
        "no initials over it"
    );
    // Selected, the check on its disc takes the picture's place.
    screen.app.update(|| selected.set(true));
    screen.app.settle();
    assert_eq!(screen.app.scene().picture_instances().len(), 0);
    assert!(
        glyph_alphas(&screen.app).iter().any(|&a| a > 0.0),
        "the check"
    );
}

// ---- rule 11 ----

#[test]
fn image_at_rest_wants_no_frame() {
    let mut screen = screen_with(1, 1, widget(image));
    screen.settle(1);
    screen.app.assert_at_rest();
}

#[test]
fn a_shown_image_frame_allocates_nothing() {
    let mut screen = screen_with(30, 30, widget(image));
    screen.settle(30);
    assert_eq!(screen.app.scene().picture_instances().len(), 30);
    screen.app.assert_steady();
}

/// Opens the held decode's gate, delivers its result and draws the frames after it, counting
/// the heap operations of each: the delivery, the arrival frame, the frame after.
fn count_arrival(screen: &mut Screen, gate: framebind_test::images::Gate) -> (u64, u64, u64) {
    // Wakes of earlier deliveries are spent: the next is this decode's.
    while screen.woke.try_recv().is_ok() {}
    gate.open();
    screen
        .woke
        .recv_timeout(WAIT)
        .expect("the decode wakes the host");
    let app = &mut screen.app;
    let (_, delivery) = heap::count(|| app.app_mut().deliver_plugin());
    let (drawn, frame) = heap::count(|| app.frame());
    assert!(drawn, "the arrival draws");
    app.app_mut().take_picture_uploads();
    let (redrawn, follow) = heap::count(|| app.frame());
    assert!(redrawn, "the placeholder goes in the frame after");
    app.assert_at_rest();
    (delivery, frame, follow)
}

#[test]
fn an_arrival_costs_its_pinned_count() {
    // A first picture shown before, so the counted arrival is a later picture's.
    let mut screen = screen_with(2, 1, widget(image));
    screen.settle(1);
    let gate = reveal_held(&mut screen);
    assert!(!screen.app.frame(), "no frame while it decodes");
    let counts = count_arrival(&mut screen, gate);
    assert_eq!(screen.state(1), ImageState::Shown);
    assert_eq!(screen.app.scene().picture_instances().len(), 2);
    assert_eq!(
        counts,
        (token_drop_ops(), ARRIVAL_FRAME_OPS, FOLLOW_FRAME_OPS),
        "heap operations of the delivery, the arrival frame and the frame after"
    );
}

#[test]
fn an_eviction_costs_its_pinned_count() {
    // Every slot taken, then the first picture no longer drawn: the next arrival evicts it.
    let mut screen = screen_with(MAX_IMAGES + 1, MAX_IMAGES, widget(image));
    screen.settle(MAX_IMAGES);
    let hide = screen.hide_first;
    screen.app.update(|| hide.set(true));
    for _ in 0..3 {
        screen.app.app_mut().repaint_all();
        assert!(screen.app.frame(), "a repainted frame draws");
    }
    assert_eq!(screen.app.app().image_stats().evictions, 0);
    let gate = reveal_held(&mut screen);
    let counts = count_arrival(&mut screen, gate);
    assert_eq!(screen.app.app().image_stats().evictions, 1, "one eviction");
    assert_eq!(screen.state(MAX_IMAGES), ImageState::Shown);
    assert_eq!(screen.app.scene().picture_instances().len(), MAX_IMAGES);
    assert_eq!(
        counts,
        (
            token_drop_ops(),
            ARRIVAL_FRAME_OPS + EVICTION_OPS,
            FOLLOW_FRAME_OPS
        ),
        "heap operations of the delivery, the evicting frame and the frame after"
    );
}
