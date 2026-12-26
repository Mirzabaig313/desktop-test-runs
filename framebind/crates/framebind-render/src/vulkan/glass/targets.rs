//! What the glass pass keeps between frames. A layer's target: the half-size image that holds its shrunk
//! backdrops, one with a mip level for each smaller level its blur goes down to, which then holds the rung
//! written up from the level below, and, for a layer whose surfaces read rung 1, a second half-size image
//! for it (`glass/levels.rs`). A blur pass reads one mip level and writes another; the composite reads the
//! whole chain, so its sampler mixes two rungs in one read. And the page, on which every surface's backdrop
//! is drawn before it is shrunk, whole or in strips: one for all layers. Their sizes and how long they are
//! kept follow the rules every backend shares (`draw_plan/glass/sizes/mod.rs`).

use std::time::Instant;

use ash::vk;

use super::image::{GlassImage, ImagePlan};
use super::passes::RenderPasses;
use super::pipelines::{GlassPipelines, ReadSets};
use super::support::longest_side;
use crate::backend::RenderError;
use crate::draw_plan::glass::{grown, holds, is_filled, is_usable};
use crate::geometry::Size;
use crate::glass::{DEEPEST_LEVEL, level_size, rung_level};
use crate::vulkan::device::Gpu;

/// How many levels a layer's target has, level 0 among them.
const LEVELS: u8 = DEEPEST_LEVEL + 1;

/// Where a target's set for the composite is, after one for each level.
const COMPOSITE_SET: usize = LEVELS as usize;

/// What makes the images and their sets.
#[derive(Clone, Copy)]
pub(super) struct Maker<'a> {
    pub(super) gpu: &'a Gpu,
    pub(super) passes: &'a RenderPasses,
    pub(super) pipelines: &'a GlassPipelines,
    /// Tests: how many images may still be made.
    #[cfg(all(test, target_os = "linux"))]
    pub(super) images_left: &'a std::cell::Cell<Option<u32>>,
}

impl Maker<'_> {
    /// The image of `plan`. A side the device makes no image of is refused before it is asked.
    ///
    /// # Safety
    /// The device is valid.
    unsafe fn image(&self, plan: ImagePlan) -> Result<GlassImage, RenderError> {
        if !is_usable(plan.size, longest_side(&self.gpu.limits)) {
            return Err(RenderError::Unsupported("glass image size"));
        }
        #[cfg(all(test, target_os = "linux"))]
        if let Some(left) = self.images_left.get() {
            let Some(left) = left.checked_sub(1) else {
                return Err(RenderError::Device(-2));
            };
            self.images_left.set(Some(left));
        }
        // SAFETY: the caller's duty; the passes were made on the same device.
        unsafe { GlassImage::new(self.gpu, self.passes, plan) }
    }

    /// # Safety
    /// The device is valid and made the views.
    unsafe fn sets(&self, reads: &[[vk::ImageView; 3]]) -> Result<ReadSets, RenderError> {
        // SAFETY: the caller's duty; the pipelines were made on the same device.
        unsafe { ReadSets::new(self.gpu, self.pipelines, reads) }
    }
}

/// Rung 1 of one layer, the size of its level 0: made for the first surface that reads it, and let go on its
/// own when none does.
pub(super) struct LightBlur {
    image: GlassImage,
    /// The composite's set, with this image in its place.
    sets: ReadSets,
    /// When a frame last needed it.
    needed: Instant,
}

/// The images of one glass layer.
pub(super) struct LayerTarget {
    /// Level 0.
    half: GlassImage,
    /// The smaller levels: mip level `n` is level `n + 1`.
    wide_blurs: GlassImage,
    /// One for each level, which a pass reads, then the composite's, with level 0 in the light blur's
    /// place: no surface of a layer without one reads it.
    sets: ReadSets,
    light_blur: Option<LightBlur>,
    /// When a frame last filled it.
    filled: Instant,
}

impl LayerTarget {
    /// A target for a layer that needs `need` half-size texels, no smaller on either axis than `replaced`,
    /// the one it takes the place of. It has no image for rung 1 yet, and what its images hold is undefined.
    ///
    /// # Safety
    /// `maker`'s device is valid.
    pub(super) unsafe fn new(
        maker: Maker<'_>,
        need: Size,
        replaced: Option<Size>,
        now: Instant,
    ) -> Result<LayerTarget, RenderError> {
        let size = grown(need, replaced);
        let plan = |size, mips| ImagePlan {
            size,
            mips,
            drawn: false,
        };
        let d = &maker.gpu.device;
        // SAFETY: the caller's duty. On an error what was made is destroyed, and nothing was recorded with
        // it.
        unsafe {
            let mut half = maker.image(plan(size, 1))?;
            let wide = maker.image(plan(level_size(size, 1), u32::from(LEVELS) - 1));
            let mut wide_blurs = wide.inspect_err(|_| half.destroy(d))?;
            let mut reads: Vec<[vk::ImageView; 3]> = vec![[half.mip(0); 3]];
            reads.extend((0..wide_blurs.plan().mips).map(|mip| [wide_blurs.mip(mip); 3]));
            reads.push([half.mip(0), half.mip(0), wide_blurs.whole()]);
            let sets = maker.sets(&reads).inspect_err(|_| {
                half.destroy(d);
                wide_blurs.destroy(d);
            })?;
            Ok(LayerTarget {
                half,
                wide_blurs,
                sets,
                light_blur: None,
                filled: now,
            })
        }
    }

    /// Notes that a frame at `now` reads rung 1 from it, and makes the image it lacks.
    ///
    /// # Safety
    /// `maker`'s device is valid.
    pub(super) unsafe fn need_light_blur(
        &mut self,
        maker: Maker<'_>,
        now: Instant,
    ) -> Result<(), RenderError> {
        if let Some(light) = &mut self.light_blur {
            light.needed = now;
            return Ok(());
        }
        let plan = ImagePlan {
            size: self.size(),
            mips: 1,
            drawn: false,
        };
        // SAFETY: the caller's duty; on an error the image is destroyed, and nothing was recorded with it.
        let light = unsafe {
            let mut image = maker.image(plan)?;
            let read = [self.half.mip(0), image.mip(0), self.wide_blurs.whole()];
            let sets = maker
                .sets(&[read])
                .inspect_err(|_| image.destroy(&maker.gpu.device))?;
            LightBlur {
                image,
                sets,
                needed: now,
            }
        };
        self.light_blur = Some(light);
        Ok(())
    }

    /// Rung 1's image, taken out, when `idle` says so of the time a frame last needed it.
    pub(super) fn take_light_blur(&mut self, idle: impl Fn(Instant) -> bool) -> Option<LightBlur> {
        self.light_blur.take_if(|light| idle(light.needed))
    }

    /// Whether it has an image for rung 1.
    pub(super) fn has_light_blur(&self) -> bool {
        self.light_blur.is_some()
    }

    /// The size of level 0, in half-size pixels.
    pub(super) fn size(&self) -> Size {
        self.half.size()
    }

    /// The size of `level`.
    pub(super) fn level_size(&self, level: u8) -> Size {
        level_size(self.size(), level)
    }

    /// The framebuffer over `level`.
    pub(super) fn framebuffer(&self, level: u8) -> vk::Framebuffer {
        match level.checked_sub(1) {
            None => self.half.framebuffer(0),
            Some(mip) => self.wide_blurs.framebuffer(u32::from(mip)),
        }
    }

    /// The framebuffer rung `rung` is written up into: rung 1's own image, or the level under it for a
    /// wider one. `None` for rung 1 where it has none, and for rung 0, which no pass writes up.
    pub(super) fn rung_framebuffer(&self, rung: u8) -> Option<vk::Framebuffer> {
        match rung {
            0 => None,
            1 => Some(self.light_blur.as_ref()?.image.framebuffer(0)),
            _ => Some(self.framebuffer(rung_level(rung))),
        }
    }

    /// The set that names `level`.
    pub(super) fn level_set(&self, level: u8) -> vk::DescriptorSet {
        self.sets.set(usize::from(level))
    }

    /// The set the composite reads its rungs with.
    pub(super) fn composite_set(&self) -> vk::DescriptorSet {
        match &self.light_blur {
            Some(light) => light.sets.set(0),
            None => self.sets.set(COMPOSITE_SET),
        }
    }

    /// Whether a layer of `need` half-size texels fits in it.
    pub(super) fn holds(&self, need: Size) -> bool {
        holds(self.size(), need)
    }

    /// Notes that a frame at `now` used `need` of it: it stays when that is a fair share of its half-size
    /// image.
    pub(super) fn note_use(&mut self, need: Size, now: Instant) {
        if is_filled(need, self.size()) {
            self.filled = now;
        }
    }

    /// When a frame last filled it.
    pub(super) fn last_filled(&self) -> Instant {
        self.filled
    }

    /// Every image of it: level 0, the smaller ones, and rung 1's where it has one.
    pub(super) fn images(&self) -> impl Iterator<Item = &GlassImage> {
        let light = self.light_blur.iter().map(|light| &light.image);
        [&self.half, &self.wide_blurs].into_iter().chain(light)
    }
}

/// The page: the image a surface's backdrop is drawn on at the surface's own size, a row of its strips at a
/// time. Nothing reads a row after its shrink. A pass clears and writes only the tiles its row takes, so the
/// rest of the image holds what earlier passes drew until it is zeroed whole, when it goes.
pub(super) struct PageTarget {
    image: GlassImage,
    /// The shrink's.
    sets: ReadSets,
    /// When a frame last filled it.
    filled: Instant,
}

impl PageTarget {
    /// A page of at least `need`, no smaller on either axis than `replaced`, the one it takes the place of.
    ///
    /// # Safety
    /// `maker`'s device is valid.
    pub(super) unsafe fn new(
        maker: Maker<'_>,
        need: Size,
        replaced: Option<Size>,
        now: Instant,
    ) -> Result<PageTarget, RenderError> {
        let plan = ImagePlan {
            size: grown(need, replaced),
            mips: 1,
            drawn: true,
        };
        // SAFETY: the caller's duty; on an error the image is destroyed, and nothing was recorded with it.
        unsafe {
            let mut image = maker.image(plan)?;
            let sets = maker
                .sets(&[[image.mip(0); 3]])
                .inspect_err(|_| image.destroy(&maker.gpu.device))?;
            Ok(PageTarget {
                image,
                sets,
                filled: now,
            })
        }
    }

    pub(super) fn image(&self) -> &GlassImage {
        &self.image
    }

    pub(super) fn size(&self) -> Size {
        self.image.size()
    }

    /// The set that names it.
    pub(super) fn set(&self) -> vk::DescriptorSet {
        self.sets.set(0)
    }

    /// Whether `need` pixels fit on it.
    pub(super) fn holds(&self, need: Size) -> bool {
        holds(self.size(), need)
    }

    /// Notes that a frame at `now` drew on `need` of it: it stays when that is a fair share of it.
    pub(super) fn note_use(&mut self, need: Size, now: Instant) {
        if is_filled(need, self.size()) {
            self.filled = now;
        }
    }

    /// When a frame last filled it.
    pub(super) fn last_filled(&self) -> Instant {
        self.filled
    }
}

/// Images that go together, whatever they were for.
pub(super) enum LetGo {
    Layer(Box<LayerTarget>),
    Light(LightBlur),
    Page(PageTarget),
}

impl LetGo {
    /// Every image of it.
    pub(super) fn images(&self) -> impl Iterator<Item = &GlassImage> {
        let (layer, one) = match self {
            LetGo::Layer(target) => (Some(&**target), None),
            LetGo::Light(light) => (None, Some(&light.image)),
            LetGo::Page(page) => (None, Some(&page.image)),
        };
        layer.into_iter().flat_map(LayerTarget::images).chain(one)
    }

    /// Destroys the images and the sets that name them.
    ///
    /// # Safety
    /// `d` made them, and every submitted command that refers to any has completed.
    pub(super) unsafe fn destroy(self, d: &ash::Device) {
        let light_blur = |mut light: LightBlur| {
            // SAFETY: the caller's duty.
            unsafe {
                light.sets.destroy(d);
                light.image.destroy(d);
            }
        };
        match self {
            LetGo::Layer(mut target) => {
                target.light_blur.take().into_iter().for_each(light_blur);
                // SAFETY: the caller's duty.
                unsafe {
                    target.sets.destroy(d);
                    target.wide_blurs.destroy(d);
                    target.half.destroy(d);
                }
            }
            LetGo::Light(light) => light_blur(light),
            LetGo::Page(mut page) => {
                // SAFETY: the caller's duty.
                unsafe {
                    page.sets.destroy(d);
                    page.image.destroy(d);
                }
            }
        }
    }
}
