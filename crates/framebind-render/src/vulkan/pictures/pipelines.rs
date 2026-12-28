//! The picture pipelines, one for each pipeline set and one for pass B. `Pipelines` makes each
//! together with its set.

use std::mem::{offset_of, size_of};

use ash::vk;

use crate::instances::PictureInstance;
use crate::pipelines::{F1, F4, InstanceLayout, PICTURE_LAYOUT, PipelineSet, U1};
use crate::shaders::{PictureForm, ShaderModuleWords};

/// [`PICTURE_LAYOUT`] with the paint-order number, for `picture_depth.wgsl`.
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::vulkan) enum PictureVariant {
    /// [`PipelineSet::Interpolated`].
    Interpolated,
    /// [`PipelineSet::Position`].
    Position,
    /// [`PipelineSet::Clamped`].
    Clamped,
    /// Pass B, which tests depth.
    Depth,
}

impl PictureVariant {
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

/// The picture pipelines in one colour form. Null until made.
pub(in crate::vulkan) struct PicturePipelines {
    form: PictureForm,
    pipelines: [vk::Pipeline; 4],
}

impl PicturePipelines {
    pub(in crate::vulkan) fn null(form: PictureForm) -> Self {
        Self {
            form,
            pipelines: [vk::Pipeline::null(); 4],
        }
    }

    pub(in crate::vulkan) fn words(&self, variant: PictureVariant) -> ShaderModuleWords {
        let shaders = self.form.shaders();
        match variant {
            PictureVariant::Interpolated => shaders.interpolated,
            PictureVariant::Position => shaders.position,
            PictureVariant::Clamped => shaders.clamped,
            PictureVariant::Depth => shaders.depth,
        }
    }

    pub(in crate::vulkan) fn layout(variant: PictureVariant) -> &'static InstanceLayout {
        match variant {
            PictureVariant::Depth => &PICTURE_DEPTH_LAYOUT,
            _ => &PICTURE_LAYOUT,
        }
    }

    pub(in crate::vulkan) fn get(&self, variant: PictureVariant) -> vk::Pipeline {
        self.pipelines[variant.slot()]
    }

    pub(in crate::vulkan) fn put(&mut self, variant: PictureVariant, pipeline: vk::Pipeline) {
        self.pipelines[variant.slot()] = pipeline;
    }

    /// The pipeline that goes with `set`.
    pub(in crate::vulkan) fn for_set(&self, set: PipelineSet) -> vk::Pipeline {
        self.get(match set {
            PipelineSet::Interpolated => PictureVariant::Interpolated,
            PipelineSet::Position => PictureVariant::Position,
            PipelineSet::Clamped => PictureVariant::Clamped,
        })
    }

    /// # Safety
    /// `d` made the pipelines, and no submission uses them.
    pub(in crate::vulkan) unsafe fn destroy(&mut self, d: &ash::Device) {
        for variant in PictureVariant::ALL {
            // SAFETY: this function's contract. Null handles are ignored.
            unsafe { d.destroy_pipeline(self.get(variant), None) };
            self.put(variant, vk::Pipeline::null());
        }
    }
}
