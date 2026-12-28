//! Numbers of the scene set that can be worked out by hand, as a check on the golden file.

use framebind_render::cost::{ClassCost, FrameCost};

use super::measured;
use super::measured::{AREA_TOLERANCE_PX, Measured};
use crate::scene_set::{Calibration, Config, SceneId};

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

/// All quad classes together.
fn quads(cost: &FrameCost) -> ClassCost {
    let classes = [cost.opaque_flat, cost.blended_plain, cost.rounded];
    ClassCost::new(
        classes.iter().map(|c| c.instances).sum(),
        classes.iter().map(|c| c.area_px).sum(),
    )
}

#[test]
fn the_list_costs_what_the_meter_counts() {
    // The same numbers as `check_list_baseline` in `gpu_energy.rs`.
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
        // A draw for each of the 200 quads and 200 lines.
        let batches = of(Calibration::Batches);
        assert_class(batches.blended_plain, 200, 200.0, "layer quads");
        assert_eq!(batches.glyph, ClassCost::default(), "no glyphs");
        assert_eq!(batches.line.instances, 200, "layer lines");
        assert_eq!((batches.batches, batches.draws), (400, 400));
        // The empty scene costs only its surface.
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
            // The sheet hides cards. The scrim is translucent and hides nothing, and the dialog's
            // panel hides more.
            assert!(
                sheets("cards") < sheets("sheet"),
                "the sheet hides the cards"
            );
            assert!(sheets("sheet") < sheets("dialog"), "the panel hides more");
            // The background is the clear colour, and a glyph hides nothing.
            assert_eq!(hidden(SceneId::TextPage, "top"), 0);
            // The rows do not overlap, so under 5% of the surface is hidden.
            let surface = u64::from(config.width_px) * u64::from(config.height_px);
            assert!(
                hidden(SceneId::List, "top") * 20 < surface,
                "{}",
                config.name
            );
            // Each quad after the first hides the quad and the line before it.
            let layers = hidden(SceneId::Calibration(Calibration::Batches), "full surface");
            assert_eq!(layers, 2 * 199);
        }
    }
}
