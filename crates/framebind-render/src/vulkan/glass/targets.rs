//! The images the glass pass keeps from frame to frame: a target for each layer and one page.
//!
//! A target has a half-size image and one with a mip level for each smaller level. A layer whose
//! surfaces read rung 1 has a second half-size image for it (`glass/levels.rs`). A blur step reads
//! one level and writes another, and the composite's sampler mixes two rungs of the chain in one
//! read.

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

/// The levels of a target, level 0 included.
const LEVELS: u8 = DEEPEST_LEVEL + 1;

/// The composite's set comes after one for each level.
const COMPOSITE_SET: usize = LEVELS as usize;

/// Makes images and their descriptor sets.
#[derive(Clone, Copy)]
pub(super) struct Maker<'a> {
    pub(super) gpu: &'a Gpu,
    pub(super) passes: &'a RenderPasses,
    pub(super) pipelines: &'a GlassPipelines,
    /// How many images can still be made before one fails.
    #[cfg(all(test, target_os = "linux"))]
    pub(super) images_left: &'a std::cell::Cell<Option<u32>>,
}

impl Maker<'_> {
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
        // SAFETY: this function's contract. The passes were made on the same device.
        unsafe { GlassImage::new(self.gpu, self.passes, plan) }
    }

    /// # Safety
    /// The device is valid and made the views.
    unsafe fn sets(&self, reads: &[[vk::ImageView; 3]]) -> Result<ReadSets, RenderError> {
        // SAFETY: this function's contract. The pipelines were made on the same device.
        unsafe { ReadSets::new(self.gpu, self.pipelines, reads) }
    }
}

/// Rung 1 of a layer, the size of its level 0. It is made when a surface reads it.
pub(super) struct LightBlur {
    image: GlassImage,
    /// The composite's set with this image.
    sets: ReadSets,
    /// When a frame last needed it.
    needed: Instant,
}

pub(super) struct LayerTarget {
    half: GlassImage,
    /// Mip level `n` is level `n + 1`.
    wide_blurs: GlassImage,
    /// One for each level, then the composite's. That one names level 0 in place of the light blur,
    /// which no surface reads without one.
    sets: ReadSets,
    light_blur: Option<LightBlur>,
    /// When a frame last used a fair share of it.
    filled: Instant,
}

impl LayerTarget {
    /// Makes a target for `need` half-size texels, at least as large as `replaced`. Its images are
    /// undefined.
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
        // SAFETY: this function's contract. Nothing was recorded with what an error destroys.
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

    /// A frame at `now` reads rung 1. Makes its image when there is none.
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
        // SAFETY: this function's contract. Nothing was recorded with what an error destroys.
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

    /// Takes the light blur out when it is `idle`.
    pub(super) fn take_light_blur(&mut self, idle: impl Fn(Instant) -> bool) -> Option<LightBlur> {
        self.light_blur.take_if(|light| idle(light.needed))
    }

    pub(super) fn has_light_blur(&self) -> bool {
        self.light_blur.is_some()
    }

    /// The size of level 0.
    pub(super) fn size(&self) -> Size {
        self.half.size()
    }

    pub(super) fn level_size(&self, level: u8) -> Size {
        level_size(self.size(), level)
    }

    pub(super) fn framebuffer(&self, level: u8) -> vk::Framebuffer {
        match level.checked_sub(1) {
            None => self.half.framebuffer(0),
            Some(mip) => self.wide_blurs.framebuffer(u32::from(mip)),
        }
    }

    /// The framebuffer that rung `rung` is written into: the light blur for rung 1, a level for the
    /// wider ones. `None` for rung 0, which no pass writes.
    pub(super) fn rung_framebuffer(&self, rung: u8) -> Option<vk::Framebuffer> {
        match rung {
            0 => None,
            1 => Some(self.light_blur.as_ref()?.image.framebuffer(0)),
            _ => Some(self.framebuffer(rung_level(rung))),
        }
    }

    pub(super) fn level_set(&self, level: u8) -> vk::DescriptorSet {
        self.sets.set(usize::from(level))
    }

    pub(super) fn composite_set(&self) -> vk::DescriptorSet {
        match &self.light_blur {
            Some(light) => light.sets.set(0),
            None => self.sets.set(COMPOSITE_SET),
        }
    }

    /// Whether `need` half-size texels fit.
    pub(super) fn holds(&self, need: Size) -> bool {
        holds(self.size(), need)
    }

    /// Counts as a use when `need` is a fair share of the image, so an image that is too large goes
    /// in the end.
    pub(super) fn note_use(&mut self, need: Size, now: Instant) {
        if is_filled(need, self.size()) {
            self.filled = now;
        }
    }

    /// When a frame last used a fair share of it.
    pub(super) fn last_filled(&self) -> Instant {
        self.filled
    }

    pub(super) fn images(&self) -> impl Iterator<Item = &GlassImage> {
        let light = self.light_blur.iter().map(|light| &light.image);
        [&self.half, &self.wide_blurs].into_iter().chain(light)
    }
}

/// The image that backdrops are drawn on at full size, a row of strips at a time. Its other tiles
/// keep what earlier passes drew until the page is zeroed.
pub(super) struct PageTarget {
    image: GlassImage,
    sets: ReadSets,
    /// When a frame last used a fair share of it.
    filled: Instant,
}

impl PageTarget {
    /// Makes a page for `need` pixels, at least as large as `replaced`.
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
        // SAFETY: this function's contract. Nothing was recorded with what an error destroys.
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

    pub(super) fn set(&self) -> vk::DescriptorSet {
        self.sets.set(0)
    }

    pub(super) fn holds(&self, need: Size) -> bool {
        holds(self.size(), need)
    }

    /// Counts as a use when `need` is a fair share of the page.
    pub(super) fn note_use(&mut self, need: Size, now: Instant) {
        if is_filled(need, self.size()) {
            self.filled = now;
        }
    }

    /// When a frame last used a fair share of it.
    pub(super) fn last_filled(&self) -> Instant {
        self.filled
    }
}

/// Images that are freed together.
pub(super) enum LetGo {
    Layer(Box<LayerTarget>),
    Light(LightBlur),
    Page(PageTarget),
}

impl LetGo {
    pub(super) fn images(&self) -> impl Iterator<Item = &GlassImage> {
        let (layer, one) = match self {
            LetGo::Layer(target) => (Some(&**target), None),
            LetGo::Light(light) => (None, Some(&light.image)),
            LetGo::Page(page) => (None, Some(&page.image)),
        };
        layer.into_iter().flat_map(LayerTarget::images).chain(one)
    }

    /// # Safety
    /// `d` made the images, and every command that uses one has completed.
    pub(super) unsafe fn destroy(self, d: &ash::Device) {
        let light_blur = |mut light: LightBlur| {
            // SAFETY: this function's contract.
            unsafe {
                light.sets.destroy(d);
                light.image.destroy(d);
            }
        };
        match self {
            LetGo::Layer(mut target) => {
                target.light_blur.take().into_iter().for_each(light_blur);
                // SAFETY: this function's contract.
                unsafe {
                    target.sets.destroy(d);
                    target.wide_blurs.destroy(d);
                    target.half.destroy(d);
                }
            }
            LetGo::Light(light) => light_blur(light),
            LetGo::Page(mut page) => {
                // SAFETY: this function's contract.
                unsafe {
                    page.sets.destroy(d);
                    page.image.destroy(d);
                }
            }
        }
    }
}
