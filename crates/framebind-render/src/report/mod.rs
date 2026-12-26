//! The frame report: the numbers a developer reads about a frame, as one value.
//!
//! Every field is a number. Nothing in a report holds text, a payload or a pixel, and its
//! [`Display`](std::fmt::Display) prints fixed keys with numbers only, so a report is safe to
//! log (rule 7). Nothing leaves the device unless the developer copies it.

use std::fmt;

use crate::cost::{ClassCost, ClipRouting, FrameCost, GlassCost};
use crate::draw_plan::GlassForm;
use crate::geometry::Size;
use crate::scene::Scene;

/// The latest numbers the threads have about frames: the UI thread's time, the render
/// thread's time, the GPU's time where the device can give one, and a scene's [`FrameCost`].
/// The numbers do not all describe one frame; each field says which moment it is from.
///
/// The backend fills in what it knows (`VulkanBackend::frame_report`, `MetalBackend`'s
/// `RenderBackend::frame_report`);
/// the host adds `ui_ns`. New fields may be added, so outside this crate a value is made with
/// [`FrameReport::new`] and its fields are set.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct FrameReport {
    /// CPU time the UI thread spent building a frame, in nanoseconds: the frame before the
    /// one being built when the host reads the report (both where it writes `Env::frame_report`
    /// and where it logs the line). 0 as a backend makes the report: the host measures it and
    /// sets it.
    pub ui_ns: u64,
    /// CPU time the render thread spent recording and submitting the last draw, in
    /// nanoseconds. A draw that was skipped leaves the earlier draw's time.
    pub render_ns: u64,
    /// GPU time of a frame, in nanoseconds, from the GPU's timestamps. `None` when the device
    /// cannot give one, and before the first result is read. It belongs to the frame drawn two
    /// draws before the latest (one per frame in flight), as
    /// `VulkanBackend::last_gpu_ns` says. On Metal it is the command buffer's `GPUEndTime` less
    /// its `GPUStartTime`, read once the buffer's status is `Completed` (a buffer taken at the
    /// slot wait before that is kept and read later), so it belongs to a draw two or three before
    /// the latest; a buffer whose times read 0 leaves the number from the buffer before it.
    pub gpu_ns: Option<u64>,
    /// GPU time of the glass pass's own work in a frame, the backdrops drawn again and shrunk to half
    /// size and their blurs, in nanoseconds; the surfaces themselves are drawn with the frame, in `gpu_ns`. It
    /// is in no other number: a frame's GPU time is the two together. It is the time of the last
    /// frame that drew a backdrop and carried no upload, an atlas's or a picture's (the uploads run with the
    /// backdrops, which read them), read as `gpu_ns` is; a frame whose backdrops are all the last
    /// frame's does none of this work and leaves the number. Vulkan times the work apart from the uploads, so
    /// there a frame with one counts too. `None` before one was read, and in a build without the crate's
    /// `glass` feature.
    pub glass_gpu_ns: Option<u64>,
    /// For Framebind's own lab, [outside the version promise](crate#what-is-promised), and part of a
    /// build with the crate's `lab` feature only.
    ///
    /// The lab's replay mode: the median time of one replay pass, in nanoseconds, over the last
    /// 20 lab frames ([`RendererConfig::with_replay_passes`](crate::renderer_config::RendererConfig::with_replay_passes)).
    /// `None` when replay is off, and until 20 lab frames have been measured.
    #[cfg(any(test, feature = "lab"))]
    pub replay_median_ns: Option<u64>,
    /// For Framebind's own lab, [outside the version promise](crate#what-is-promised), and part of a
    /// build with the crate's `lab` feature only.
    ///
    /// The pixels the last frame the app drew redrew, with
    /// [`RendererStage::PartialRedraw`](crate::renderer_config::RendererStage::PartialRedraw)
    /// on: the area of the frame's render pass (the whole surface for a full redraw, the
    /// bounding box of the changed region otherwise, 0 for a frame that kept the image as it
    /// was). `None` when the stage is off, and also when it is on but the path could not start
    /// (`PartialRedrawUnavailable`); 0 before the first frame. It is the pixels the pass covers,
    /// not the pixels that differ.
    #[cfg(any(test, feature = "lab"))]
    pub damage_pixels: Option<u64>,
    /// The pixels pass B of a depth frame drew and the depth test rejected, from one occlusion
    /// query around pass B of a sampled depth frame of the opaque path (once a second while the
    /// report is on): the area pass B rasterises as the cost model prices it (the interiors are
    /// not in it, since pass A draws them), less the samples that passed.
    ///
    /// It is an estimate. The area is continuous and the passed count counts samples, so the
    /// edges of each primitive of pass B move the difference in either direction, by at most half
    /// a pixel for each pixel of edge. A count that passes more than the area gives 0, which
    /// removes the negative errors and keeps the positive ones, so the number errs upward. The
    /// area also counts every instance of the scene, so an instance the ring dropped is in it.
    ///
    /// With `occlusionQueryPrecise` on the device (the backend enables it with the report on,
    /// where the device lists it) the passed count is exact. Without it the query only tells zero
    /// from non-zero: the field reads the whole drawn area when no sample of pass B passed, and
    /// `None` when one did, since no number is known then.
    ///
    /// The number is that of the last sampled depth frame whose result was read; like `gpu_ns`,
    /// that frame was drawn two draws before the latest. A result that is not ready leaves the
    /// earlier number while it is young. The number is at most two sampling intervals old (two
    /// seconds), and in steady depth drawing about one interval plus the read lag. It is `None`
    /// after a sampling second in which no depth frame of the app was drawn (a runs frame, or an
    /// unsplit frame past the ring), and when it is two seconds old.
    ///
    /// `None` until the first sample is read, with the opaque path off, in runs mode (no depth
    /// frame, no pass B) and when the device lost its depth mode. See
    /// [`RendererStage::OpaquePath`](crate::renderer_config::RendererStage::OpaquePath).
    pub hidden_pixels: Option<u64>,
    /// What the backend's kept scene costs by shader class, as the backend draws it: the
    /// clamped routing of stage 1 while that set draws (the pricing
    /// [`Scene::cost_for`](crate::scene::Scene::cost_for) describes, with the line runs of the
    /// lines the ring keeps), and [`Scene::cost`](crate::scene::Scene::cost) otherwise. It is
    /// the last scene handed to the backend, which is a scene that was never drawn when that
    /// frame was skipped. The backend prices stage 1 only: with the opaque path on,
    /// `opaque_flat` and `hidden` read 0, and `instances`, `instance_bytes` and `draws` are
    /// those of the uncut frame.
    pub cost: FrameCost,
}

impl FrameReport {
    /// A report of nothing: every time and count 0, and no GPU time and no hidden pixels.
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

    /// The replay median and the damage pixels, for the report line, which has their keys in every
    /// build: none without the lab.
    fn lab_numbers(&self) -> (Option<u64>, Option<u64>) {
        #[cfg(any(test, feature = "lab"))]
        return (self.replay_median_ns, self.damage_pixels);
        #[cfg(not(any(test, feature = "lab")))]
        (None, None)
    }

    /// The backend's part of the report, or `None` when `on` is false: then the scene is not
    /// walked and nothing is computed, so one branch per frame is the whole price. `kept` is
    /// the backend's kept scene, costed on `extent` (the swapchain's size) or, with no
    /// swapchain, on `size`; with no kept scene the cost is empty. The cost is the scene's as
    /// the backend draws it, through `routing` ([`Scene::cost_for`]) and with its glass drawn as the
    /// second of the two says.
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
                ui_ns: 0,
                render_ns,
                gpu_ns,
                glass_gpu_ns: None,
                #[cfg(any(test, feature = "lab"))]
                replay_median_ns: None,
                #[cfg(any(test, feature = "lab"))]
                damage_pixels: None,
                hidden_pixels: None,
                cost: kept.map_or_else(FrameCost::new, |scene| {
                    scene.cost_routed(surface, routing, glass)
                }),
            }
        })
    }
}

/// One line of `key=value` numbers, in a fixed order: the three times, the replay median, the
/// damage pixels, the hidden pixels, the scene's counts and its overdraw factor, then each
/// class's instances and area, then the glass pass's surfaces and areas
/// ([`GlassCost`]) and its GPU time, last so a reader by position finds the rest where
/// it was. An unknown number (no GPU time, no replay median, no damage with
/// the stage off, no hidden pixels sampled, or an area that is not finite) prints as `--`.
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

/// The glass pass's numbers of a report line.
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

/// The ten classes of a cost with their key stems, in the order the line prints them. `picture`
/// comes last, so the keys before it keep their places.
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

/// `value`, or `--` when there is none.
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
