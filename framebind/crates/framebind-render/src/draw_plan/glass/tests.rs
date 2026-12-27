//! The glass plan: glass layers, their sub-rectangles, their backdrops, the backdrop key and its
//! cache, the backdrop steps and the damage growth.

use super::page::MAX_PAGE_HEIGHT_PX;
use super::*;
use crate::alloc_count::heap_ops;
use crate::backend::{PictureUpload, TextureSlot, TextureUpload};
use crate::color::Rgba;
use crate::damage::{Damage, FrameFacts, Region};
use crate::draw_plan::GlassForm;
use crate::geometry::{Rect, Size};
use crate::glass::{DEEPEST_LEVEL, Pass, level_size};
use crate::pack::opaque::FrameOrdering;
use crate::pack::{Ring, SplitFrame, pack_split};
use crate::picture_plan::{PictureStamps, StampBook};
use crate::scene::{Glass, Glyph, INSTANCE_KINDS, Kind, Picture, Quad, Scene, Shadow};
use crate::test_support::{flat_picture, glass_at, picture_at, rect, release_picture};
use crate::warnings::WarningLog;

const SURFACE: Size = Size { w: 400, h: 800 };
const WHITE: Rgba = Rgba(255, 255, 255, 255);
const CARD: Rgba = Rgba(200, 40, 20, 255);
/// The top bar: [`glass_at`] reaches 60 px past its bounds (its blur's `REACH_SIGMAS`).
const TOP_BAR: Rect = rect(0.0, 0.0, 400.0, 60.0);
const TAB_BAR: Rect = rect(40.0, 720.0, 320.0, 60.0);
/// Under the top bar's reach, not under its bounds.
const CARD_UNDER_TOP: Rect = rect(20.0, 80.0, 200.0, 60.0);
/// Under no reach.
const CARD_MIDDLE: Rect = rect(20.0, 380.0, 200.0, 60.0);

fn facts() -> FrameFacts {
    FrameFacts {
        surface: SURFACE,
        clear: WHITE,
        atlas_uploaded: false,
    }
}

fn quad_at(bounds: Rect, fill: Rgba) -> Quad {
    Quad {
        bounds,
        radii: [0.0; 4],
        fill,
        border_width: 0.0,
        border: fill,
    }
}

fn glyph_at(bounds: Rect) -> Glyph {
    Glyph {
        bounds,
        uv: rect(0.0, 0.0, 1.0, 1.0),
        color: Rgba(0, 0, 0, 255),
    }
}

/// A plan of `scene` with a fresh cache.
fn planned(scene: &Scene) -> GlassPlan {
    planned_with(scene, facts())
}

/// One drawn frame: planned, then committed.
fn draw(plan: &mut GlassPlan, scene: &Scene, facts: FrameFacts, keys: &mut BackdropKeys) {
    plan.make((scene, &PictureStamps::ALL), facts, keys);
    keys.commit();
}

fn planned_with(scene: &Scene, facts: FrameFacts) -> GlassPlan {
    let mut plan = GlassPlan::new();
    plan.make(
        (scene, &PictureStamps::ALL),
        facts,
        &mut BackdropKeys::new(),
    );
    plan
}

/// The feed under the bars: a background, a card under the top bar's reach and one under no
/// reach.
fn feed(s: &mut Scene, card: Rgba) {
    s.push_quad(quad_at(rect(0.0, 0.0, 400.0, 800.0), WHITE));
    s.push_quad(quad_at(CARD_UNDER_TOP, card));
    s.push_quad(quad_at(CARD_MIDDLE, CARD));
}

/// The feed, a top bar with its title and a tab bar with an icon, in the paint walk's order.
fn bars(card: Rgba) -> Scene {
    let mut s = Scene::default();
    feed(&mut s, card);
    s.push_glass(glass_at(TOP_BAR));
    s.push_glyph(glyph_at(rect(20.0, 20.0, 100.0, 20.0)));
    s.push_glass(glass_at(TAB_BAR));
    s.push_glyph(glyph_at(rect(60.0, 740.0, 20.0, 20.0)));
    s
}

/// The runs of `surface`'s backdrop, as (kind, first, count).
fn runs_of(plan: &GlassPlan, surface: usize) -> Vec<(Kind, u32, u32)> {
    plan.backdrop(surface)
        .map(|run| (run.kind, run.first, run.count))
        .collect()
}

fn steps_of(plan: &GlassPlan) -> Vec<GlassStep> {
    let mut steps = Vec::new();
    plan.steps(&mut |step| steps.push(step));
    assert_eq!(plan.has_steps(), !steps.is_empty());
    steps
}

fn warnings_of(plan: &GlassPlan) -> Vec<(&'static str, u32)> {
    let mut log = WarningLog::default();
    plan.note_warnings(&mut log);
    log.take().iter().map(|w| (w.kind, w.count)).collect()
}

#[test]
fn bars_share_one_glass_layer() {
    // The top bar's title lies between the bars in draw order, outside the tab bar's reach.
    let s = bars(CARD);
    let plan = planned(&s);
    assert_eq!(plan.layers().len(), 1);
    assert_eq!(plan.surfaces().len(), 2);
    assert_eq!(plan.layer_of(0), Some(0));
    assert_eq!(plan.layer_of(1), Some(0));
    assert!(!plan.draws_fallback(0) && !plan.draws_fallback(1));
    assert!(warnings_of(&plan).is_empty());
}

#[test]
fn label_between_splits_glass_layers() {
    // A label drawn after the top bar, inside the tab bar's reach: the tab bar must see it.
    let mut s = Scene::default();
    feed(&mut s, CARD);
    s.push_glass(glass_at(TOP_BAR));
    s.push_glyph(glyph_at(rect(60.0, 650.0, 40.0, 20.0)));
    s.push_glass(glass_at(TAB_BAR));
    let plan = planned(&s);
    assert_eq!(plan.layers().len(), 2);
    assert_eq!(plan.layer_of(0), Some(0));
    assert_eq!(plan.layer_of(1), Some(1));
    // The label is in the second layer's backdrop.
    let runs = runs_of(&plan, 1);
    assert!(runs.contains(&(Kind::Glyph, 0, 1)), "{runs:?}");
}

#[test]
fn overlapping_glass_in_one_batch_splits() {
    // Two glass surfaces in one scene batch; the second's reach meets the first's bounds.
    let mut s = Scene::default();
    feed(&mut s, CARD);
    s.push_glass(glass_at(rect(0.0, 100.0, 200.0, 100.0)));
    s.push_glass(glass_at(rect(100.0, 150.0, 200.0, 100.0)));
    let kinds: Vec<Kind> = s.batches().iter().map(|b| b.kind).collect();
    assert_eq!(kinds, [Kind::Quad, Kind::Glass], "one glass batch");
    let plan = planned(&s);
    assert_eq!(plan.layers().len(), 2);
    assert_eq!(runs_of(&plan, 1).last(), Some(&(Kind::Glass, 0, 1)));
    assert!(!runs_of(&plan, 0).iter().any(|r| r.0 == Kind::Glass));
}

#[test]
fn glass_apart_in_one_batch_share_layer() {
    let mut s = Scene::default();
    feed(&mut s, CARD);
    s.push_glass(glass_at(TOP_BAR));
    s.push_glass(glass_at(TAB_BAR));
    let plan = planned(&s);
    assert_eq!(plan.layers().len(), 1);
}

/// Five bars down the surface 100 px apart, the first `first`, each followed by a label inside
/// the next bar's reach.
fn split_bars(first: Glass) -> Scene {
    let mut s = Scene::default();
    feed(&mut s, CARD);
    for i in 0..5 {
        let y = 100.0 * i as f32;
        let bar = glass_at(rect(0.0, y, 400.0, 30.0));
        s.push_glass(if i == 0 { first } else { bar });
        s.push_glyph(glyph_at(rect(10.0, y + 80.0, 20.0, 10.0)));
    }
    s
}

fn five_split_bars() -> Scene {
    split_bars(glass_at(rect(0.0, 0.0, 400.0, 30.0)))
}

#[test]
fn fifth_layer_draws_fallback() {
    let plan = planned(&five_split_bars());
    assert_eq!(plan.layers().len(), MAX_GLASS_LAYERS);
    for glass in 0..4 {
        assert_eq!(plan.layer_of(glass), Some(glass), "glass {glass}");
        assert!(!plan.draws_fallback(glass));
    }
    assert_eq!(plan.layer_of(4), None);
    assert!(plan.draws_fallback(4));
    assert_eq!(plan.backdrop_of(4), None);
    assert_eq!(
        warnings_of(&plan),
        [(WARN_GLASS_LAYERS, 1)],
        "noted once a frame"
    );
}

#[test]
fn backdrop_holds_only_instances_under_reach() {
    let mut s = Scene::default();
    feed(&mut s, CARD);
    s.push_glass(glass_at(TOP_BAR));
    // Content after the glass is never in its backdrop.
    s.push_quad(quad_at(rect(10.0, 10.0, 20.0, 20.0), CARD));
    let plan = planned(&s);
    // The background and the card under the reach; not the middle card (quad 2) nor quad 3.
    assert_eq!(runs_of(&plan, 0), [(Kind::Quad, 0, 2)]);
    assert_eq!(plan.layers()[0].instances(), 2);
}

#[test]
fn backdrop_filters_by_extent_not_bounds() {
    // A shadow whose bounds lie past the reach and whose blur reaches into it.
    let mut s = Scene::default();
    s.push_quad(quad_at(CARD_MIDDLE, CARD));
    s.push_shadow(Shadow {
        bounds: rect(20.0, 160.0, 100.0, 40.0),
        radius: 4.0,
        blur: 20.0,
        color: Rgba(0, 0, 0, 255),
    });
    s.push_quad(quad_at(rect(20.0, 160.0, 100.0, 40.0), CARD));
    s.push_glass(glass_at(TOP_BAR));
    let plan = planned(&s);
    assert_eq!(runs_of(&plan, 0), [(Kind::Shadow, 0, 1)]);
}

#[test]
fn glass_in_backdrop_is_fallback() {
    let with_bar0 = split_bars;
    let bar0 = glass_at(rect(0.0, 0.0, 400.0, 50.0));
    // Bar 0 is in bar 1's backdrop as a glass run.
    let base = planned(&with_bar0(bar0));
    assert!(runs_of(&base, 1).contains(&(Kind::Glass, 0, 1)));
    let key = |s: &Scene| planned(s).layers()[1].key();
    let same = key(&with_bar0(bar0));
    // Its tone and blur are not drawn there: its fallback quad is.
    let tinted = Glass {
        tone: [0.6, 0.2, 0.0, 0.5],
        blur_px: 40.0,
        ..bar0
    };
    assert_eq!(key(&with_bar0(tinted)), same, "tone and blur");
    let refilled = Glass {
        fallback: Rgba(10, 10, 10, 255),
        ..bar0
    };
    assert_ne!(key(&with_bar0(refilled)), same, "fallback fill");
}

#[test]
fn own_shadow_never_in_backdrop() {
    // A quad apart from the bar keeps the current layer holding a later kind, so the glass
    // splits the layer after its own shadow was placed in it.
    let mut s = Scene::default();
    s.push_quad(quad_at(rect(300.0, 700.0, 10.0, 10.0), CARD));
    s.push_shadow(Shadow {
        bounds: TOP_BAR,
        radius: 8.0,
        blur: 6.0,
        color: Rgba(0, 0, 0, 80),
    });
    s.push_glass(glass_at(TOP_BAR));
    let kinds: Vec<Kind> = s.batches().iter().map(|b| b.kind).collect();
    assert_eq!(kinds, [Kind::Quad, Kind::Shadow, Kind::Glass]);
    let plan = planned(&s);
    assert!(runs_of(&plan, 0).is_empty(), "{:?}", runs_of(&plan, 0));
}

#[test]
fn covered_shadow_stays_in_backdrop() {
    // A card's shadow with its card over it: the card covers it, so it stays in its layer and
    // in the bar's backdrop.
    let mut s = Scene::default();
    s.push_shadow(Shadow {
        bounds: CARD_UNDER_TOP,
        radius: 8.0,
        blur: 6.0,
        color: Rgba(0, 0, 0, 80),
    });
    s.push_quad(quad_at(CARD_UNDER_TOP, CARD));
    s.push_glass(glass_at(TOP_BAR));
    let plan = planned(&s);
    assert_eq!(
        runs_of(&plan, 0),
        [(Kind::Shadow, 0, 1), (Kind::Quad, 0, 1)]
    );
}

/// The key of the top bar's layer, for a scene of the feed (with `card`) and the top bar, made
/// by `build` between the feed and the bar.
fn top_key(facts: FrameFacts, build: impl FnOnce(&mut Scene), bar: Glass) -> u64 {
    let mut s = Scene::default();
    s.push_quad(quad_at(rect(0.0, 0.0, 400.0, 800.0), WHITE));
    build(&mut s);
    s.push_quad(quad_at(CARD_MIDDLE, CARD));
    s.push_glass(bar);
    planned_with(&s, facts).layers()[0].key()
}

#[test]
fn key_changes_for_each_backdrop_change() {
    let bar = glass_at(TOP_BAR);
    let card = |s: &mut Scene| s.push_quad(quad_at(CARD_UNDER_TOP, CARD));
    let base = top_key(facts(), card, bar);
    let moved = rect(21.0, 80.0, 200.0, 60.0);
    let changes: [(&str, u64); 8] = [
        (
            "recoloured",
            top_key(
                facts(),
                |s| s.push_quad(quad_at(CARD_UNDER_TOP, WHITE)),
                bar,
            ),
        ),
        (
            "moved",
            top_key(facts(), |s| s.push_quad(quad_at(moved, CARD)), bar),
        ),
        (
            "added",
            top_key(
                facts(),
                |s| {
                    card(s);
                    s.push_quad(quad_at(rect(50.0, 90.0, 10.0, 10.0), CARD));
                },
                bar,
            ),
        ),
        ("removed", top_key(facts(), |_| {}, bar)),
        (
            "clip changed",
            top_key(
                facts(),
                |s| {
                    s.push_clip(rect(0.0, 0.0, 400.0, 120.0));
                    card(s);
                    s.pop_clip();
                },
                bar,
            ),
        ),
        (
            "darken changed",
            top_key(
                facts(),
                |s| {
                    s.set_darken(0.2);
                    card(s);
                    s.set_darken(0.0);
                },
                bar,
            ),
        ),
        (
            "surface resized",
            top_key(
                FrameFacts {
                    surface: Size { w: 400, h: 801 },
                    ..facts()
                },
                card,
                bar,
            ),
        ),
        (
            "plan changed",
            top_key(
                facts(),
                card,
                Glass {
                    blur_px: 40.0,
                    ..bar
                },
            ),
        ),
    ];
    for (change, key) in changes {
        assert_ne!(key, base, "{change}: the key did not change");
    }
}

#[test]
fn key_ignores_change_outside_reach() {
    let bar = glass_at(TOP_BAR);
    let card = |s: &mut Scene| s.push_quad(quad_at(CARD_UNDER_TOP, CARD));
    let base = top_key(facts(), card, bar);
    let far = |fill: Rgba| {
        move |s: &mut Scene| {
            card(s);
            s.push_quad(quad_at(rect(20.0, 500.0, 50.0, 50.0), fill));
        }
    };
    assert_eq!(
        top_key(facts(), far(CARD), bar),
        base,
        "a quad added far away"
    );
    assert_eq!(
        top_key(facts(), far(CARD), bar),
        top_key(facts(), far(WHITE), bar),
        "a quad recoloured far away"
    );
    // A change to the tone of the glass itself is not its backdrop's.
    let tinted = Glass {
        tone: [0.1, 0.8, 0.0, 1.0],
        ..bar
    };
    assert_eq!(top_key(facts(), card, tinted), base, "its own tone");
}

/// Plans `scene` twice with one cache, the second time with `second` facts after `between` ran
/// on the cache, and says whether the second frame reused the layer.
fn reused_after(
    scene: &Scene,
    between: impl FnOnce(&mut BackdropKeys),
    second: FrameFacts,
) -> bool {
    let mut keys = BackdropKeys::new();
    let mut plan = GlassPlan::new();
    draw(&mut plan, scene, facts(), &mut keys);
    assert!(!plan.layers()[0].reused(), "a first frame blurs");
    between(&mut keys);
    draw(&mut plan, scene, second, &mut keys);
    plan.layers()[0].reused()
}

#[test]
fn unchanged_backdrop_is_reused() {
    assert!(reused_after(&bars(CARD), |_| {}, facts()));
}

#[test]
fn changed_backdrop_reblurs() {
    let mut keys = BackdropKeys::new();
    let mut plan = GlassPlan::new();
    draw(&mut plan, &bars(CARD), facts(), &mut keys);
    draw(&mut plan, &bars(WHITE), facts(), &mut keys);
    assert!(!plan.layers()[0].reused());
    draw(&mut plan, &bars(WHITE), facts(), &mut keys);
    assert!(plan.layers()[0].reused());
}

#[test]
fn atlas_upload_clears_every_key() {
    let uploaded = FrameFacts {
        atlas_uploaded: true,
        ..facts()
    };
    assert!(!reused_after(&five_split_bars(), |_| {}, uploaded));
    // Every layer, not only the first.
    let mut keys = BackdropKeys::new();
    let mut plan = GlassPlan::new();
    draw(&mut plan, &five_split_bars(), facts(), &mut keys);
    draw(&mut plan, &five_split_bars(), uploaded, &mut keys);
    assert!(plan.layers().iter().all(|l| !l.reused()));
    draw(&mut plan, &five_split_bars(), facts(), &mut keys);
    assert!(plan.layers().iter().all(GlassLayer::reused));
}

#[test]
fn clear_forgets_every_key() {
    // What a purge, a new surface and a released target call.
    assert!(!reused_after(
        &five_split_bars(),
        BackdropKeys::clear,
        facts()
    ));
    let mut keys = BackdropKeys::new();
    let mut plan = GlassPlan::new();
    draw(&mut plan, &five_split_bars(), facts(), &mut keys);
    keys.clear();
    draw(&mut plan, &five_split_bars(), facts(), &mut keys);
    assert!(plan.layers().iter().all(|l| !l.reused()));
}

#[test]
fn resized_surface_reblurs() {
    let mut keys = BackdropKeys::new();
    let mut plan = GlassPlan::new();
    let s = bars(CARD);
    draw(&mut plan, &s, facts(), &mut keys);
    let taller = FrameFacts {
        surface: Size { w: 400, h: 900 },
        ..facts()
    };
    draw(&mut plan, &s, taller, &mut keys);
    assert!(!plan.layers()[0].reused());
}

#[test]
fn reused_layer_emits_no_backdrop_step() {
    let mut keys = BackdropKeys::new();
    let mut plan = GlassPlan::new();
    draw(&mut plan, &bars(CARD), facts(), &mut keys);
    assert!(!steps_of(&plan).is_empty());
    draw(&mut plan, &bars(CARD), facts(), &mut keys);
    assert_eq!(steps_of(&plan), []);
    let page = plan.page_target();
    assert_eq!((page.w, page.h, plan.strip(0, 0)), (0, 0, None));
}

#[test]
fn steps_draw_then_blur_each_level() {
    let plan = planned(&bars(CARD));
    let target = plan.layers()[0].target();
    let down = |source| GlassStep::Blur {
        layer: 0,
        pass: Pass::Down,
        source,
    };
    let up = |source| GlassStep::Blur {
        layer: 0,
        pass: Pass::Up,
        source,
    };
    let both = [
        GlassStep::BlurRegion { surface: 0 },
        GlassStep::BlurRegion { surface: 1 },
    ];
    let mut expected = vec![GlassStep::BackdropBegin { layer: 0, target }];
    // Each bar's page, then its shrink. The top bar's backdrop: the background and the card; the tab
    // bar's: the background. The second shrink keeps the first one's place.
    for (surface, first, count, keep) in [(0, 0, 2, false), (1, 0, 1, true)] {
        let page = plan.surfaces()[usize::from(surface)].page();
        let extent = Size {
            w: page.w,
            h: page.h,
        };
        expected.extend([
            GlassStep::PageBegin { surface, extent },
            GlassStep::BackdropDraw {
                surface,
                strip: 0,
                kind: Kind::Quad,
                texture: None,
                first,
                count,
            },
            GlassStep::ShrinkBegin { surface, keep },
            GlassStep::ShrinkStrip { surface, strip: 0 },
        ]);
    }
    // The sharp read lies between rungs 0 and 1, the blurred one between 3 and 4: no pass up to rung 2.
    assert_eq!(rungs_of(&plan), [0b11011; 2]);
    for source in 0..4 {
        expected.push(down(source));
        expected.extend(both);
    }
    for rung in [1, 3, 4] {
        expected.push(up(rung));
        expected.extend(both);
    }
    expected.push(GlassStep::BackdropEnd { layer: 0 });
    assert_eq!(steps_of(&plan), expected);
}

fn rungs_of(plan: &GlassPlan) -> Vec<u8> {
    plan.surfaces().iter().map(|s| s.rungs).collect()
}

#[test]
fn blur_steps_skip_surfaces_with_fewer_rungs() {
    let mut s = Scene::default();
    feed(&mut s, CARD);
    // No blur: rung 0 alone, the half-size backdrop with no pass.
    s.push_glass(plain_glass(TOP_BAR));
    s.push_glass(glass_at(TAB_BAR));
    let plan = planned(&s);
    assert_eq!(rungs_of(&plan), [0b1, 0b11011]);
    let regions: Vec<GlassStep> = steps_of(&plan)
        .into_iter()
        .filter(|step| matches!(step, GlassStep::BlurRegion { .. }))
        .collect();
    assert_eq!(regions, [GlassStep::BlurRegion { surface: 1 }; 7]);
}

#[test]
fn no_glass_plans_nothing() {
    let mut s = Scene::default();
    feed(&mut s, CARD);
    let plan = planned(&s);
    assert!(plan.layers().is_empty() && plan.surfaces().is_empty());
    assert_eq!(steps_of(&plan), []);
}

#[test]
fn glass_with_no_layer_plans_nothing() {
    // A lone fallback-only bar, a bar wholly below the surface, and a surface of no pixel.
    let mut lone = Scene::default();
    feed(&mut lone, CARD);
    lone.push_glass(Glass {
        fallback_only: true,
        ..glass_at(TOP_BAR)
    });
    let mut below = Scene::default();
    feed(&mut below, CARD);
    below.push_glass(glass_at(rect(0.0, 900.0, 400.0, 60.0)));
    let none = FrameFacts {
        surface: Size { w: 0, h: 0 },
        ..facts()
    };
    let cases = [
        ("fallback only", lone, facts()),
        ("below the surface", below, facts()),
        ("no pixel", bars(CARD), none),
    ];
    for (case, scene, facts) in cases {
        let plan = planned_with(&scene, facts);
        assert!(plan.layers().is_empty(), "{case}");
        assert!(plan.draws_fallback(0), "{case}");
        assert_eq!(steps_of(&plan), [], "{case}");
    }
}

#[test]
fn atlas_upload_without_glass_clears_keys() {
    let mut keys = BackdropKeys::new();
    let mut plan = GlassPlan::new();
    draw(&mut plan, &bars(CARD), facts(), &mut keys);
    let mut bare = Scene::default();
    feed(&mut bare, CARD);
    let uploaded = FrameFacts {
        atlas_uploaded: true,
        ..facts()
    };
    draw(&mut plan, &bare, uploaded, &mut keys);
    draw(&mut plan, &bars(CARD), facts(), &mut keys);
    assert!(!plan.layers()[0].reused());
}

#[test]
fn fallback_only_glass_takes_no_layer() {
    let mut s = Scene::default();
    feed(&mut s, CARD);
    s.push_glass(Glass {
        fallback_only: true,
        ..glass_at(TOP_BAR)
    });
    s.push_glass(glass_at(TAB_BAR));
    let plan = planned(&s);
    assert!(plan.draws_fallback(0));
    assert_eq!(plan.layer_of(0), None);
    assert_eq!(plan.layer_of(1), Some(0));
    assert!(
        warnings_of(&plan).is_empty(),
        "the walk's choice, not a bound"
    );
}

#[test]
fn backdrop_of_names_the_region() {
    let plan = planned(&bars(CARD));
    for (glass, surface) in plan.surfaces().iter().enumerate() {
        let r = surface.region;
        let expected = [r.x, r.y, r.w, r.h].map(|v| v as f32);
        assert_eq!(plan.backdrop_of(glass), Some(expected));
    }
    let mut instance = bars(CARD).glass_instances().next().expect("one glass");
    plan.place(0, &mut instance);
    assert_eq!(Some(instance.backdrop), plan.backdrop_of(0));
    assert_eq!(
        instance.backdrop_origin, 0,
        "the top bar's region starts at the corner"
    );
    plan.place(1, &mut instance);
    let [x, y] = plan.surfaces()[1].origin_half;
    assert!(y > 0, "the tab bar's does not");
    assert_eq!(
        instance.backdrop_origin,
        x | (y << 16),
        "the half-size texel of the surface at the region's corner, two 16-bit halves"
    );
    // A surface with no place in a target has no origin either.
    let fallback = planned(&five_split_bars());
    fallback.place(4, &mut instance);
    assert_eq!((instance.backdrop, instance.backdrop_origin), ([0.0; 4], 0));
}

#[test]
fn region_covers_reach_at_half_size() {
    let plan = planned(&bars(CARD));
    let top = plan.surfaces()[0];
    // The top bar's reach on the surface: 0..400 by 0..120, at half size 200 by 60.
    assert_eq!((top.reach.w, top.reach.h), (400, 120));
    assert_eq!((top.region.w, top.region.h), (200, 60));
    assert_eq!(top.origin_half, [0, 0]);
    let page = |surface| plan.strip(surface, 0).expect("one strip");
    assert_eq!(page(0).held_on_target(), [0, 0, 400, 120]);
    // The tab bar's: 0..400 by 660..800 (cut to the surface).
    let tab = plan.surfaces()[1];
    assert_eq!((tab.reach.y, tab.reach.h), (660, 140));
    assert_eq!((tab.origin_half, tab.region.h), ([0, 330], 70));
    assert_eq!(page(1).target_corner(), [0.0, 660.0]);
    assert_eq!(page(1).held_on_target(), [0, 0, 400, 140]);
    assert_eq!(plan.strip(0, 1), None, "the top bar's page is in one piece");
    assert_eq!(plan.strip(2, 0), None, "there is no third surface");
}

#[test]
fn page_holds_an_odd_reach() {
    // A bar on odd pixels: its reach starts and ends inside a half-size texel, so its page is a pixel
    // larger on each side, and the shrink reads the reach alone.
    let mut s = Scene::default();
    feed(&mut s, CARD);
    s.push_glass(glass_at(rect(101.0, 301.0, 100.0, 40.0)));
    let plan = planned(&s);
    let surface = plan.surfaces()[0];
    let PixelRect { x, y, w, h } = surface.reach;
    assert_eq!((x, y, w, h), (41, 241, 220, 160));
    let page = surface.page();
    assert_eq!((page.x, page.y, page.w, page.h), (40, 240, 222, 162));
    assert_eq!((surface.region.w, surface.region.h), (111, 81));
    let strip = plan.strip(0, 0).expect("the page in one piece");
    assert_eq!(strip.region, surface.region);
    assert_eq!(strip.held_on_target(), [1, 1, 221, 161]);
    // Level 0's texel at the region's corner covers the page's first two pixels on each axis.
    let r = surface.region;
    let origin = strip.shrink_origin();
    assert_eq!(2.0 * r.x as f32 + origin[0], 0.0);
    assert_eq!(2.0 * r.y as f32 + origin[1], 0.0);
}

/// A surface large enough to hold [`mixed_surfaces`] apart.
fn large() -> FrameFacts {
    FrameFacts {
        surface: Size { w: 4000, h: 1600 },
        ..facts()
    }
}

/// Ten surfaces of mixed blurs in one layer, apart from each other: the widest reaches 225 px.
fn mixed_surfaces() -> Scene {
    let mut s = Scene::default();
    s.push_quad(quad_at(rect(0.0, 0.0, 4000.0, 1600.0), WHITE));
    let blurs = [0.0, 3.0, 8.0, 24.0, 60.0, 90.0, 5.0, 33.0, 12.0, 70.0];
    for (i, blur) in blurs.into_iter().enumerate() {
        let x = (i % 5) as f32 * 800.0;
        let y = (i / 5) as f32 * 800.0;
        s.push_glass(Glass {
            blur_px: blur,
            ..glass_at(rect(
                x + 3.0,
                y + 7.0,
                17.0 + i as f32,
                9.0 + 2.0 * i as f32,
            ))
        });
    }
    s
}

fn disjoint(a: PixelRect, b: PixelRect) -> bool {
    a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y
}

fn within(inner: PixelRect, outer: PixelRect) -> bool {
    outer.x <= inner.x
        && outer.y <= inner.y
        && inner.x + inner.w <= outer.x + outer.w
        && inner.y + inner.h <= outer.y + outer.h
}

/// `r` at `level`, each edge rounded out.
fn at_level(r: PixelRect, level: u8) -> PixelRect {
    let scale = 1 << level;
    let (x0, y0) = (r.x / scale, r.y / scale);
    let (x1, y1) = ((r.x + r.w).div_ceil(scale), (r.y + r.h).div_ceil(scale));
    PixelRect {
        x: x0,
        y: y0,
        w: x1 - x0,
        h: y1 - y0,
    }
}

#[test]
fn subrects_never_overlap() {
    let plan = planned_with(&mixed_surfaces(), large());
    assert_eq!(plan.layers().len(), 1);
    let layer = plan.layers()[0];
    let surfaces = plan.surfaces();
    assert_eq!(surfaces.len(), 10);
    for level in 0..=DEEPEST_LEVEL {
        let target = level_size(layer.target(), level);
        let whole = PixelRect {
            x: 0,
            y: 0,
            w: target.w,
            h: target.h,
        };
        for (i, a) in surfaces.iter().enumerate() {
            let alloc = at_level(a.alloc, level);
            assert!(within(alloc, whole), "{i} at level {level}");
            assert!(
                within(at_level(a.region, level), alloc),
                "{i} at level {level}"
            );
            for (j, b) in surfaces.iter().enumerate().skip(i + 1) {
                assert!(
                    disjoint(alloc, at_level(b.alloc, level)),
                    "{i} and {j} at {level}"
                );
            }
        }
    }
    let align = 1 << DEEPEST_LEVEL;
    for s in surfaces {
        assert_eq!(
            [s.alloc.x, s.alloc.y, s.alloc.w, s.alloc.h].map(|v| v % align),
            [0; 4]
        );
        assert_eq!((s.region.x, s.region.y), (s.alloc.x, s.alloc.y));
        assert!(s.alloc.w - s.region.w < align && s.alloc.h - s.region.h < align);
    }
    let t = layer.target();
    assert!(t.w <= MAX_BACKDROP_SIDE_PX && t.h <= MAX_BACKDROP_SIDE_PX);
    assert_eq!((t.w % align, t.h % align), (0, 0));
}

#[test]
fn wide_glass_past_target_side_falls_back() {
    let wide = FrameFacts {
        surface: Size { w: 9000, h: 800 },
        ..facts()
    };
    let mut s = Scene::default();
    s.push_quad(quad_at(rect(0.0, 0.0, 9000.0, 800.0), WHITE));
    s.push_glass(glass_at(rect(0.0, 0.0, 8800.0, 60.0)));
    s.push_glass(glass_at(rect(0.0, 700.0, 400.0, 60.0)));
    let plan = planned_with(&s, wide);
    assert!(plan.draws_fallback(0));
    assert_eq!(plan.layer_of(0), None);
    assert!(!plan.draws_fallback(1));
    assert_eq!(warnings_of(&plan), [(WARN_GLASS_TARGET, 1)]);
}

/// A window `w` px wide under one glass surface whose two reads lie at `blur_px`.
fn narrow_window(w: u32, blur_px: f32) -> GlassPlan {
    let mut s = Scene::default();
    let whole = rect(0.0, 0.0, w as f32, 200.0);
    s.push_quad(quad_at(whole, WHITE));
    s.push_glass(Glass {
        blur_px,
        sharp_px: blur_px,
        ..glass_at(whole)
    });
    let facts = FrameFacts {
        surface: Size { w, h: 200 },
        ..facts()
    };
    planned_with(&s, facts)
}

#[test]
fn a_place_too_small_falls_back() {
    // The last width whose place is half a texel of the smallest level read, or less: 1, 2, 4, 8 and 16
    // texels of half size on levels 1 to 5.
    for (blur_px, last) in [(8.0, 2), (16.0, 4), (30.0, 8), (60.0, 16), (120.0, 32)] {
        let small = narrow_window(last, blur_px);
        assert!(small.draws_fallback(0), "{blur_px} px on {last}");
        assert!(small.layers().is_empty() && steps_of(&small).is_empty());
        assert_eq!(warnings_of(&small), [], "a window this small has no glass");
        let wide = narrow_window(last + 1, blur_px);
        assert!(!wide.draws_fallback(0), "{blur_px} px on {}", last + 1);
    }
    // A read of the half-size backdrop and of the light blur has a texel on any window.
    assert!(!narrow_window(1, 2.0).draws_fallback(0));
    assert!(!narrow_window(1, 5.0).draws_fallback(0));
}

/// The page of `scene` on a surface of `w` by `h` px.
fn page_of(scene: &Scene, w: u32, h: u32) -> Size {
    let facts = FrameFacts {
        surface: Size { w, h },
        ..facts()
    };
    planned_with(scene, facts).page_target()
}

/// A toolbar over the whole width and a sidebar under it, blurred by 32 px, as a Mac window has them.
fn toolbar_and_sidebar(w: f32, h: f32) -> Scene {
    let mut s = Scene::default();
    s.push_quad(quad_at(rect(0.0, 0.0, w, h), WHITE));
    for bounds in [
        rect(0.0, 0.0, w, 104.0),
        rect(16.0, 300.0, 480.0, h - 316.0),
    ] {
        s.push_glass(Glass {
            blur_px: 32.0,
            ..glass_at(bounds)
        });
    }
    s
}

/// The passes over the page that `plan` gives: each one's extent and the strips it draws and shrinks, as
/// (surface, strip).
fn page_passes(plan: &GlassPlan) -> Vec<(Size, Vec<(u16, u16)>)> {
    let mut passes: Vec<(Size, Vec<(u16, u16)>)> = Vec::new();
    for step in steps_of(plan) {
        match step {
            GlassStep::PageBegin { extent, .. } => passes.push((extent, Vec::new())),
            GlassStep::ShrinkStrip { surface, strip } => {
                let (_, strips) = passes.last_mut().expect("a pass before its shrink");
                strips.push((surface, strip));
            }
            _ => {}
        }
    }
    passes
}

#[test]
fn a_page_is_no_larger_than_its_strips() {
    // The sidebar's page, 576 by 1,744 px and 576 by 2,660, is cut to lie beside itself: one pass for each
    // surface, as with a page as large as the window.
    for (w, h, rows, strips) in [(3024, 1964, 384, 5), (5120, 2880, 384, 7)] {
        let scene = toolbar_and_sidebar(w as f32, h as f32);
        let page = page_of(&scene, w, h);
        assert_eq!((page.w, page.h), (w, rows));
        let facts = FrameFacts {
            surface: Size { w, h },
            ..facts()
        };
        let passes = page_passes(&planned_with(&scene, facts));
        let drawn: Vec<usize> = passes.iter().map(|(_, strips)| strips.len()).collect();
        assert_eq!(drawn, [1, strips], "on {w} by {h}");
    }
}

/// One glass surface over a window of `w` by `h` px.
fn sheet(w: u32, h: u32) -> GlassPlan {
    let whole = rect(0.0, 0.0, w as f32, h as f32);
    let mut s = Scene::default();
    s.push_quad(quad_at(whole, WHITE));
    s.push_glass(glass_at(whole));
    let facts = FrameFacts {
        surface: Size { w, h },
        ..facts()
    };
    planned_with(&s, facts)
}

#[test]
fn a_narrow_page_has_few_strips() {
    // A bar as wide as the window and a hairline of glass down it, which would fit beside itself 196
    // times: the strips keep 256 rows.
    let mut s = Scene::default();
    s.push_glass(plain_glass(rect(0.0, 0.0, 5120.0, 20.0)));
    s.push_glass(plain_glass(rect(40.0, 60.0, 20.0, 2740.0)));
    let facts = FrameFacts {
        surface: Size { w: 5120, h: 2880 },
        ..facts()
    };
    let plan = planned_with(&s, facts);
    assert_eq!(plan.page_target().h, 256);
    let passes = page_passes(&plan);
    let strips: Vec<usize> = passes.iter().map(|(_, strips)| strips.len()).collect();
    assert_eq!(strips, [1, 11]);
}

#[test]
fn a_sheet_is_drawn_in_passes() {
    // As wide as the page, so its strips lie in no row: a pass each, over the same rows of the target.
    let plan = sheet(1206, 2622);
    let page = plan.page_target();
    assert_eq!((page.w, page.h), (1206, 896));
    let extents: Vec<(u32, u32)> = page_passes(&plan).iter().map(|(e, _)| (e.w, e.h)).collect();
    assert_eq!(extents, [(1206, 896), (1206, 896), (1206, 830)]);
    // Only the first shrink clears the level: the later ones keep the texels of those before.
    let keeps: Vec<bool> = steps_of(&plan)
        .into_iter()
        .filter_map(|step| match step {
            GlassStep::ShrinkBegin { keep, .. } => Some(keep),
            _ => None,
        })
        .collect();
    assert_eq!(keeps, [false, true, true]);
    // A page of as many rows as the target may have is drawn in one, and one more row takes two.
    assert_eq!(page_passes(&sheet(1206, MAX_PAGE_HEIGHT_PX)).len(), 1);
    assert_eq!(page_passes(&sheet(1206, MAX_PAGE_HEIGHT_PX + 1)).len(), 2);
}

#[test]
fn one_bar_and_a_button_take_no_cut() {
    // A phone's bar and the button over it, at 3 px a dp: each whole, though the button would fit beside
    // itself, as the target has the button's rows in any case.
    let mut s = Scene::default();
    s.push_quad(quad_at(rect(0.0, 0.0, 1206.0, 2622.0), WHITE));
    let bar = Glass {
        blur_px: 60.0,
        ..glass_at(rect(63.0, 2373.0, 1080.0, 186.0))
    };
    s.push_glass(bar);
    let page = page_of(&s, 1206, 2622);
    assert_eq!((page.w, page.h), (1206, 400));
    s.push_glass(Glass {
        bounds: rect(960.0, 1900.0, 186.0, 186.0),
        ..bar
    });
    let facts = FrameFacts {
        surface: Size { w: 1206, h: 2622 },
        ..facts()
    };
    let plan = planned_with(&s, facts);
    let page = plan.page_target();
    assert_eq!((page.w, page.h), (1206, 486));
    let passes = page_passes(&plan);
    let strips: Vec<usize> = passes.iter().map(|(_, strips)| strips.len()).collect();
    assert_eq!(strips, [1, 1]);
}

#[test]
fn strips_hold_the_whole_reach_once() {
    // Every row of the reach is read by one strip, each strip lies apart from the others of its pass and
    // inside what the pass clears, and their regions make up the surface's.
    for (w, h) in [(700, 2047), (1206, 2622), (3024, 1964), (5120, 2880)] {
        let mut s = toolbar_and_sidebar(w as f32, h as f32);
        s.push_glass(glass_at(rect(w as f32 - 61.0, 501.0, 31.0, 1201.0)));
        let facts = FrameFacts {
            surface: Size { w, h },
            ..facts()
        };
        let plan = planned_with(&s, facts);
        let target = plan.page_target();
        assert!(target.w <= w && target.h <= MAX_PAGE_HEIGHT_PX);
        let mut rows = vec![0; plan.surfaces().len()];
        for (extent, strips) in page_passes(&plan) {
            assert!(extent.w <= target.w && extent.h <= target.h);
            let mut places: Vec<PixelRect> = Vec::new();
            for (surface, strip) in strips {
                let placed = plan.surfaces()[usize::from(surface)];
                let on_page = plan.strip(surface, strip).expect("a strip of the plan");
                let PixelRect { x, y, w, h } = on_page.place;
                assert!(x + w <= extent.w && y + h <= extent.h);
                assert_eq!((w % 2, h % 2), (0, 0), "whole half-size texels");
                assert!(places.iter().all(|p| disjoint(*p, on_page.place)));
                places.push(on_page.place);
                let [left, top, right, bottom] = on_page.held_on_target();
                assert!(x <= left && y <= top && right <= x + w && bottom <= y + h);
                assert_eq!(right - left, placed.reach.w);
                assert_eq!(
                    on_page.region.y,
                    placed.region.y + rows[usize::from(surface)] / 2
                );
                assert_eq!((on_page.region.w, on_page.region.h), (w / 2, h / 2));
                // The surface row the strip's first held row is.
                let [_, corner] = on_page.target_corner();
                let first = corner as u32 + top;
                let page = placed.page();
                assert_eq!(
                    first,
                    placed.reach.y.max(page.y + rows[usize::from(surface)])
                );
                rows[usize::from(surface)] += h;
            }
        }
        for (surface, rows) in plan.surfaces().iter().zip(rows) {
            assert_eq!(rows, surface.page().h, "every row of {:?}", surface.reach);
        }
    }
}

#[test]
fn a_strip_draws_only_what_meets_it() {
    // A card under the top strip of a sidebar, one under its last, and one across the first cut.
    let mut s = Scene::default();
    let across = rect(40.0, 590.0, 60.0, 30.0);
    for bounds in [
        rect(40.0, 400.0, 60.0, 30.0),
        rect(40.0, 1900.0, 60.0, 30.0),
        across,
    ] {
        s.push_quad(quad_at(bounds, CARD));
        // Outside every reach, so each card is a run of its own.
        s.push_quad(quad_at(rect(2000.0, 1000.0, 10.0, 10.0), CARD));
    }
    for bounds in [
        rect(0.0, 0.0, 3024.0, 104.0),
        rect(16.0, 300.0, 480.0, 1648.0),
    ] {
        s.push_glass(Glass {
            blur_px: 32.0,
            ..glass_at(bounds)
        });
    }
    let facts = FrameFacts {
        surface: Size { w: 3024, h: 1964 },
        ..facts()
    };
    let draws: Vec<(u16, u32)> = steps_of(&planned_with(&s, facts))
        .into_iter()
        .filter_map(|step| match step {
            GlassStep::BackdropDraw { strip, first, .. } => Some((strip, first)),
            _ => None,
        })
        .collect();
    // The page starts at 220 and each strip has 384 rows: the first cut is at 604.
    assert_eq!(draws, [(0, 0), (0, 4), (1, 4), (4, 2)]);
}

#[test]
fn surfaces_past_bound_fall_back() {
    // Unblurred dots 20 px apart: each reaches 3 px, so none meets another and
    // all share one layer.
    let mut s = Scene::default();
    feed(&mut s, CARD);
    for i in 0..=MAX_GLASS_SURFACES {
        let x = (i % 20) as f32 * 20.0;
        let y = (i / 20) as f32 * 20.0;
        s.push_glass(Glass {
            blur_px: 0.0,
            ..glass_at(rect(x, y, 4.0, 4.0))
        });
    }
    let plan = planned(&s);
    assert_eq!(plan.layers().len(), 1);
    assert_eq!(plan.surfaces().len(), MAX_GLASS_SURFACES);
    assert_eq!(plan.layer_of(MAX_GLASS_SURFACES - 1), Some(0));
    assert!(plan.draws_fallback(MAX_GLASS_SURFACES));
    assert_eq!(warnings_of(&plan), [(WARN_GLASS_SURFACES, 1)]);
}

#[test]
fn backdrop_past_bound_falls_back() {
    let mut s = Scene::default();
    for i in 0..=MAX_BACKDROP_INSTANCES {
        let x = (i % 40) as f32 * 10.0;
        let y = 65.0 + (i / 40) as f32;
        s.push_quad(quad_at(rect(x, y, 5.0, 1.0), CARD));
    }
    s.push_glass(glass_at(TOP_BAR));
    let plan = planned(&s);
    assert!(plan.draws_fallback(0));
    assert_eq!(plan.layer_of(0), None);
    assert_eq!(steps_of(&plan), []);
    assert_eq!(warnings_of(&plan), [(WARN_GLASS_BACKDROP, 1)]);
    // One instance fewer fits.
    let mut s = Scene::default();
    for i in 0..MAX_BACKDROP_INSTANCES {
        let x = (i % 40) as f32 * 10.0;
        let y = 65.0 + (i / 40) as f32;
        s.push_quad(quad_at(rect(x, y, 5.0, 1.0), CARD));
    }
    s.push_glass(glass_at(TOP_BAR));
    let plan = planned(&s);
    assert!(!plan.draws_fallback(0));
    assert_eq!(plan.layers()[0].instances(), MAX_BACKDROP_INSTANCES);
}

/// A region of the one rectangle `r`.
fn region_of(r: PixelRect) -> Damage {
    let mut region = Region::EMPTY;
    region.add(r);
    Damage::Region(region)
}

#[test]
fn damage_meeting_reach_grows_to_glass() {
    let plan = planned(&bars(CARD));
    // A change under the top bar's reach, below its bounds.
    let change = PixelRect {
        x: 30,
        y: 100,
        w: 10,
        h: 10,
    };
    let Damage::Region(grown) = plan.grow_damage(region_of(change)) else {
        panic!("a region stays a region");
    };
    let top = plan.surfaces()[0].visible;
    assert!(grown.rects().contains(&change));
    assert!(grown.rects().contains(&top), "{:?}", grown.rects());
    assert_eq!(grown.rects().len(), 2, "the tab bar is left out");
}

#[test]
fn damage_meeting_no_reach_leaves_glass_out() {
    let plan = planned(&bars(CARD));
    let change = PixelRect {
        x: 30,
        y: 400,
        w: 10,
        h: 10,
    };
    assert_eq!(plan.grow_damage(region_of(change)), region_of(change));
    assert_eq!(plan.grow_damage(Damage::Full), Damage::Full);
}

#[test]
fn fallback_glass_grows_no_damage() {
    let plan = planned(&five_split_bars());
    // Under the fifth bar's reach only (400..430 grown by 60), which draws its fallback.
    let change = PixelRect {
        x: 300,
        y: 470,
        w: 10,
        h: 10,
    };
    assert_eq!(plan.grow_damage(region_of(change)), region_of(change));
}

#[test]
fn steady_glass_plan_allocates_nothing() {
    let mut keys = BackdropKeys::new();
    let mut plan = GlassPlan::new();
    let (a, b) = (bars(CARD), bars(WHITE));
    let mut log = WarningLog::default();
    let mut steps = 0;
    let mut frame = |scene: &Scene, plan: &mut GlassPlan, keys: &mut BackdropKeys| {
        draw(plan, scene, facts(), keys);
        plan.steps(&mut |_| steps += 1);
        let change = PixelRect {
            x: 30,
            y: 100,
            w: 10,
            h: 10,
        };
        let _ = plan.grow_damage(region_of(change));
        plan.note_warnings(&mut log);
    };
    frame(&a, &mut plan, &mut keys);
    frame(&b, &mut plan, &mut keys);
    // The backdrop changes every frame: every frame blurs.
    let ops = heap_ops(|| {
        for _ in 0..4 {
            frame(&a, &mut plan, &mut keys);
            frame(&b, &mut plan, &mut keys);
        }
    });
    assert_eq!(ops, 0);
    assert!(steps > 0);
}

#[test]
fn unchanged_glass_plan_allocates_nothing() {
    let mut keys = BackdropKeys::new();
    let mut plan = GlassPlan::new();
    let s = bars(CARD);
    draw(&mut plan, &s, facts(), &mut keys);
    let mut steps = 0;
    let ops = heap_ops(|| {
        for _ in 0..4 {
            draw(&mut plan, &s, facts(), &mut keys);
            plan.steps(&mut |_| steps += 1);
        }
    });
    assert_eq!(ops, 0);
    assert_eq!(steps, 0, "a still backdrop is reused: no step");
}

#[test]
fn plans_and_keys_are_made_once() {
    // What the backend keeps: made on the first frame with glass, never grown.
    let ops = heap_ops(|| {
        let _ = (GlassPlan::new(), BackdropKeys::new());
    });
    assert!(ops > 0);
    let plan = GlassPlan::new();
    assert_eq!(plan.capacities(), (MAX_GLASS_SURFACES, MAX_BACKDROP_RUNS));
    let mut plan = plan;
    plan.make(
        (&mixed_surfaces(), &PictureStamps::ALL),
        large(),
        &mut BackdropKeys::new(),
    );
    assert_eq!(plan.capacities(), (MAX_GLASS_SURFACES, MAX_BACKDROP_RUNS));
}

/// Four bars 500 px apart on a 400 by 2000 surface, each with a backdrop of exactly
/// [`MAX_BACKDROP_INSTANCES`] draws, each draw a run of its own: every quad under a reach is
/// followed by a quad under none, and a label inside each later bar's reach splits the layers.
fn four_full_layers() -> (Scene, FrameFacts) {
    let mut s = Scene::default();
    for bar in 0..4u32 {
        let y = 500.0 * bar as f32;
        // The label before bars 1 to 3 is one draw of their backdrop.
        let quads = MAX_BACKDROP_INSTANCES - usize::from(bar > 0);
        for i in 0..quads {
            let (x, row) = ((i % 380) as f32, (i / 380) as f32);
            s.push_quad(quad_at(rect(x, y + 5.0 + row, 1.0, 1.0), CARD));
            s.push_quad(quad_at(rect(x, y + 300.0, 1.0, 1.0), CARD));
        }
    }
    for bar in 0..4 {
        let y = 500.0 * bar as f32;
        if bar > 0 {
            s.push_glyph(glyph_at(rect(10.0, y - 20.0, 10.0, 10.0)));
        }
        s.push_glass(glass_at(rect(0.0, y, 400.0, 30.0)));
    }
    let facts = FrameFacts {
        surface: Size { w: 400, h: 2000 },
        ..facts()
    };
    (s, facts)
}

#[test]
fn four_full_layers_keep_the_room() {
    let (s, facts) = four_full_layers();
    let mut plan = GlassPlan::new();
    plan.make((&s, &PictureStamps::ALL), facts, &mut BackdropKeys::new());
    assert_eq!(plan.layers().len(), 4);
    for (i, layer) in plan.layers().iter().enumerate() {
        assert_eq!(layer.instances(), MAX_BACKDROP_INSTANCES, "layer {i}");
        assert!(!plan.draws_fallback(i), "layer {i}");
    }
    let runs: usize = (0..4).map(|surface| plan.backdrop(surface).count()).sum();
    assert_eq!(runs, MAX_BACKDROP_RUNS, "every draw a run of its own");
    assert_eq!(plan.capacities(), (MAX_GLASS_SURFACES, MAX_BACKDROP_RUNS));
}

#[test]
fn earlier_scene_layer_shadow_splits_join() {
    // The top bar's scene layer holds a tall shadow that reaches into the tab bar's reach. The
    // tab bar is in a later scene layer, so that shadow is drawn between the two surfaces.
    let mut s = Scene::default();
    feed(&mut s, CARD);
    s.push_shadow(Shadow {
        bounds: rect(0.0, 0.0, 400.0, 620.0),
        radius: 0.0,
        blur: 20.0,
        color: Rgba(0, 0, 0, 255),
    });
    s.push_glass(glass_at(TOP_BAR));
    s.push_glyph(glyph_at(rect(20.0, 20.0, 100.0, 20.0)));
    s.push_glass(glass_at(TAB_BAR));
    let kinds: Vec<Kind> = s.batches().iter().map(|b| b.kind).collect();
    assert_eq!(
        kinds,
        [
            Kind::Quad,
            Kind::Shadow,
            Kind::Glass,
            Kind::Glyph,
            Kind::Glass
        ]
    );
    let plan = planned(&s);
    assert_eq!(plan.layers().len(), 2);
    assert!(runs_of(&plan, 1).contains(&(Kind::Shadow, 0, 1)));
    assert!(!runs_of(&plan, 0).iter().any(|r| r.0 == Kind::Shadow));
}

#[test]
fn first_layer_shadows_stay_out() {
    // A stated limit: S1, S2, G1, G2 in one scene layer. S2 is G2's shadow and meets G1's reach,
    // but it is out of G1's backdrop, as every shadow of the layer's scene layer is.
    let g1 = rect(0.0, 0.0, 180.0, 40.0);
    let g2 = rect(220.0, 0.0, 180.0, 40.0);
    let mut s = Scene::default();
    feed(&mut s, CARD);
    for bounds in [g1, g2] {
        s.push_shadow(Shadow {
            bounds,
            radius: 8.0,
            blur: 8.0,
            color: Rgba(0, 0, 0, 255),
        });
    }
    // Over the feed, so the first shadow starts a layer and the rest join it.
    s.push_glass(glass_at(g1));
    s.push_glass(glass_at(g2));
    let kinds: Vec<Kind> = s.batches().iter().map(|b| b.kind).collect();
    assert_eq!(kinds, [Kind::Quad, Kind::Shadow, Kind::Glass]);
    let plan = planned(&s);
    assert!(
        plan.surfaces()[0].reach.x + plan.surfaces()[0].reach.w > 220,
        "S2 meets G1's reach"
    );
    assert!(!runs_of(&plan, 0).iter().any(|r| r.0 == Kind::Shadow));
}

#[test]
fn full_layer_keeps_no_key() {
    // A frame whose layer is full draws no blur; the next frame, one quad fewer, must blur.
    let under = |count: usize| {
        let mut s = Scene::default();
        for i in 0..count {
            let x = (i % 40) as f32 * 10.0;
            let y = 65.0 + (i / 40) as f32;
            s.push_quad(quad_at(rect(x, y, 5.0, 1.0), CARD));
        }
        s.push_glass(glass_at(TOP_BAR));
        s
    };
    let mut keys = BackdropKeys::new();
    let mut plan = GlassPlan::new();
    draw(
        &mut plan,
        &under(MAX_BACKDROP_INSTANCES + 1),
        facts(),
        &mut keys,
    );
    assert!(plan.draws_fallback(0));
    draw(
        &mut plan,
        &under(MAX_BACKDROP_INSTANCES),
        facts(),
        &mut keys,
    );
    assert!(!plan.draws_fallback(0));
    assert!(
        !plan.layers()[0].reused(),
        "a layer never blurred is not reused"
    );
}

#[test]
fn planned_frame_keys_wait_for_commit() {
    let mut keys = BackdropKeys::new();
    let mut plan = GlassPlan::new();
    draw(&mut plan, &bars(CARD), facts(), &mut keys);
    // Planned and never committed or failed: it may have written the target, so the next
    // frame reuses nothing, though the first frame's key equals its own.
    plan.make((&bars(WHITE), &PictureStamps::ALL), facts(), &mut keys);
    plan.make((&bars(CARD), &PictureStamps::ALL), facts(), &mut keys);
    assert!(
        !plan.layers()[0].reused(),
        "after a frame neither committed nor failed"
    );
    keys.commit();
    plan.make((&bars(CARD), &PictureStamps::ALL), facts(), &mut keys);
    assert!(plan.layers()[0].reused(), "after a committed frame");
}

#[test]
fn failed_frame_forgets_its_keys() {
    let mut keys = BackdropKeys::new();
    let mut plan = GlassPlan::new();
    draw(&mut plan, &bars(CARD), facts(), &mut keys);
    plan.make((&bars(CARD), &PictureStamps::ALL), facts(), &mut keys);
    assert!(plan.layers()[0].reused());
    keys.frame_failed();
    plan.make((&bars(CARD), &PictureStamps::ALL), facts(), &mut keys);
    assert!(
        !plan.layers()[0].reused(),
        "a failed frame may have written the target"
    );
    // A commit with nothing pending changes nothing.
    keys.frame_failed();
    keys.commit();
    plan.make((&bars(CARD), &PictureStamps::ALL), facts(), &mut keys);
    assert!(!plan.layers()[0].reused());
}

/// A surface of 9,000 px a side, for surfaces wider than half a target.
fn huge() -> FrameFacts {
    FrameFacts {
        surface: Size { w: 9000, h: 9000 },
        ..facts()
    }
}

/// Unblurred glass at `bounds`, reaching 3 px past them.
fn plain_glass(bounds: Rect) -> Glass {
    Glass {
        blur_px: 0.0,
        sharp_px: 0.0,
        ..glass_at(bounds)
    }
}

#[test]
fn shelf_wraps_to_a_second_row() {
    let mut s = Scene::default();
    // Allocations of 1,504, 1,504 and 1,408 texels wide or a little more: the third passes 4,096 in the
    // first row.
    for x in [0.0, 3100.0, 6200.0] {
        s.push_glass(plain_glass(rect(x, 0.0, 3000.0, 40.0)));
    }
    let plan = planned_with(&s, huge());
    assert_eq!(plan.layers().len(), 1);
    let [a, b, c] = [0, 1, 2].map(|i| plan.surfaces()[i].alloc);
    assert_eq!((a.x, a.y), (0, 0));
    assert_eq!((b.x, b.y), (a.w, 0));
    assert_eq!((c.x, c.y), (0, a.h), "the third does not fit the first row");
    let target = plan.layers()[0].target();
    assert_eq!((target.w, target.h), (a.w + b.w, a.h + c.h));
    assert_eq!(warnings_of(&plan), []);
}

#[test]
fn shelf_past_height_falls_back() {
    // Two allocations of 2,112 a side: the second wraps to a row that passes 4,096.
    let mut s = Scene::default();
    s.push_glass(plain_glass(rect(0.0, 0.0, 4200.0, 4200.0)));
    s.push_glass(plain_glass(rect(4400.0, 0.0, 4200.0, 4200.0)));
    let plan = planned_with(&s, huge());
    assert_eq!(plan.surfaces()[0].alloc.h, 2112);
    assert!(!plan.draws_fallback(0));
    assert!(plan.draws_fallback(1));
    assert_eq!(warnings_of(&plan), [(WARN_GLASS_TARGET, 1)]);
}

#[test]
fn blur_steps_write_only_rungs_read() {
    let mut s = Scene::default();
    feed(&mut s, CARD);
    // On rung 1, and on rung 3 with a sharp read on rung 2.
    let on = |bounds: Rect, sharp_px: f32, blur_px: f32| Glass {
        sharp_px,
        blur_px,
        ..glass_at(bounds)
    };
    s.push_glass(on(TOP_BAR, 1.0, 5.228));
    s.push_glass(on(TAB_BAR, 10.599, 21.268));
    let plan = planned(&s);
    assert_eq!(rungs_of(&plan), [0b11, 0b1100]);
    assert!(plan.layers()[0].light_blur);
    let blur: Vec<GlassStep> = steps_of(&plan)
        .into_iter()
        .filter(|step| matches!(step, GlassStep::Blur { .. } | GlassStep::BlurRegion { .. }))
        .collect();
    let pass = |pass, source| GlassStep::Blur {
        layer: 0,
        pass,
        source,
    };
    let region = |surface| GlassStep::BlurRegion { surface };
    assert_eq!(
        blur,
        [
            pass(Pass::Down, 0),
            region(0),
            region(1),
            pass(Pass::Down, 1),
            region(1),
            pass(Pass::Down, 2),
            region(1),
            pass(Pass::Up, 1),
            region(0),
            pass(Pass::Up, 2),
            region(1),
            pass(Pass::Up, 3),
            region(1),
        ]
    );
    // With the first bar gone no surface reads rung 1: the layer needs no texture for it.
    let mut s = Scene::default();
    feed(&mut s, CARD);
    s.push_glass(on(TAB_BAR, 10.599, 21.268));
    assert!(!planned(&s).layers()[0].light_blur);
}

/// The key of the top bar's layer for the feed, then `build`, then the bar, on `facts`.
fn key_with(facts: FrameFacts, build: impl FnOnce(&mut Scene)) -> u64 {
    let mut s = Scene::default();
    s.push_quad(quad_at(rect(0.0, 0.0, 400.0, 800.0), WHITE));
    build(&mut s);
    s.push_glass(glass_at(TOP_BAR));
    planned_with(&s, facts).layers()[0].key()
}

#[test]
fn key_changes_for_each_kind_and_order() {
    let glyph = |color: Rgba| {
        move |s: &mut Scene| {
            s.push_glyph(Glyph {
                color,
                ..glyph_at(rect(20.0, 90.0, 10.0, 10.0))
            })
        }
    };
    // A card's shadow under its card, so it stays in the card's layer and in the backdrop.
    let shadow = |color: Rgba| {
        move |s: &mut Scene| {
            let card = rect(20.0, 90.0, 40.0, 20.0);
            s.push_shadow(Shadow {
                bounds: card,
                radius: 4.0,
                blur: 4.0,
                color,
            });
            s.push_quad(quad_at(card, WHITE));
        }
    };
    let (red, blue) = (Rgba(200, 0, 0, 255), Rgba(0, 0, 200, 255));
    assert_ne!(
        key_with(facts(), glyph(red)),
        key_with(facts(), glyph(blue)),
        "glyph recoloured"
    );
    assert_ne!(
        key_with(facts(), shadow(red)),
        key_with(facts(), shadow(blue)),
        "shadow recoloured"
    );
    let a = rect(20.0, 90.0, 20.0, 20.0);
    let b = rect(60.0, 90.0, 20.0, 20.0);
    let pair = |first: Rect, second: Rect| {
        move |s: &mut Scene| {
            s.push_quad(quad_at(first, red));
            s.push_quad(quad_at(second, blue));
        }
    };
    assert_ne!(
        key_with(facts(), pair(a, b)),
        key_with(facts(), pair(b, a)),
        "two instances swapped"
    );
    // The same two instances in the other order: a fold that ignores order keeps the key.
    let order = |first: Rgba, second: Rgba| {
        move |s: &mut Scene| {
            s.push_quad(quad_at(a, first));
            s.push_quad(quad_at(a, second));
        }
    };
    assert_ne!(
        key_with(facts(), order(red, blue)),
        key_with(facts(), order(blue, red)),
        "the same two instances in the other order"
    );
    let other_clear = FrameFacts {
        clear: Rgba(0, 0, 0, 255),
        ..facts()
    };
    assert_ne!(
        key_with(facts(), |_| {}),
        key_with(other_clear, |_| {}),
        "clear colour changed"
    );
}

#[test]
fn key_changes_with_the_rungs_alone() {
    // Two blurs whose reaches both end on the surface's edges, so the regions are equal and only the
    // rungs they read differ: the last frame's levels do not hold the second one's.
    let plan_of = |blur_px: f32| {
        let mut s = Scene::default();
        feed(&mut s, CARD);
        s.push_glass(Glass {
            blur_px,
            ..glass_at(rect(0.0, 0.0, 400.0, 790.0))
        });
        planned(&s)
    };
    let (a, b) = (plan_of(10.0), plan_of(24.0));
    assert_ne!(rungs_of(&a), rungs_of(&b));
    assert_eq!(a.surfaces()[0].region, b.surfaces()[0].region);
    assert_eq!(a.surfaces()[0].reach, b.surfaces()[0].reach);
    assert_ne!(a.layers()[0].key(), b.layers()[0].key());
}

#[test]
fn key_changes_with_the_reach_alone() {
    // The reach ends a pixel later, inside the same half-size texel: the region, its place and its origin
    // are the same, and the shrink reads one pixel more.
    let plan_of = |w: f32| {
        let mut s = Scene::default();
        feed(&mut s, CARD);
        s.push_glass(glass_at(rect(101.0, 301.0, w, 40.0)));
        planned(&s)
    };
    let (a, b) = (plan_of(100.0), plan_of(101.0));
    let [first, second] = [&a, &b].map(|plan| plan.surfaces()[0]);
    assert_eq!((first.reach.w, second.reach.w), (220, 221));
    assert_eq!(first.region, second.region);
    assert_eq!(first.origin_half, second.origin_half);
    assert_ne!(a.layers()[0].key(), b.layers()[0].key());
}

#[test]
fn a_moved_surface_draws_its_backdrop_again() {
    // The same instances under it, the same rungs and a region of the same size: only its place on the
    // surface is another.
    let bar = |y: f32| {
        let mut s = Scene::default();
        feed(&mut s, CARD);
        s.push_glass(glass_at(rect(40.0, y, 320.0, 60.0)));
        s
    };
    let (mut plan, mut keys) = (GlassPlan::new(), BackdropKeys::new());
    draw(&mut plan, &bar(300.0), facts(), &mut keys);
    let first = plan.surfaces()[0];
    let runs = runs_of(&plan, 0);
    draw(&mut plan, &bar(340.0), facts(), &mut keys);
    let second = plan.surfaces()[0];
    assert_eq!((first.region, first.rungs), (second.region, second.rungs));
    assert_eq!(runs_of(&plan, 0), runs);
    assert_ne!(first.origin_half, second.origin_half);
    assert!(!plan.layers()[0].reused());
}

#[test]
fn key_reads_each_glyph_in_its_place() {
    // Glyph 0 lies under no reach, glyph 1 under the top bar's, in two batches: the key must hash
    // glyph 1's instance, not the one the walk passed before it.
    let scene = |first: Rgba, second: Rgba| {
        move |s: &mut Scene| {
            s.push_glyph(Glyph {
                color: first,
                ..glyph_at(rect(20.0, 400.0, 10.0, 10.0))
            });
            s.push_quad(quad_at(rect(15.0, 395.0, 20.0, 20.0), CARD));
            s.push_glyph(Glyph {
                color: second,
                ..glyph_at(rect(20.0, 90.0, 10.0, 10.0))
            });
        }
    };
    let (red, blue) = (Rgba(200, 0, 0, 255), Rgba(0, 0, 200, 255));
    assert_eq!(
        key_with(facts(), scene(red, red)),
        key_with(facts(), scene(blue, red)),
        "the glyph under no reach"
    );
    assert_ne!(
        key_with(facts(), scene(red, red)),
        key_with(facts(), scene(red, blue)),
        "the glyph under the reach"
    );
}

/// A scene and, for each kind, when each instance of its list was pushed.
#[derive(Default)]
struct Pushed {
    scene: Scene,
    order: [Vec<usize>; INSTANCE_KINDS],
    pushes: usize,
}

impl Pushed {
    fn push(&mut self, push: impl FnOnce(&mut Scene)) {
        let before = self.scene.instance_counts();
        push(&mut self.scene);
        let after = self.scene.instance_counts();
        for (kind, order) in self.order.iter_mut().enumerate() {
            order.extend((before[kind]..after[kind]).map(|_| self.pushes));
        }
        self.pushes += 1;
    }

    fn glass(&mut self, bounds: Rect) {
        self.push(|s| s.push_glass(glass_at(bounds)));
    }

    /// A field of one secret: its box, its text and the shadow under it, each inside `at`.
    fn secret(&mut self, at: Rect) {
        self.push(|s| {
            s.push_shadow(Shadow {
                bounds: at,
                radius: 0.0,
                blur: 2.0,
                color: CARD,
            });
        });
        self.push(|s| s.push_quad(quad_at(at, CARD)));
        self.push(|s| s.push_glyph(glyph_at(at)));
    }

    /// Checks that no backdrop step of `plan` draws an instance pushed after its surface, and
    /// returns how many instances the steps draw for each surface.
    fn check(&self, plan: &GlassPlan, case: &str) -> Vec<u32> {
        let mut drawn = vec![0; plan.surfaces().len()];
        for step in steps_of(plan) {
            let GlassStep::BackdropDraw {
                surface,
                kind,
                first,
                count,
                ..
            } = step
            else {
                continue;
            };
            let glass = plan.surfaces()[usize::from(surface)].glass as usize;
            let own = self.order[Kind::Glass.index()][glass];
            for i in first..first + count {
                let at = self.order[kind.index()][i as usize];
                assert!(
                    at < own,
                    "{case}: {kind:?} {i}, push {at}, under {glass}, push {own}"
                );
            }
            drawn[usize::from(surface)] += count;
        }
        drawn
    }
}

/// The page, then glass A, a secret, and glass B after it, with what is between them placed by
/// the case.
fn secret_between(a: Rect, secret: Rect, b: Rect) -> Pushed {
    let mut p = Pushed::default();
    p.push(|s| s.push_quad(quad_at(rect(0.0, 0.0, 400.0, 800.0), WHITE)));
    p.glass(a);
    p.secret(secret);
    p.glass(b);
    p
}

#[test]
fn backdrop_holds_nothing_pushed_after_it() {
    // The paint walk lets glass stay glass when a secret is painted after it: this is what makes
    // that safe. A secret inside A's reach, B somewhere else, so both share one layer; a secret
    // on A; one inside B's reach too, which splits the layers; and one on B.
    let beside_top = rect(20.0, 80.0, 60.0, 20.0);
    let on_top = rect(20.0, 20.0, 60.0, 20.0);
    let close = rect(0.0, 140.0, 400.0, 40.0);
    for (case, secret, b, layers) in [
        ("in A's reach", beside_top, TAB_BAR, 1),
        ("on A", on_top, TAB_BAR, 1),
        ("in both reaches", beside_top, close, 2),
        (
            "under B's bounds",
            rect(60.0, 740.0, 60.0, 20.0),
            TAB_BAR,
            2,
        ),
    ] {
        let p = secret_between(TOP_BAR, secret, b);
        let plan = planned(&p.scene);
        assert_eq!(plan.layers().len(), layers, "{case}");
        let drawn = p.check(&plan, case);
        assert_eq!(drawn[0], 1, "{case}: A's backdrop is the page alone");
        // What B sees is checked for its own order; a secret before B in its reach is in it, which
        // is why the paint walk makes such a B its fallback.
        assert_eq!(drawn[1] > 1, layers == 2, "{case}: {drawn:?}");
    }
    // The secret pushed after both, on B.
    let mut p = secret_between(TOP_BAR, rect(20.0, 400.0, 60.0, 20.0), TAB_BAR);
    p.secret(rect(60.0, 740.0, 60.0, 20.0));
    let plan = planned(&p.scene);
    assert_eq!(p.check(&plan, "on B, after it"), [1, 1]);
}

#[test]
fn kept_backdrop_never_hides_a_moved_secret() {
    // Frame 1 has the secret before A and in its reach, so A's blur holds it; in frame 2 it is
    // painted after A. The kept blur must not stand for the new backdrop, nor a later one.
    let secret = rect(20.0, 80.0, 60.0, 20.0);
    let mut first = Pushed::default();
    first.push(|s| s.push_quad(quad_at(rect(0.0, 0.0, 400.0, 800.0), WHITE)));
    first.secret(secret);
    first.glass(TOP_BAR);
    first.glass(TAB_BAR);
    let second = secret_between(TOP_BAR, secret, TAB_BAR);
    let mut keys = BackdropKeys::new();
    let mut plan = GlassPlan::new();
    draw(&mut plan, &first.scene, facts(), &mut keys);
    assert!(first.check(&plan, "before A")[0] > 1, "the blur holds it");
    draw(&mut plan, &second.scene, facts(), &mut keys);
    assert!(!plan.layers()[0].reused(), "blurred again without it");
    assert_eq!(second.check(&plan, "after A"), [1, 1]);
    // A reused layer shows a blur whose draws were those of this plan.
    draw(&mut plan, &second.scene, facts(), &mut keys);
    assert!(plan.layers()[0].reused());
    assert_eq!(runs_of(&plan, 0), [(Kind::Quad, 0, 1)]);
}

#[test]
fn both_orderings_plan_the_same_backdrops() {
    // The opaque path draws a later opaque quad first in the main pass. The backdrops are taken
    // from the scene in paint order, whatever the packer made of the frame.
    let p = secret_between(TOP_BAR, rect(20.0, 80.0, 60.0, 20.0), TAB_BAR);
    let plain = steps_of(&planned(&p.scene));
    for ordering in [FrameOrdering::Depth, FrameOrdering::Runs] {
        let frame = SplitFrame {
            scene: &p.scene,
            glass: GlassForm::Fallback,
            surface: SURFACE,
            ordering,
        };
        let ring = Ring::new(1 << 20, 2);
        let packed = pack_split(&ring, 0, frame, None, |_, _| {}, &mut Vec::new());
        assert!(packed.split, "{ordering:?}: the frame is split");
        let plan = planned(&p.scene);
        assert_eq!(p.check(&plan, "split"), [1, 1], "{ordering:?}");
        assert_eq!(steps_of(&plan), plain, "{ordering:?}");
    }
}

#[test]
fn a_moved_length_never_reads_stale_rungs() {
    // The slider moves the sharp read, the blur or the mix. Whenever the glass then reads a rung the
    // last frame did not write, or reaches farther, its layer is drawn again; where it reads the same
    // rungs over the same region, the targets hold what it reads and the layer is kept.
    let bar = |sharp_px: f32, blur_px: f32, mix: [f32; 2]| {
        let mut s = Scene::default();
        feed(&mut s, CARD);
        s.push_glass(Glass {
            sharp_px,
            blur_px,
            mix,
            ..glass_at(TOP_BAR)
        });
        s
    };
    let half = [0.5; 2];
    let moves = [
        // The sharp read leaves the backdrop as it is for a mix with rung 1, then rung 1 with 2.
        ((1.0, 24.0, half), (3.0, 24.0, half), false),
        ((4.0, 24.0, half), (6.0, 24.0, half), false),
        // The blur goes on to the next rung.
        ((1.0, 21.0, half), (1.0, 22.0, half), false),
        // The mix begins to show the blur, or the sharp read.
        ((1.0, 24.0, [1.0; 2]), (1.0, 24.0, half), false),
        ((4.0, 24.0, [0.0; 2]), (4.0, 24.0, half), false),
        // The same rungs, a pixel farther.
        ((1.0, 24.0, half), (1.0, 24.4, half), false),
        // The same rungs and region: what is kept is what is read, only the share of each changes.
        ((3.0, 24.0, half), (4.0, 24.0, half), true),
        ((1.0, 24.0, half), (2.0, 24.0, half), true),
        ((1.0, 24.0, half), (1.0, 24.0, [0.4, 0.6]), true),
    ];
    for (from, to, kept) in moves {
        let (mut plan, mut keys) = (GlassPlan::new(), BackdropKeys::new());
        draw(&mut plan, &bar(from.0, from.1, from.2), facts(), &mut keys);
        let first = plan.surfaces()[0];
        draw(&mut plan, &bar(to.0, to.1, to.2), facts(), &mut keys);
        let second = plan.surfaces()[0];
        assert_eq!(plan.layers()[0].reused(), kept, "{from:?} to {to:?}");
        if kept {
            assert_eq!(second.rungs & !first.rungs, 0, "{from:?} to {to:?}");
            assert_eq!(second.region, first.region, "{from:?} to {to:?}");
        }
    }
}

/// A picture of slot `slot`, uploaded `generation` times.
fn photo_at(bounds: Rect, slot: u32, generation: u32) -> Picture {
    Picture {
        texture: TextureSlot::new(slot),
        generation,
        ..picture_at(bounds)
    }
}

/// The feed under two bars, with `pictures` in it.
fn photos_under_bars(pictures: impl IntoIterator<Item = Picture>) -> Scene {
    let mut s = Scene::default();
    feed(&mut s, CARD);
    pictures.into_iter().for_each(|p| s.push_picture(p));
    s.push_glass(glass_at(TOP_BAR));
    s.push_glass(glass_at(TAB_BAR));
    s
}

/// The runs of pictures in `surface`'s backdrop, as (slot, first, count).
fn picture_runs_of(plan: &GlassPlan, surface: usize) -> Vec<(u32, u32, u32)> {
    let runs = plan
        .backdrop(surface)
        .filter(|run| run.kind == Kind::Picture);
    runs.map(|run| {
        let slot = run.texture().expect("a run of pictures has a slot");
        (slot.index(), run.first, run.count)
    })
    .collect()
}

/// What the slots hold after `steps`, from none.
fn stamps_after(frames: &[Vec<TextureUpload>]) -> PictureStamps {
    let mut book = StampBook::default();
    let mut stamps = PictureStamps::NONE;
    for steps in frames {
        stamps = book.after(steps);
        for step in steps {
            match step {
                TextureUpload::Picture(PictureUpload::Create { slot, .. }) => book.filled(*slot),
                TextureUpload::Picture(PictureUpload::Release { slot }) => book.emptied(*slot),
                _ => {}
            }
        }
    }
    stamps
}

fn create(slot: u32) -> TextureUpload {
    flat_picture(slot, CARD)
}

#[test]
fn a_picture_lies_in_the_backdrop_it_meets() {
    // Under the bar's reach, below its bounds; one under no reach; one clipped to what the reach leaves
    // out; one below the window; and one under the tab bar.
    let mut s = Scene::default();
    feed(&mut s, CARD);
    s.push_picture(photo_at(rect(20.0, 80.0, 200.0, 300.0), 3, 1));
    s.push_picture(photo_at(CARD_MIDDLE, 4, 1));
    s.push_clip(rect(0.0, 120.0, 400.0, 400.0));
    s.push_picture(photo_at(rect(20.0, 80.0, 200.0, 300.0), 5, 1));
    s.pop_clip();
    s.push_picture(photo_at(rect(40.0, 801.0, 200.0, 60.0), 6, 1));
    s.push_picture(photo_at(rect(40.0, 700.0, 200.0, 60.0), 7, 1));
    s.push_glass(glass_at(TOP_BAR));
    s.push_glass(glass_at(TAB_BAR));
    let plan = planned(&s);
    assert!(!plan.draws_fallback(0) && !plan.draws_fallback(1));
    assert_eq!(plan.layers().len(), 1);
    assert_eq!(picture_runs_of(&plan, 0), [(3, 0, 1)]);
    assert_eq!(picture_runs_of(&plan, 1), [(7, 4, 1)]);
    assert_eq!(warnings_of(&plan), []);
}

#[test]
fn pictures_draw_in_order_a_run_for_each_slot() {
    // Two of one slot side by side in the list, one of another, one of the first again; a glyph over them,
    // and a fifth over the glyph.
    let mut s = Scene::default();
    feed(&mut s, CARD);
    for (i, slot) in [2, 2, 9, 2].into_iter().enumerate() {
        s.push_picture(photo_at(rect(20.0 * i as f32, 0.0, 30.0, 30.0), slot, 1));
    }
    s.push_glyph(glyph_at(rect(0.0, 10.0, 90.0, 10.0)));
    s.push_picture(photo_at(rect(0.0, 0.0, 90.0, 30.0), 9, 1));
    s.push_glass(glass_at(TOP_BAR));
    let plan = planned(&s);
    let draws: Vec<(Kind, Option<u32>, u32, u32)> = steps_of(&plan)
        .into_iter()
        .filter_map(|step| match step {
            GlassStep::BackdropDraw {
                kind,
                texture,
                first,
                count,
                ..
            } => Some((kind, texture.map(TextureSlot::index), first, count)),
            _ => None,
        })
        .collect();
    assert_eq!(
        draws,
        [
            (Kind::Quad, None, 0, 2),
            (Kind::Picture, Some(2), 0, 2),
            (Kind::Picture, Some(9), 2, 1),
            (Kind::Picture, Some(2), 3, 1),
            (Kind::Glyph, None, 0, 1),
            (Kind::Picture, Some(9), 4, 1),
        ]
    );
}

#[test]
fn a_picture_with_no_texture_is_in_no_backdrop() {
    let photos = [2, 9, 2].map(|slot| photo_at(TOP_BAR, slot, 1));
    let s = photos_under_bars(photos);
    let mut plan = GlassPlan::new();
    let held = stamps_after(&[vec![create(9)]]);
    plan.make((&s, &held), facts(), &mut BackdropKeys::new());
    assert!(!plan.draws_fallback(0), "glass over what the screen shows");
    assert_eq!(picture_runs_of(&plan, 0), [(9, 1, 1)]);
}

#[test]
fn a_picture_over_glass_changes_nothing() {
    let mut s = Scene::default();
    feed(&mut s, CARD);
    s.push_glass(glass_at(TOP_BAR));
    let (key, steps) = (planned(&s).layers()[0].key(), steps_of(&planned(&s)));
    s.push_picture(picture_at(rect(20.0, 20.0, 30.0, 30.0)));
    assert_eq!(planned(&s).layers()[0].key(), key);
    assert_eq!(steps_of(&planned(&s)), steps);
    // A second surface over that picture shows it, from a layer of its own.
    s.push_glass(glass_at(rect(10.0, 10.0, 60.0, 60.0)));
    let plan = planned(&s);
    assert_eq!(plan.layers().len(), 2);
    assert_eq!(picture_runs_of(&plan, 0), []);
    assert_eq!(picture_runs_of(&plan, 1), [(0, 0, 1)]);
}

#[test]
fn a_picture_between_splits_glass_layers() {
    // Drawn after the top bar, inside the tab bar's reach, over a card that lies there from the start: joined
    // to the top bar's layer, the tab bar would show the card and not the picture that covers it.
    let mut s = Scene::default();
    feed(&mut s, CARD);
    s.push_quad(quad_at(TAB_BAR, CARD));
    s.push_glass(glass_at(TOP_BAR));
    s.push_picture(picture_at(TAB_BAR));
    s.push_glass(glass_at(TAB_BAR));
    let plan = planned(&s);
    assert_eq!((plan.layer_of(0), plan.layer_of(1)), (Some(0), Some(1)));
    assert_eq!(picture_runs_of(&plan, 0), []);
    assert_eq!(picture_runs_of(&plan, 1), [(0, 0, 1)]);
}

/// Every way a backdrop's pictures change, each a frame after the last, and one that changes nothing between
/// them: what the slots hold, then the picture.
#[test]
fn a_kept_backdrop_follows_each_picture() {
    let photo = |slot, generation| photos_under_bars([photo_at(CARD_UNDER_TOP, slot, generation)]);
    let moved = photos_under_bars([photo_at(rect(20.0, 81.0, 200.0, 60.0), 0, 1)]);
    let faded = photos_under_bars([Picture {
        opacity: 200,
        ..photo_at(CARD_UNDER_TOP, 0, 1)
    }]);
    let cropped = photos_under_bars([Picture {
        uv: rect(0.0, 0.0, 1.0, 1.0),
        ..photo_at(CARD_UNDER_TOP, 0, 1)
    }]);
    let (one, none) = (photo(0, 1), photos_under_bars([]));
    let mut frames = vec![vec![create(1)]];
    let (mut plan, mut keys) = (GlassPlan::new(), BackdropKeys::new());
    for (what, scene, steps) in [
        ("no picture", &none, vec![]),
        ("one arrives, not decoded", &one, vec![]),
        ("its decode finishes", &one, vec![create(0)]),
        ("it moves", &moved, vec![]),
        ("it fades", &faded, vec![]),
        ("it is cropped", &cropped, vec![]),
        ("back", &one, vec![]),
        ("it is uploaded again", &photo(0, 2), vec![]),
        ("another slot", &photo(1, 2), vec![]),
        ("back again", &one, vec![]),
        // The scene says nothing of these two: the slot's own number does.
        (
            "another picture in the slot",
            &one,
            vec![release_picture(0), create(0)],
        ),
        ("its slot is freed", &one, vec![release_picture(0)]),
        ("filled again", &one, vec![create(0)]),
        ("it goes", &none, vec![]),
    ] {
        frames.push(steps);
        let held = stamps_after(&frames);
        let same = ["no picture", "one arrives, not decoded"].contains(&what);
        for kept in [frames.len() > 2 && same, true] {
            plan.make((scene, &held), facts(), &mut keys);
            keys.commit();
            assert_eq!(plan.layers()[0].reused(), kept, "{what}");
        }
    }
}

/// A plan made with no slots to ask ([`PictureStamps::ALL`]) goes by the scene alone.
#[test]
fn a_kept_backdrop_follows_the_scenes_pictures() {
    let (mut plan, mut keys) = (GlassPlan::new(), BackdropKeys::new());
    for (slot, generation) in [(0, 1), (1, 1), (1, 2), (0, 1)] {
        let s = photos_under_bars([photo_at(CARD_UNDER_TOP, slot, generation)]);
        for kept in [false, true] {
            draw(&mut plan, &s, facts(), &mut keys);
            assert_eq!(plan.layers()[0].reused(), kept, "{slot}, {generation}");
        }
    }
}

#[test]
fn a_backdrop_holds_a_bounded_count_of_pictures() {
    let under = |pictures: usize, at: Rect| {
        photos_under_bars((0..pictures).map(|i| photo_at(at, i as u32 % 128, 1)))
    };
    let most = planned(&under(MAX_BACKDROP_PICTURES, TOP_BAR));
    assert!(!most.draws_fallback(0) && !most.draws_fallback(1));
    assert_eq!(picture_runs_of(&most, 0).len(), MAX_BACKDROP_PICTURES);
    let past = planned(&under(MAX_BACKDROP_PICTURES + 1, TOP_BAR));
    assert!(
        past.draws_fallback(0) && past.draws_fallback(1),
        "the layer"
    );
    assert_eq!(warnings_of(&past), [(WARN_GLASS_BACKDROP, 1)]);
    assert_eq!(steps_of(&past), []);
    // Counted once for each surface it meets.
    let both = rect(0.0, 0.0, 400.0, 800.0);
    let half = MAX_BACKDROP_PICTURES / 2;
    assert!(!planned(&under(half, both)).draws_fallback(0));
    assert!(planned(&under(half + 1, both)).draws_fallback(0));
    // A picture with no texture is none of them.
    let mut plan = GlassPlan::new();
    let held = stamps_after(&[vec![create(0)]]);
    let scene = under(MAX_BACKDROP_PICTURES + 1, TOP_BAR);
    plan.make((&scene, &held), facts(), &mut BackdropKeys::new());
    assert!(!plan.draws_fallback(0));
}

#[test]
fn planning_pictures_under_glass_allocates_nothing() {
    let photos = |y: f32| {
        let at = |i: usize| rect(3.0 * i as f32, y, 3.0, 40.0);
        photos_under_bars((0..120).map(|i| photo_at(at(i), i as u32, 1)))
    };
    let (still, moved, clear) = (photos(80.0), photos(81.0), photos_under_bars([]));
    let (mut plan, mut keys) = (GlassPlan::new(), BackdropKeys::new());
    let ops = heap_ops(|| {
        for scene in [&still, &still, &moved, &clear, &still] {
            draw(&mut plan, scene, facts(), &mut keys);
            plan.steps(&mut |_| {});
        }
    });
    assert_eq!(ops, 0);
}

/// [`photo_at`] of a picture marked as a secret.
fn secret_at(bounds: Rect) -> Picture {
    Picture {
        secret: true,
        ..photo_at(bounds, 0, 1)
    }
}

/// The surfaces whose backdrop the steps draw.
fn drawn_surfaces(plan: &GlassPlan) -> Vec<u16> {
    let steps = steps_of(plan).into_iter();
    let shrinks = steps.filter_map(|step| match step {
        GlassStep::ShrinkBegin { surface, .. } => Some(surface),
        _ => None,
    });
    shrinks.collect()
}

/// No surface of these is marked by the paint walk: the picture's own flag does it.
#[test]
fn a_secret_picture_turns_the_surfaces_over_it_solid() {
    let whole = rect(0.0, 0.0, 400.0, 800.0);
    for (what, bounds, solid) in [
        ("under the top bar", CARD_UNDER_TOP, [true, false]),
        ("under the tab bar", TAB_BAR, [false, true]),
        ("under both", whole, [true, true]),
        ("under neither", CARD_MIDDLE, [false, false]),
    ] {
        let plan = planned(&photos_under_bars([secret_at(bounds)]));
        let drawn = [0, 1].map(|glass| plan.draws_fallback(glass));
        assert_eq!(drawn, solid, "{what}");
        let live = (0..2u16).filter(|&s| !solid[usize::from(s)]);
        assert_eq!(drawn_surfaces(&plan), live.collect::<Vec<_>>(), "{what}");
        assert_eq!(plan.layers()[0].is_live(), solid != [true, true], "{what}");
        assert_eq!(plan.page_target().w == 0, solid == [true, true], "{what}");
        assert_eq!(warnings_of(&plan), [], "{what}");
    }
}

#[test]
fn a_secret_picture_no_glass_shows_turns_nothing() {
    // Drawn after the bar; and one whose slot holds no texture, which draws nothing.
    let mut over = Scene::default();
    feed(&mut over, CARD);
    over.push_glass(glass_at(TOP_BAR));
    over.push_picture(secret_at(TOP_BAR));
    assert!(!planned(&over).draws_fallback(0));
    let mut plan = GlassPlan::new();
    let scene = photos_under_bars([secret_at(CARD_UNDER_TOP)]);
    let none = PictureStamps::NONE;
    plan.make((&scene, &none), facts(), &mut BackdropKeys::new());
    assert!(!plan.draws_fallback(0));
}

/// The tab bar keeps its layer alive while the top bar turns solid and back, over the same page: the blur
/// kept from the solid frame has no place for the top bar.
#[test]
fn a_surface_that_was_solid_is_blurred_again() {
    let clear = photos_under_bars([]);
    let secret = photos_under_bars([secret_at(CARD_UNDER_TOP)]);
    let (mut plan, mut keys) = (GlassPlan::new(), BackdropKeys::new());
    for (scene, solid) in [(&clear, false), (&secret, true), (&clear, false)] {
        for kept in [false, true] {
            draw(&mut plan, scene, facts(), &mut keys);
            assert_eq!(plan.draws_fallback(0), solid);
            assert_eq!(plan.layers()[0].reused(), kept, "solid: {solid}");
        }
    }
}

/// The top bar alone reads the light blur: once it is solid, no texture is asked for it.
#[test]
fn a_solid_surface_asks_for_no_light_blur() {
    let scene = |secret| {
        let mut s = Scene::default();
        s.push_picture(Picture {
            secret,
            ..photo_at(TOP_BAR, 0, 1)
        });
        s.push_glass(glass_at(TOP_BAR));
        s.push_glass(Glass {
            blur_px: 0.0,
            sharp_px: 0.0,
            ..glass_at(TAB_BAR)
        });
        s
    };
    assert!(planned(&scene(false)).layers()[0].has_light_blur());
    assert!(!planned(&scene(true)).layers()[0].has_light_blur());
}

#[test]
fn turning_surfaces_solid_allocates_nothing() {
    let scenes = [false, true].map(|secret| {
        let photo = photo_at(CARD_UNDER_TOP, 0, 1);
        photos_under_bars([Picture { secret, ..photo }])
    });
    let (mut plan, mut keys) = (GlassPlan::new(), BackdropKeys::new());
    let ops = heap_ops(|| {
        for scene in scenes.iter().chain(&scenes) {
            draw(&mut plan, scene, facts(), &mut keys);
        }
    });
    assert_eq!(ops, 0);
}
