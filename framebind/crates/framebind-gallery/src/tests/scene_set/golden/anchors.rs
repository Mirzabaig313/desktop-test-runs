//! Numbers of the scene set that can be worked out by hand, so the golden file is not the only
//! thing that says what a frame costs or hides: the List meter's baselines, the calibration
//! scenes' areas, and the order of the stacked sheets' hidden counts.

use framebind_render::cost::{ClassCost, FrameCost};

use super::measured;
use super::measured::{AREA_TOLERANCE_PX, Measured};
use crate::scene_set::{Calibration, Config, SceneId};

/// The measurement of `frame` of `scene` at `config` in the light or dark theme.
fn frame(scene: SceneId, name: &str, config: Config, dark: bool) -> &'static Measured {
    let found = measured()
        .iter()
        .find(|m| m.scene == scene && m.frame == name && m.config == config && m.dark == dark);
    found.unwrap_or_else(|| panic!("no frame {name:?} of {}", scene.name()))
}

fn assert_class(class: ClassCost, instances: usize, area_px: f64, what: &str) {
    assert_eq!(class.instances, instances, "{what}: {class:?}");
    assert!(
        (class.area_px - area_px).abs() <= AREA_TOLERANCE_PX,
        "{what}: {} px², expected {area_px}",
        class.area_px
    );
}

/// Every quad class of `cost`, as one: the quad pipeline's instances and area.
fn quads(cost: &FrameCost) -> ClassCost {
    let classes = [cost.opaque_flat, cost.blended_plain, cost.rounded];
    ClassCost::new(
        classes.iter().map(|c| c.instances).sum(),
        classes.iter().map(|c| c.area_px).sum(),
    )
}

#[test]
fn the_list_costs_what_the_meter_counts() {
    // The numbers of `gpu_energy.rs`'s `check_list_baseline`, at its configuration. Before the
    // tab bar ended the page they were 22 quads and 464 glyphs at the top and 24 and 557
    // scrolled; with the bar 23 and 443 at the top and 23 and 532 scrolled. The page with its
    // search field, chips and avatar rows (no fill at rest) gives these, from one run.
    // The rows without an end check (and without its room) move the times 28 dp out: the glyph
    // rectangles 140,971 to 141,194 px² at the top and 176,054 to 175,649 scrolled, the counts
    // unchanged.
    for dark in [false, true] {
        for (name, glyphs, glyph_area, total, quad_count, quad_area) in [
            ("top", 283, 141_194.0, 744_446.588, 25, 603_252.588),
            ("scrolled", 364, 175_649.0, 778_948.838, 27, 603_299.838),
        ] {
            let cost = frame(SceneId::List, name, Config::PIXEL_6, dark).cost;
            assert_class(quads(&cost), quad_count, quad_area, name);
            assert_class(cost.glyph, glyphs, glyph_area, name);
            let shaded = cost.overdraw() * cost.surface_px;
            assert!(
                (shaded - total).abs() <= AREA_TOLERANCE_PX,
                "{name}: {shaded}"
            );
        }
    }
}

#[test]
fn calibration_scenes_cost_what_they_fill() {
    for config in Config::ALL {
        let surface = f64::from(config.width_px) * f64::from(config.height_px);
        let of =
            |c: Calibration| frame(SceneId::Calibration(c), "full surface", config, false).cost;
        assert_class(
            of(Calibration::PlainQuad).blended_plain,
            1,
            surface,
            "plain quad",
        );
        assert_class(
            of(Calibration::RoundedQuad).rounded,
            1,
            surface,
            "rounded quad",
        );
        assert_class(of(Calibration::Shadow).shadow, 1, surface, "shadow");
        // The batches scene: 200 layers of a 1 px quad and a 1 px line, a draw each.
        let batches = of(Calibration::Batches);
        assert_class(batches.blended_plain, 200, 200.0, "layer quads");
        assert_eq!(batches.glyph, ClassCost::default(), "no glyphs");
        assert_eq!(batches.line.instances, 200, "layer lines");
        assert_eq!((batches.batches, batches.draws), (400, 400));
        // The empty scene costs nothing but the surface it is drawn on.
        let empty = of(Calibration::Empty);
        let mut nothing = FrameCost::new();
        nothing.surface_px = surface;
        assert_eq!(empty, nothing);
    }
}

#[test]
fn hidden_counts_follow_the_layers() {
    for config in Config::ALL {
        for dark in [false, true] {
            let hidden = |scene, name| frame(scene, name, config, dark).hidden_writes;
            let sheets = |name| hidden(SceneId::StackedSheets, name);
            // An opaque sheet hides cards under it; the dialog's translucent scrim hides
            // nothing, but its opaque panel hides more.
            assert!(
                sheets("cards") < sheets("sheet"),
                "the sheet hides the cards"
            );
            assert!(sheets("sheet") < sheets("dialog"), "the panel hides more");
            // Text on the page background: the background is the clear colour, so the page
            // draws glyphs only, and a glyph hides nothing.
            assert_eq!(hidden(SceneId::TextPage, "top"), 0);
            // The List's rows do not overlap each other, so little is hidden: under 5% of the
            // surface (the golden file has the exact count).
            let surface = u64::from(config.width_px) * u64::from(config.height_px);
            assert!(
                hidden(SceneId::List, "top") * 20 < surface,
                "{}",
                config.name
            );
            // 200 layers of an opaque quad then a 1 px line: each quad after the first hides
            // the quad and the line before it.
            let layers = hidden(SceneId::Calibration(Calibration::Batches), "full surface");
            assert_eq!(layers, 2 * 199);
        }
    }
}
