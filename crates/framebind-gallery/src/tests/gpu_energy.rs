//! Reproducible List-frame area meter, not a GPU invocation or energy counter.
//! Run with `cargo test -p framebind-gallery gpu_energy -- --nocapture`.

use framebind_core::testing;
use framebind_core::{ClassCost, FrameCost, Rgba, Scene};
use framebind_render::color::to_linear_premul;
use framebind_render::geometry::{Rect, Size};
use framebind_render::instances::QuadInstance;
use framebind_render::scene::Quad;
use framebind_widgets::default_theme;

use super::{BackEvent, H, Phone, W, node_box, phone, quads};
use crate::list;

/// Pixel 6 raw rows record 1080×2400, density 420 dpi, font scale 1 and night mode.
const PIXEL_SCALE: f32 = 420.0 / 160.0;
const SURFACE: [f32; 4] = [0.0, 0.0, W as f32, H as f32];
/// A middle-of-list frame with both end rows clipped, away from navigation/overscroll.
const SCROLL_DP: f32 = 1_000.0 * list::ROW_HEIGHT + 36.25;
pub(super) const STATS: &str = "ui 0.31 ms · render 0.12 ms · gpu 0.09 ms";

/// A List frame's cost from `Scene::cost`, and the List's colour categories on top of it: the
/// area of the quads with one meaning (a row's fill, a divider, a backing).
#[derive(Debug, Default)]
struct Meter {
    cost: FrameCost,
    plain_opaque: ClassCost,
    with_radius: ClassCost,
    background: ClassCost,
    navigation_background: ClassCost,
    swipe_backing: ClassCost,
    row_fill: ClassCost,
    divider: ClassCost,
}

/// The area a quad shades inside its clip and the surface: `Scene::cost` of a scene that
/// holds that quad alone, so the meter has no clipping arithmetic of its own.
fn lone_quad_px(bounds: [f32; 4], radii: [f32; 4], clip: [f32; 4]) -> f64 {
    let rect = |[x, y, w, h]: [f32; 4]| Rect { x, y, w, h };
    let mut scene = Scene::default();
    scene.push_clip(rect(clip));
    scene.push_quad(Quad {
        bounds: rect(bounds),
        radii,
        fill: Rgba(255, 255, 255, 255),
        border_width: 0.0,
        border: Rgba(0, 0, 0, 0),
    });
    let cost = scene.cost(Size { w: W, h: H });
    cost.opaque_flat.area_px + cost.blended_plain.area_px + cost.rounded.area_px
}

/// Counts the quads of `quads` that `keep` selects, with the area each shades.
fn category(quads: &[QuadInstance], keep: impl Fn(&QuadInstance) -> bool) -> ClassCost {
    let chosen = quads.iter().filter(|q| keep(q));
    let (count, area_px) = chosen.fold((0, 0.0), |(count, area_px), q| {
        (count + 1, area_px + lone_quad_px(q.bounds, q.radii, q.clip))
    });
    ClassCost::new(count, area_px)
}

fn plain_opaque(q: &QuadInstance) -> bool {
    q.fill[3] == 1.0 && q.radii == [0.0; 4] && q.border_width == 0.0
}

impl Meter {
    fn read(scene: &Scene, dark: bool) -> Self {
        let colors = default_theme(dark).colors;
        let quads = testing::instances(scene).quads;
        let filled = |role| move |q: &QuadInstance| q.fill == to_linear_premul(role);
        Self {
            cost: scene.cost(Size { w: W, h: H }),
            plain_opaque: category(&quads, plain_opaque),
            with_radius: category(&quads, |q| q.radii.iter().any(|r| *r > 0.0)),
            background: category(&quads, |q| {
                q.bounds == SURFACE && filled(colors.background)(q)
            }),
            navigation_background: category(&quads, |q| {
                q.bounds != SURFACE && filled(colors.background)(q)
            }),
            swipe_backing: category(&quads, filled(colors.danger)),
            // A row and a divider have no border; the Back button is a Tonal button, which is
            // `Surface` in the light theme and the colour of a divider in the dark one.
            row_fill: category(&quads, |q| {
                filled(colors.surface)(q) && q.border_width == 0.0
            }),
            divider: category(&quads, |q| {
                filled(colors.separator)(q) && q.border_width == 0.0
            }),
        }
    }

    /// Every quad class: the quad pipeline's instances and area.
    fn quads(&self) -> ClassCost {
        let classes = [
            self.cost.opaque_flat,
            self.cost.blended_plain,
            self.cost.rounded,
        ];
        ClassCost::new(
            classes.iter().map(|c| c.instances).sum(),
            classes.iter().map(|c| c.area_px).sum(),
        )
    }

    /// The area every class shades, summed.
    fn total(&self) -> f64 {
        self.cost.overdraw() * self.cost.surface_px
    }

    fn print(&self, state: &str, dark: bool) {
        println!(
            "List state={state} dark={dark} surface={:.0}",
            self.cost.surface_px
        );
        let c = &self.cost;
        let classes = [
            ("Shadow", c.shadow),
            ("Quad", self.quads()),
            ("Line", c.line),
            ("Glyph", c.glyph),
            ("ColorGlyph", c.color_glyph),
            ("Picture", c.picture),
        ];
        for (kind, class) in classes {
            println!(
                "{kind}: instances={} clipped={:.3} share={:.3}%",
                class.instances,
                class.area_px,
                100.0 * class.area_px / self.total()
            );
        }
        println!(
            "plain_opaque={:?} with_radius={:?} background={:?} navigation_background={:?}\n\
             swipe_backing={:?} row_fill={:?} divider={:?}\n\
             total={:.3} outside_clip={:.3} overdraw={:.6} with_clear={:.6} batches={} clip_runs={}",
            self.plain_opaque,
            self.with_radius,
            self.background,
            self.navigation_background,
            self.swipe_backing,
            self.row_fill,
            self.divider,
            self.total(),
            c.outside_clip.area_px,
            c.overdraw(),
            1.0 + c.overdraw(),
            c.batches,
            c.clip_runs
        );
    }
}

fn list_phone(dark: bool) -> Phone {
    let mut p = phone();
    p.app.set_viewport(W, H, PIXEL_SCALE);
    p.scale = PIXEL_SCALE;
    p.open(0);
    p.app.set_system_dark(dark);
    p
}

#[test]
fn a_lone_quad_clips_on_every_edge() {
    let bounds = [10.0, 20.0, 30.0, 40.0];
    for (clip, expected) in [
        ([0.0, 0.0, 100.0, 100.0], 1200.0),
        ([20.0, 30.0, 10.0, 20.0], 200.0),
        ([0.0, 0.0, 20.0, 30.0], 100.0),
        ([40.0, 20.0, 1.0, 40.0], 0.0),
        ([0.0, 0.0, 0.0, 0.0], 0.0),
    ] {
        assert_eq!(
            lone_quad_px(bounds, [0.0; 4], clip),
            expected,
            "clip={clip:?}"
        );
    }
    // Off the surface's top left, and cut by a clip inside the surface.
    let cut = lone_quad_px(
        [-10.0, -20.0, 30.0, 50.0],
        [0.0; 4],
        [5.0, 5.0, 100.0, 100.0],
    );
    assert_eq!(cut, 375.0);
}

fn clipped_fixture() -> Scene {
    use framebind_core::Rgba;
    use framebind_render::geometry::Rect;
    use framebind_render::scene::{ColorGlyph, Glyph, Quad, Shadow};

    let bounds = Rect {
        x: 10.0,
        y: 20.0,
        w: 30.0,
        h: 40.0,
    };
    let mut scene = Scene::default();
    scene.push_clip(Rect {
        x: 20.0,
        y: 30.0,
        w: 10.0,
        h: 20.0,
    });
    scene.push_shadow(Shadow {
        bounds,
        radius: 3.0,
        blur: 2.0,
        color: Rgba(0, 0, 0, 100),
    });
    scene.push_quad(Quad {
        bounds,
        radii: [0.0; 4],
        fill: Rgba(255, 255, 255, 255),
        border_width: 0.0,
        border: Rgba(0, 0, 0, 0),
    });
    let glyph_bounds = Rect {
        x: 18.0,
        y: 28.0,
        w: 4.0,
        h: 4.0,
    };
    scene.push_glyph(Glyph {
        bounds: glyph_bounds,
        uv: glyph_bounds,
        color: Rgba(0, 0, 0, 255),
    });
    scene.push_color_glyph(ColorGlyph {
        bounds: glyph_bounds,
        uv: glyph_bounds,
        opacity: 255,
    });
    scene
}

#[test]
fn gpu_energy_meter_counts_blur_extent_and_both_atlases() {
    let meter = Meter::read(&clipped_fixture(), false);
    assert_eq!(meter.cost.shadow, ClassCost::new(1, 200.0));
    assert_eq!(meter.quads(), ClassCost::new(1, 200.0));
    assert_eq!(meter.cost.line, ClassCost::new(0, 0.0));
    assert_eq!(meter.cost.glyph, ClassCost::new(1, 4.0));
    assert_eq!(meter.cost.color_glyph, ClassCost::new(1, 4.0));
    assert_eq!(meter.plain_opaque.instances, 1);
    assert!((meter.total() - 408.0).abs() < 1e-6, "{}", meter.total());
    // The rectangles' areas before the clip, 2,184 + 1,200 + 16 + 16, less the 408 inside it.
    assert_eq!(meter.cost.outside_clip.area_px, 3008.0);
}

/// Within this many px² of an expected area: the areas are f32 rectangles summed in f64.
const AREA_TOLERANCE: f64 = 1.0;

fn assert_area(class: ClassCost, instances: usize, area_px: f64, what: &str) {
    assert_eq!(class.instances, instances, "{what}: {class:?}");
    assert!(
        (class.area_px - area_px).abs() <= AREA_TOLERANCE,
        "{what}: {} px², expected {area_px}",
        class.area_px
    );
}

/// The exact geometry of this fixture, not a ceiling: a regression in either direction fails.
/// 36 quads, 11,563,853 and 11,533,910 px² before the clear-colour rule (D-RENDER-12); 33 quads,
/// 4,352,585 and 4,322,642 px² before the swipe row owned its backing (D-VIEW-10). The footer
/// line of three numbers draws 13 more glyphs than the old two (`render`, one more number
/// of 4, its `ms` and one more middle dot): 477 to 490 at the top and 556 to 569 scrolled,
/// 3,474 px² more in both. The line then left the page for the Lab page: its glyphs are gone
/// and the list's viewport is 27.6 dp taller, so the row fills cover more area: 490 to 464
/// glyphs at the top and 569 to 557 scrolled, the quads 2,110,548.1 to 2,188,794.0 px². Soft's
/// top bar and header (a hairline card, 600 titles) move the row fills to 2,182,727.6 px², and its
/// 16 dp body on a 24 dp line makes the glyph rectangles 148,858 to 170,627 px² at the top and
/// 185,932 to 211,255 scrolled. The Back button draws at the look's 44 dp control height and no
/// longer at its 48 dp target (the hit outset wiring), so the list starts 4 dp higher: the row
/// fills 2,132,730 to 2,144,070 px², the quads 2,182,727.6 to 2,192,263.6 px² at the top (22) and
/// 2,195,098.6 px² scrolled (24, one more row fill and one more divider), the Back button 21,647.6
/// to 19,843.6 px², and the glyph rectangles 170,627 to 170,649 px² at the top. The tab bar then
/// ended the page the list's viewport is 80 dp shorter and shows one row and one divider fewer,
/// and the bar adds its background (counted with the row fills), its line (with the dividers) and
/// the chosen tab's pill: 23 quads at the top and scrolled, 2,271,879.9 px², 11 row fills and 10
/// dividers, 443 glyphs at the top (172,554 px²) and 532 scrolled (212,736 px²), and two rounded
/// quads (the Back button and the pill), 31,419.9 px². The List page then became a search field,
/// four chips and rows with an avatar and no fill at rest, so the rows no longer cover the
/// surface: 25 quads at the top and 27 scrolled (603,252.6 and 603,299.8 px²), of which 10 and 11
/// are flat (the one fill, 294,840 px², is the tab bar's background, and 9 and 10 are dividers)
/// and 15 and 16 are rounded (the search field, four chips, the pill and an avatar per visible
/// row: 283,779.6 and 281,102.1 px²), 283 glyphs at the top (140,971 px²) and 364 scrolled
/// (176,054 px²), and 744,223.6 and 779,353.8 px² shaded in all. The viewport shows 9 whole rows;
/// scrolled, 8 whole rows and the two at the ends cut. A selected row then drew no check at its
/// end and no row kept room for one, so the times sit 28 dp further out and the glyph rectangles
/// are 140,971 to 141,194 px² at the top and 176,054 to 175,649 scrolled (the counts are the same,
/// 283 and 364), the shaded area 744,446.6 and 778,948.8 px².
fn check_list_baseline(meter: &Meter, scrolling: bool) {
    let (glyphs, glyph_area, total, quads, quad_area, rows, row_area, dividers, divider_area) =
        if scrolling {
            (
                364,
                175_649.0,
                778_948.838,
                27,
                603_299.838,
                1,
                294_840.0,
                10,
                27_357.75,
            )
        } else {
            (
                283,
                141_194.0,
                744_446.588,
                25,
                603_252.588,
                1,
                294_840.0,
                9,
                24_633.0,
            )
        };
    let (rounded, rounded_area) = if scrolling {
        (16, 281_102.088_435_173)
    } else {
        (15, 283_779.588_435_173)
    };
    assert_area(meter.cost.shadow, 0, 0.0, "shadows");
    assert_area(meter.quads(), quads, quad_area, "quads");
    assert_area(meter.cost.line, 0, 0.0, "lines");
    assert_area(meter.cost.glyph, glyphs, glyph_area, "glyphs");
    assert_area(meter.cost.color_glyph, 0, 0.0, "colour glyphs");
    // The shell, navigator and page backgrounds are the clear colour over nothing.
    assert_area(meter.background, 0, 0.0, "full-surface root quad");
    assert_area(
        meter.navigation_background,
        0,
        0.0,
        "navigator and page backgrounds",
    );
    // At rest no backing is painted: the rows' red shows only where a swipe uncovers it.
    assert_area(meter.swipe_backing, 0, 0.0, "swipe backings");
    assert_area(meter.row_fill, rows, row_area, "row fills");
    assert_area(meter.divider, dividers, divider_area, "dividers");
    assert_area(
        meter.with_radius,
        rounded,
        rounded_area,
        "the search field, the chips, the avatars and the chosen tab's pill",
    );
    assert!(
        (meter.total() - total).abs() <= AREA_TOLERANCE,
        "total {} px², expected {total}",
        meter.total()
    );
}

#[test]
fn gpu_energy_list_frame_meter() {
    for dark in [true, false] {
        let mut p = list_phone(dark);
        let state = list::probe().expect("List built through App");
        for (name, offset) in [("top", 0.0), ("scroll", SCROLL_DP)] {
            p.app.update(|| state.offset.set(offset));
            let scene = p.settle();
            assert_eq!(p.app.update(|| state.offset.get_untracked()), offset);
            let meter = Meter::read(&scene, dark);
            meter.print(name, dark);
            check_list_baseline(&meter, offset > 0.0);
            let c = &meter.cost;
            // The List draws no glass, which has no class of its own.
            let counts = [
                c.shadow.instances,
                0,
                meter.quads().instances,
                c.picture.instances,
                c.line.instances,
                c.glyph.instances,
                c.color_glyph.instances,
            ];
            assert_eq!(counts, scene.instance_counts());
            assert!(p.frame().is_none(), "List requests no frames at rest");
            p.app.recycle_scene(scene);
        }
    }
}

/// The page backgrounds in the clear colour, as `[x, y, w, h]` px.
fn page_backgrounds(scene: &Scene) -> Vec<[f32; 4]> {
    quads(scene, default_theme(false).colors.background)
}

#[test]
fn a_page_background_is_drawn_while_it_slides_over_another_page() {
    let mut p = phone();
    let home = p.settle();
    assert!(
        page_backgrounds(&home).is_empty(),
        "at rest: the clear colour"
    );
    let list_row = node_box(&mut p, accesskit::Role::ListItem, "List");
    p.tap(list_row);
    // Some frames into the slide: Home's content is drawn first, under the List page.
    for _ in 0..4 {
        p.frame().expect("the slide goes on");
    }
    let pushing = p.frame().expect("the slide goes on");
    let incoming = page_backgrounds(&pushing);
    assert!(!incoming.is_empty(), "the List page covers Home's content");
    assert!(
        incoming.iter().all(|b| b[0] > 0.0),
        "it is still sliding in: {incoming:?}"
    );
    let list = p.settle();
    assert!(page_backgrounds(&list).is_empty(), "at rest again");
    p.app.recycle_scene(list);
    // Back: the List page slides out over Home, which is drawn below it.
    assert!(p.app.back(BackEvent::Invoked));
    for _ in 0..4 {
        p.frame().expect("the slide goes on");
    }
    let popping = p.frame().expect("the slide goes on");
    assert!(
        !page_backgrounds(&popping).is_empty(),
        "the List page covers Home's content"
    );
    assert!(page_backgrounds(&p.settle()).is_empty(), "at rest on Home");
}
