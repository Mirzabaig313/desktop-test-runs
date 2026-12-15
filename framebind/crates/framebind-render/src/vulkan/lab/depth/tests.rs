use ash::vk::{self, Handle};

use super::*;
use crate::vulkan::depth::{depth_image_info, depth_pass_plan};
use crate::vulkan::pipelines::AttachmentPlan;

const DEVICE_LOCAL: u32 = vk::MemoryPropertyFlags::DEVICE_LOCAL.as_raw();
const HOST_VISIBLE: u32 = vk::MemoryPropertyFlags::HOST_VISIBLE.as_raw();
const HOST_COHERENT: u32 = vk::MemoryPropertyFlags::HOST_COHERENT.as_raw();
const LAZILY_ALLOCATED: u32 = vk::MemoryPropertyFlags::LAZILY_ALLOCATED.as_raw();

/// The memory types of a phone with a tile-based GPU: three ordinary types and a lazily allocated
/// device-local type last.
fn phone_types() -> [u32; 4] {
    [
        DEVICE_LOCAL,
        HOST_VISIBLE | HOST_COHERENT,
        HOST_VISIBLE | HOST_COHERENT | DEVICE_LOCAL,
        DEVICE_LOCAL | LAZILY_ALLOCATED,
    ]
}

#[test]
fn the_lab_pass_matches_the_depth_pass() {
    let format = vk::Format::B8G8R8A8_SRGB;
    let main = depth_pass_plan(format);
    let lab = lab_depth_pass_plan(format);
    // The lab's colour attachment ends in the layout the lab draws in; every other field of
    // it, which render pass compatibility and the pipelines read, is the swapchain's.
    assert_eq!(
        lab.attachments[0].final_layout,
        vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL
    );
    assert_ne!(
        lab.attachments[0].final_layout,
        main.attachments[0].final_layout
    );
    let alike = AttachmentPlan {
        final_layout: main.attachments[0].final_layout,
        ..lab.attachments[0]
    };
    assert_eq!(alike, main.attachments[0]);
    // The depth attachment and the dependency are the swapchain pass's own.
    assert_eq!(lab.attachments[1], main.attachments[1]);
    let (a, b) = (lab.dependency, main.dependency);
    assert_eq!(
        (a.src_subpass, a.dst_subpass),
        (b.src_subpass, b.dst_subpass)
    );
    assert_eq!(
        (a.src_stage_mask, a.dst_stage_mask),
        (b.src_stage_mask, b.dst_stage_mask)
    );
    assert_eq!(
        (a.src_access_mask, a.dst_access_mask),
        (b.src_access_mask, b.dst_access_mask)
    );
    assert_eq!(a.dependency_flags, b.dependency_flags);
}

#[test]
fn the_lab_depth_is_lazy_and_transient() {
    let types = phone_types();
    // The create info is the one every depth image has: transient D16.
    let info = depth_image_info(vk::Extent2D {
        width: 1268,
        height: 2756,
    });
    assert_eq!(info.format, vk::Format::D16_UNORM);
    assert_eq!(
        info.usage,
        vk::ImageUsageFlags::TRANSIENT_ATTACHMENT | vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT
    );
    // The memory is the mode's lazily allocated type and no other.
    assert_eq!(
        lab_depth_memory(DepthMode::Depth { memory_type: 3 }, &types),
        Some(3)
    );
    for other in [0, 1, 2, 4, 32] {
        let mode = DepthMode::Depth { memory_type: other };
        assert_eq!(lab_depth_memory(mode, &types), None, "type {other}");
    }
    let lab = LabDepth {
        pass: vk::RenderPass::null(),
        memory_type: 3,
        memory_flags: types.to_vec(),
    };
    assert_eq!(lab.memory().type_for(0b1000).ok(), Some(3));
    // The image may not use the type, or the type is not lazy: refused.
    assert!(lab.memory().type_for(0b0111).is_err());
    let ordinary = LabDepth {
        memory_type: 0,
        ..lab
    };
    assert!(ordinary.memory().type_for(u32::MAX).is_err());
}

#[test]
fn runs_mode_keeps_the_colour_lab_pass() {
    // No depth pass and no depth image in runs mode, whatever the device has.
    assert_eq!(lab_depth_memory(DepthMode::Runs, &phone_types()), None);
    for layout in [FrameLayout::Plain, FrameLayout::Runs, FrameLayout::Depth] {
        assert!(!target_wants_depth(layout, false), "{layout:?}");
    }
    // A target with no depth half is drawn in the colour-only pass.
    let colour = (vk::RenderPass::from_raw(1), vk::Framebuffer::from_raw(2));
    assert_eq!(
        lab_pass_of(colour, None),
        LabPass {
            render_pass: colour.0,
            framebuffer: colour.1,
            with_depth: false
        }
    );
}

#[test]
fn a_depth_half_draws_in_the_depth_pass() {
    let colour = (vk::RenderPass::from_raw(1), vk::Framebuffer::from_raw(2));
    let depth = LabPass {
        render_pass: vk::RenderPass::from_raw(3),
        framebuffer: vk::Framebuffer::from_raw(4),
        with_depth: true,
    };
    assert_eq!(lab_pass_of(colour, Some(depth)), depth);
}

#[test]
fn rotation_depth_follows_the_mode() {
    let depth = DepthMode::Depth { memory_type: 3 };
    assert!(rotation_wants_depth(depth, true));
    // The mode fell back to runs after the lab was made: no frame is a depth frame, so a rotation
    // image gets no depth half.
    assert!(!rotation_wants_depth(DepthMode::Runs, true));
    // No lab depth pass to draw it with.
    assert!(!rotation_wants_depth(depth, false));
    assert!(!rotation_wants_depth(DepthMode::Runs, false));
}

#[test]
fn only_a_depth_frame_gets_a_depth_image() {
    assert!(target_wants_depth(FrameLayout::Depth, true));
    assert!(!target_wants_depth(FrameLayout::Plain, true));
    assert!(!target_wants_depth(FrameLayout::Runs, true));
}
