//! The render pass and the shadow, quad, line, glyph and color-glyph pipelines,
//! built to the pipeline contract of the shaders in `shaders/` (see
//! `shaders/mod.rs`).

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

/// The push constant range of every pipeline layout.
fn push_constant_range() -> vk::PushConstantRange {
    vk::PushConstantRange {
        stage_flags: vk::ShaderStageFlags::VERTEX,
        offset: 0,
        size: PUSH_CONSTANT_BYTES,
    }
}

/// One pipeline of a variant set: the kind it draws, its shaders, the instance layout it
/// shares with the kind's own pipeline, and whether it samples an atlas (and so uses the glyph
/// pipeline layout).
pub(crate) struct SetVariant {
    pub kind: Kind,
    pub words: ShaderModuleWords,
    pub layout: &'static InstanceLayout,
    pub samples_atlas: bool,
}

/// The kinds with a position variant; `line.wgsl` already computes from the position.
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

/// The kinds with a clamped variant: the four of [`POSITION_VARIANTS`] in their order, then the
/// line. The line's is `line.wgsl` with no clip test, for a line that lies inside its clip; a
/// line that crosses its clip keeps today's pipeline, which tests it.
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
    /// Shadow, quad and line: no descriptor sets.
    pub plain_layout: vk::PipelineLayout,
    /// Glyph and color glyph: one set with an atlas image and its sampler.
    pub glyph_layout: vk::PipelineLayout,
    pub shadow: vk::Pipeline,
    pub quad: vk::Pipeline,
    pub line: vk::Pipeline,
    pub glyph: vk::Pipeline,
    pub color_glyph: vk::Pipeline,
    /// The position set, parallel to [`POSITION_VARIANTS`]; null until
    /// [`Self::create_position_set`] makes it.
    position: [vk::Pipeline; POSITION_VARIANTS.len()],
    /// The clamped set, parallel to [`CLAMPED_VARIANTS`]; null until
    /// [`Self::create_clamped_set`] makes it.
    clamped: [vk::Pipeline; CLAMPED_VARIANTS.len()],
    /// The flat opaque pipeline of the colour-only pass (`PipelineGroup::OpaqueRuns`); null until
    /// [`Self::create_opaque_runs`] makes it.
    opaque_runs: vk::Pipeline,
    /// The colour-plus-depth render pass (`depth::create_depth_pass`); null until
    /// [`Self::create_depth_groups`] makes it. The depth framebuffers are made for it.
    depth_pass: vk::RenderPass,
    /// The flat opaque pipeline of the depth pass (`PipelineGroup::OpaqueDepth`, pass A); null
    /// until [`Self::create_depth_groups`] makes it.
    opaque_depth: vk::Pipeline,
    /// Pass B's pipelines, parallel to [`PASS_B_VARIANTS`]; null until
    /// [`Self::create_depth_groups`] makes them.
    pass_b: [vk::Pipeline; PASS_B_VARIANTS.len()],
    /// The picture pipeline of each set and of pass B, each made with its set or group.
    pictures: PicturePipelines,
    /// The nearest-texel sampler of an atlas set's binding 1.
    sampler: vk::Sampler,
    /// The linear sampler of an atlas set's binding 2, for glyphs drawn scaled.
    linear_sampler: vk::Sampler,
    pool: vk::DescriptorPool,
    /// Grey atlas image (binding 0) and samplers (bindings 1 and 2); see [`Self::bind_atlas`].
    pub atlas_set: vk::DescriptorSet,
    /// The same for the color atlas.
    pub color_atlas_set: vk::DescriptorSet,
}

impl Pipelines {
    /// Placeholder owning nothing; destroying it is a no-op.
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

    /// The render pass, today's pipelines, the interpolated picture pipeline in `form` and the
    /// atlases' sets; the other sets, and their picture pipelines, come later.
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
        // SAFETY: valid device (caller); on error every handle made so far is
        // destroyed (destroying a null handle is a no-op) and never used.
        match unsafe { p.fill(device, format) } {
            Ok(()) => Ok(p),
            Err(e) => {
                // SAFETY: nothing has been submitted that uses these objects.
                unsafe { p.destroy(device) };
                Err(e)
            }
        }
    }

    /// # Safety
    /// `device` must be valid.
    unsafe fn fill(&mut self, d: &ash::Device, format: vk::Format) -> Result<(), RenderError> {
        // SAFETY (whole body): create infos and the arrays they point to live
        // until each call returns; the device is valid (caller).
        unsafe {
            self.render_pass = create_render_pass(d, format)?;
            self.create_layouts(d)?;
            self.create_pipelines(d)?;
            self.create_descriptor_sets(d)?;
        }
        Ok(())
    }

    /// The atlas set layout and the two pipeline layouts: plain, and glyph (with the set).
    ///
    /// # Safety
    /// `device` must be valid.
    unsafe fn create_layouts(&mut self, d: &ash::Device) -> Result<(), RenderError> {
        // SAFETY (whole body): create infos and the arrays they point to live
        // until each call returns; the device is valid (caller).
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

    /// The five pipelines, in the render pass.
    ///
    /// # Safety
    /// `device` must be valid.
    unsafe fn create_pipelines(&mut self, d: &ash::Device) -> Result<(), RenderError> {
        let state = group_plan(PipelineGroup::Today).state;
        // SAFETY (whole body): create infos and the arrays they point to live
        // until each call returns; the device is valid (caller); today's state has no depth,
        // as the colour-only pass has no depth attachment.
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

    /// Makes the picture pipeline of `variant` in `render_pass` with the glyph layout and
    /// `state`, in the form chosen at start. One that exists already is kept.
    ///
    /// # Safety
    /// `d` made the render pass and the layouts, and `state` fits `render_pass` (depth state only
    /// in the depth pass).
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
        // SAFETY: the caller's duty. Every picture shader reads the glyph atlases' set (texture at
        // 0, the two samplers at 1 and 2) and the 48-byte push block from the vertex stage, and
        // takes `PICTURE_LAYOUT`, or `PICTURE_DEPTH_LAYOUT` for pass B, as its inputs
        // (`picture_inputs_follow_the_instance_layout` in `tests/shader_layout.rs`,
        // `the_depth_picture_layout_adds_only_the_sequence`), so the glyph layout fits it.
        let pipeline =
            unsafe { create_pipeline(d, render_pass, self.glyph_layout, words, layout, state) }?;
        self.pictures.put(variant, pipeline);
        Ok(())
    }

    /// The pipeline that draws `kind` from `set`: a null handle for a kind of the position or
    /// the clamped set (the picture's among them) before [`Self::create_position_set`] or
    /// [`Self::create_clamped_set`] has made it, and in every set for glass, which has no
    /// pipeline. `VulkanBackend` chooses either set only after that call succeeded, and the draw
    /// plan draws a glass batch with the quad's pipeline, so a draw does not meet the null handle. In
    /// the clamped set the line is the one with no clip test, which draws only a line that lies
    /// inside its clip: a draw of lines takes [`Self::line_pipeline`], by each line's route.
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
            // None here: the draw plan draws a fallback with the quad's, and glass with the glass pass's.
            Kind::Glass => vk::Pipeline::null(),
            Kind::Quad => self.quad,
            Kind::Picture => self.picture_pipeline(set),
            Kind::Line => self.line,
            Kind::Glyph => self.glyph,
            Kind::ColorGlyph => self.color_glyph,
        }
    }

    /// The picture pipeline of the colour-only pass's `set`: a null handle before its set was
    /// made.
    fn picture_pipeline(&self, set: PipelineSet) -> vk::Pipeline {
        self.pictures.for_set(set)
    }

    /// The pipeline that draws a line of `route` in `pass`. In the colour-only pass, under the
    /// clamped set: today's line, in every set, for a line that keeps the clip test, and the
    /// clamped set's own for one that does not (a null handle before
    /// [`Self::create_clamped_set`] has made it). In the colour-plus-depth pass, pass B's two
    /// depth-writing lines: the clip-tested one and the clamped one (null before
    /// [`Self::create_depth_groups`] has made them).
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

    /// The pipeline `pipeline` names: a null handle for one that was not made (the position and
    /// clamped sets, the flat opaque pipelines and pass B's), which a frame draws only after the
    /// choice that makes it succeeded ([`Self::pipeline`], [`Self::line_pipeline`],
    /// [`Self::has_opaque_runs`], [`Self::has_depth_groups`]). A kind with no pass B variant of
    /// its own (a line draws by route) names the first slot of its kind.
    pub(super) fn pipeline_for(&self, pipeline: PipelineRef) -> vk::Pipeline {
        match pipeline {
            PipelineRef::Kind(set, kind) => self.pipeline(set, kind),
            PipelineRef::Line(route, pass) => self.line_pipeline(route, pass),
            // The glass pass has its own (`GlassPass::surface_draw`), bound with its layer's set.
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

    /// Whether every pipeline of the clamped set exists.
    pub fn has_clamped_set(&self) -> bool {
        self.clamped.iter().all(|p| *p != vk::Pipeline::null())
            && self.pictures.get(PictureVariant::Clamped) != vk::Pipeline::null()
    }

    /// Makes the position set beside today's pipelines, in the same render pass and with the
    /// same pipeline layouts. A pipeline that exists already is kept. When one fails, the ones
    /// made before it stay and `destroy` frees them.
    ///
    /// # Safety
    /// `d` must be the device the render pass and the layouts were made on, and no pending
    /// command buffer may be recording a draw that replaces these pipelines (none does: they
    /// are only added).
    pub unsafe fn create_position_set(&mut self, d: &ash::Device) -> Result<(), RenderError> {
        let state = group_plan(PipelineGroup::Position).state;
        // SAFETY: the caller's contract; `position` is parallel to `POSITION_VARIANTS`.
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

    /// Makes the clamped set beside the others, in the same render pass and with the same
    /// pipeline layouts, as [`Self::create_position_set`] does the position set.
    ///
    /// # Safety
    /// As [`Self::create_position_set`]: `d` must be the device the render pass and the layouts
    /// were made on, and nothing recorded may be replaced (the call only adds pipelines).
    pub unsafe fn create_clamped_set(&mut self, d: &ash::Device) -> Result<(), RenderError> {
        let state = group_plan(PipelineGroup::Clamped).state;
        // SAFETY: the caller's contract; `clamped` is parallel to `CLAMPED_VARIANTS`.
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

    /// Makes the flat opaque pipeline (`PipelineGroup::OpaqueRuns`: blend off, no depth state) in
    /// today's colour-only pass, beside the others, with the plain pipeline layout. A pipeline
    /// that exists already is kept.
    ///
    /// # Safety
    /// As [`Self::create_position_set`]: `d` must be the device the render pass and the layout
    /// were made on, and nothing recorded may be replaced (the call only adds a pipeline).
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
        // SAFETY: the caller's contract. The shader reads no descriptor set and the 48-byte push
        // constant block `plain_layout` declares (`the_opaque_shader_is_flat_and_binds_nothing`
        // and `every_shader_declares_the_48_byte_push_constant` in `tests/shader_layout.rs`), and
        // its vertex inputs are `OPAQUE_LAYOUT`'s (`the_opaque_vertex_reads_32_bytes`). The plan's
        // state has no depth, which the colour-only pass has no attachment for.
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

    /// Whether the flat opaque pipeline of the colour-only pass exists.
    pub fn has_opaque_runs(&self) -> bool {
        self.opaque_runs != vk::Pipeline::null()
    }

    /// The colour-plus-depth render pass: a null handle before [`Self::create_depth_groups`]
    /// has made it.
    pub fn depth_pass(&self) -> vk::RenderPass {
        self.depth_pass
    }

    /// Whether the colour-plus-depth pass and every pipeline made for it exist.
    pub fn has_depth_groups(&self) -> bool {
        self.depth_pass != vk::RenderPass::null()
            && self.opaque_depth != vk::Pipeline::null()
            && self.pass_b.iter().all(|p| *p != vk::Pipeline::null())
            && self.pictures.get(PictureVariant::Depth) != vk::Pipeline::null()
    }

    /// Makes the colour-plus-depth render pass for `colour_format` and the pipelines made for
    /// it: `opaque_depth` (`PipelineGroup::OpaqueDepth`: blend off, depth test LESS with write,
    /// pass A) and pass B's six ([`PASS_B_VARIANTS`], `PipelineGroup::PassB`: blend over,
    /// depth test LESS, no write). A pass or a pipeline that exists already is kept; when one
    /// fails, the ones made before it stay and `destroy` frees them. An error without making
    /// anything when `opaque_runs` does not exist: the overflow frame draws with it in the
    /// colour-only pass, so a depth mode without it would have no pipeline for that frame
    /// (`depth_groups_wanted`).
    ///
    /// # Safety
    /// As [`Self::create_position_set`]: `d` must be the device the layouts were made on, and
    /// nothing recorded may be replaced (the call only adds a pass and pipelines).
    /// `colour_format` must be the format the colour-only pass was made with.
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
            // SAFETY: the caller's contract; the row's state has a depth test, which
            // `depth_pass` has an attachment for (`depth_pass_plan`'s attachment 1).
            unsafe { self.make_depth_group(d, entry, row.state) }?;
        }
        // Pass B's picture pipeline, with pass B's state.
        // SAFETY: the caller's contract; pass B's state has a depth test, which `depth_pass` has
        // an attachment for.
        unsafe {
            self.make_picture(
                d,
                self.depth_pass,
                PictureVariant::Depth,
                group_plan(PipelineGroup::PassB).state,
            )
        }
    }

    /// Makes the pipelines of `entry` in the depth pass with `state`: a `One` entry is
    /// `opaque_depth`, a `Variants` entry fills `pass_b`, which is parallel to
    /// [`PASS_B_VARIANTS`]. A pipeline that exists already is kept.
    ///
    /// # Safety
    /// As [`Self::create_depth_groups`], with `depth_pass` made; `state` must be the row of
    /// `entry.group`, whose depth state suits the pass.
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
                // SAFETY: the caller's contract. The shader reads no descriptor set and the
                // 48-byte push constant block `plain_layout` declares
                // (`the_opaque_shader_is_flat_and_binds_nothing` and
                // `every_shader_declares_the_48_byte_push_constant` in `tests/shader_layout.rs`),
                // and its vertex inputs are `OPAQUE_LAYOUT`'s (`the_opaque_vertex_reads_32_bytes`).
                self.opaque_depth = unsafe {
                    create_pipeline(d, self.depth_pass, self.plain_layout, words, layout, state)
                }?;
                Ok(())
            }
            // SAFETY: the caller's contract; `variants` is `PASS_B_VARIANTS`, as `pass_b` is.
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

    /// The two atlas samplers, the descriptor pool, and one set per atlas.
    ///
    /// # Safety
    /// `device` must be valid.
    unsafe fn create_descriptor_sets(&mut self, d: &ash::Device) -> Result<(), RenderError> {
        // SAFETY (whole body): create infos and the arrays they point to live
        // until each call returns; the device is valid (caller). A sampler made here is owned
        // by `self` and destroyed once by `destroy` (a failure after it leaves the handle in
        // `self`, which `new` destroys).
        unsafe {
            self.sampler = d
                .create_sampler(&atlas_sampler_info(), None)
                .map_err(vk_err)?;
            self.linear_sampler = d
                .create_sampler(&linear_atlas_sampler_info(), None)
                .map_err(vk_err)?;

            // One set per atlas, both with the glyph set layout.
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

    /// The descriptor set that samples `atlas`.
    pub fn set_for(&self, atlas: Atlas) -> vk::DescriptorSet {
        match atlas {
            Atlas::Grey => self.atlas_set,
            Atlas::Color => self.color_atlas_set,
        }
    }

    /// Points `atlas`'s descriptor set at a new atlas view, and at both samplers.
    ///
    /// # Safety
    /// No pending command buffer may use the set (the caller waits for the
    /// device to be idle), and `view` must stay alive while the set is used.
    pub unsafe fn bind_atlas(&self, d: &ash::Device, atlas: Atlas, view: vk::ImageView) {
        // SAFETY: the caller's duty.
        unsafe { self.write_texture_set(d, self.set_for(atlas), view) };
    }

    /// The descriptor set layout of the atlases' sets, which the picture sets and the glass pass's glyph
    /// pipelines share.
    pub(super) fn texture_set_layout(&self) -> vk::DescriptorSetLayout {
        self.set_layout
    }

    /// The pool sizes of `sets` sets of the atlases' layout.
    pub(super) fn texture_pool_sizes(&self, sets: u32) -> Vec<vk::DescriptorPoolSize> {
        atlas_pool_sizes(sets)
    }

    /// Writes `set`, a set of the atlases' layout, to name `view` (in
    /// `SHADER_READ_ONLY_OPTIMAL`) at binding 0 and the nearest and linear samplers at bindings 1
    /// and 2.
    ///
    /// # Safety
    /// `set` is a set of this device of the atlases' layout, and no pending command buffer binds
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
        // SAFETY: the caller's duties (no pending command buffer uses the set, `view` lives on)
        // are what make the update legal; the three writes name this set's own bindings, each
        // with the descriptor type the layout declares, and the info arrays outlive the call.
        unsafe { d.update_descriptor_sets(&writes, &[]) };
    }

    /// # Safety
    /// The GPU must be done with every object (device idle).
    pub unsafe fn destroy(&mut self, d: &ash::Device) {
        // SAFETY: guaranteed by the caller; reverse creation order. Freeing
        // the pool frees the set; null handles are ignored by Vulkan.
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

/// The one color attachment of a render pass, as plain values: cleared on load, stored. Both
/// the swapchain's pass and the lab's offscreen pass are built from it with a different
/// `final_layout`, so every pipeline made for one is compatible with the other (render pass
/// compatibility depends on the formats and the sample counts; layouts and operations do not
/// take part). A test compares the two plans field by field.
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
    /// The attachment of `format` that ends in `final_layout`.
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

    /// The attachment of `format` that keeps what the image holds: loaded, not cleared, from
    /// `COLOR_ATTACHMENT_OPTIMAL` back to `PRESENT_SRC_KHR`. For the lab's look check, which
    /// loads a presented image and draws nothing. The image is in `PRESENT_SRC_KHR` when it is
    /// acquired, so a barrier before the pass moves it to the initial layout, with the read
    /// access the load needs (`ImageUse::ColourReadWrite`); the pass's dependency stays the
    /// production pass's (see [`AttachmentPlan::dependency`]).
    #[cfg(any(test, feature = "lab"))]
    pub(super) fn colour_loaded(format: vk::Format) -> Self {
        Self {
            load_op: vk::AttachmentLoadOp::LOAD,
            initial_layout: vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
            ..Self::colour(format, vk::ImageLayout::PRESENT_SRC_KHR)
        }
    }

    /// The pass's external dependency: the acquire semaphore is waited at
    /// `COLOR_ATTACHMENT_OUTPUT`, so the layout transition and the colour writes wait for it too.
    /// It is the same for every plan, on purpose: render pass compatibility requires identical
    /// subpass dependencies, and the lab and look passes draw into framebuffers made with the
    /// swapchain's pass. A plan that needs more (the look pass's read) gets it from a barrier
    /// before its pass, not from here. A test compares this value across the plans.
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

/// The render pass the swapchain draws with: one color attachment, cleared on load, stored,
/// handed to present.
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

/// A render pass whose one color attachment ends in `final_layout`: the same pass as
/// [`create_render_pass`] otherwise. The lab's offscreen pass is this with
/// `COLOR_ATTACHMENT_OPTIMAL`, the layout the pass draws in, so its end changes no layout.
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

/// A render pass whose one color attachment is `plan`, with the subpass of
/// [`create_render_pass`] and the dependency every plan has ([`AttachmentPlan::dependency`]).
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
    // SAFETY: valid device (caller); arrays outlive the call.
    unsafe { d.create_render_pass(&info, None) }.map_err(vk_err)
}

/// Makes each pipeline of `variants` into the slot of `slots` at its index, in `pass_and_layouts`
/// (the render pass, the plain pipeline layout and the glyph one), with `state`. A slot that
/// holds a pipeline already is kept; when one fails, the ones made before it stay.
///
/// # Safety
/// `d` must be the device the render pass and the layouts were made on, and no pending command
/// buffer may be recording a draw that replaces these pipelines (none does: they are only
/// added). `slots` must be parallel to `variants`, and `state` must suit the render pass: depth
/// state only for a pass with a depth attachment.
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
        // SAFETY: `d`, the render pass and the layout are valid (caller). The variant's shaders
        // read the same instance inputs (`the_variants_take_the_same_instance_inputs` and
        // `clamped_variants_take_the_same_inputs`; for a depth variant the base's and the
        // paint-order number that `variant.layout` adds:
        // `a_depth_variant_adds_the_sequence_input` against
        // `a_variant_layout_adds_only_the_sequence`; for the colour glyph, whose base reads the
        // darken factor at location 4 so the number is at 5,
        // `colour_glyph_factor_is_four_and_number_five` too), the same
        // `@group`/`@binding` resources (`the_variants_declare_the_same_bindings`,
        // `a_depth_variant_keeps_bindings_and_flat_outputs`) and the same 48-byte push
        // constant block (`every_shader_declares_the_48_byte_push_constant`,
        // `every_depth_variant_validates_and_has_both_stages`) as their base's, all in
        // `tests/shader_layout.rs` and `pipelines/pass_b/tests.rs`, so the base's pipeline layout
        // fits them.
        *slot = unsafe {
            create_pipeline(d, render_pass, layout, variant.words, variant.layout, state)
        }?;
    }
    Ok(())
}

/// A pipeline drawing 4-vertex triangle strips, one per instance, fed by `instances` (see
/// [`InstanceLayout`]), with the blending and depth state of `state`.
///
/// # Safety
/// `d`, `render_pass` and `layout` must be valid, and `state.depth` must be `Some` exactly when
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
    // Viewport and scissor are dynamic so swapchain recreation keeps pipelines.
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
    // SAFETY: every state struct lives until the call returns; the modules
    // may be destroyed once the pipeline exists.
    let result = unsafe { d.create_graphics_pipelines(vk::PipelineCache::null(), &[info], None) };
    // SAFETY: modules are only needed during pipeline creation.
    unsafe {
        d.destroy_shader_module(fs, None);
        d.destroy_shader_module(vs, None);
    }
    first_pipeline(d, result)
}

/// The vertex and fragment modules of `words`; neither is left behind on an error.
///
/// # Safety
/// `d` must be valid.
unsafe fn create_shader_modules(
    d: &ash::Device,
    words: ShaderModuleWords,
) -> Result<(vk::ShaderModule, vk::ShaderModule), RenderError> {
    // SAFETY: valid device; the words are SPIR-V compiled at build time.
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
            // SAFETY: unused module.
            unsafe { d.destroy_shader_module(vs, None) };
            return Err(vk_err(e));
        }
    };
    Ok((vs, fs))
}

/// The Vulkan format of an instance-layout attribute format.
pub(crate) fn vk_format(format: VertexFormat) -> vk::Format {
    match format {
        VertexFormat::F32x4 => vk::Format::R32G32B32A32_SFLOAT,
        VertexFormat::F32 => vk::Format::R32_SFLOAT,
        VertexFormat::U16x4 => vk::Format::R16G16B16A16_UINT,
        VertexFormat::U32 => vk::Format::R32_UINT,
    }
}

/// One vertex attribute per entry of `instances.attrs`, at location `i`, from binding 0.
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

/// The sampler both atlases are read with: the nearest texel, clamped to the edge, with
/// normalised coordinates and one level. The reference renderer's glyph replica samples the
/// same way (`src/testing/reference/shaders.rs`).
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

/// The sampler of glyphs drawn scaled (binding 2 of the atlas set): the same as
/// [`atlas_sampler_info`] with linear filtering. A glyph whose quad size differs from its
/// source rectangle's takes it (the glyph shaders derive that from the instance), and the
/// atlas packer's empty pixel around every entry keeps the filter's extra texel from reading a
/// neighbour.
fn linear_atlas_sampler_info() -> vk::SamplerCreateInfo<'static> {
    atlas_sampler_info()
        .mag_filter(vk::Filter::LINEAR)
        .min_filter(vk::Filter::LINEAR)
}

/// The atlas set's three bindings, read by the fragment stage: the atlas image (0), the
/// nearest-texel sampler (1) and the linear sampler (2). The glyph shaders declare the same
/// numbers (`tests/shader_layout.rs` checks it).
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

/// The descriptor sets of the atlas pool: one for the grey atlas and one for the colour atlas.
const ATLAS_SETS: u32 = 2;

/// What a pool holds `sets` sets of the atlas layout with: for each descriptor type, the
/// descriptors of that type in one set ([`atlas_set_bindings`]) times `sets`.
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

/// The one colour attachment's blending. The reference renderer blends the same way
/// (`src/testing/reference/blend.rs`).
fn premultiplied_over() -> [vk::PipelineColorBlendAttachmentState; 1] {
    // Premultiplied "over"; the sRGB attachment encodes the linear result.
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

/// The one pipeline `result` made, or its error after destroying any it made in part.
fn first_pipeline(
    d: &ash::Device,
    result: Result<Vec<vk::Pipeline>, (Vec<vk::Pipeline>, vk::Result)>,
) -> Result<vk::Pipeline, RenderError> {
    match result {
        Ok(p) => Ok(p[0]),
        Err((partial, e)) => {
            for p in partial {
                // SAFETY: failed creation; null handles are ignored.
                unsafe { d.destroy_pipeline(p, None) };
            }
            Err(vk_err(e))
        }
    }
}

#[cfg(test)]
mod tests;
