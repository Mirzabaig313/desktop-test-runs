use super::*;

fn region(x: u32, y: u32, w: u32, h: u32) -> TextureUpload {
    TextureUpload::Region {
        x,
        y,
        w,
        h,
        data: vec![7; (w * h) as usize],
    }
}

fn picture_release(slot: u32) -> TextureUpload {
    TextureUpload::Picture(crate::backend::PictureUpload::Release {
        slot: crate::backend::TextureSlot::new(slot),
    })
}

#[test]
fn picture_steps_stay_queued_and_unplanned() {
    let mut pending = vec![picture_release(1), region(0, 0, 1, 1)];
    let new = vec![
        TextureUpload::Resize(64),
        picture_release(2),
        TextureUpload::Clear,
        picture_release(3),
    ];
    queue_uploads(&mut pending, new, 4096);
    assert_eq!(
        pending,
        [
            picture_release(1),
            TextureUpload::Resize(64),
            picture_release(2),
            TextureUpload::Clear,
            picture_release(3),
        ],
        "the resize drops the region before it, not the picture steps"
    );
    let plan = plan_uploads(&pending, Atlas::Grey, None, 4096, 0);
    assert_eq!(plan.resize, Some(64));
    assert!(plan.regions.is_empty() && plan.warnings.is_empty());
}

#[test]
fn queued_uploads_keep_only_the_last_resize_and_what_follows() {
    let mut pending = vec![TextureUpload::Resize(256), region(0, 0, 2, 2)];
    queue_uploads(&mut pending, vec![region(1, 1, 2, 2)], 4096);
    assert_eq!(pending.len(), 3, "no newer resize: nothing dropped");
    queue_uploads(
        &mut pending,
        vec![
            TextureUpload::Resize(512),
            region(0, 0, 3, 3),
            region(3, 4, 5, 6),
        ],
        4096,
    );
    assert_eq!(
        pending,
        [
            TextureUpload::Resize(512),
            region(0, 0, 3, 3),
            region(3, 4, 5, 6)
        ]
    );
}

#[test]
fn skipped_frames_do_not_grow_the_queue() {
    let mut pending = Vec::new();
    for _ in 0..100 {
        queue_uploads(
            &mut pending,
            vec![TextureUpload::Resize(64), region(0, 0, 4, 4)],
            4096,
        );
    }
    assert_eq!(pending, [TextureUpload::Resize(64), region(0, 0, 4, 4)]);
}

#[test]
fn an_invalid_resize_does_not_drop_the_queue() {
    let mut pending = vec![TextureUpload::Resize(64), region(0, 0, 64, 64)];
    queue_uploads(&mut pending, vec![TextureUpload::Resize(0)], 4096);
    queue_uploads(&mut pending, vec![TextureUpload::Resize(9000)], 4096);
    assert_eq!(pending.len(), 4);
    let plan = plan_uploads(&pending, Atlas::Grey, None, 4096, 0);
    assert_eq!(plan.resize, Some(64));
    assert_eq!(plan.regions.len(), 1);
}

#[test]
fn a_clear_drops_the_regions_before_it() {
    // On the current texture: the regions before the clear are not copied.
    let uploads = [region(0, 0, 2, 2), TextureUpload::Clear, region(1, 1, 2, 2)];
    let plan = plan_uploads(&uploads, Atlas::Grey, Some(64), 4096, 0);
    assert_eq!((plan.resize, plan.clear), (None, true));
    assert_eq!(plan.regions.len(), 1);
    assert_eq!((plan.regions[0].x, plan.regions[0].offset), (1, 0));
    assert_eq!(plan.staging_bytes, 4, "no bytes for the clear");
    // A resize then a clear (an atlas shrunk and wiped): a new texture, cleared.
    let uploads = [
        region(0, 0, 2, 2),
        TextureUpload::Resize(16),
        TextureUpload::Clear,
    ];
    let plan = plan_uploads(&uploads, Atlas::Grey, Some(64), 4096, 0);
    assert_eq!((plan.resize, plan.clear), (Some(16), true));
    assert!(plan.regions.is_empty() && plan.warnings.is_empty());
    // A resize after a clear replaces the texture it cleared.
    let uploads = [
        TextureUpload::Clear,
        TextureUpload::Resize(128),
        region(0, 0, 128, 128),
    ];
    let plan = plan_uploads(&uploads, Atlas::Grey, Some(64), 4096, 0);
    assert_eq!((plan.resize, plan.clear), (Some(128), false));
    assert_eq!(plan.regions.len(), 1);
    // Each atlas reads its own clear.
    let uploads = [TextureUpload::ColorClear];
    assert!(!plan_uploads(&uploads, Atlas::Grey, Some(64), 4096, 0).clear);
    assert!(plan_uploads(&uploads, Atlas::Color, Some(64), 4096, 0).clear);
    // With no texture there is nothing to clear.
    let uploads = [TextureUpload::Clear];
    let plan = plan_uploads(&uploads, Atlas::Grey, None, 4096, 0);
    assert!(!plan.clear);
    assert_eq!(plan.warnings, [WARN_REGION_BEFORE_RESIZE]);
}

#[test]
fn queued_regions_before_a_clear_are_dropped() {
    // Frames are being skipped when the atlas is wiped: what the clear overwrites goes at
    // once, the resize before it stays (the backend learns the size only from it).
    let mut pending = vec![
        TextureUpload::Resize(256),
        region(0, 0, 256, 256),
        color_region(0, 0, 2, 2),
        region(1, 1, 2, 2),
    ];
    queue_uploads(
        &mut pending,
        vec![TextureUpload::Clear, region(3, 3, 1, 1)],
        4096,
    );
    assert_eq!(
        pending,
        [
            TextureUpload::Resize(256),
            color_region(0, 0, 2, 2),
            TextureUpload::Clear,
            region(3, 3, 1, 1),
        ]
    );
}

#[test]
fn region_before_any_resize_is_ignored_with_a_warning() {
    let uploads = [region(0, 0, 2, 2)];
    let plan = plan_uploads(&uploads, Atlas::Grey, None, 4096, 0);
    assert_eq!(plan.resize, None);
    assert!(plan.regions.is_empty());
    assert_eq!(plan.warnings, [WARN_REGION_BEFORE_RESIZE]);
}

#[test]
fn last_resize_wins_and_drops_earlier_regions() {
    let uploads = [
        TextureUpload::Resize(256),
        region(0, 0, 256, 256),
        TextureUpload::Resize(512),
        region(0, 0, 512, 512),
        region(3, 4, 5, 6),
    ];
    let plan = plan_uploads(&uploads, Atlas::Grey, None, 4096, 0);
    assert_eq!(plan.resize, Some(512));
    assert_eq!(plan.regions.len(), 2);
    assert_eq!(plan.regions[0].offset, 0);
    // 512*512 is a multiple of 4; the next region starts right after it.
    assert_eq!(plan.regions[1].offset, 512 * 512);
    assert_eq!((plan.regions[1].x, plan.regions[1].w), (3, 5));
    assert_eq!(plan.staging_bytes, 512 * 512 + 30);
    assert!(plan.warnings.is_empty());
}

#[test]
fn staging_offsets_are_four_byte_aligned() {
    let uploads = [region(0, 0, 3, 1), region(0, 1, 1, 1)];
    let plan = plan_uploads(&uploads, Atlas::Grey, Some(16), 4096, 0);
    assert_eq!(plan.regions[1].offset, 4);
    assert_eq!(plan.staging_bytes, 5);
}

#[test]
fn bad_regions_and_resizes_are_rejected() {
    let short = TextureUpload::Region {
        x: 0,
        y: 0,
        w: 2,
        h: 2,
        data: vec![0; 3],
    };
    let uploads = [
        region(15, 0, 2, 1),
        region(0, 0, 0, 0),
        short,
        region(u32::MAX, 0, 1, 1),
        TextureUpload::Resize(0),
        TextureUpload::Resize(9000),
    ];
    let plan = plan_uploads(&uploads, Atlas::Grey, Some(16), 4096, 0);
    assert_eq!(plan.resize, None);
    assert!(plan.regions.is_empty());
    assert_eq!(plan.warnings, [WARN_REGION_INVALID, WARN_RESIZE_INVALID]);
}

fn color_region(x: u32, y: u32, w: u32, h: u32) -> TextureUpload {
    TextureUpload::ColorRegion {
        x,
        y,
        w,
        h,
        data: vec![9; (w * h * 4) as usize],
    }
}

#[test]
fn each_atlas_keeps_its_own_last_resize() {
    let mut pending = vec![
        TextureUpload::Resize(64),
        region(0, 0, 2, 2),
        TextureUpload::ColorResize(32),
        color_region(0, 0, 2, 2),
    ];
    // A new color resize drops only the color steps before it.
    queue_uploads(
        &mut pending,
        vec![TextureUpload::ColorResize(64), color_region(1, 1, 1, 1)],
        4096,
    );
    assert_eq!(
        pending,
        [
            TextureUpload::Resize(64),
            region(0, 0, 2, 2),
            TextureUpload::ColorResize(64),
            color_region(1, 1, 1, 1),
        ]
    );
    // And a grey resize only the grey ones.
    queue_uploads(&mut pending, vec![TextureUpload::Resize(128)], 4096);
    assert_eq!(
        pending,
        [
            TextureUpload::ColorResize(64),
            color_region(1, 1, 1, 1),
            TextureUpload::Resize(128),
        ]
    );
}

#[test]
fn plans_read_only_their_atlas() {
    let uploads = [
        TextureUpload::Resize(16),
        region(0, 0, 3, 1),
        TextureUpload::ColorResize(8),
        color_region(0, 0, 2, 2),
        // Grey-sized data is too short for a color region.
        TextureUpload::ColorRegion {
            x: 0,
            y: 0,
            w: 2,
            h: 2,
            data: vec![0; 4],
        },
    ];
    let grey = plan_uploads(&uploads, Atlas::Grey, None, 4096, 0);
    assert_eq!(grey.resize, Some(16));
    assert_eq!(grey.regions.len(), 1);
    assert_eq!(grey.staging_bytes, 3);
    assert!(grey.warnings.is_empty());
    // The color regions go after the grey bytes in the same staging buffer.
    let color = plan_uploads(&uploads, Atlas::Color, None, 4096, grey.staging_bytes);
    assert_eq!(color.resize, Some(8));
    assert_eq!(color.regions.len(), 1);
    assert_eq!(color.regions[0].offset, 4);
    assert_eq!(color.regions[0].data.len(), 16);
    assert_eq!(color.staging_bytes, 20);
    assert_eq!(color.warnings, [WARN_REGION_INVALID]);
    // No color steps at all: nothing to do, no warnings.
    let none = plan_uploads(&uploads[..2], Atlas::Color, None, 4096, 7);
    assert_eq!((none.resize, none.regions.len()), (None, 0));
    assert_eq!(none.staging_bytes, 7);
    assert!(none.warnings.is_empty());
}
