//! The error of the device's hidden-pixel estimate, found on the host: the estimate is the area
//! pass B rasterises as the cost model prices it, less the samples that passed. The area is a
//! continuous area and the passed count counts samples, so the edges of each primitive of pass B
//! move the estimate by at most half a pixel for each pixel of edge. This test sums that bound
//! over S1 and S3's dialog frame, and prints it with the host's own estimate and the reference's
//! count. It asserts nothing about a device: the bound is for the phone session to read its
//! numbers against.

use framebind_core::{Scene, testing};
use framebind_render::cost::FrameCost;
use framebind_render::geometry::Size;
use framebind_render::scene::shadow_spread;
use framebind_render::testing::reference::{OpaqueOrdering, render_ordered};

use super::super::Shown;
use super::RUNS;
use crate::scene_set::{Config, SceneId};

/// Half the perimeter, in px, of `bounds` (`[x, y, w, h]`) inside its `clip` and the surface: the
/// most its edges can move a sample count from the area, since an edge a fraction of a pixel off
/// the pixel grid shifts the count by at most half a sample for each pixel of its length. 0 when
/// nothing is left.
fn half_perimeter(bounds: [f32; 4], clip: [f32; 4], surface: Size) -> f64 {
    let edges = |b: [f32; 4]| [b[0], b[1], b[0] + b[2], b[1] + b[3]].map(f64::from);
    let (b, c) = (edges(bounds), edges(clip));
    let left = b[0].max(c[0]).max(0.0);
    let top = b[1].max(c[1]).max(0.0);
    let right = b[2].min(c[2]).min(f64::from(surface.w));
    let bottom = b[3].min(c[3]).min(f64::from(surface.h));
    if right <= left || bottom <= top {
        return 0.0;
    }
    (right - left) + (bottom - top)
}

/// The sum of [`half_perimeter`] over the primitives pass B draws. An opaque quad counts its
/// whole outline, though its interior is drawn by pass A: the strips' inner edge lies on whole
/// pixels and adds none, so the outline is what is left. A shadow counts the extent its blur
/// reaches, a line the box of its capsule.
fn edge_bound(scene: &Scene, surface: Size) -> f64 {
    let data = testing::instances(scene);
    let mut total = 0.0;
    for q in &data.quads {
        total += half_perimeter(q.bounds, q.clip, surface);
    }
    for s in &data.shadows {
        let spread = shadow_spread(s.blur);
        let [x, y, w, h] = s.bounds;
        let extent = [x - spread, y - spread, w + 2.0 * spread, h + 2.0 * spread];
        total += half_perimeter(extent, s.clip, surface);
    }
    for g in &data.glyphs {
        total += half_perimeter(g.bounds, g.clip, surface);
    }
    for g in &data.color_glyphs {
        total += half_perimeter(g.bounds, g.clip, surface);
    }
    for l in &data.lines {
        let [x0, y0, x1, y1] = l.points;
        let reach = l.half_width;
        let capsule = [
            x0.min(x1) - reach,
            y0.min(y1) - reach,
            (x1 - x0).abs() + 2.0 * reach,
            (y1 - y0).abs() + 2.0 * reach,
        ];
        total += half_perimeter(capsule, l.clip, surface);
    }
    total
}

/// The area pass B rasterises, as the backend prices it: every class but the interiors, in runs
/// order.
fn drawn_area(scene: &Scene, surface: Size) -> f64 {
    let c: FrameCost = scene.cost_for(surface, &RUNS);
    [
        c.blended_plain,
        c.rounded,
        c.shadow,
        c.glyph,
        c.color_glyph,
        c.line,
    ]
    .iter()
    .map(|class| class.area_px)
    .sum()
}

/// One frame's numbers.
struct EdgeError {
    key: String,
    drawn: f64,
    /// The reference's pass B fragments: those the depth test rejected and those it passed.
    fragments: u64,
    /// The estimate the device would give with the reference's passed count, and the reference's
    /// hidden count.
    estimate: u64,
    reference: u64,
    bound: f64,
}

fn measure(id: SceneId, frame_name: &str, config: Config, dark: bool) -> EdgeError {
    let surface = Size {
        w: config.width_px,
        h: config.height_px,
    };
    let mut shown = Shown::new(id, config, dark);
    let frame = id
        .frames()
        .iter()
        .find(|f| f.name == frame_name)
        .expect("the scene has the frame");
    // The frames before it have to run too: the dialog frame opens over the sheet's.
    let mut scene = None;
    for f in id.frames() {
        let drawn = shown.draw(f);
        shown.apply_uploads();
        if f.name == frame.name {
            scene = Some(drawn);
            break;
        }
    }
    let scene = scene.expect("the frame was drawn");
    let rendered = render_ordered(
        &scene,
        shown.clear,
        shown.surface,
        &shown.atlases,
        OpaqueOrdering::Depth,
    );
    let drawn = drawn_area(&scene, surface);
    EdgeError {
        key: format!(
            "{} | {frame_name} | {} | {}",
            id.name(),
            config.name,
            if dark { "dark" } else { "light" }
        ),
        drawn,
        fragments: rendered.hidden_under_interiors + rendered.pass_b_passed,
        estimate: (drawn.round() as u64).saturating_sub(rendered.pass_b_passed),
        reference: rendered.hidden_under_interiors,
        bound: edge_bound(&scene, surface),
    }
}

#[test]
fn hidden_estimate_stays_within_its_edge_bound() {
    let mut frames = Vec::new();
    // The phone the session measures on.
    let config = Config::POCO;
    for dark in [false, true] {
        for f in SceneId::List.frames() {
            frames.push(measure(SceneId::List, f.name, config, dark));
        }
        frames.push(measure(SceneId::StackedSheets, "dialog", config, dark));
    }
    for e in &frames {
        println!(
            "{}: drawn {:.0} px, reference fragments {}, estimate {} against reference {}, \
             edge bound {:.0} px ({:.3}% of the drawn area)",
            e.key,
            e.drawn,
            e.fragments,
            e.estimate,
            e.reference,
            e.bound,
            100.0 * e.bound / e.drawn
        );
        // The bound is what the model's area can be off from the fragments the reference counts.
        assert!(
            (e.drawn - e.fragments as f64).abs() <= e.bound,
            "{}: the area is {:.1} px off the fragments, the bound is {:.1}",
            e.key,
            (e.drawn - e.fragments as f64).abs(),
            e.bound
        );
    }
}
