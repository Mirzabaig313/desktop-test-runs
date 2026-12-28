//! The render pass, the pipelines and the atlas descriptor sets. `shaders/mod.rs` describes what
//! the shaders expect.

use ash::vk;

mod groups;
mod pass_b;

#[cfg(any(test, feature = "glass"))]
pub(super) use self::groups::state_of;
pub(super) use self::groups::{FixedState, PipelineGroup, depth_groups_wanted, opaque_make};
use self::groups::{fixed_state_parts, group_plan};
use self::pass_b::{
    DEPTH_GROUP_PLANS, DepthGroupPipelines, DepthGroupPlan, PASS_B_CLAMPED_LINE,
    PASS_B_CLIP_TESTED_LINE, PASS_B_VARIANTS,
};
use super::depth::create_depth_pass;
use super::pictures::{PicturePipelines, PictureVariant};
use super::vk_err;
use crate::backend::{Atlas, RenderError};
use crate::draw_plan::PipelineRef;
use crate::lines::LineRoute;
use crate::pipelines::{
    COLOR_GLYPH_LAYOUT, GLYPH_LAYOUT, InstanceLayout, LINE_LAYOUT, OPAQUE_LAYOUT,
    PUSH_CONSTANT_BYTES, PipelineSet, QUAD_LAYOUT, RenderPassUse, SHADOW_LAYOUT,
};
use crate::scene::Kind;
use crate::shaders::PictureForm;
use crate::shaders::{
    COLOR_GLYPH, COLOR_GLYPH_CLAMPED, COLOR_GLYPH_POSITION, GLYPH, GLYPH_CLAMPED, GLYPH_POSITION,
    LINE, LINE_CLAMPED, OPAQUE, QUAD, QUAD_CLAMPED, QUAD_POSITION, SHADOW, SHADOW_CLAMPED,
    SHADOW_POSITION, ShaderModuleWords,
};
use crate::vertex_format::VertexFormat;

fn push_constant_range() -> vk::PushConstantRange {
    vk::PushConstantRange {
        stage_flags: vk::ShaderStageFlags::VERTEX,
        offset: 0,
        size: PUSH_CONSTANT_BYTES,
    }
}

/// One pipeline of a variant set. One that samples an atlas uses the glyph pipeline layout.
pub(crate) struct SetVariant {
    pub kind: Kind,
    pub words: ShaderModuleWords,
    pub layout: &'static InstanceLayout,
    pub samples_atlas: bool,
}

/// `line.wgsl` has no variant, since it computes from the position anyway.
pub(crate) const POSITION_VARIANTS: [SetVariant; 4] = [
    SetVariant {
        kind: Kind::Shadow,
        words: SHADOW_POSITION,
        layout: &SHADOW_LAYOUT,
        samples_atlas: false,
    },
    SetVariant {
        kind: Kind::Quad,
        words: QUAD_POSITION,
        layout: &QUAD_LAYOUT,
        samples_atlas: false,
    },
    SetVariant {
        kind: Kind::Glyph,
        words: GLYPH_POSITION,
        layout: &GLYPH_LAYOUT,
        samples_atlas: true,
    },
    SetVariant {
        kind: Kind::ColorGlyph,
        words: COLOR_GLYPH_POSITION,
        layout: &COLOR_GLYPH_LAYOUT,
        samples_atlas: true,
    },
];

/// The order of [`POSITION_VARIANTS`], then the line without a clip test, for lines that lie inside
/// their clip.
pub(crate) const CLAMPED_VARIANTS: [SetVariant; 5] = [
    SetVariant {
        kind: Kind::Shadow,
        words: SHADOW_CLAMPED,
        layout: &SHADOW_LAYOUT,
        samples_atlas: false,
    },
    SetVariant {
        kind: Kind::Quad,
        words: QUAD_CLAMPED,
        layout: &QUAD_LAYOUT,
        samples_atlas: false,
    },
    SetVariant {
        kind: Kind::Glyph,
        words: GLYPH_CLAMPED,
        layout: &GLYPH_LAYOUT,
        samples_atlas: true,
    },
    SetVariant {
        kind: Kind::ColorGlyph,
        words: COLOR_GLYPH_CLAMPED,
        layout: &COLOR_GLYPH_LAYOUT,
        samples_atlas: true,
    },
    SetVariant {
        kind: Kind::Line,
        words: LINE_CLAMPED,
        layout: &LINE_LAYOUT,
        samples_atlas: false,
    },
];

pub(crate) struct Pipelines {
    pub render_pass: vk::RenderPass,
    set_layout: vk::DescriptorSetLayout,
    /// Shadow, quad and line: no descriptor set.
    pub plain_layout: vk::PipelineLayout,
    /// Glyphs and pictures: one set with a texture and two samplers.
    pub glyph_layout: vk::PipelineLayout,
    pub shadow: vk::Pipeline,
    pub quad: vk::Pipeline,
    pub line: vk::Pipeline,
    pub glyph: vk::Pipeline,
    pub color_glyph: vk::Pipeline,
    /// As [`POSITION_VARIANTS`]. Null until [`Self::create_position_set`].
    position: [vk::Pipeline; POSITION_VARIANTS.len()],
    /// As [`CLAMPED_VARIANTS`]. Null until [`Self::create_clamped_set`].
    clamped: [vk::Pipeline; CLAMPED_VARIANTS.len()],
    /// Null until [`Self::create_opaque_runs`].
    opaque_runs: vk::Pipeline,
    /// Null until [`Self::create_depth_groups`].
    depth_pass: vk::RenderPass,
    /// Pass A's pipeline. Null until [`Self::create_depth_groups`].
    opaque_depth: vk::Pipeline,
    /// As [`PASS_B_VARIANTS`]. Null until [`Self::create_depth_groups`].
    pass_b: [vk::Pipeline; PASS_B_VARIANTS.len()],
    /// Each made with its set or with pass B.
    pictures: PicturePipelines,
    sampler: vk::Sampler,
    /// For glyphs drawn scaled.
    linear_sampler: vk::Sampler,
    pool: vk::DescriptorPool,
    /// See [`Self::bind_atlas`].
    pub atlas_set: vk::DescriptorSet,
    pub color_atlas_set: vk::DescriptorSet,
}

impl Pipelines {
    /// Owns nothing. Destroying it does nothing.
    pub fn null() -> Self {
        Self {
            render_pass: vk::RenderPass::null(),
            set_layout: vk::DescriptorSetLayout::null(),
            plain_layout: vk::PipelineLayout::null(),
            glyph_layout: vk::PipelineLayout::null(),
            shadow: vk::Pipeline::null(),
            quad: vk::Pipeline::null(),
            line: vk::Pipeline::null(),
            glyph: vk::Pipeline::null(),
            color_glyph: vk::Pipeline::null(),
            position: [vk::Pipeline::null(); POSITION_VARIANTS.len()],
            clamped: [vk::Pipeline::null(); CLAMPED_VARIANTS.len()],
            opaque_runs: vk::Pipeline::null(),
            depth_pass: vk::RenderPass::null(),
            opaque_depth: vk::Pipeline::null(),
            pass_b: [vk::Pipeline::null(); PASS_B_VARIANTS.len()],
            pictures: PicturePipelines::null(PictureForm::Unorm),
            sampler: vk::Sampler::null(),
            linear_sampler: vk::Sampler::null(),
            pool: vk::DescriptorPool::null(),
            atlas_set: vk::DescriptorSet::null(),
            color_atlas_set: vk::DescriptorSet::null(),
        }
    }

    /// Makes the render pass, the interpolated pipelines and the atlas sets. The other pipelines
    /// come later. Pictures are drawn in `form`.
    ///
    /// # Safety
    /// `device` must be valid.
    pub unsafe fn new(
        device: &ash::Device,
        format: vk::Format,
        form: PictureForm,
    ) -> Result<Self, RenderError> {
        let mut p = Self::null();
        p.pictures = PicturePipelines::null(form);
        // SAFETY: valid device (caller). `p` is destroyed on an error, and null handles are
        // ignored.
        match unsafe { p.fill(device, format) } {
            Ok(()) => Ok(p),
            Err(e) => {
                // SAFETY: nothing was submitted that uses these objects.
                unsafe { p.destroy(device) };
                Err(e)
            }
        }
    }

    /// # Safety
    /// `device` must be valid.
    unsafe fn fill(&mut self, d: &ash::Device, format: vk::Format) -> Result<(), RenderError> {
        // SAFETY: valid device (caller).
        unsafe {
            self.render_pass = create_render_pass(d, format)?;
            self.create_layouts(d)?;
            self.create_pipelines(d)?;
            self.create_descriptor_sets(d)?;
        }
        Ok(())
    }

    /// # Safety
    /// `device` must be valid.
    unsafe fn create_layouts(&mut self, d: &ash::Device) -> Result<(), RenderError> {
        // SAFETY: valid device (caller). The create infos and their arrays outlive each call.
        unsafe {
            let bindings = atlas_set_bindings();
            let set_info = vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings);
            self.set_layout = d
                .create_descriptor_set_layout(&set_info, None)
                .map_err(vk_err)?;

            let push = [push_constant_range()];
            let plain = vk::PipelineLayoutCreateInfo::default().push_constant_ranges(&push);
            self.plain_layout = d.create_pipeline_layout(&plain, None).map_err(vk_err)?;
            let set_layouts = [self.set_layout];
            let glyph = plain.set_layouts(&set_layouts);
            self.glyph_layout = d.create_pipeline_layout(&glyph, None).map_err(vk_err)?;
        }
        Ok(())
    }

    /// # Safety
    /// `device` must be valid.
    unsafe fn create_pipelines(&mut self, d: &ash::Device) -> Result<(), RenderError> {
        let state = group_plan(PipelineGroup::Interpolated).state;
        // SAFETY: valid device (caller). The state has no depth test, and the render pass no depth
        // attachment.
        unsafe {
            self.shadow = create_pipeline(
                d,
                self.render_pass,
                self.plain_layout,
                SHADOW,
                &SHADOW_LAYOUT,
                state,
            )?;
            self.quad = create_pipeline(
                d,
                self.render_pass,
                self.plain_layout,
                QUAD,
                &QUAD_LAYOUT,
                state,
            )?;
            self.line = create_pipeline(
                d,
                self.render_pass,
                self.plain_layout,
                LINE,
                &LINE_LAYOUT,
                state,
            )?;
            self.glyph = create_pipeline(
                d,
                self.render_pass,
                self.glyph_layout,
                GLYPH,
                &GLYPH_LAYOUT,
                state,
            )?;
            self.color_glyph = create_pipeline(
                d,
                self.render_pass,
                self.glyph_layout,
                COLOR_GLYPH,
                &COLOR_GLYPH_LAYOUT,
                state,
            )?;
            self.make_picture(d, self.render_pass, PictureVariant::Interpolated, state)?;
        }
        Ok(())
    }

    /// Makes the picture pipeline `variant`, unless it exists.
    ///
    /// # Safety
    /// `d` made the render pass and the layouts, and `state` has a depth test only when
    /// `render_pass` has a depth attachment.
    unsafe fn make_picture(
        &mut self,
        d: &ash::Device,
        render_pass: vk::RenderPass,
        variant: PictureVariant,
        state: FixedState,
    ) -> Result<(), RenderError> {
        if self.pictures.get(variant) != vk::Pipeline::null() {
            return Ok(());
        }
        let words = self.pictures.words(variant);
        let layout = PicturePipelines::layout(variant);
        // SAFETY: this function's contract. The picture shaders read the atlas set and the push
        // block, and take the instance layout of their variant (`tests/shader_layout.rs`), so the
        // glyph layout fits.
        let pipeline =
            unsafe { create_pipeline(d, render_pass, self.glyph_layout, words, layout, state) }?;
        self.pictures.put(variant, pipeline);
        Ok(())
    }

    /// The pipeline that draws `kind` from `set`, null when it was not made. The backend chooses a
    /// set only after it was made. The line of the clamped set has no clip test, so draw lines with
    /// [`Self::line_pipeline`].
    pub fn pipeline(&self, set: PipelineSet, kind: Kind) -> vk::Pipeline {
        let variant = |variants: &[SetVariant], slots: &[vk::Pipeline]| {
            variants
                .iter()
                .position(|v| v.kind == kind)
                .map(|i| slots[i])
        };
        let chosen = match set {
            PipelineSet::Interpolated => None,
            PipelineSet::Position => variant(&POSITION_VARIANTS, &self.position),
            PipelineSet::Clamped => variant(&CLAMPED_VARIANTS, &self.clamped),
        };
        if let Some(pipeline) = chosen {
            return pipeline;
        }
        match kind {
            Kind::Shadow => self.shadow,
            // The draw plan draws a fallback with the quad's pipeline and glass with that of the
            // glass pass.
            Kind::Glass => vk::Pipeline::null(),
            Kind::Quad => self.quad,
            Kind::Picture => self.picture_pipeline(set),
            Kind::Line => self.line,
            Kind::Glyph => self.glyph,
            Kind::ColorGlyph => self.color_glyph,
        }
    }

    fn picture_pipeline(&self, set: PipelineSet) -> vk::Pipeline {
        self.pictures.for_set(set)
    }

    /// The pipeline for lines of `route` in `pass`, null when it was not made.
    pub fn line_pipeline(&self, route: LineRoute, pass: RenderPassUse) -> vk::Pipeline {
        match (pass, route) {
            (RenderPassUse::ColourOnly, LineRoute::WithClipTest) => self.line,
            (RenderPassUse::ColourOnly, LineRoute::WithoutClipTest) => {
                self.pipeline(PipelineSet::Clamped, Kind::Line)
            }
            (RenderPassUse::ColourDepth, LineRoute::WithClipTest) => {
                self.pass_b[PASS_B_CLIP_TESTED_LINE]
            }
            (RenderPassUse::ColourDepth, LineRoute::WithoutClipTest) => {
                self.pass_b[PASS_B_CLAMPED_LINE]
            }
        }
    }

    /// The pipeline that `pipeline` names, null when it was not made. The backend plans only with
    /// pipelines that exist.
    pub(super) fn pipeline_for(&self, pipeline: PipelineRef) -> vk::Pipeline {
        match pipeline {
            PipelineRef::Kind(set, kind) => self.pipeline(set, kind),
            PipelineRef::Line(route, pass) => self.line_pipeline(route, pass),
            // The glass pass has its own (`GlassPass::surface_draw`).
            PipelineRef::Glass { .. } | PipelineRef::GlassPassB { .. } => vk::Pipeline::null(),
            PipelineRef::PassB(Kind::Picture) => self.pictures.get(PictureVariant::Depth),
            PipelineRef::PassB(kind) => PASS_B_VARIANTS
                .iter()
                .position(|variant| variant.kind == kind)
                .map_or(vk::Pipeline::null(), |slot| self.pass_b[slot]),
            PipelineRef::Opaque(RenderPassUse::ColourOnly) => self.opaque_runs,
            PipelineRef::Opaque(RenderPassUse::ColourDepth) => self.opaque_depth,
        }
    }

    pub fn has_clamped_set(&self) -> bool {
        self.clamped.iter().all(|p| *p != vk::Pipeline::null())
            && self.pictures.get(PictureVariant::Clamped) != vk::Pipeline::null()
    }

    /// Makes the pipelines of [`PipelineSet::Position`], unless they exist. After an error,
    /// `destroy` frees those that were made.
    ///
    /// # Safety
    /// `d` made the render pass and the layouts.
    pub unsafe fn create_position_set(&mut self, d: &ash::Device) -> Result<(), RenderError> {
        let state = group_plan(PipelineGroup::Position).state;
        // SAFETY: this function's contract. `position` is parallel to `POSITION_VARIANTS`.
        unsafe {
            create_variants(
                d,
                (self.render_pass, self.plain_layout, self.glyph_layout),
                state,
                &POSITION_VARIANTS,
                &mut self.position,
            )?;
            self.make_picture(d, self.render_pass, PictureVariant::Position, state)
        }
    }

    /// Makes the pipelines of [`PipelineSet::Clamped`], as [`Self::create_position_set`] does.
    ///
    /// # Safety
    /// As [`Self::create_position_set`].
    pub unsafe fn create_clamped_set(&mut self, d: &ash::Device) -> Result<(), RenderError> {
        let state = group_plan(PipelineGroup::Clamped).state;
        // SAFETY: this function's contract. `clamped` is parallel to `CLAMPED_VARIANTS`.
        unsafe {
            create_variants(
                d,
                (self.render_pass, self.plain_layout, self.glyph_layout),
                state,
                &CLAMPED_VARIANTS,
                &mut self.clamped,
            )?;
            self.make_picture(d, self.render_pass, PictureVariant::Clamped, state)
        }
    }

    /// Makes the flat pipeline that draws opaque interiors in the colour-only pass, unless it
    /// exists.
    ///
    /// # Safety
    /// As [`Self::create_position_set`].
    pub(super) unsafe fn create_opaque_runs(&mut self, d: &ash::Device) -> Result<(), RenderError> {
        if self.opaque_runs != vk::Pipeline::null() {
            return Ok(());
        }
        let plan = group_plan(PipelineGroup::OpaqueRuns);
        debug_assert_eq!(
            plan.pass,
            RenderPassUse::ColourOnly,
            "`render_pass` is the colour-only pass"
        );
        // SAFETY: this function's contract. The shader reads only the push block and takes
        // `OPAQUE_LAYOUT` (`tests/shader_layout.rs`). The state has no depth test, as the pass has
        // no depth attachment.
        self.opaque_runs = unsafe {
            create_pipeline(
                d,
                self.render_pass,
                self.plain_layout,
                OPAQUE,
                &OPAQUE_LAYOUT,
                plan.state,
            )
        }?;
        Ok(())
    }

    pub fn has_opaque_runs(&self) -> bool {
        self.opaque_runs != vk::Pipeline::null()
    }

    /// Null until [`Self::create_depth_groups`].
    pub fn depth_pass(&self) -> vk::RenderPass {
        self.depth_pass
    }

    /// Whether the depth pass and all its pipelines exist.
    pub fn has_depth_groups(&self) -> bool {
        self.depth_pass != vk::RenderPass::null()
            && self.opaque_depth != vk::Pipeline::null()
            && self.pass_b.iter().all(|p| *p != vk::Pipeline::null())
            && self.pictures.get(PictureVariant::Depth) != vk::Pipeline::null()
    }

    /// Makes the depth pass and its pipelines, unless they exist. It is an error to call it without
    /// the flat pipeline of the colour-only pass, which draws a frame with too many instances for
    /// depth.
    ///
    /// # Safety
    /// As [`Self::create_position_set`]. The colour-only pass was made with `colour_format`.
    pub(super) unsafe fn create_depth_groups(
        &mut self,
        d: &ash::Device,
        colour_format: vk::Format,
    ) -> Result<(), RenderError> {
        if self.opaque_runs == vk::Pipeline::null() {
            return Err(RenderError::Unsupported("opaque pipeline"));
        }
        if self.depth_pass == vk::RenderPass::null() {
            // SAFETY: valid device (caller).
            self.depth_pass = unsafe { create_depth_pass(d, colour_format) }?;
        }
        for entry in &DEPTH_GROUP_PLANS {
            let row = group_plan(entry.group);
            debug_assert_eq!(
                row.pass,
                RenderPassUse::ColourDepth,
                "`depth_pass` is the colour-plus-depth pass"
            );
            // SAFETY: this function's contract. The state has a depth test, and `depth_pass` a
            // depth attachment.
            unsafe { self.make_depth_group(d, entry, row.state) }?;
        }
        // SAFETY: as above.
        unsafe {
            self.make_picture(
                d,
                self.depth_pass,
                PictureVariant::Depth,
                group_plan(PipelineGroup::PassB).state,
            )
        }
    }

    /// Makes the pipelines of `entry` in the depth pass, unless they exist.
    ///
    /// # Safety
    /// As [`Self::create_depth_groups`]. `depth_pass` exists, and `state` is that of `entry.group`.
    unsafe fn make_depth_group(
        &mut self,
        d: &ash::Device,
        entry: &DepthGroupPlan,
        state: FixedState,
    ) -> Result<(), RenderError> {
        match entry.pipelines {
            DepthGroupPipelines::One { words, layout } => {
                if self.opaque_depth != vk::Pipeline::null() {
                    return Ok(());
                }
                // SAFETY: this function's contract. The shader reads only the push block and takes
                // `OPAQUE_LAYOUT` (`tests/shader_layout.rs`).
                self.opaque_depth = unsafe {
                    create_pipeline(d, self.depth_pass, self.plain_layout, words, layout, state)
                }?;
                Ok(())
            }
            // SAFETY: this function's contract. `variants` is `PASS_B_VARIANTS`, as `pass_b` is.
            DepthGroupPipelines::Variants(variants) => unsafe {
                create_variants(
                    d,
                    (self.depth_pass, self.plain_layout, self.glyph_layout),
                    state,
                    variants,
                    &mut self.pass_b,
                )
            },
        }
    }

    /// # Safety
    /// `device` must be valid.
    unsafe fn create_descriptor_sets(&mut self, d: &ash::Device) -> Result<(), RenderError> {
        // SAFETY: valid device (caller). The create infos and their arrays outlive each call. After
        // an error `new` destroys what was made.
        unsafe {
            self.sampler = d
                .create_sampler(&atlas_sampler_info(), None)
                .map_err(vk_err)?;
            self.linear_sampler = d
                .create_sampler(&linear_atlas_sampler_info(), None)
                .map_err(vk_err)?;

            let sizes = atlas_pool_sizes(ATLAS_SETS);
            let pool = vk::DescriptorPoolCreateInfo::default()
                .max_sets(ATLAS_SETS)
                .pool_sizes(&sizes);
            self.pool = d.create_descriptor_pool(&pool, None).map_err(vk_err)?;
            let both = [self.set_layout; ATLAS_SETS as usize];
            let alloc = vk::DescriptorSetAllocateInfo::default()
                .descriptor_pool(self.pool)
                .set_layouts(&both);
            let sets = d.allocate_descriptor_sets(&alloc).map_err(vk_err)?;
            self.atlas_set = sets[0];
            self.color_atlas_set = sets[1];
        }
        Ok(())
    }

    pub fn set_for(&self, atlas: Atlas) -> vk::DescriptorSet {
        match atlas {
            Atlas::Grey => self.atlas_set,
            Atlas::Color => self.color_atlas_set,
        }
    }

    /// Points the descriptor set of `atlas` at a new view.
    ///
    /// # Safety
    /// No pending command buffer uses the set, and `view` outlives its use.
    pub unsafe fn bind_atlas(&self, d: &ash::Device, atlas: Atlas, view: vk::ImageView) {
        // SAFETY: this function's contract.
        unsafe { self.write_texture_set(d, self.set_for(atlas), view) };
    }

    /// The layout of the atlas sets, which the picture sets and the glass pass share.
    pub(super) fn texture_set_layout(&self) -> vk::DescriptorSetLayout {
        self.set_layout
    }

    /// The pool sizes for `sets` sets of [`Self::texture_set_layout`].
    pub(super) fn texture_pool_sizes(&self, sets: u32) -> Vec<vk::DescriptorPoolSize> {
        atlas_pool_sizes(sets)
    }

    /// Lets `set` name `view`, which is sampled in `SHADER_READ_ONLY_OPTIMAL`, and the two
    /// samplers.
    ///
    /// # Safety
    /// `set` has the layout of [`Self::texture_set_layout`], and no pending command buffer binds
    /// it.
    pub(super) unsafe fn write_texture_set(
        &self,
        d: &ash::Device,
        set: vk::DescriptorSet,
        view: vk::ImageView,
    ) {
        let image = [vk::DescriptorImageInfo {
            sampler: vk::Sampler::null(),
            image_view: view,
            image_layout: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
        }];
        let sampler = [vk::DescriptorImageInfo {
            sampler: self.sampler,
            image_view: vk::ImageView::null(),
            image_layout: vk::ImageLayout::UNDEFINED,
        }];
        let linear = [vk::DescriptorImageInfo {
            sampler: self.linear_sampler,
            image_view: vk::ImageView::null(),
            image_layout: vk::ImageLayout::UNDEFINED,
        }];
        let writes = [
            vk::WriteDescriptorSet::default()
                .dst_set(set)
                .dst_binding(0)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .image_info(&image),
            vk::WriteDescriptorSet::default()
                .dst_set(set)
                .dst_binding(1)
                .descriptor_type(vk::DescriptorType::SAMPLER)
                .image_info(&sampler),
            vk::WriteDescriptorSet::default()
                .dst_set(set)
                .dst_binding(2)
                .descriptor_type(vk::DescriptorType::SAMPLER)
                .image_info(&linear),
        ];
        // SAFETY: this function's contract. The writes name the bindings and types that the layout
        // declares.
        unsafe { d.update_descriptor_sets(&writes, &[]) };
    }

    /// # Safety
    /// The device is idle.
    pub unsafe fn destroy(&mut self, d: &ash::Device) {
        // SAFETY: this function's contract. Freeing the pool frees its sets, and null handles are
        // ignored.
        unsafe {
            d.destroy_descriptor_pool(self.pool, None);
            d.destroy_sampler(self.linear_sampler, None);
            d.destroy_sampler(self.sampler, None);
            for pipeline in self.pass_b {
                d.destroy_pipeline(pipeline, None);
            }
            d.destroy_pipeline(self.opaque_depth, None);
            self.pictures.destroy(d);
            d.destroy_render_pass(self.depth_pass, None);
            d.destroy_pipeline(self.opaque_runs, None);
            for pipeline in self.clamped.into_iter().chain(self.position) {
                d.destroy_pipeline(pipeline, None);
            }
            d.destroy_pipeline(self.color_glyph, None);
            d.destroy_pipeline(self.glyph, None);
            d.destroy_pipeline(self.line, None);
            d.destroy_pipeline(self.quad, None);
            d.destroy_pipeline(self.shadow, None);
            d.destroy_pipeline_layout(self.glyph_layout, None);
            d.destroy_pipeline_layout(self.plain_layout, None);
            d.destroy_descriptor_set_layout(self.set_layout, None);
            d.destroy_render_pass(self.render_pass, None);
        }
    }
}

/// The colour attachment of a render pass. Passes that differ only in layouts and load or store
/// operations are compatible, so they share pipelines and framebuffers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct AttachmentPlan {
    pub format: vk::Format,
    pub samples: vk::SampleCountFlags,
    pub load_op: vk::AttachmentLoadOp,
    pub store_op: vk::AttachmentStoreOp,
    pub stencil_load_op: vk::AttachmentLoadOp,
    pub stencil_store_op: vk::AttachmentStoreOp,
    pub initial_layout: vk::ImageLayout,
    pub final_layout: vk::ImageLayout,
}

impl AttachmentPlan {
    pub(super) fn colour(format: vk::Format, final_layout: vk::ImageLayout) -> Self {
        Self {
            format,
            samples: vk::SampleCountFlags::TYPE_1,
            load_op: vk::AttachmentLoadOp::CLEAR,
            store_op: vk::AttachmentStoreOp::STORE,
            stencil_load_op: vk::AttachmentLoadOp::DONT_CARE,
            stencil_store_op: vk::AttachmentStoreOp::DONT_CARE,
            initial_layout: vk::ImageLayout::UNDEFINED,
            final_layout,
        }
    }

    /// Keeps what the image holds. A barrier before the pass moves the image from `PRESENT_SRC_KHR`
    /// to the initial layout, with the read access that the load needs. The pass's dependency has
    /// to stay as it is ([`AttachmentPlan::dependency`]).
    #[cfg(any(test, feature = "lab"))]
    pub(super) fn colour_loaded(format: vk::Format) -> Self {
        Self {
            load_op: vk::AttachmentLoadOp::LOAD,
            initial_layout: vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
            ..Self::colour(format, vk::ImageLayout::PRESENT_SRC_KHR)
        }
    }

    /// Makes the layout transition and the colour writes wait for the acquire semaphore, which the
    /// submit waits for at `COLOR_ATTACHMENT_OUTPUT`. It must be the same for every plan, since
    /// compatible passes have identical dependencies.
    pub(super) fn dependency(self) -> vk::SubpassDependency {
        vk::SubpassDependency {
            src_subpass: vk::SUBPASS_EXTERNAL,
            dst_subpass: 0,
            src_stage_mask: vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
            dst_stage_mask: vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
            src_access_mask: vk::AccessFlags::empty(),
            dst_access_mask: vk::AccessFlags::COLOR_ATTACHMENT_WRITE,
            dependency_flags: vk::DependencyFlags::empty(),
        }
    }

    pub(super) fn description(self) -> vk::AttachmentDescription {
        vk::AttachmentDescription::default()
            .format(self.format)
            .samples(self.samples)
            .load_op(self.load_op)
            .store_op(self.store_op)
            .stencil_load_op(self.stencil_load_op)
            .stencil_store_op(self.stencil_store_op)
            .initial_layout(self.initial_layout)
            .final_layout(self.final_layout)
    }
}

/// The render pass the swapchain is drawn with.
///
/// # Safety
/// `d` must be valid.
unsafe fn create_render_pass(
    d: &ash::Device,
    format: vk::Format,
) -> Result<vk::RenderPass, RenderError> {
    // SAFETY: valid device (caller).
    unsafe { create_pass_ending_in(d, format, vk::ImageLayout::PRESENT_SRC_KHR) }
}

/// As [`create_render_pass`], but the attachment ends in `final_layout`.
///
/// # Safety
/// `d` must be valid.
pub(super) unsafe fn create_pass_ending_in(
    d: &ash::Device,
    format: vk::Format,
    final_layout: vk::ImageLayout,
) -> Result<vk::RenderPass, RenderError> {
    // SAFETY: valid device (caller).
    unsafe { create_pass(d, AttachmentPlan::colour(format, final_layout)) }
}

/// A render pass with the one attachment `plan`.
///
/// # Safety
/// `d` must be valid.
pub(super) unsafe fn create_pass(
    d: &ash::Device,
    plan: AttachmentPlan,
) -> Result<vk::RenderPass, RenderError> {
    let attachments = [plan.description()];
    let color = [vk::AttachmentReference {
        attachment: 0,
        layout: vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
    }];
    let subpasses = [vk::SubpassDescription::default()
        .pipeline_bind_point(vk::PipelineBindPoint::GRAPHICS)
        .color_attachments(&color)];
    let deps = [plan.dependency()];
    let info = vk::RenderPassCreateInfo::default()
        .attachments(&attachments)
        .subpasses(&subpasses)
        .dependencies(&deps);
    // SAFETY: valid device (caller).
    unsafe { d.create_render_pass(&info, None) }.map_err(vk_err)
}

/// Makes the pipeline of each variant in the slot with its index, unless the slot is taken.
/// `pass_and_layouts` has the render pass, the plain layout and the glyph layout.
///
/// # Safety
/// `d` made the render pass and the layouts, and `state` has a depth test only when the pass has a
/// depth attachment.
unsafe fn create_variants(
    d: &ash::Device,
    pass_and_layouts: (vk::RenderPass, vk::PipelineLayout, vk::PipelineLayout),
    state: FixedState,
    variants: &[SetVariant],
    slots: &mut [vk::Pipeline],
) -> Result<(), RenderError> {
    let (render_pass, plain, glyph) = pass_and_layouts;
    debug_assert_eq!(
        slots.len(),
        variants.len(),
        "slots are parallel to variants"
    );
    for (slot, variant) in slots.iter_mut().zip(variants) {
        if *slot != vk::Pipeline::null() {
            continue;
        }
        let layout = if variant.samples_atlas { glyph } else { plain };
        // SAFETY: this function's contract. A variant reads the same bindings, push block and
        // instance inputs as its base, a depth variant also the paint-order number that its layout
        // adds (`tests/shader_layout.rs`, `pipelines/pass_b/tests.rs`). So the base's layout fits.
        *slot = unsafe {
            create_pipeline(d, render_pass, layout, variant.words, variant.layout, state)
        }?;
    }
    Ok(())
}

/// A pipeline that draws one 4-vertex triangle strip per instance.
///
/// # Safety
/// `d`, `render_pass` and `layout` are valid, and `state.depth` is `Some` exactly when
/// `render_pass` has a depth attachment.
pub(super) unsafe fn create_pipeline(
    d: &ash::Device,
    render_pass: vk::RenderPass,
    layout: vk::PipelineLayout,
    words: ShaderModuleWords,
    instances: &InstanceLayout,
    state: FixedState,
) -> Result<vk::Pipeline, RenderError> {
    // SAFETY: valid device (caller).
    let (vs, fs) = unsafe { create_shader_modules(d, words) }?;
    let stages = [
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::VERTEX)
            .module(vs)
            .name(c"vs_main"),
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::FRAGMENT)
            .module(fs)
            .name(c"fs_main"),
    ];
    let bindings = [vk::VertexInputBindingDescription {
        binding: 0,
        stride: instances.stride as u32,
        input_rate: vk::VertexInputRate::INSTANCE,
    }];
    let attributes = vertex_attributes(instances);
    let vertex_input = vk::PipelineVertexInputStateCreateInfo::default()
        .vertex_binding_descriptions(&bindings)
        .vertex_attribute_descriptions(&attributes);
    let assembly = vk::PipelineInputAssemblyStateCreateInfo::default()
        .topology(vk::PrimitiveTopology::TRIANGLE_STRIP);
    let viewport = vk::PipelineViewportStateCreateInfo::default()
        .viewport_count(1)
        .scissor_count(1);
    let raster = vk::PipelineRasterizationStateCreateInfo::default()
        .polygon_mode(vk::PolygonMode::FILL)
        .cull_mode(vk::CullModeFlags::NONE)
        .front_face(vk::FrontFace::COUNTER_CLOCKWISE)
        .line_width(1.0);
    let multisample = vk::PipelineMultisampleStateCreateInfo::default()
        .rasterization_samples(vk::SampleCountFlags::TYPE_1);
    let (blend_attachments, depth_stencil) = fixed_state_parts(state);
    let blend = vk::PipelineColorBlendStateCreateInfo::default().attachments(&blend_attachments);
    // Dynamic, so a new swapchain keeps the pipelines.
    let dynamic_states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
    let dynamic = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dynamic_states);
    let mut info = vk::GraphicsPipelineCreateInfo::default()
        .stages(&stages)
        .vertex_input_state(&vertex_input)
        .input_assembly_state(&assembly)
        .viewport_state(&viewport)
        .rasterization_state(&raster)
        .multisample_state(&multisample)
        .color_blend_state(&blend)
        .dynamic_state(&dynamic)
        .layout(layout)
        .render_pass(render_pass)
        .subpass(0);
    if let Some(depth_stencil) = depth_stencil.as_ref() {
        info = info.depth_stencil_state(depth_stencil);
    }
    // SAFETY: this function's contract. Every state struct outlives the call.
    let result = unsafe { d.create_graphics_pipelines(vk::PipelineCache::null(), &[info], None) };
    // SAFETY: the modules are needed only while the pipeline is made.
    unsafe {
        d.destroy_shader_module(fs, None);
        d.destroy_shader_module(vs, None);
    }
    first_pipeline(d, result)
}

/// The vertex and fragment modules of `words`.
///
/// # Safety
/// `d` must be valid.
unsafe fn create_shader_modules(
    d: &ash::Device,
    words: ShaderModuleWords,
) -> Result<(vk::ShaderModule, vk::ShaderModule), RenderError> {
    // SAFETY: valid device (caller). The words are SPIR-V compiled at build time.
    let vs = unsafe {
        d.create_shader_module(
            &vk::ShaderModuleCreateInfo::default().code(words.vertex),
            None,
        )
    }
    .map_err(vk_err)?;
    // SAFETY: as above.
    let fs = match unsafe {
        d.create_shader_module(
            &vk::ShaderModuleCreateInfo::default().code(words.fragment),
            None,
        )
    } {
        Ok(fs) => fs,
        Err(e) => {
            // SAFETY: nothing uses the module.
            unsafe { d.destroy_shader_module(vs, None) };
            return Err(vk_err(e));
        }
    };
    Ok((vs, fs))
}

pub(crate) fn vk_format(format: VertexFormat) -> vk::Format {
    match format {
        VertexFormat::F32x4 => vk::Format::R32G32B32A32_SFLOAT,
        VertexFormat::F32 => vk::Format::R32_SFLOAT,
        VertexFormat::U16x4 => vk::Format::R16G16B16A16_UINT,
        VertexFormat::U32 => vk::Format::R32_UINT,
    }
}

/// Attribute `i` of `instances` is at location `i`, all from binding 0.
fn vertex_attributes(instances: &InstanceLayout) -> Vec<vk::VertexInputAttributeDescription> {
    (0u32..)
        .zip(instances.attrs)
        .map(
            |(location, &(format, offset))| vk::VertexInputAttributeDescription {
                location,
                binding: 0,
                format: vk_format(format),
                offset: offset as u32,
            },
        )
        .collect()
}

/// Glyphs drawn at their own size take the nearest texel.
fn atlas_sampler_info() -> vk::SamplerCreateInfo<'static> {
    vk::SamplerCreateInfo::default()
        .mag_filter(vk::Filter::NEAREST)
        .min_filter(vk::Filter::NEAREST)
        .mipmap_mode(vk::SamplerMipmapMode::NEAREST)
        .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
        .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
        .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE)
        .min_lod(0.0)
        .max_lod(0.0)
        .unnormalized_coordinates(false)
}

/// For glyphs drawn scaled. The atlas keeps an empty pixel around each entry, so the filter never
/// reads a neighbour.
fn linear_atlas_sampler_info() -> vk::SamplerCreateInfo<'static> {
    atlas_sampler_info()
        .mag_filter(vk::Filter::LINEAR)
        .min_filter(vk::Filter::LINEAR)
}

/// The texture, the nearest and the linear sampler, as the glyph shaders declare them.
fn atlas_set_bindings() -> [vk::DescriptorSetLayoutBinding<'static>; 3] {
    let binding = |binding, descriptor_type| {
        vk::DescriptorSetLayoutBinding::default()
            .binding(binding)
            .descriptor_type(descriptor_type)
            .descriptor_count(1)
            .stage_flags(vk::ShaderStageFlags::FRAGMENT)
    };
    [
        binding(0, vk::DescriptorType::SAMPLED_IMAGE),
        binding(1, vk::DescriptorType::SAMPLER),
        binding(2, vk::DescriptorType::SAMPLER),
    ]
}

const ATLAS_SETS: u32 = 2;

/// The descriptors of each type for `sets` atlas sets.
fn atlas_pool_sizes(sets: u32) -> Vec<vk::DescriptorPoolSize> {
    let mut sizes: Vec<vk::DescriptorPoolSize> = Vec::new();
    for b in atlas_set_bindings() {
        let count = b.descriptor_count * sets;
        match sizes.iter_mut().find(|s| s.ty == b.descriptor_type) {
            Some(size) => size.descriptor_count += count,
            None => sizes.push(vk::DescriptorPoolSize {
                ty: b.descriptor_type,
                descriptor_count: count,
            }),
        }
    }
    sizes
}

/// Premultiplied "over". The sRGB attachment encodes the linear result.
fn premultiplied_over() -> [vk::PipelineColorBlendAttachmentState; 1] {
    [vk::PipelineColorBlendAttachmentState {
        blend_enable: vk::TRUE,
        src_color_blend_factor: vk::BlendFactor::ONE,
        dst_color_blend_factor: vk::BlendFactor::ONE_MINUS_SRC_ALPHA,
        color_blend_op: vk::BlendOp::ADD,
        src_alpha_blend_factor: vk::BlendFactor::ONE,
        dst_alpha_blend_factor: vk::BlendFactor::ONE_MINUS_SRC_ALPHA,
        alpha_blend_op: vk::BlendOp::ADD,
        color_write_mask: vk::ColorComponentFlags::RGBA,
    }]
}

/// The pipeline of `result`, or its error after destroying what was made.
fn first_pipeline(
    d: &ash::Device,
    result: Result<Vec<vk::Pipeline>, (Vec<vk::Pipeline>, vk::Result)>,
) -> Result<vk::Pipeline, RenderError> {
    match result {
        Ok(p) => Ok(p[0]),
        Err((partial, e)) => {
            for p in partial {
                // SAFETY: nothing uses the pipeline. Null handles are ignored.
                unsafe { d.destroy_pipeline(p, None) };
            }
            Err(vk_err(e))
        }
    }
}

#[cfg(test)]
mod tests;
