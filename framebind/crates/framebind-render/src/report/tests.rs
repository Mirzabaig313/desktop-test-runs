use std::cell::Cell;

use super::*;
use crate::color::Rgba;
use crate::cost::{COST_CALLS, GlassCost};
use crate::geometry::Rect;
use crate::scene::Quad;

/// A report whose every number is distinct, so a key printed with another field's value shows.
fn sample() -> FrameReport {
    let mut cost = FrameCost::new();
    cost.opaque_flat = ClassCost::new(1, 11.0);
    cost.blended_plain = ClassCost::new(2, 22.0);
    cost.rounded = ClassCost::new(3, 33.0);
    cost.shadow = ClassCost::new(4, 44.0);
    cost.glyph = ClassCost::new(5, 55.0);
    cost.color_glyph = ClassCost::new(6, 66.0);
    cost.line = ClassCost::new(7, 77.0);
    cost.outside_clip = ClassCost::new(8, 88.0);
    cost.hidden = ClassCost::new(15, 150.0);
    cost.surface_px = 1000.0;
    cost.instances = 9;
    cost.instance_bytes = 10;
    cost.batches = 12;
    cost.draws = 13;
    cost.clip_runs = 14;
    let mut glass = GlassCost::new();
    glass.surfaces = 16;
    glass.backdrop_instances = 17;
    glass.backdrop_area_px = 180.0;
    glass.blur_area_px = 190.0;
    glass.composite_area_px = 200.0;
    glass.reused = 21;
    cost.glass = glass;
    let mut report = FrameReport::new();
    report.ui_ns = 300_000;
    report.render_ns = 120_000;
    report.gpu_ns = Some(90_000);
    report.glass_gpu_ns = Some(40_000);
    report.replay_median_ns = Some(70_000);
    report.damage_pixels = Some(24_336);
    report.hidden_pixels = Some(51_234);
    report.cost = cost;
    report
}

fn tokens(report: &FrameReport) -> Vec<(String, String)> {
    report
        .to_string()
        .split(' ')
        .map(|token| {
            let (key, value) = token.split_once('=').expect("every token is key=value");
            (key.to_owned(), value.to_owned())
        })
        .collect()
}

#[test]
fn the_line_is_numbers_and_fixed_keys_only() {
    let mut unknown = sample();
    unknown.gpu_ns = None;
    for report in [sample(), unknown, FrameReport::new()] {
        for (key, value) in tokens(&report) {
            assert!(
                key.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'),
                "key {key}"
            );
            let number =
                !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit() || b == b'.');
            assert!(number || value == "--", "{key}={value}");
        }
    }
    let line = sample().to_string();
    assert!(line.contains("gpu_ns=90000 "), "{line}");
    let mut unknown = sample();
    unknown.gpu_ns = None;
    assert!(unknown.to_string().contains("gpu_ns=-- "), "{unknown}");
}

#[test]
fn the_replay_median_has_its_own_key() {
    let line = sample().to_string();
    assert!(line.contains(" replay_median_ns=70000 "), "{line}");
    let mut none = sample();
    none.replay_median_ns = None;
    assert!(none.to_string().contains(" replay_median_ns=-- "), "{none}");
    // The gpu time and the replay median do not stand in for each other.
    none.gpu_ns = None;
    let both_unknown = none.to_string();
    assert!(
        both_unknown.contains("gpu_ns=-- replay_median_ns=-- "),
        "{both_unknown}"
    );
}

#[test]
fn the_report_line_prints_damage_pixels() {
    let line = sample().to_string();
    assert!(
        line.contains(" replay_median_ns=70000 damage_pixels=24336 "),
        "{line}"
    );
    // A stage that is off has no number, and the other numbers do not stand in for it.
    let mut off = sample();
    off.damage_pixels = None;
    let line = off.to_string();
    assert!(line.contains(" damage_pixels=-- "), "{line}");
    assert!(!line.contains("24336"), "{line}");
    // Zero pixels is a number: a frame that redrew nothing.
    off.damage_pixels = Some(0);
    assert!(off.to_string().contains(" damage_pixels=0 "), "{off}");
}

#[test]
fn the_report_line_prints_hidden_pixels() {
    let line = sample().to_string();
    assert!(
        line.contains(" damage_pixels=24336 hidden_pixels=51234 "),
        "{line}"
    );
    // No sample is no number, and the other numbers do not stand in for it.
    let mut none = sample();
    none.hidden_pixels = None;
    let line = none.to_string();
    assert!(line.contains(" hidden_pixels=-- "), "{line}");
    assert!(!line.contains("51234"), "{line}");
    // Zero hidden pixels is a number: a depth frame whose pass B was all visible.
    none.hidden_pixels = Some(0);
    assert!(none.to_string().contains(" hidden_pixels=0 "), "{none}");
}

#[test]
fn hidden_pixels_start_as_none() {
    assert_eq!(FrameReport::new().hidden_pixels, None);
    // The backend's part carries no hidden pixels: the backend adds the sampled number.
    let report = on(5, Some(6), Some(&one_quad()), None).expect("on gives a report");
    assert_eq!(report.hidden_pixels, None);
}

#[test]
fn damage_pixels_is_none_when_off() {
    assert_eq!(FrameReport::new().damage_pixels, None);
    assert!(
        FrameReport::new()
            .to_string()
            .contains(" damage_pixels=-- ")
    );
    // The backend's part of a report carries no damage: the backend adds it when the stage is
    // on, so a report made with the stage off has none.
    let report = on(5, Some(6), Some(&one_quad()), None).expect("on gives a report");
    assert_eq!(report.damage_pixels, None);
}

#[test]
fn a_number_not_finite_prints_as_unknown() {
    let mut report = sample();
    report.cost.glyph.area_px = f64::NAN;
    report.cost.surface_px = f64::INFINITY;
    let line = report.to_string();
    assert!(line.contains("glyph_area_px=-- "), "{line}");
    assert!(line.contains("surface_px=-- "), "{line}");
    assert!(line.contains("overdraw=-- "), "{line}");
    assert!(!line.contains("NaN") && !line.contains("inf"), "{line}");
}

#[test]
fn the_line_has_one_key_per_field() {
    // Both destructurings name every field: a new field is a compile error here until the
    // line and this list print it.
    let FrameReport {
        ui_ns,
        render_ns,
        gpu_ns,
        glass_gpu_ns,
        replay_median_ns,
        damage_pixels,
        hidden_pixels,
        cost,
    } = sample();
    let FrameCost {
        opaque_flat,
        blended_plain,
        rounded,
        shadow,
        glyph,
        color_glyph,
        line,
        picture,
        outside_clip,
        hidden,
        surface_px,
        instances,
        instance_bytes,
        batches,
        draws,
        clip_runs,
        glass,
    } = cost;
    let mut want: Vec<(String, String)> = vec![
        ("ui_ns".into(), ui_ns.to_string()),
        ("render_ns".into(), render_ns.to_string()),
        ("gpu_ns".into(), gpu_ns.expect("sample has one").to_string()),
        (
            "replay_median_ns".into(),
            replay_median_ns.expect("sample has one").to_string(),
        ),
        (
            "damage_pixels".into(),
            damage_pixels.expect("sample has one").to_string(),
        ),
        (
            "hidden_pixels".into(),
            hidden_pixels.expect("sample has one").to_string(),
        ),
        ("instances".into(), instances.to_string()),
        ("batches".into(), batches.to_string()),
        ("draws".into(), draws.to_string()),
        ("clip_runs".into(), clip_runs.to_string()),
        ("instance_bytes".into(), instance_bytes.to_string()),
        ("surface_px".into(), format!("{surface_px:.0}")),
        ("overdraw".into(), format!("{:.3}", cost.overdraw())),
    ];
    for (name, class) in [
        ("opaque_flat", opaque_flat),
        ("blended_plain", blended_plain),
        ("rounded", rounded),
        ("shadow", shadow),
        ("glyph", glyph),
        ("color_glyph", color_glyph),
        ("line", line),
        ("outside_clip", outside_clip),
        ("hidden", hidden),
        ("picture", picture),
    ] {
        // Named in full, so a field added to a class is a compile error here too.
        let ClassCost { instances, area_px } = class;
        want.push((format!("{name}_instances"), instances.to_string()));
        want.push((format!("{name}_area_px"), format!("{area_px:.0}")));
    }
    // Named in full, so a field added to the glass cost is a compile error here too.
    let GlassCost {
        surfaces,
        backdrop_instances,
        backdrop_area_px,
        blur_area_px,
        composite_area_px,
        reused,
    } = glass;
    want.extend([
        ("glass_surfaces".into(), surfaces.to_string()),
        (
            "glass_backdrop_instances".into(),
            backdrop_instances.to_string(),
        ),
        (
            "glass_backdrop_area_px".into(),
            format!("{backdrop_area_px:.0}"),
        ),
        ("glass_blur_area_px".into(), format!("{blur_area_px:.0}")),
        (
            "glass_composite_area_px".into(),
            format!("{composite_area_px:.0}"),
        ),
        ("glass_reused".into(), reused.to_string()),
        (
            "glass_gpu_ns".into(),
            glass_gpu_ns.expect("sample has one").to_string(),
        ),
    ]);
    assert_eq!(tokens(&sample()), want);
}

/// A scene of one 10 by 10 px quad.
fn one_quad() -> Scene {
    let mut scene = Scene::default();
    scene.push_quad(Quad {
        bounds: Rect {
            x: 0.0,
            y: 0.0,
            w: 10.0,
            h: 10.0,
        },
        radii: [0.0; 4],
        fill: Rgba(200, 100, 50, 255),
        border_width: 0.0,
        border: Rgba(0, 0, 0, 0),
    });
    scene
}

/// How many times [`Scene::cost`] ran on this thread while `f` ran.
fn cost_calls(f: impl FnOnce()) -> u32 {
    let before = COST_CALLS.with(Cell::get);
    f();
    COST_CALLS.with(Cell::get) - before
}

const SIZE: Size = Size { w: 100, h: 200 };

/// A report asked for, with the clip tested in each fragment stage.
fn on(
    render_ns: u64,
    gpu_ns: Option<u64>,
    kept: Option<&Scene>,
    extent: Option<(u32, u32)>,
) -> Option<FrameReport> {
    FrameReport::of_kept_frame(
        true,
        render_ns,
        gpu_ns,
        kept,
        extent,
        SIZE,
        (ClipRouting::FragmentTest, GlassForm::Fallback),
    )
}

#[test]
fn a_report_off_computes_no_cost() {
    let scene = one_quad();
    let mut report = Some(FrameReport::new());
    let calls = cost_calls(|| {
        report = FrameReport::of_kept_frame(
            false,
            5,
            Some(6),
            Some(&scene),
            None,
            SIZE,
            (ClipRouting::FragmentTest, GlassForm::Fallback),
        );
    });
    assert_eq!(report, None);
    assert_eq!(calls, 0, "the scene is not walked");
}

#[test]
fn a_report_on_computes_the_cost_once() {
    let scene = one_quad();
    let mut report = None;
    let calls = cost_calls(|| {
        report = on(5, Some(6), Some(&scene), None);
    });
    let report = report.expect("on gives a report");
    assert_eq!(calls, 1);
    assert_eq!((report.render_ns, report.gpu_ns), (5, Some(6)));
    assert_eq!(report.cost, scene.cost(SIZE));
    assert_eq!(report.cost.instances, 1);
    assert_eq!(report.ui_ns, 0, "the host fills in the UI time");
}

#[test]
fn the_cost_uses_the_swapchain_extent() {
    let scene = one_quad();
    let on_extent = on(0, None, Some(&scene), Some((30, 40))).expect("on");
    assert_eq!(on_extent.cost.surface_px, 1_200.0);
    let on_size = on(0, None, Some(&scene), None).expect("on");
    assert_eq!(on_size.cost.surface_px, 20_000.0);
}

#[test]
fn the_cost_follows_the_routing_in_use() {
    // A quad over a clip with fractional edges: the clip test leaves area outside the clip,
    // and the clamped pipelines rasterise none of it.
    let mut scene = Scene::default();
    scene.push_clip(Rect {
        x: 2.3,
        y: 2.0,
        w: 5.4,
        h: 10.0,
    });
    scene.push_quad(Quad {
        bounds: Rect {
            x: 0.0,
            y: 0.0,
            w: 50.0,
            h: 50.0,
        },
        radii: [0.0; 4],
        fill: Rgba(200, 100, 50, 255),
        border_width: 0.0,
        border: Rgba(0, 0, 0, 0),
    });
    let clamped = ClipRouting::Clamped {
        kept_lines: u32::MAX,
    };
    let by = |routing| {
        FrameReport::of_kept_frame(true, 0, None, Some(&scene), None, SIZE, routing).expect("on")
    };
    let tested = by((ClipRouting::FragmentTest, GlassForm::Fallback));
    assert_eq!(tested.cost, scene.cost(SIZE));
    assert!(tested.cost.outside_clip.area_px > 0.0, "{:?}", tested.cost);
    let cut = by((clamped, GlassForm::Fallback));
    assert_eq!(cut.cost.outside_clip.area_px, 0.0);
    assert_eq!(
        cut.cost,
        scene.cost_routed(SIZE, clamped, GlassForm::Fallback)
    );
}

#[test]
fn no_kept_scene_gives_an_empty_cost() {
    let mut calls_report = None;
    let calls = cost_calls(|| {
        calls_report = on(5, None, None, None);
    });
    assert_eq!(calls, 0);
    assert_eq!(calls_report.expect("on").cost, FrameCost::new());
}

#[test]
fn the_report_line_ends_with_the_glass() {
    let line = sample().to_string();
    assert!(
        line.ends_with(
            " glass_surfaces=16 glass_backdrop_instances=17 glass_backdrop_area_px=180 \
             glass_blur_area_px=190 glass_composite_area_px=200 glass_reused=21 \
             glass_gpu_ns=40000"
        ),
        "{line}"
    );
}
