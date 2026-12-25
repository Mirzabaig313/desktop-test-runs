//! The picture pipelines: one for each pipeline set of the colour-only pass and one for pass B,
//! in the colour form the backend chose at start. `Pipelines` makes each one with its set (the
//! interpolated one with today's pipelines, the position and clamped ones with their sets, pass
//! B's with the depth groups), with the glyph pipeline layout, so a set that exists always has its
//! picture pipeline.

use std::mem::{offset_of, size_of};

use ash::vk;

use crate::instances::PictureInstance;
use crate::pipelines::{F1, F4, InstanceLayout, PICTURE_LAYOUT, PipelineSet, U1};
use crate::shaders::{PictureForm, ShaderModuleWords};

/// The picture's attributes and its paint-order number at byte 68, as location 6, for pass B's
/// depth variant (`picture_depth.wgsl`).
pub(crate) const PICTURE_DEPTH_LAYOUT: InstanceLayout = InstanceLayout {
    stride: size_of::<PictureInstance>(),
    attrs: &[
        (F4, offset_of!(PictureInstance, bounds)),
        (F4, offset_of!(PictureInstance, uv)),
        (F4, offset_of!(PictureInstance, radii)),
        (F4, offset_of!(PictureInstance, clip)),
        (F1, offset_of!(PictureInstance, opacity)),
        (F1, offset_of!(PictureInstance, color_factor)),
        (U1, offset_of!(PictureInstance, sequence)),
    ],
};

/// One picture pipeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::vulkan) enum PictureVariant {
    /// The interpolated set's.
    Interpolated,
    /// The position set's.
    Position,
    /// The clamped set's.
    Clamped,
    /// Pass B's depth-testing pipeline.
    Depth,
}

impl PictureVariant {
    /// The variants in the order of [`PicturePipelines`]' slots.
    const ALL: [PictureVariant; 4] = [
        PictureVariant::Interpolated,
        PictureVariant::Position,
        PictureVariant::Clamped,
        PictureVariant::Depth,
    ];

    fn slot(self) -> usize {
        match self {
            PictureVariant::Interpolated => 0,
            PictureVariant::Position => 1,
            PictureVariant::Clamped => 2,
            PictureVariant::Depth => 3,
        }
    }
}

/// The four picture pipelines of one colour form; a null handle for one not made yet.
pub(in crate::vulkan) struct PicturePipelines {
    form: PictureForm,
    pipelines: [vk::Pipeline; 4],
}

impl PicturePipelines {
    /// No pipeline made, in `form`.
    pub(in crate::vulkan) fn null(form: PictureForm) -> Self {
        Self {
            form,
            pipelines: [vk::Pipeline::null(); 4],
        }
    }

    /// The shaders of `variant` in this form.
    pub(in crate::vulkan) fn words(&self, variant: PictureVariant) -> ShaderModuleWords {
        let shaders = self.form.shaders();
        match variant {
            PictureVariant::Interpolated => shaders.interpolated,
            PictureVariant::Position => shaders.position,
            PictureVariant::Clamped => shaders.clamped,
            PictureVariant::Depth => shaders.depth,
        }
    }

    /// The instance layout of `variant`: pass B's reads the paint-order number too.
    pub(in crate::vulkan) fn layout(variant: PictureVariant) -> &'static InstanceLayout {
        match variant {
            PictureVariant::Depth => &PICTURE_DEPTH_LAYOUT,
            _ => &PICTURE_LAYOUT,
        }
    }

    /// The pipeline of `variant`, null before it is made.
    pub(in crate::vulkan) fn get(&self, variant: PictureVariant) -> vk::Pipeline {
        self.pipelines[variant.slot()]
    }

    /// Keeps `pipeline` as `variant`'s.
    pub(in crate::vulkan) fn put(&mut self, variant: PictureVariant, pipeline: vk::Pipeline) {
        self.pipelines[variant.slot()] = pipeline;
    }

    /// The picture pipeline of the colour-only pass's `set`.
    pub(in crate::vulkan) fn for_set(&self, set: PipelineSet) -> vk::Pipeline {
        self.get(match set {
            PipelineSet::Interpolated => PictureVariant::Interpolated,
            PipelineSet::Position => PictureVariant::Position,
            PipelineSet::Clamped => PictureVariant::Clamped,
        })
    }

    /// Destroys every pipeline made; null handles are ignored.
    ///
    /// # Safety
    /// No submission that is pending or not finished uses them, and `d` made them.
    pub(in crate::vulkan) unsafe fn destroy(&mut self, d: &ash::Device) {
        for variant in PictureVariant::ALL {
            // SAFETY: the caller's duty; a null handle is ignored.
            unsafe { d.destroy_pipeline(self.get(variant), None) };
            self.put(variant, vk::Pipeline::null());
        }
    }
}
