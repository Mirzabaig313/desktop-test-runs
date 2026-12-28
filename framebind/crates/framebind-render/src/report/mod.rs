//! The frame report.
//!
//! It holds numbers only: no text, no pixels and no positions. [`Display`](std::fmt::Display)
//! prints it as one line that is safe to log.

use std::fmt;

use crate::cost::{ClassCost, ClipRouting, FrameCost, GlassCost};
use crate::draw_plan::GlassForm;
use crate::geometry::Size;
use crate::scene::Scene;

/// The latest numbers about frames: the time of the UI thread, the render thread and the GPU, and
/// the [`FrameCost`] of a scene. They do not all describe the same frame.
///
/// A backend fills in what it knows, and the host adds `ui_ns`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct FrameReport {
    /// CPU time the UI thread spent building the previous frame, in nanoseconds. Set by the host.
    pub ui_ns: u64,
    /// CPU time the render thread spent recording and submitting the last frame that was drawn, in
    /// nanoseconds.
    pub render_ns: u64,
    /// GPU time of a frame, in nanoseconds, or `None` when the device gives none or no result has
    /// arrived. It belongs to a frame drawn two or three draws ago.
    pub gpu_ns: Option<u64>,
    /// GPU time of drawing and blurring the glass backdrops, in nanoseconds. Not included in
    /// `gpu_ns`.
    ///
    /// It is from the last frame that did such work. On Metal, frames that also uploaded glyphs or
    /// pictures are left out. `None` before the first one, and without the `glass` feature.
    pub glass_gpu_ns: Option<u64>,
    /// For Framebind's own lab, [outside the version promise](crate#what-is-promised). Needs the
    /// `lab` feature.
    ///
    /// The median time of one replay pass over the last 20 frames, in nanoseconds
    /// ([`RendererConfig::with_replay_passes`](crate::renderer_config::RendererConfig::with_replay_passes)).
    /// `None` until 20 frames were measured.
    #[cfg(any(test, feature = "lab"))]
    pub replay_median_ns: Option<u64>,
    /// For Framebind's own lab, [outside the version promise](crate#what-is-promised). Needs the
    /// `lab` feature.
    ///
    /// The pixels the last frame's render pass covered with
    /// [`RendererStage::PartialRedraw`](crate::renderer_config::RendererStage::PartialRedraw): the
    /// whole surface, or the box around what changed. `None` when the stage is off or could not
    /// start.
    #[cfg(any(test, feature = "lab"))]
    pub damage_pixels: Option<u64>,
    /// An estimate of the pixels the depth test rejected, or `None` when the opaque path does not
    /// draw with depth.
    ///
    /// A frame is sampled about once a second with an occlusion query. The number is the area that
    /// the cost model expects for everything but the interiors, less the samples that passed. It
    /// errs upwards, because edges are not modelled and negative results become 0. Without
    /// `occlusionQueryPrecise` a number is only known when no sample passed. A number older than
    /// two seconds is dropped.
    pub hidden_pixels: Option<u64>,
    /// The cost of the last scene handed to the backend, as the backend draws it. Vulkan and Metal
    /// leave out the opaque path: `opaque_flat` and `hidden` are 0 there. Direct3D 11 prices it as
    /// it drew the last frame, in runs or with depth.
    pub cost: FrameCost,
}

impl FrameReport {
    /// A report without any numbers.
    pub const fn new() -> Self {
        Self {
            ui_ns: 0,
            render_ns: 0,
            gpu_ns: None,
            glass_gpu_ns: None,
            #[cfg(any(test, feature = "lab"))]
            replay_median_ns: None,
            #[cfg(any(test, feature = "lab"))]
            damage_pixels: None,
            hidden_pixels: None,
            cost: FrameCost::new(),
        }
    }

    /// The replay median and the damage pixels. The report line has their keys in every build.
    fn lab_numbers(&self) -> (Option<u64>, Option<u64>) {
        #[cfg(any(test, feature = "lab"))]
        return (self.replay_median_ns, self.damage_pixels);
        #[cfg(not(any(test, feature = "lab")))]
        (None, None)
    }

    /// The backend's part of the report. `None` when `on` is false, without looking at the scene.
    /// The scene is priced on `extent`, or on `size` when there is no swapchain.
    pub(crate) fn of_kept_frame(
        on: bool,
        render_ns: u64,
        gpu_ns: Option<u64>,
        kept: Option<&Scene>,
        extent: Option<(u32, u32)>,
        size: Size,
        (routing, glass): (ClipRouting, GlassForm<'_>),
    ) -> Option<Self> {
        on.then(|| {
            let surface = extent.map_or(size, |(w, h)| Size { w, h });
            Self {
                render_ns,
                gpu_ns,
                cost: kept.map_or_else(FrameCost::new, |scene| {
                    scene.cost_routed(surface, routing, glass)
                }),
                ..Self::new()
            }
        })
    }
}

/// One line of `key=value` pairs in a fixed order. New keys go to the end. An unknown number prints
/// as `--`.
impl fmt::Display for FrameReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let cost = &self.cost;
        write!(
            f,
            "ui_ns={} render_ns={} gpu_ns=",
            self.ui_ns, self.render_ns
        )?;
        write_optional(f, self.gpu_ns)?;
        f.write_str(" replay_median_ns=")?;
        write_optional(f, self.lab_numbers().0)?;
        f.write_str(" damage_pixels=")?;
        write_optional(f, self.lab_numbers().1)?;
        f.write_str(" hidden_pixels=")?;
        write_optional(f, self.hidden_pixels)?;
        write!(
            f,
            " instances={} batches={} draws={} clip_runs={} instance_bytes={}",
            cost.instances, cost.batches, cost.draws, cost.clip_runs, cost.instance_bytes
        )?;
        f.write_str(" surface_px=")?;
        write_number(f, cost.surface_px, 0)?;
        f.write_str(" overdraw=")?;
        write_number(f, cost.overdraw(), 3)?;
        for (key, class) in classes(cost) {
            write!(f, " {key}_instances={}", class.instances)?;
            write!(f, " {key}_area_px=")?;
            write_number(f, class.area_px, 0)?;
        }
        write_glass(f, &cost.glass)?;
        f.write_str(" glass_gpu_ns=")?;
        write_optional(f, self.glass_gpu_ns)
    }
}

fn write_glass(f: &mut fmt::Formatter<'_>, glass: &GlassCost) -> fmt::Result {
    write!(
        f,
        " glass_surfaces={} glass_backdrop_instances={}",
        glass.surfaces, glass.backdrop_instances
    )?;
    let areas = [
        ("backdrop", glass.backdrop_area_px),
        ("blur", glass.blur_area_px),
        ("composite", glass.composite_area_px),
    ];
    for (key, area_px) in areas {
        write!(f, " glass_{key}_area_px=")?;
        write_number(f, area_px, 0)?;
    }
    write!(f, " glass_reused={}", glass.reused)
}

/// In the order they are printed. New classes go to the end.
fn classes(cost: &FrameCost) -> [(&'static str, ClassCost); 10] {
    [
        ("opaque_flat", cost.opaque_flat),
        ("blended_plain", cost.blended_plain),
        ("rounded", cost.rounded),
        ("shadow", cost.shadow),
        ("glyph", cost.glyph),
        ("color_glyph", cost.color_glyph),
        ("line", cost.line),
        ("outside_clip", cost.outside_clip),
        ("hidden", cost.hidden),
        ("picture", cost.picture),
    ]
}

fn write_optional(f: &mut fmt::Formatter<'_>, value: Option<u64>) -> fmt::Result {
    match value {
        Some(ns) => write!(f, "{ns}"),
        None => f.write_str("--"),
    }
}

/// `value` with `digits` decimals, or `--` when it is not finite.
fn write_number(f: &mut fmt::Formatter<'_>, value: f64, digits: usize) -> fmt::Result {
    if value.is_finite() {
        write!(f, "{value:.digits$}")
    } else {
        f.write_str("--")
    }
}

#[cfg(test)]
mod tests;
