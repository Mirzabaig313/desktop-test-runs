//! The pipelines of the glass pass, their layouts, the sampler and the descriptor sets: the glass surface
//! for the colour-only pass and for pass B, each kind's backdrop variant, the shrink and the blur's two
//! passes.
//!
//! **One set layout for everything the pass reads of its own images** ([`set_bindings`]): the image a blur
//! pass samples, or the half-size backdrops for a surface, at binding 0, the sampler at 2, and a surface's
//! light blur and wide ones at 3 and 4. A blur's set names its one image at all three, so no binding is ever
//! without an image. A set lives as long as the images it names ([`ReadSets`]): it is made with them and goes
//! with them, so none is ever written while a frame reads it.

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

/// The stages the push blocks of the blur and of the backdrop variants are declared for: a variant's
/// fragment stage reads the map to the surface too.
pub(super) const BOTH_STAGES: vk::ShaderStageFlags = vk::ShaderStageFlags::from_raw(
    vk::ShaderStageFlags::VERTEX.as_raw() | vk::ShaderStageFlags::FRAGMENT.as_raw(),
);

/// Each kind's backdrop variant but the picture's, in the order of [`BACKDROP`]: its instance layout, and
/// whether it samples an atlas.
pub(super) const BACKDROP_KINDS: [(Kind, &InstanceLayout, bool); BACKDROP.len()] = [
    (Kind::Shadow, &SHADOW_LAYOUT, false),
    (Kind::Quad, &QUAD_LAYOUT, false),
    (Kind::Line, &LINE_LAYOUT, false),
    (Kind::Glyph, &GLYPH_LAYOUT, true),
    (Kind::ColorGlyph, &COLOR_GLYPH_LAYOUT, true),
];

/// The blur shaders draw three vertices from no buffer.
const NO_INSTANCES: InstanceLayout = InstanceLayout {
    stride: 0,
    attrs: &[],
};

/// The bindings an image is named at, for the fragment stage: `glass.wgsl`'s, of which the blur shaders
/// read the first.
const IMAGE_BINDINGS: [u32; 3] = [0, 3, 4];

/// The binding of the sampler.
const SAMPLER_BINDING: u32 = 2;

/// The bindings of the pass's sets, `sampler` in the layout itself.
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

/// The sampler of every read of the pass: linear within a mip level and between two, clamped to the edge,
/// down to the last mip level the wide blurs have. A view of one level has no other to mix in.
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

/// The passes of the frame that a glass surface is drawn in, the set layout of the glyph atlases and of the
/// picture slots, and how those hold their colours.
#[derive(Clone, Copy)]
pub(in crate::vulkan) struct MainPass {
    pub(in crate::vulkan) colour_only: vk::RenderPass,
    /// Null on a device that draws without depth.
    pub(in crate::vulkan) depth: vk::RenderPass,
    pub(in crate::vulkan) atlas_set_layout: vk::DescriptorSetLayout,
    /// The colour form of the picture slots' textures.
    pub(in crate::vulkan) pictures: PictureForm,
}

/// The pipelines of the pass. The handles are null until [`GlassPipelines::new`] makes them.
#[derive(Default)]
pub(super) struct GlassPipelines {
    sampler: vk::Sampler,
    set_layout: vk::DescriptorSetLayout,
    /// The pass's set, and [`BlurParams`] for both stages.
    blur_layout: vk::PipelineLayout,
    /// The pass's set, and the main pass's push block for the vertex stage.
    surface_layout: vk::PipelineLayout,
    /// No set, and the push block for both stages.
    plain_layout: vk::PipelineLayout,
    /// The set of an atlas or a picture slot, and the push block for both stages.
    glyph_layout: vk::PipelineLayout,
    surface: vk::Pipeline,
    /// In pass B; null on a device that draws without depth.
    surface_depth: vk::Pipeline,
    /// In [`BACKDROP_KINDS`]' order.
    backdrop: [vk::Pipeline; BACKDROP.len()],
    picture_backdrop: vk::Pipeline,
    shrink: vk::Pipeline,
    down: vk::Pipeline,
    up: vk::Pipeline,
}

impl GlassPipelines {
    /// Makes the sampler, the layouts and every pipeline. Nothing is left behind on an error.
    ///
    /// # Safety
    /// `d` is valid and made `passes` and what `main` names.
    pub(super) unsafe fn new(
        d: &ash::Device,
        passes: &RenderPasses,
        main: MainPass,
    ) -> Result<GlassPipelines, RenderError> {
        let mut made = GlassPipelines::default();
        // SAFETY: this function's contract; on an error what was made is destroyed and never used.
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
        // SAFETY (whole block): the create infos and the arrays they point to live until each call
        // returns; the device is valid (caller). A handle is stored as soon as it exists.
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
        // A pass of the blur replaces its target's pixels.
        let replaces = state_of(PipelineGroup::OpaqueRuns);
        // SAFETY (whole block): the device, the passes and the layouts are valid (caller). Each shader
        // reads the set and the push block its layout declares, for the stages it declares them for
        // (`every_glass_shader_fits_its_layout`), and takes its instance layout's inputs (the backdrop
        // variants and the depth variant their base's, `tests/shader_layout.rs`). No state has a depth test
        // but pass B's, which its pass has an attachment for.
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

    /// The pipeline of a glass surface, in pass B or in the colour-only pass.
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

    /// The pipeline that draws `kind` into a backdrop, and its layout: glass as its fallback quad. Every kind
    /// has one.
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

    /// The pipeline of the pass that shrinks a page.
    pub(super) fn shrink(&self) -> vk::Pipeline {
        self.shrink
    }

    /// The pipeline of a blur pass.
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
        // SAFETY: the caller's duty; reverse creation order, and null handles are ignored.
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

/// Descriptor sets over images that are made and destroyed with them, in a pool of their own.
#[derive(Default)]
pub(super) struct ReadSets {
    pool: vk::DescriptorPool,
    sets: Vec<vk::DescriptorSet>,
}

impl ReadSets {
    /// A set for each of `reads`, which name the views at bindings 0, 3 and 4. Nothing is left behind on an
    /// error.
    ///
    /// # Safety
    /// `gpu` is valid and made `pipelines` and every view, whose images outlive the sets' last use.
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
        // SAFETY: valid device (caller); the info outlives the call.
        let pool = unsafe { d.create_descriptor_pool(&info, None) }.map_err(vk_err)?;
        let layouts = vec![pipelines.set_layout; reads.len()];
        let allocate = vk::DescriptorSetAllocateInfo::default()
            .descriptor_pool(pool)
            .set_layouts(&layouts);
        // SAFETY: the pool was made for exactly these sets.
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
            // SAFETY: the set was just allocated, so no command buffer uses it; the writes name bindings of
            // its layout with their type, and the infos outlive the call.
            unsafe { d.update_descriptor_sets(&writes, &[]) };
        }
        Ok(ReadSets { pool, sets })
    }

    /// The set of the read of place `at`.
    pub(super) fn set(&self, at: usize) -> vk::DescriptorSet {
        self.sets[at]
    }

    /// # Safety
    /// `d` made the pool, and no submission that reads a set of it is pending.
    pub(super) unsafe fn destroy(&mut self, d: &ash::Device) {
        // SAFETY: the caller's duty; it frees the sets, and a null handle is ignored.
        unsafe { d.destroy_descriptor_pool(self.pool, None) };
        self.pool = vk::DescriptorPool::null();
        self.sets.clear();
    }
}
