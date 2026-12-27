//! The frame report on Metal: the report switch, the render time, the GPU time of a command buffer
//! once its status is `Completed` (a buffer the slot wait took before that is kept and read
//! later), and the scene's cost, on the off-screen renderer (this machine's GPU).

use super::super::Renderer;
use super::super::report::{gpu_span_ns, keep_earlier};
use super::{
    CLEAR, atlas_uploads, cost_with_glass, every_kind_scene, metal_or_skip, quad, surface,
};
use crate::color::Rgba;
use crate::cost::FrameCost;
use crate::geometry::Rect;

#[test]
fn gpu_span_is_the_end_less_the_start() {
    assert_eq!(gpu_span_ns(10.0, 10.0005), Some(500_000));
    assert_eq!(gpu_span_ns(1.0, 2.0), Some(1_000_000_000));
}

#[test]
fn gpu_span_refuses_a_time_that_means_nothing() {
    // Metal reads 0 before the buffer started or while its completion has not come.
    assert_eq!(gpu_span_ns(0.0, 1.0), None);
    assert_eq!(gpu_span_ns(1.0, 0.0), None);
    assert_eq!(gpu_span_ns(0.0, 0.0), None);
    // Ends before it starts, or takes no time.
    assert_eq!(gpu_span_ns(2.0, 1.0), None);
    assert_eq!(gpu_span_ns(1.0, 1.0), None);
    for odd in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1.0] {
        assert_eq!(gpu_span_ns(odd, 1.0), None);
        assert_eq!(gpu_span_ns(1.0, odd), None);
    }
}

#[test]
fn metal_report_is_none_unless_asked() {
    let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface(64))) else {
        return;
    };
    let scene = every_kind_scene();
    renderer
        .draw(&scene, atlas_uploads(), CLEAR)
        .expect("frame");
    assert!(renderer.frame_report(Some(&scene)).is_none());
    renderer.core.set_report(true);
    assert!(renderer.frame_report(Some(&scene)).is_some());
    renderer.core.set_report(false);
    assert!(renderer.frame_report(Some(&scene)).is_none());
}

#[test]
fn a_time_that_means_nothing_keeps_the_earlier_one() {
    assert_eq!(keep_earlier(Some(5), None), Some(5));
    assert_eq!(keep_earlier(Some(5), Some(7)), Some(7));
    assert_eq!(keep_earlier(None, Some(7)), Some(7));
    assert_eq!(keep_earlier(None, None), None);
}

#[test]
fn metal_report_holds_render_and_gpu_time() {
    let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface(64))) else {
        return;
    };
    renderer.core.set_report(true);
    let scene = every_kind_scene();
    renderer
        .draw(&scene, atlas_uploads(), CLEAR)
        .expect("first frame");
    let report = renderer.frame_report(Some(&scene)).expect("asked for");
    assert!(report.render_ns > 0);
    assert_eq!(report.gpu_ns, None, "before any buffer was waited for");
    // Each slot's buffer is taken when the slot is used again, so the third draw takes the
    // first one, completed or not.
    for _ in 0..2 {
        renderer
            .draw(&scene, Vec::new(), CLEAR)
            .expect("later frame");
    }
    // A buffer the third draw took before its completion arrived is kept: let the GPU finish it. A
    // virtual machine's GPU gives some buffers no time that means anything (`gpu_span_ns`), so a
    // few more frames may be drawn for one that has it.
    let mut report = renderer.frame_report(Some(&scene)).expect("asked for");
    for _ in 0..20 {
        renderer.core.timing.finish_kept_buffer();
        report = renderer.frame_report(Some(&scene)).expect("asked for");
        if report.gpu_ns.is_some() {
            break;
        }
        renderer
            .draw(&scene, Vec::new(), CLEAR)
            .expect("one more frame");
    }
    let gpu_ns = report.gpu_ns.expect("a completed buffer gives a GPU time");
    // One small scene takes well under a second. A time read from the start alone would be the
    // host clock itself, hours of uptime.
    assert!(gpu_ns > 0 && gpu_ns < 1_000_000_000, "gpu_ns {gpu_ns}");
    assert!(report.render_ns > 0);
    assert_eq!(report.ui_ns, 0, "the host sets the UI time");
}

#[test]
fn metal_report_cost_matches_vulkans() {
    let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface(64))) else {
        return;
    };
    renderer.core.set_report(true);
    let mut scene = every_kind_scene();
    // A quad half outside its clip: the clamped pipelines of Vulkan's stage 1 price its area
    // cut to the clip, the fragment-test pricing does not.
    scene.push_clip(Rect {
        x: 8.0,
        y: 8.0,
        w: 20.0,
        h: 20.0,
    });
    scene.push_quad(quad(0.0, 0.0, 40.0, 40.0, Rgba(9, 9, 9, 255)));
    scene.pop_clip();
    renderer
        .draw(&scene, atlas_uploads(), CLEAR)
        .expect("frame");
    let report = renderer.frame_report(Some(&scene)).expect("asked for");
    // Metal draws the position-coordinate set, which tests each pixel against the clip in the
    // fragment shader: the pricing Vulkan's report gives for that set (`Scene::cost`), but for the
    // glass surface, which Metal draws as glass.
    assert_eq!(report.cost, cost_with_glass(&scene, surface(64)));
    renderer.core.glass.set_on(false);
    renderer.draw(&scene, Vec::new(), CLEAR).expect("frame");
    let report = renderer.frame_report(Some(&scene)).expect("asked for");
    assert_eq!(report.cost, scene.cost(surface(64)), "with the pass off");
    assert!(report.cost.instances > 0);
    let none = renderer.frame_report(None).expect("asked for");
    assert_eq!(none.cost, FrameCost::new());
}
