//! Two glass surfaces of the look that overlap, drawn by the CPU reference as the app draws them: past
//! its own round shape the upper one changes nothing of the lower one but for its outline and its shadow,
//! and it leaves no part of the lower one out in the corners of its box.

use framebind_core::{
    BuildCx, Density, Dimension, ElementId, GlassLevel, GlassMaterial, GlassStyle, LayoutStyle,
    Offsets, Position, Rgba, ShadowStyle, TextStyle, Visual,
};
use framebind_look_glass::GLASS;
use framebind_render::geometry::Size;
use framebind_render::testing::reference::{Image, ReferenceAtlases, render_glass};
use framebind_test::{TestApp, TestAppConfig};
use framebind_widgets::{LookInput, Material, MaterialRole};

const SCALE: f32 = 2.0;
const SIDE_DP: f32 = 200.0;
/// How far past the shape an outline draws, px: its 0.5 dp, its soft edge's 3 sigmas, and the half pixel
/// of an edge.
const OUTLINE_PX: f32 = 2.6;

/// A surface: its box in dp (x, y, w, h), its corners' radius, its glass and its element's own shadow.
#[derive(Clone, Copy)]
struct Surface {
    at: [f32; 4],
    radius: f32,
    style: GlassStyle,
    shadow: Option<ShadowStyle>,
}

fn style(dark: bool, role: MaterialRole) -> GlassStyle {
    let input = LookInput::new(dark, Density::Touch, false, false, false);
    let theme = GLASS.theme(input.with_glass_material(GlassMaterial::Regular));
    let Material::Glass(tokens) = theme.materials.get(role) else {
        panic!("{role:?} is glass");
    };
    tokens.at(GlassLevel::DEFAULT)
}

fn placed([x, y, w, h]: [f32; 4]) -> LayoutStyle {
    LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            start: Some(x),
            top: Some(y),
            ..Offsets::default()
        },
        width: Dimension::Dp(w),
        height: Dimension::Dp(h),
        ..LayoutStyle::default()
    }
}

/// What the surfaces lie on and what is drawn between them.
#[derive(Clone, Copy, Debug)]
struct Page {
    dark: bool,
    text: bool,
    /// A mark on the first surface, drawn before the second, clear of the second's shape.
    between: bool,
}

/// The page with `surfaces` on it, in order, drawn as glass.
fn drawn(page: Page, surfaces: &[Surface]) -> Image {
    let side = (SIDE_DP * SCALE) as u32;
    let config = TestAppConfig {
        width_px: side,
        height_px: side,
        scale: SCALE,
        ..TestAppConfig::default()
    };
    let (ground, ink) = if page.dark {
        (Rgba(28, 28, 30, 255), Rgba(255, 255, 255, 255))
    } else {
        (Rgba(255, 255, 255, 255), Rgba(0, 0, 0, 255))
    };
    let shown = surfaces.to_vec();
    let mut app = TestApp::from_config(config, move || {
        move |cx: &mut BuildCx| -> ElementId {
            let root = cx.element();
            let mut kids = Vec::new();
            for n in 0..if page.text { 10 } else { 0 } {
                let line = || "Learn about the design and history".to_owned();
                let e = cx.text(line, move || (TextStyle::new(15.0), ink));
                cx.bind_layout(e, move || placed([2.0, 20.0 * n as f32, 400.0, 20.0]));
                kids.push(e);
            }
            for (i, surface) in shown.iter().copied().enumerate() {
                let e = cx.element();
                cx.bind_layout(e, move || placed(surface.at));
                cx.bind_visual(e, move || {
                    let visual = Visual::default().radii([surface.radius; 4]);
                    visual.shadow(surface.shadow).glass(surface.style)
                });
                kids.push(e);
                if i == 0 && page.between {
                    let mark = cx.element();
                    let [x, y, _, h] = surface.at;
                    cx.bind_layout(mark, move || placed([x + 20.0, y + h / 2.0, 4.0, 4.0]));
                    cx.bind_visual(mark, move || Visual::default().background(ink));
                    kids.push(mark);
                }
            }
            cx.set_children(root, &kids);
            root
        }
    });
    app.settle();
    let mut atlases = ReferenceAtlases::new();
    atlases.apply(&app.app_mut().text_painter_mut().take_uploads());
    let size = Size { w: side, h: side };
    let glass = app.scene().cost(size).glass.surfaces;
    assert_eq!(glass, surfaces.len(), "each is drawn as glass");
    render_glass(app.scene(), ground, size, &atlases)
}

/// How far the centre of the pixel `(x, y)` lies outside `surface`'s rounded shape, px; below 0 inside.
fn outside(surface: &Surface, x: u32, y: u32) -> f32 {
    let [left, top, w, h] = surface.at.map(|v| v * SCALE);
    let r = (surface.radius * SCALE).min(w.min(h) / 2.0);
    let across = (x as f32 + 0.5 - left - w / 2.0).abs() - w / 2.0 + r;
    let down = (y as f32 + 0.5 - top - h / 2.0).abs() - h / 2.0 + r;
    across.max(0.0).hypot(down.max(0.0)) + across.max(down).min(0.0) - r
}

fn light(level: u8) -> f32 {
    let v = f32::from(level) / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// Draws `lower` with and without `upper` on `page` and holds every pixel outside `upper`'s shape to the
/// picture without it: equal where only an outline can lie, no lighter anywhere, and past the outline
/// no darker than its shadows make it.
fn check(what: &str, page: Page, lower: Surface, upper: Surface) {
    let (alone, both) = (drawn(page, &[lower]), drawn(page, &[lower, upper]));
    let model = upper.style.shadow.map_or(0.0, |s| s.alpha);
    let own = upper.shadow.map_or(0.0, |s| f32::from(s.color.3) / 255.0);
    let through = (1.0 - model) * (1.0 - own);
    let side = (SIDE_DP * SCALE) as u32;
    let mut darkest_line = 0;
    for (x, y) in (0..side).flat_map(|y| (0..side).map(move |x| (x, y))) {
        let away = outside(&upper, x, y);
        if away <= 0.5 {
            continue;
        }
        let (a, b) = (alone.pixel(x, y), both.pixel(x, y));
        let at = format!("{what}, {page:?}, pixel {x},{y}, {away:.1} px outside: {b:?} for {a:?}");
        let line = upper.style.outline.is_some() && away <= OUTLINE_PX;
        for (a, b) in a.into_iter().zip(b).take(3) {
            if through == 1.0 && !line {
                assert_eq!(a, b, "{at}");
            }
            assert!(b <= a, "lighter: {at}");
            // Half a level each for the two pictures' rounding.
            let least = light(a.saturating_sub(1)) * through;
            assert!(line || light(b.saturating_add(1)) >= least, "darker: {at}");
            if line && outside(&lower, x, y) < -4.0 {
                darkest_line = darkest_line.max(a - b);
            }
        }
    }
    if upper.style.outline.is_some() {
        assert!(
            darkest_line >= 20,
            "{what}, {page:?}: no line over the lower one"
        );
    }
}

/// `check` on a light and a dark page, over a plain page and over text, with nothing between the two
/// surfaces and with a mark that parts them.
fn check_pages(what: &str, pair: impl Fn(bool) -> (Surface, Surface)) {
    for dark in [false, true] {
        let (lower, upper) = pair(dark);
        for (text, between) in [(false, false), (true, false), (true, true)] {
            let page = Page {
                dark,
                text,
                between,
            };
            check(what, page, lower, upper);
        }
    }
}

const LEFT: [f32; 4] = [20.0, 80.0, 100.0, 36.0];
const RIGHT: [f32; 4] = [112.0, 80.0, 70.0, 36.0];

#[test]
fn overlapping_capsules_leave_no_gap() {
    // The capsules of Apple's capture that overlap by 8 dp: as the look draws them, and with no line
    // and no shadow, when both lie in one layer of the scene.
    let capsule = |dark: bool, at: [f32; 4]| Surface {
        at,
        radius: 18.0,
        style: style(dark, MaterialRole::Floating),
        shadow: None,
    };
    check_pages("two buttons", |dark| {
        (capsule(dark, LEFT), capsule(dark, RIGHT))
    });
    check_pages("two bare capsules", |dark| {
        let bare = |at| {
            let mut surface = capsule(dark, at);
            surface.style.outline = None;
            surface.style.shadow = None;
            surface
        };
        (bare(LEFT), bare(RIGHT))
    });
}

#[test]
fn a_surface_over_a_bar_leaves_no_gap() {
    // What the widgets lay over a tab bar: a snackbar, and a menu or a dialog, each with its level's
    // shadow, and the corners of each on the bar.
    let level = Some(ShadowStyle::new(10.0, 16.5, Rgba(0, 0, 0, 51)));
    for (what, role, at, radius) in [
        (
            "a snackbar over a bar",
            MaterialRole::Snackbar,
            [40.0, 100.0, 120.0, 44.0],
            12.0,
        ),
        (
            "a dialog over a bar",
            MaterialRole::Sheet,
            [30.0, 20.0, 140.0, 142.0],
            26.0,
        ),
    ] {
        check_pages(what, |dark| {
            let bar = Surface {
                at: [10.0, 120.0, 180.0, 62.0],
                radius: 31.0,
                style: style(dark, MaterialRole::Bar),
                shadow: None,
            };
            let over = Surface {
                at,
                radius,
                style: style(dark, role),
                shadow: level,
            };
            (bar, over)
        });
    }
}
