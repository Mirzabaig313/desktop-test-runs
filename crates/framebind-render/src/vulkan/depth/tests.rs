use super::*;
use crate::vulkan::pipelines::AttachmentPlan;

const DEVICE_LOCAL: u32 = vk::MemoryPropertyFlags::DEVICE_LOCAL.as_raw();
const HOST_VISIBLE: u32 = vk::MemoryPropertyFlags::HOST_VISIBLE.as_raw();
const HOST_COHERENT: u32 = vk::MemoryPropertyFlags::HOST_COHERENT.as_raw();
const LAZILY_ALLOCATED: u32 = vk::MemoryPropertyFlags::LAZILY_ALLOCATED.as_raw();

/// The memory types of a phone with a tile-based GPU: device local, host visible, and a lazily
/// allocated device-local type (the Pixel 6's `propertyFlags` 17) last.
fn phone_types() -> [u32; 4] {
    [
        DEVICE_LOCAL,
        HOST_VISIBLE | HOST_COHERENT,
        HOST_VISIBLE | HOST_COHERENT | DEVICE_LOCAL,
        DEVICE_LOCAL | LAZILY_ALLOCATED,
    ]
}

#[test]
fn lazy_memory_and_d16_choose_depth() {
    let all = 0b1111;
    assert_eq!(
        depth_mode(&phone_types(), all, true),
        DepthMode::Depth { memory_type: 3 }
    );
}

#[test]
fn no_lazy_memory_chooses_runs() {
    let types = [DEVICE_LOCAL, HOST_VISIBLE | HOST_COHERENT];
    assert_eq!(depth_mode(&types, 0b11, true), DepthMode::Runs);
    assert_eq!(depth_mode(&[], 0, true), DepthMode::Runs);
}

#[test]
fn a_lazy_type_outside_the_bits_chooses_runs() {
    // The device has a lazily allocated type (3), but a transient D16 image may not use it.
    assert_eq!(depth_mode(&phone_types(), 0b0111, true), DepthMode::Runs);
    // A lazy type the image may use is found past types it may not.
    assert_eq!(
        depth_mode(&phone_types(), 0b1000, true),
        DepthMode::Depth { memory_type: 3 }
    );
}

#[test]
fn no_d16_attachment_chooses_runs() {
    assert_eq!(depth_mode(&phone_types(), 0b1111, false), DepthMode::Runs);
}

#[test]
fn the_first_allowed_lazy_type_is_chosen() {
    let types = [
        DEVICE_LOCAL,
        DEVICE_LOCAL | LAZILY_ALLOCATED,
        DEVICE_LOCAL | LAZILY_ALLOCATED,
    ];
    assert_eq!(
        depth_mode(&types, 0b110, true),
        DepthMode::Depth { memory_type: 1 }
    );
    assert_eq!(
        depth_mode(&types, 0b100, true),
        DepthMode::Depth { memory_type: 2 }
    );
}

#[test]
fn the_lab_key_forces_runs() {
    let (types, all) = (phone_types(), 0b1111);
    assert_eq!(
        choose_depth_mode(DepthRequest::Device, &types, all, true),
        DepthMode::Depth { memory_type: 3 },
        "no force: the device decides"
    );
    assert_eq!(
        choose_depth_mode(DepthRequest::ForceRuns, &types, all, true),
        DepthMode::Runs,
        "forced runs on a device that has depth"
    );
}

#[test]
fn depth_memory_is_lazily_allocated_only() {
    let types = phone_types();
    assert!(is_lazily_allocated(&types, 3));
    for other in 0..3 {
        assert!(!is_lazily_allocated(&types, other), "type {other}");
    }
    assert!(!is_lazily_allocated(&types, 4), "past the types");
    assert!(!is_lazily_allocated(&[], 0));
}

#[test]
fn an_allowed_lazy_type_is_returned() {
    let types = phone_types();
    // The type the image may use and that is lazily allocated comes back as the index to
    // allocate from.
    assert_eq!(depth_memory_type(&types, 3, 0b1111).ok(), Some(3));
    assert_eq!(depth_memory_type(&types, 3, 0b1000).ok(), Some(3));
}

#[test]
fn a_type_that_is_not_lazy_is_refused() {
    let types = phone_types();
    for other in 0..3 {
        assert!(depth_memory_type(&types, other, 0b1111).is_err(), "{other}");
    }
}

#[test]
fn a_type_outside_the_image_bits_is_refused() {
    // Lazy, but the image's `memoryTypeBits` does not have it.
    assert!(depth_memory_type(&phone_types(), 3, 0b0111).is_err());
    assert!(depth_memory_type(&phone_types(), 3, 0).is_err());
}

#[test]
fn a_memory_type_past_the_types_is_refused() {
    let types = phone_types();
    assert!(depth_memory_type(&types, 4, u32::MAX).is_err());
    assert!(depth_memory_type(&types, 32, u32::MAX).is_err());
    assert!(depth_memory_type(&types, u32::MAX, u32::MAX).is_err());
    assert!(depth_memory_type(&[], 0, u32::MAX).is_err(), "no types");
    // A lazy type at index 32 or more is out of reach of the 32-bit mask.
    let many = [LAZILY_ALLOCATED; 40];
    assert!(depth_memory_type(&many, 33, u32::MAX).is_err());
    assert!(depth_memory_type(&many, 31, u32::MAX).is_ok());
}

#[test]
fn the_depth_pass_clears_and_discards_depth() {
    let format = vk::Format::B8G8R8A8_SRGB;
    let plan = depth_pass_plan(format);
    // Attachment 0 is the colour attachment of today's pass.
    assert_eq!(
        plan.attachments[0],
        AttachmentPlan::colour(format, vk::ImageLayout::PRESENT_SRC_KHR)
    );
    // Attachment 1 is D16, cleared on load and not kept.
    let depth = plan.attachments[1];
    assert_eq!(depth.format, vk::Format::D16_UNORM);
    assert_eq!(depth.samples, vk::SampleCountFlags::TYPE_1);
    assert_eq!(depth.load_op, vk::AttachmentLoadOp::CLEAR);
    assert_eq!(depth.store_op, vk::AttachmentStoreOp::DONT_CARE);
    assert_eq!(depth.stencil_load_op, vk::AttachmentLoadOp::DONT_CARE);
    assert_eq!(depth.stencil_store_op, vk::AttachmentStoreOp::DONT_CARE);
    assert_eq!(depth.initial_layout, vk::ImageLayout::UNDEFINED);
    assert_eq!(
        depth.final_layout,
        vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL
    );
    // The clear is 1.0 (the far plane), which a depth test of LESS needs.
    assert_eq!(DEPTH_CLEAR_VALUE, 1.0);
}

#[test]
fn the_dependency_covers_depth_tests() {
    let dependency = depth_pass_plan(vk::Format::R8G8B8A8_SRGB).dependency;
    assert_eq!(dependency.src_subpass, vk::SUBPASS_EXTERNAL);
    assert_eq!(dependency.dst_subpass, 0);
    let tests =
        vk::PipelineStageFlags::EARLY_FRAGMENT_TESTS | vk::PipelineStageFlags::LATE_FRAGMENT_TESTS;
    let colour = vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT;
    for (side, stages) in [
        ("src", dependency.src_stage_mask),
        ("dst", dependency.dst_stage_mask),
    ] {
        assert!(stages.contains(tests | colour), "{side} stages {stages:?}");
    }
    assert!(
        dependency
            .dst_access_mask
            .contains(vk::AccessFlags::DEPTH_STENCIL_ATTACHMENT_WRITE),
        "the pass's external dependency orders the depth clear and writes after the last use"
    );
    assert!(
        dependency
            .dst_access_mask
            .contains(vk::AccessFlags::COLOR_ATTACHMENT_WRITE),
        "the colour writes still do"
    );
    // The colour half is today's dependency: nothing was taken away.
    let today = AttachmentPlan::colour(vk::Format::R8G8B8A8_SRGB, vk::ImageLayout::PRESENT_SRC_KHR)
        .dependency();
    assert!(dependency.src_stage_mask.contains(today.src_stage_mask));
    assert!(dependency.dst_stage_mask.contains(today.dst_stage_mask));
    assert!(dependency.dst_access_mask.contains(today.dst_access_mask));
}

#[test]
fn every_swapchain_image_gets_a_depth_image() {
    // `DepthTargets::fill` makes an image and a framebuffer for each view this picks.
    for images in 1..=8 {
        let views = vec![vk::ImageView::null(); images];
        assert_eq!(views_with_depth(&views).len(), images);
    }
    assert!(views_with_depth(&[]).is_empty());
}

#[test]
fn a_depth_image_is_transient_d16() {
    let extent = vk::Extent2D {
        width: 1220,
        height: 2712,
    };
    let info = depth_image_info(extent);
    assert_eq!(info.format, vk::Format::D16_UNORM);
    assert_eq!(
        info.extent,
        vk::Extent3D {
            width: 1220,
            height: 2712,
            depth: 1
        }
    );
    assert_eq!(
        info.usage,
        vk::ImageUsageFlags::TRANSIENT_ATTACHMENT | vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT
    );
    assert_eq!(info.tiling, vk::ImageTiling::OPTIMAL);
    assert_eq!(info.samples, vk::SampleCountFlags::TYPE_1);
    assert_eq!((info.mip_levels, info.array_layers), (1, 1));
    assert_eq!(info.sharing_mode, vk::SharingMode::EXCLUSIVE);
    assert_eq!(info.image_type, vk::ImageType::TYPE_2D);
    assert_eq!(info.initial_layout, vk::ImageLayout::UNDEFINED);
}
