//! The pipelines, layouts and descriptor sets of the glass pass.
//!
//! All reads of the pass's own images use one set layout ([`set_bindings`]). A blur step reads one
//! image, so its set names that image at every image binding. A set is made and destroyed with its
//! images ([`ReadSets`]), so none is written while a frame reads it.

use ash::vk;

use super::super::device::Gpu;
use super::super::pipelines::{PipelineGroup, create_pipeline, state_of};
use super::super::vk_err;
use super::image::REST_LAYOUT;
use super::passes::RenderPasses;
use crate::backend::RenderError;
use crate::draw_plan::glass::BlurParams;
use crate::glass::{DEEPEST_LEVEL, Pass};
use crate::pipelines::{
    COLOR_GLYPH_LAYOUT, GLASS_LAYOUT, GLYPH_LAYOUT, InstanceLayout, LINE_LAYOUT, PICTURE_LAYOUT,
    PUSH_CONSTANT_BYTES, QUAD_LAYOUT, SHADOW_LAYOUT,
};
use crate::scene::Kind;
use crate::shaders::glass::{
    BACKDROP, BLUR_DOWN, BLUR_SHRINK, BLUR_UP, GLASS, GLASS_DEPTH, picture_backdrop,
};
use crate::shaders::{PictureForm, ShaderModuleWords};

/// The fragment stage of a backdrop variant reads the push block too.
pub(super) const BOTH_STAGES: vk::ShaderStageFlags = vk::ShaderStageFlags::from_raw(
    vk::ShaderStageFlags::VERTEX.as_raw() | vk::ShaderStageFlags::FRAGMENT.as_raw(),
);

/// Each kind in the order of [`BACKDROP`], with its instance layout and whether it samples an
/// atlas. Pictures are not among them.
pub(super) const BACKDROP_KINDS: [(Kind, &InstanceLayout, bool); BACKDROP.len()] = [
    (Kind::Shadow, &SHADOW_LAYOUT, false),
    (Kind::Quad, &QUAD_LAYOUT, false),
    (Kind::Line, &LINE_LAYOUT, false),
    (Kind::Glyph, &GLYPH_LAYOUT, true),
    (Kind::ColorGlyph, &COLOR_GLYPH_LAYOUT, true),
];

/// The blur shaders make their three vertices without a buffer.
const NO_INSTANCES: InstanceLayout = InstanceLayout {
    stride: 0,
    attrs: &[],
};

/// The image bindings of `glass.wgsl`. The blur shaders read the first.
const IMAGE_BINDINGS: [u32; 3] = [0, 3, 4];

const SAMPLER_BINDING: u32 = 2;

/// `sampler` is part of the layout.
pub(super) fn set_bindings(sampler: &[vk::Sampler; 1]) -> [vk::DescriptorSetLayoutBinding<'_>; 4] {
    let image = |binding| {
        vk::DescriptorSetLayoutBinding::default()
            .binding(binding)
            .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
            .descriptor_count(1)
            .stage_flags(vk::ShaderStageFlags::FRAGMENT)
    };
    let [first, light, wide] = IMAGE_BINDINGS.map(image);
    let sampler = vk::DescriptorSetLayoutBinding::default()
        .binding(SAMPLER_BINDING)
        .descriptor_type(vk::DescriptorType::SAMPLER)
        .stage_flags(vk::ShaderStageFlags::FRAGMENT)
        .immutable_samplers(sampler);
    [first, sampler, light, wide]
}

/// Linear, also between mip levels, up to the last level of the wide blurs.
pub(super) fn sampler_info() -> vk::SamplerCreateInfo<'static> {
    vk::SamplerCreateInfo::default()
        .mag_filter(vk::Filter::LINEAR)
        .min_filter(vk::Filter::LINEAR)
        .mipmap_mode(vk::SamplerMipmapMode::LINEAR)
        .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
        .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
        .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE)
        .min_lod(0.0)
        .max_lod(f32::from(DEEPEST_LEVEL - 1))
}

/// What the glass pass needs to know of the main pass.
#[derive(Clone, Copy)]
pub(in crate::vulkan) struct MainPass {
    pub(in crate::vulkan) colour_only: vk::RenderPass,
    /// Null without depth.
    pub(in crate::vulkan) depth: vk::RenderPass,
    pub(in crate::vulkan) atlas_set_layout: vk::DescriptorSetLayout,
    pub(in crate::vulkan) pictures: PictureForm,
}

/// The pipelines and layouts of the pass, null until made.
#[derive(Default)]
pub(super) struct GlassPipelines {
    sampler: vk::Sampler,
    set_layout: vk::DescriptorSetLayout,
    /// The pass's set, and [`BlurParams`] for both stages.
    blur_layout: vk::PipelineLayout,
    /// The pass's set, and the push block for the vertex stage.
    surface_layout: vk::PipelineLayout,
    /// No set, and the push block for both stages.
    plain_layout: vk::PipelineLayout,
    /// The set of an atlas or a picture, and the push block for both stages.
    glyph_layout: vk::PipelineLayout,
    surface: vk::Pipeline,
    /// For pass B. Null without depth.
    surface_depth: vk::Pipeline,
    /// In the order of [`BACKDROP_KINDS`].
    backdrop: [vk::Pipeline; BACKDROP.len()],
    picture_backdrop: vk::Pipeline,
    shrink: vk::Pipeline,
    down: vk::Pipeline,
    up: vk::Pipeline,
}

impl GlassPipelines {
    /// # Safety
    /// `d` is valid and made `passes` and what `main` names.
    pub(super) unsafe fn new(
        d: &ash::Device,
        passes: &RenderPasses,
        main: MainPass,
    ) -> Result<GlassPipelines, RenderError> {
        let mut made = GlassPipelines::default();
        // SAFETY: this function's contract.
        let filled = unsafe {
            made.create_layouts(d, main.atlas_set_layout)
                .and_then(|()| made.create_pipelines(d, passes, main))
        };
        match filled {
            Ok(()) => Ok(made),
            Err(e) => {
                // SAFETY: nothing was recorded with them.
                unsafe { made.destroy(d) };
                Err(e)
            }
        }
    }

    /// # Safety
    /// As [`GlassPipelines::new`], with no handle in `self`.
    unsafe fn create_layouts(
        &mut self,
        d: &ash::Device,
        atlas_sets: vk::DescriptorSetLayout,
    ) -> Result<(), RenderError> {
        // SAFETY: valid device (caller). The create infos and their arrays outlive each call.
        unsafe {
            self.sampler = d.create_sampler(&sampler_info(), None).map_err(vk_err)?;
            let samplers = [self.sampler];
            let bindings = set_bindings(&samplers);
            let info = vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings);
            self.set_layout = d
                .create_descriptor_set_layout(&info, None)
                .map_err(vk_err)?;
            let own = [self.set_layout];
            let atlas = [atlas_sets];
            let layout = |sets: &[vk::DescriptorSetLayout], stages, size| {
                let push = [vk::PushConstantRange {
                    stage_flags: stages,
                    offset: 0,
                    size,
                }];
                let info = vk::PipelineLayoutCreateInfo::default()
                    .set_layouts(sets)
                    .push_constant_ranges(&push);
                d.create_pipeline_layout(&info, None).map_err(vk_err)
            };
            let params = size_of::<BlurParams>() as u32;
            self.blur_layout = layout(&own, BOTH_STAGES, params)?;
            let vertex = vk::ShaderStageFlags::VERTEX;
            self.surface_layout = layout(&own, vertex, PUSH_CONSTANT_BYTES)?;
            self.plain_layout = layout(&[], BOTH_STAGES, PUSH_CONSTANT_BYTES)?;
            self.glyph_layout = layout(&atlas, BOTH_STAGES, PUSH_CONSTANT_BYTES)?;
        }
        Ok(())
    }

    /// # Safety
    /// As [`GlassPipelines::new`], with the layouts made.
    unsafe fn create_pipelines(
        &mut self,
        d: &ash::Device,
        passes: &RenderPasses,
        main: MainPass,
    ) -> Result<(), RenderError> {
        let blended = state_of(PipelineGroup::Position);
        // A blur step replaces the pixels it writes.
        let replaces = state_of(PipelineGroup::OpaqueRuns);
        // SAFETY: the device, the passes and the layouts are valid (caller). Tests check that each
        // shader fits its layout and its instance inputs. Only pass B's state has a depth test, and
        // only its render pass has a depth attachment.
        unsafe {
            let blur = |words: ShaderModuleWords| {
                let (pass, layout) = (passes.level(), self.blur_layout);
                create_pipeline(d, pass, layout, words, &NO_INSTANCES, replaces)
            };
            self.shrink = blur(BLUR_SHRINK)?;
            self.down = blur(BLUR_DOWN)?;
            self.up = blur(BLUR_UP)?;
            for (i, (_, instances, sampled)) in BACKDROP_KINDS.into_iter().enumerate() {
                let layout = if sampled {
                    self.glyph_layout
                } else {
                    self.plain_layout
                };
                self.backdrop[i] =
                    create_pipeline(d, passes.page(), layout, BACKDROP[i], instances, blended)?;
            }
            self.picture_backdrop = create_pipeline(
                d,
                passes.page(),
                self.glyph_layout,
                picture_backdrop(main.pictures),
                &PICTURE_LAYOUT,
                blended,
            )?;
            let surface = |pass, words, state| {
                create_pipeline(d, pass, self.surface_layout, words, &GLASS_LAYOUT, state)
            };
            self.surface = surface(main.colour_only, GLASS, blended)?;
            if main.depth != vk::RenderPass::null() {
                let pass_b = state_of(PipelineGroup::PassB);
                self.surface_depth = surface(main.depth, GLASS_DEPTH, pass_b)?;
            }
        }
        Ok(())
    }

    pub(super) fn surface(&self, pass_b: bool) -> vk::Pipeline {
        if pass_b {
            self.surface_depth
        } else {
            self.surface
        }
    }

    pub(super) fn surface_layout(&self) -> vk::PipelineLayout {
        self.surface_layout
    }

    /// The pipeline that draws `kind` into a backdrop, and its layout. Glass under glass is drawn
    /// as its fallback quad.
    pub(super) fn backdrop(&self, kind: Kind) -> Option<(vk::Pipeline, vk::PipelineLayout)> {
        let kind = match kind {
            Kind::Picture => return Some((self.picture_backdrop, self.glyph_layout)),
            Kind::Glass => Kind::Quad,
            kind => kind,
        };
        let at = BACKDROP_KINDS.iter().position(|&(k, ..)| k == kind)?;
        let layout = if BACKDROP_KINDS[at].2 {
            self.glyph_layout
        } else {
            self.plain_layout
        };
        Some((self.backdrop[at], layout))
    }

    pub(super) fn shrink(&self) -> vk::Pipeline {
        self.shrink
    }

    pub(super) fn blur(&self, pass: Pass) -> vk::Pipeline {
        match pass {
            Pass::Down => self.down,
            Pass::Up => self.up,
        }
    }

    pub(super) fn blur_layout(&self) -> vk::PipelineLayout {
        self.blur_layout
    }

    /// # Safety
    /// `d` made the objects, and no submission that uses one is pending.
    pub(super) unsafe fn destroy(&mut self, d: &ash::Device) {
        let old = std::mem::take(self);
        // SAFETY: this function's contract. Null handles are ignored.
        unsafe {
            let single = [
                old.surface,
                old.surface_depth,
                old.shrink,
                old.down,
                old.up,
                old.picture_backdrop,
            ];
            for pipeline in single.into_iter().chain(old.backdrop) {
                d.destroy_pipeline(pipeline, None);
            }
            for layout in [
                old.blur_layout,
                old.surface_layout,
                old.plain_layout,
                old.glyph_layout,
            ] {
                d.destroy_pipeline_layout(layout, None);
            }
            d.destroy_descriptor_set_layout(old.set_layout, None);
            d.destroy_sampler(old.sampler, None);
        }
    }
}

/// The descriptor sets of some images, in a pool of their own.
#[derive(Default)]
pub(super) struct ReadSets {
    pool: vk::DescriptorPool,
    sets: Vec<vk::DescriptorSet>,
}

impl ReadSets {
    /// Makes a set for each of `reads`, the views at the three image bindings.
    ///
    /// # Safety
    /// `gpu` is valid and made `pipelines` and the views, whose images outlive the sets' last use.
    pub(super) unsafe fn new(
        gpu: &Gpu,
        pipelines: &GlassPipelines,
        reads: &[[vk::ImageView; 3]],
    ) -> Result<ReadSets, RenderError> {
        let d = &gpu.device;
        let count = reads.len() as u32;
        let sizes = [
            vk::DescriptorPoolSize {
                ty: vk::DescriptorType::SAMPLED_IMAGE,
                descriptor_count: count * IMAGE_BINDINGS.len() as u32,
            },
            vk::DescriptorPoolSize {
                ty: vk::DescriptorType::SAMPLER,
                descriptor_count: count,
            },
        ];
        let info = vk::DescriptorPoolCreateInfo::default()
            .max_sets(count)
            .pool_sizes(&sizes);
        // SAFETY: valid device (caller).
        let pool = unsafe { d.create_descriptor_pool(&info, None) }.map_err(vk_err)?;
        let layouts = vec![pipelines.set_layout; reads.len()];
        let allocate = vk::DescriptorSetAllocateInfo::default()
            .descriptor_pool(pool)
            .set_layouts(&layouts);
        // SAFETY: the pool has room for exactly these sets.
        let sets = match unsafe { d.allocate_descriptor_sets(&allocate) } {
            Ok(sets) => sets,
            Err(e) => {
                // SAFETY: nothing uses the pool.
                unsafe { d.destroy_descriptor_pool(pool, None) };
                return Err(vk_err(e));
            }
        };
        for (&set, views) in sets.iter().zip(reads) {
            let images = views.map(|view| {
                [vk::DescriptorImageInfo {
                    sampler: vk::Sampler::null(),
                    image_view: view,
                    image_layout: REST_LAYOUT,
                }]
            });
            let writes = [0, 1, 2].map(|i: usize| {
                vk::WriteDescriptorSet::default()
                    .dst_set(set)
                    .dst_binding(IMAGE_BINDINGS[i])
                    .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                    .image_info(&images[i])
            });
            // SAFETY: no command buffer uses the new set, and the writes name bindings of its
            // layout.
            unsafe { d.update_descriptor_sets(&writes, &[]) };
        }
        Ok(ReadSets { pool, sets })
    }

    /// The set of `reads[at]`.
    pub(super) fn set(&self, at: usize) -> vk::DescriptorSet {
        self.sets[at]
    }

    /// # Safety
    /// `d` made the pool, and no submission that uses a set of it is pending.
    pub(super) unsafe fn destroy(&mut self, d: &ash::Device) {
        // SAFETY: this function's contract. Null handles are ignored.
        unsafe { d.destroy_descriptor_pool(self.pool, None) };
        self.pool = vk::DescriptorPool::null();
        self.sets.clear();
    }
}
