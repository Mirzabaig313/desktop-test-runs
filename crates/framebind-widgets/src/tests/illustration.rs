//! The illustration against the component contract (`docs/component-contract.md`): its layers,
//! their bound, any size on any density, dark mode, accessibility and rule 11.

use std::cell::Cell;
use std::rc::Rc;

use accesskit::Role;
use framebind_core::{App, Warning, testing};
use framebind_render::instances::GlyphInstance;
use framebind_test::{TestApp, TestAppConfig};

use super::accessibility::{all, summary, tree};
use super::{FRAME, Slot, app_at, counted, frame_of, glyph_colors_at, painter, premul, probe};
use crate::{
    ColorRole, DEFAULT_ILLUSTRATION_DP, Illustration, MAX_ILLUSTRATION_LAYERS,
    MAX_ILLUSTRATION_MASK_PX, column, default_theme, icon, icons, illustration,
};

/// Three roles whose light and dark colours differ (checked in `dark_mode_recolours_without_rebuild`).
const ROLES: [ColorRole; 3] = [ColorRole::Primary, ColorRole::Danger, ColorRole::TileGreen];

/// Ten roles of distinct light colours: two more than an illustration draws.
const TEN_ROLES: [ColorRole; 10] = [
    ColorRole::Primary,
    ColorRole::Danger,
    ColorRole::TileGreen,
    ColorRole::OnSurface,
    ColorRole::OnSurfaceMuted,
    ColorRole::Outline,
    ColorRole::Separator,
    ColorRole::Focus,
    ColorRole::Background,
    ColorRole::Surface,
];

/// An illustration with one star layer per role, in order. The same outline on every layer, so
/// stacked layers have equal glyph bounds.
fn stars(roles: &[ColorRole]) -> Illustration {
    roles
        .iter()
        .fold(illustration(), |i, role| i.layer(icons::STAR, *role))
}

/// The glyph instances of a frame drawn now (after a `repaint_all`, so it always draws).
fn glyphs(app: &mut App) -> Vec<GlyphInstance> {
    app.repaint_all();
    let f = app.frame(FRAME).expect("drawn");
    testing::instances(&f.scene).glyphs
}

/// The kind and count of each warning, drained.
fn warnings(app: &mut App) -> Vec<(&'static str, u64)> {
    app.take_warnings()
        .into_iter()
        .map(|Warning { kind, count, .. }| (kind, count))
        .collect()
}

#[test]
fn layers_draw_in_order_with_their_roles() {
    let slot = Slot::default();
    let s = slot.clone();
    let mut app = app_at(400, 2.0, move || {
        column((probe(stars(&ROLES).size(64.0), &s),))
    });
    let c = default_theme(false).colors;
    let drawn = glyphs(&mut app);
    let colors: Vec<_> = drawn.iter().map(|g| g.color).collect();
    assert_eq!(colors, ROLES.map(|r| premul(c.get(r))), "first layer first");

    // Stacked: every layer in the same place, inside the illustration's square.
    let f = frame_of(&app, &slot);
    assert_eq!((f.w, f.h), (64.0, 64.0), "dp, whatever the scale");
    assert!(
        drawn.iter().all(|g| g.bounds == drawn[0].bounds),
        "one on another: {:?}",
        drawn.iter().map(|g| g.bounds).collect::<Vec<_>>()
    );
    let [x, y, w, h] = drawn[0].bounds;
    let inside = x >= f.x * 2.0
        && y >= f.y * 2.0
        && x + w <= (f.x + f.w) * 2.0
        && y + h <= (f.y + f.h) * 2.0;
    assert!(inside, "{:?} inside {f:?} at scale 2", drawn[0].bounds);
    assert!(warnings(&mut app).is_empty());
}

#[test]
fn layers_past_the_bound_are_cut_with_one_warning() {
    let mut app = app_at(400, 2.0, || column((stars(&TEN_ROLES),)));
    let c = default_theme(false).colors;
    for (i, a) in TEN_ROLES.iter().enumerate() {
        for b in &TEN_ROLES[i + 1..] {
            assert_ne!(c.get(*a), c.get(*b), "{a:?} and {b:?} tell layers apart");
        }
    }
    let kept: Vec<_> = TEN_ROLES[..MAX_ILLUSTRATION_LAYERS]
        .iter()
        .map(|r| premul(c.get(*r)))
        .collect();
    assert_eq!(glyph_colors_at(&mut app, FRAME), kept, "the first eight");
    assert_eq!(warnings(&mut app), [("IllustrationLayersCut", 2)]);
    glyphs(&mut app);
    assert!(warnings(&mut app).is_empty(), "warned once");

    let mut app = app_at(400, 2.0, || {
        column((stars(&TEN_ROLES[..MAX_ILLUSTRATION_LAYERS]),))
    });
    assert_eq!(glyphs(&mut app).len(), MAX_ILLUSTRATION_LAYERS);
    assert!(warnings(&mut app).is_empty(), "eight is not past the bound");
}

/// Where a layer's mask fits (`side × scale` at most `MAX_ILLUSTRATION_MASK_PX`), each layer is
/// drawn as a plain icon of the illustration's size is: the same glyph, placed the same.
#[test]
fn a_small_illustration_draws_unscaled() {
    let drawn = |picture: bool| {
        let mut app = app_at(400, 2.0, move || {
            if picture {
                column((stars(&ROLES[..1]).size(64.0),))
            } else {
                column((plain_star(),))
            }
        });
        glyphs(&mut app)
            .iter()
            .map(|g| (g.bounds, [g.uv[2], g.uv[3]]))
            .collect::<Vec<_>>()
    };
    let (layer, plain) = (drawn(true), drawn(false));
    assert_eq!(layer.len(), 1);
    assert_eq!(layer, plain, "scale 1: what a plain icon draws");
}

/// A plain 64 dp star in `Primary`, the colour of `ROLES[0]`.
fn plain_star() -> crate::Icon {
    icon(icons::STAR).size(64.0).color(ROLES[0])
}

#[test]
fn a_size_not_finite_or_positive_draws_nothing() {
    for dp in [f32::NAN, f32::INFINITY, 0.0, -4.0] {
        let slot = Slot::default();
        let s = slot.clone();
        let mut app = app_at(400, 2.0, move || {
            column((probe(stars(&ROLES).size(dp), &s),))
        });
        let f = frame_of(&app, &slot);
        assert_eq!((f.w, f.h), (0.0, 0.0), "{dp}");
        assert!(glyphs(&mut app).is_empty(), "{dp}");
        assert!(warnings(&mut app).is_empty(), "{dp}");
    }
}

#[test]
fn dark_mode_recolours_without_rebuild() {
    for role in ROLES {
        assert_ne!(
            default_theme(false).colors.get(role),
            default_theme(true).colors.get(role)
        );
    }
    let builds = Rc::new(Cell::new(0));
    let slot = Slot::default();
    let s = slot.clone();
    let mut app = App::new(
        painter(),
        counted(&builds, move || {
            column((probe(stars(&ROLES).size(96.0), &s),))
        }),
    );
    app.set_viewport(800, 1600, 2.0);
    app.frame(0).expect("frame");
    for dark in [true, false, true] {
        app.set_system_dark(dark);
        let c = default_theme(dark).colors;
        assert_eq!(
            glyph_colors_at(&mut app, FRAME),
            ROLES.map(|r| premul(c.get(r))),
            "dark={dark}"
        );
    }
    app.set_font_scale(2.0);
    app.set_font_weight_adjustment(300);
    app.frame(FRAME);
    let f = frame_of(&app, &slot);
    assert_eq!((f.w, f.h), (96.0, 96.0), "an illustration is not text");
    assert_eq!(builds.get(), 1, "no rebuild");
}

#[test]
fn an_illustration_is_decoration_unless_labelled() {
    let mut app = app_at(400, 2.0, || {
        column((stars(&ROLES), stars(&ROLES).label("An empty inbox")))
    });
    let u = tree(&mut app);
    let images = all(&u, Role::Image);
    let labels: Vec<_> = images.iter().map(|(_, n)| n.label()).collect();
    assert_eq!(labels, [Some("An empty inbox")], "{:?}", summary(&u));
    assert!(images[0].1.children().is_empty(), "no node per layer");
    let unlabelled = {
        let mut app = app_at(400, 2.0, || column((stars(&ROLES),)));
        tree(&mut app).nodes.len()
    };
    let bare = {
        let mut app = app_at(400, 2.0, || column(Vec::<Illustration>::new()));
        tree(&mut app).nodes.len()
    };
    assert_eq!(unlabelled, bare, "an unlabelled one adds no node");
}

#[test]
fn illustration_at_rest_wants_no_frame() {
    let mut app = TestApp::new(|| column((stars(&ROLES).label("Done"),)));
    app.settle();
    app.assert_at_rest();
}

#[test]
fn a_steady_frame_allocates_nothing() {
    let mut app = TestApp::new(|| column((stars(&TEN_ROLES[..MAX_ILLUSTRATION_LAYERS]),)));
    app.settle();
    assert_eq!(
        testing::instances(app.scene()).glyphs.len(),
        MAX_ILLUSTRATION_LAYERS
    );
    app.assert_steady();
}

/// Eight different outlines, each an atlas entry of its own.
const OUTLINES: [framebind_core::IconData; MAX_ILLUSTRATION_LAYERS] = [
    icons::STAR,
    icons::FOLDER,
    icons::SEARCH,
    icons::LOCK,
    icons::USER,
    icons::TAG,
    icons::SUN,
    icons::MOON,
];

/// An illustration of the eight `OUTLINES`, `dp` square.
fn eight_outlines(dp: f32) -> Illustration {
    OUTLINES
        .iter()
        .zip(TEN_ROLES)
        .fold(illustration(), |i, (icon, role)| i.layer(*icon, role))
        .size(dp)
}

/// A `TestApp` at `scale`, wide and tall enough for a `dp` square, showing `view`.
fn dense_app<V: framebind_core::View + 'static>(
    scale: f32,
    dp: f32,
    view: impl FnOnce() -> V + 'static,
) -> TestApp {
    let px = (dp * scale).ceil() as u32 + 64;
    let config = TestAppConfig {
        width_px: px.max(1080),
        height_px: px.max(2400),
        scale,
        ..TestAppConfig::default()
    };
    TestApp::from_config(config, view)
}

/// Checks the first frame of `app`: `layers` glyphs, each drawn within 1 px of `dp × scale` a
/// side from a mask no larger than `MAX_ILLUSTRATION_MASK_PX`, an atlas entry per outline, and
/// no warning; then that the screen is steady (0 heap operations a frame).
fn assert_drawn_whole(app: &mut TestApp, layers: usize, dp: f32, scale: f32) {
    let first = testing::instances(app.scene()).glyphs;
    assert_eq!(
        first.len(),
        layers,
        "{dp} dp at {scale}: all in the first frame"
    );
    let side = dp * scale;
    for (i, a) in first.iter().enumerate() {
        let [_, _, w, h] = a.bounds;
        assert!(
            (w - side).abs() <= 1.0 && (h - side).abs() <= 1.0,
            "{dp} dp at {scale}: {:?}, not {side} px",
            a.bounds
        );
        let [_, _, uw, uh] = a.uv;
        assert!(
            uw <= MAX_ILLUSTRATION_MASK_PX && uh <= MAX_ILLUSTRATION_MASK_PX,
            "{dp} dp at {scale}: a mask of {uw} x {uh} px"
        );
        for b in &first[i + 1..] {
            assert_ne!(a.uv, b.uv, "an atlas entry per outline");
        }
    }
    assert!(
        warnings(app.app_mut()).is_empty(),
        "{dp} dp at {scale}: nothing refused"
    );
    app.settle();
    app.assert_steady();
}

/// Eight different outlines at the default size, at densities 3.5 (448 px a side) and 4 (512
/// px, the largest mask drawn unscaled): each drawn as its own mask, at scale 1.
#[test]
fn eight_distinct_layers_at_the_default_size_draw() {
    for scale in [3.5, 4.0] {
        let mut app = dense_app(scale, DEFAULT_ILLUSTRATION_DP, || {
            column((eight_outlines(DEFAULT_ILLUSTRATION_DP),))
        });
        let side = DEFAULT_ILLUSTRATION_DP * scale;
        let masks: Vec<_> = testing::instances(app.scene())
            .glyphs
            .iter()
            .map(|g| [g.uv[2], g.uv[3]])
            .collect();
        assert_eq!(masks, [[side, side]; MAX_ILLUSTRATION_LAYERS], "{scale}");
        assert_drawn_whole(
            &mut app,
            MAX_ILLUSTRATION_LAYERS,
            DEFAULT_ILLUSTRATION_DP,
            scale,
        );
    }
}

/// A layer whose mask would pass `MAX_ILLUSTRATION_MASK_PX` (128 dp at 4.5 is 576 px; 400 dp at
/// 10 is 4,000 px) is drawn from a held mask, zoomed: whole, at its full size, with no warning.
#[test]
fn a_large_illustration_draws_on_a_dense_screen() {
    for scale in [4.5, 10.0] {
        for dp in [DEFAULT_ILLUSTRATION_DP, 400.0] {
            let mut app = dense_app(scale, dp, move || column((eight_outlines(dp),)));
            assert_drawn_whole(&mut app, MAX_ILLUSTRATION_LAYERS, dp, scale);
        }
    }
}

/// A density change re-sizes the layers and the zoom through their bindings: no rebuild.
#[test]
fn a_density_change_redraws_without_rebuild() {
    let builds = Rc::new(Cell::new(0));
    let b = Rc::clone(&builds);
    let dp = DEFAULT_ILLUSTRATION_DP;
    let mut app = dense_app(2.0, dp, move || {
        move |cx: &mut framebind_core::BuildCx| {
            b.set(b.get() + 1);
            framebind_core::View::build(column((eight_outlines(dp),)), cx)
        }
    });
    assert_eq!(
        testing::instances(app.scene()).glyphs.len(),
        MAX_ILLUSTRATION_LAYERS
    );
    app.app_mut().set_viewport(1080, 2400, 4.5);
    app.settle();
    // The 256 px masks of density 2 are still in the atlas in the first frame at 4.5, so not
    // every 512 px mask packs at once. The text painter tries a mask that found no room again
    // after `GREY_RETRY_FRAMES` (2), once the old masks are stale, but asks for no frame to do
    // it: the next frames that repaint draw the rest.
    for _ in 0..3 {
        app.app_mut().repaint_all();
        app.frame();
    }
    let drawn = testing::instances(app.scene()).glyphs;
    assert_eq!(drawn.len(), MAX_ILLUSTRATION_LAYERS);
    for g in &drawn {
        assert!((g.bounds[2] - dp * 4.5).abs() <= 1.0, "{:?}", g.bounds);
    }
    assert!(warnings(app.app_mut()).is_empty());
    assert_eq!(builds.get(), 1, "no rebuild");
    app.assert_steady();
}

/// Past `MAX_TRANSFORM_SCALE` times the mask (8 × 512 = 4,096 px a side), the zoom is split
/// over nested holders, and the layer still draws whole.
#[test]
fn a_size_past_one_zoom_step_still_draws() {
    let (dp, scale) = (1_000.0, 4.5);
    let mut app = dense_app(scale, dp, move || column((stars(&ROLES[..2]).size(dp),)));
    let first = testing::instances(app.scene()).glyphs;
    assert_eq!(first.len(), 2, "4,500 px a side");
    for g in &first {
        assert!((g.bounds[2] - dp * scale).abs() <= 1.0, "{:?}", g.bounds);
        assert!(g.uv[2] <= MAX_ILLUSTRATION_MASK_PX, "{:?}", g.uv);
    }
    assert!(warnings(app.app_mut()).is_empty(), "nothing refused");
    app.settle();
    app.assert_steady();
}
