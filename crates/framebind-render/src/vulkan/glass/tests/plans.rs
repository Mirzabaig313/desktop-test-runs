//! What the passes, the pipelines and the device check are made of, as plain values: no device.

use ash::vk;

use super::super::SPAN_START;
use super::super::image::{DRAWN_FORMAT, ImagePlan, LEVEL_FORMAT, REST_LAYOUT, USAGE, image_info};
use super::super::passes::{Start, attachment, dependencies, whole_tiles};
use super::super::pipelines::{BACKDROP_KINDS, BOTH_STAGES, sampler_info, set_bindings};
use super::super::support::{Support, longest_side};
use crate::clip::PixelRect;
use crate::geometry::Size;
use crate::glass::DEEPEST_LEVEL;
use crate::shaders::PictureForm;
use crate::shaders::ShaderModuleWords;
use crate::shaders::glass::{
    BACKDROP, BLUR_DOWN, BLUR_SHRINK, BLUR_UP, GLASS, GLASS_DEPTH, picture_backdrop,
};
use crate::vulkan::timing::TimestampClock;

#[test]
fn every_pass_ends_ready_to_be_sampled() {
    use vk::AttachmentLoadOp as Load;
    for (start, load_op, initial_layout) in [
        // The old content is not looked at, whatever layout it is in.
        (Start::Replace, Load::CLEAR, vk::ImageLayout::UNDEFINED),
        (Start::ClearArea, Load::CLEAR, REST_LAYOUT),
        (Start::Keep, Load::LOAD, REST_LAYOUT),
    ] {
        for format in [LEVEL_FORMAT, DRAWN_FORMAT] {
            let plan = attachment(format, start);
            assert_eq!(
                (plan.load_op, plan.initial_layout),
                (load_op, initial_layout)
            );
            assert_eq!(plan.store_op, vk::AttachmentStoreOp::STORE, "{start:?}");
            assert_eq!((plan.format, plan.final_layout), (format, REST_LAYOUT));
        }
    }
}

#[test]
fn a_pass_waits_for_reads_and_shows_its_writes() {
    let [before, after] = dependencies();
    let written = vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT;
    let sampled = vk::PipelineStageFlags::FRAGMENT_SHADER;
    // Before: the composite of the frame in flight samples what this pass is about to write, in the fragment
    // stage, which is logically earlier than the one waited for.
    assert_eq!(
        (before.src_subpass, before.dst_subpass),
        (vk::SUBPASS_EXTERNAL, 0)
    );
    assert_eq!(before.src_stage_mask, written);
    assert_eq!(before.dst_stage_mask, written);
    assert!(
        before
            .src_access_mask
            .contains(vk::AccessFlags::COLOR_ATTACHMENT_WRITE)
    );
    let uses = vk::AccessFlags::COLOR_ATTACHMENT_READ | vk::AccessFlags::COLOR_ATTACHMENT_WRITE;
    assert_eq!(before.dst_access_mask, uses);
    // After: the next pass and the composite sample what it wrote.
    assert_eq!(
        (after.src_subpass, after.dst_subpass),
        (0, vk::SUBPASS_EXTERNAL)
    );
    assert_eq!(
        (after.src_stage_mask, after.dst_stage_mask),
        (written, sampled)
    );
    assert_eq!(
        after.src_access_mask,
        vk::AccessFlags::COLOR_ATTACHMENT_WRITE
    );
    assert_eq!(after.dst_access_mask, vk::AccessFlags::SHADER_READ);
}

#[test]
fn the_glass_time_starts_after_the_frame_before() {
    assert_eq!(SPAN_START, vk::PipelineStageFlags::BOTTOM_OF_PIPE);
}

#[test]
fn a_pass_covers_whole_tiles() {
    let page = Size { w: 1280, h: 384 };
    let covered = |[x, y, w, h]: [u32; 4]| {
        let area = whole_tiles(PixelRect { x, y, w, h }, page);
        [area.x, area.y, area.w, area.h]
    };
    assert_eq!(covered([0, 0, 1, 65]), [0, 0, 64, 128]);
    assert_eq!(
        covered([0, 0, 1268, 384]),
        [0, 0, 1280, 384],
        "to the page's edge"
    );
    assert_eq!(covered([0, 0, 640, 128]), [0, 0, 640, 128], "whole already");
    // One of two surfaces' places.
    assert_eq!(covered([65, 128, 100, 40]), [64, 128, 128, 64]);
}

#[test]
fn images_are_drawn_on_and_sampled_alone() {
    let both = vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::SAMPLED;
    assert_eq!(USAGE, both);
}

#[test]
fn the_page_alone_lists_its_two_formats() {
    // `drawn`: the page, which has a view of each format.
    for (drawn, lists, chained) in [
        (true, true, true),
        (true, false, false),
        (false, true, false),
    ] {
        let plan = ImagePlan {
            size: Size { w: 128, h: 128 },
            mips: 1,
            drawn,
        };
        let formats = [LEVEL_FORMAT, DRAWN_FORMAT];
        let mut list = vk::ImageFormatListCreateInfo::default().view_formats(&formats);
        let info = image_info(plan, lists, &mut list);
        assert_eq!(!info.p_next.is_null(), chained, "{drawn} {lists}");
        let two_views = info.flags.contains(vk::ImageCreateFlags::MUTABLE_FORMAT);
        assert_eq!(two_views, drawn);
    }
}

#[test]
fn an_image_is_no_longer_than_its_framebuffer() {
    let limits = |image, width, height| {
        longest_side(&vk::PhysicalDeviceLimits {
            max_image_dimension2_d: image,
            max_framebuffer_width: width,
            max_framebuffer_height: height,
            ..Default::default()
        })
    };
    assert_eq!(limits(4096, 8192, 8192), 4096);
    assert_eq!(limits(16384, 4096, 8192), 4096);
    assert_eq!(limits(16384, 8192, 4096), 4096);
}

#[test]
fn the_sampler_mixes_two_rungs() {
    let info = sampler_info();
    let linear = vk::Filter::LINEAR;
    assert_eq!((info.mag_filter, info.min_filter), (linear, linear));
    assert_eq!(info.mipmap_mode, vk::SamplerMipmapMode::LINEAR);
    // The wide blurs hold levels 1 to the deepest.
    assert_eq!(
        (info.min_lod, info.max_lod),
        (0.0, f32::from(DEEPEST_LEVEL) - 1.0)
    );
    for mode in [info.address_mode_u, info.address_mode_v] {
        assert_eq!(mode, vk::SamplerAddressMode::CLAMP_TO_EDGE);
    }
}

/// The bindings the SPIR-V `words` of one stage name, and whether they declare a push block.
fn interface(words: &[u32]) -> (Vec<u32>, bool) {
    // `OpDecorate target Binding value` and `OpVariable type result PushConstant`, by the numbers of the
    // SPIR-V specification.
    const DECORATE: u32 = 71;
    const BINDING: u32 = 33;
    const VARIABLE: u32 = 59;
    const PUSH_CONSTANT: u32 = 9;
    let (mut bindings, mut pushes, mut at) = (Vec::new(), false, 5);
    while at < words.len() {
        let (length, opcode) = ((words[at] >> 16) as usize, words[at] & 0xFFFF);
        let operands = &words[at + 1..at + length];
        match (opcode, operands) {
            (DECORATE, &[_, BINDING, value]) => bindings.push(value),
            (VARIABLE, &[_, _, PUSH_CONSTANT, ..]) => pushes = true,
            _ => {}
        }
        at += length;
    }
    bindings.sort_unstable();
    (bindings, pushes)
}

#[test]
fn every_glass_shader_fits_its_layout() {
    let samplers = [vk::Sampler::null()];
    let layout = set_bindings(&samplers).map(|binding| binding.binding);
    assert_eq!(layout, [0, 2, 3, 4]);
    let check = |name: &str, words: ShaderModuleWords, own_set: &[u32], stages| {
        let (vertex_set, vertex_pushes) = interface(words.vertex);
        let (fragment_set, fragment_pushes) = interface(words.fragment);
        assert!(vertex_set.is_empty(), "{name}: {vertex_set:?}");
        assert_eq!(fragment_set, own_set, "{name}");
        let declared: vk::ShaderStageFlags = stages;
        assert!(
            !vertex_pushes || declared.contains(vk::ShaderStageFlags::VERTEX),
            "{name}"
        );
        assert!(
            !fragment_pushes || declared.contains(vk::ShaderStageFlags::FRAGMENT),
            "{name}"
        );
    };
    for (name, words) in [
        ("shrink", BLUR_SHRINK),
        ("down", BLUR_DOWN),
        ("up", BLUR_UP),
    ] {
        check(name, words, &[0, 2], BOTH_STAGES);
    }
    for (name, words) in [("glass", GLASS), ("glass_depth", GLASS_DEPTH)] {
        check(name, words, &layout, vk::ShaderStageFlags::VERTEX);
    }
    for ((kind, _, sampled), words) in BACKDROP_KINDS.into_iter().zip(BACKDROP) {
        // The atlas set: the atlas, and its samplers for a glyph as it is and one that is scaled.
        let atlas: &[u32] = if sampled { &[0, 1, 2] } else { &[] };
        check(&format!("{kind:?}"), words, atlas, BOTH_STAGES);
    }
    for form in [PictureForm::Unorm, PictureForm::Srgb] {
        // The same set, with the slot's texture in the atlas's place.
        let words = picture_backdrop(form);
        check(&format!("{form:?}"), words, &[0, 1, 2], BOTH_STAGES);
    }
}

/// What a device that runs the pass answers.
fn whole_support() -> Support {
    let every = vk::FormatFeatureFlags::SAMPLED_IMAGE
        | vk::FormatFeatureFlags::SAMPLED_IMAGE_FILTER_LINEAR
        | vk::FormatFeatureFlags::COLOR_ATTACHMENT
        | vk::FormatFeatureFlags::COLOR_ATTACHMENT_BLEND;
    Support {
        level: every,
        drawn: every,
        mips: 13,
        page_side: 4096,
    }
}

#[test]
fn a_device_that_lacks_a_need_draws_no_glass() {
    let whole = whole_support();
    let clock = TimestampClock::for_device(true, 64, 1.0);
    assert!(clock.is_some());
    assert!(whole.draws_glass(clock));
    assert!(!whole.draws_glass(None), "no GPU time, so no budget");
    let lacks = |feature: vk::FormatFeatureFlags| whole.level & !feature;
    for (what, support) in [
        (
            "sampled",
            Support {
                level: lacks(vk::FormatFeatureFlags::SAMPLED_IMAGE),
                ..whole
            },
        ),
        (
            "the linear filter",
            Support {
                level: lacks(vk::FormatFeatureFlags::SAMPLED_IMAGE_FILTER_LINEAR),
                ..whole
            },
        ),
        (
            "the attachment",
            Support {
                level: lacks(vk::FormatFeatureFlags::COLOR_ATTACHMENT),
                ..whole
            },
        ),
        (
            "blending in linear light",
            Support {
                drawn: lacks(vk::FormatFeatureFlags::COLOR_ATTACHMENT_BLEND),
                ..whole
            },
        ),
        ("the mip levels", Support { mips: 5, ..whole }),
        (
            "a second view",
            Support {
                page_side: 0,
                ..whole
            },
        ),
        ("no answer", Support::default()),
    ] {
        assert!(!support.draws_glass(clock), "{what}");
    }
}
