use super::*;
use crate::backend::{MAX_PICTURE_TEXTURES, wiped_by};

/// A create of `slot` with `width × height` texels of value 9.
fn create(slot: u32, width: u32, height: u32) -> TextureUpload {
    TextureUpload::Picture(PictureUpload::Create {
        slot: TextureSlot::new(slot),
        width,
        height,
        opaque: false,
        pixels: vec![9; (width * height * 4) as usize],
    })
}

fn release(slot: u32) -> TextureUpload {
    TextureUpload::Picture(PictureUpload::Release {
        slot: TextureSlot::new(slot),
    })
}

/// Each picture step left in `pending` as (slot, create or not), in order.
fn steps(pending: &[TextureUpload]) -> Vec<(u32, bool)> {
    pending
        .iter()
        .filter_map(|u| match u {
            TextureUpload::Picture(PictureUpload::Create { slot, .. }) => {
                Some((slot.index(), true))
            }
            TextureUpload::Picture(PictureUpload::Release { slot }) => Some((slot.index(), false)),
            _ => None,
        })
        .collect()
}

/// Queues `new` into `pending` and returns the warnings.
fn queue(
    plan: &mut PicturePlan,
    pending: &mut Vec<TextureUpload>,
    new: Vec<TextureUpload>,
) -> Vec<&'static str> {
    let mut warnings = Vec::new();
    plan.queue(pending, new, &mut |kind| warnings.push(kind));
    warnings
}

/// A plan whose slots 0 to `n - 1` hold a picture already drawn.
fn plan_with_used(n: u32) -> PicturePlan {
    let mut plan = PicturePlan::default();
    let mut pending = Vec::new();
    queue(
        &mut plan,
        &mut pending,
        (0..n).map(|s| create(s, 1, 1)).collect(),
    );
    assert_eq!(pending.len(), n as usize, "every create is kept");
    plan
}

#[test]
fn creates_and_releases_keep_their_order() {
    let mut plan = plan_with_used(2);
    let mut pending = Vec::new();
    let new = vec![
        release(0),
        create(5, 2, 2),
        TextureUpload::Resize(64),
        release(1),
        create(0, 1, 3),
    ];
    let warnings = queue(&mut plan, &mut pending, new);
    assert_eq!(warnings, [] as [&str; 0]);
    assert_eq!(
        steps(&pending),
        [(0, false), (5, true), (1, false), (0, true)]
    );
    assert_eq!(
        pending[2],
        TextureUpload::Resize(64),
        "atlas steps keep their place"
    );
    assert!(plan.take_failed().is_empty());
}

#[test]
fn a_release_then_create_replaces_the_slot() {
    let mut plan = plan_with_used(1);
    let mut pending = Vec::new();
    queue(&mut plan, &mut pending, vec![release(0), create(0, 2, 1)]);
    assert_eq!(steps(&pending), [(0, false), (0, true)]);
    // The slot holds the new picture, so a second create into it is refused.
    let warnings = queue(&mut plan, &mut pending, vec![create(0, 1, 1)]);
    assert_eq!(warnings, [WARN_PICTURE_UPLOAD_INVALID]);
}

#[test]
fn a_forgotten_slot_takes_a_create_again() {
    // The backend failed the slot's create on the GPU: the cache takes the slot back with no
    // release and may create into it again.
    let mut plan = plan_with_used(1);
    plan.forget(TextureSlot::new(0));
    let mut pending = Vec::new();
    let warnings = queue(&mut plan, &mut pending, vec![create(0, 1, 1)]);
    assert_eq!(warnings, [] as [&str; 0]);
    assert_eq!(steps(&pending), [(0, true)]);
    // A release of it, with nothing queued since, is refused as of a free slot.
    let mut plan = plan_with_used(1);
    plan.forget(TextureSlot::new(0));
    let warnings = queue(&mut plan, &mut Vec::new(), vec![release(0)]);
    assert_eq!(warnings, [WARN_PICTURE_UPLOAD_INVALID]);
}

#[test]
fn a_create_into_a_used_slot_is_dropped() {
    let mut plan = plan_with_used(1);
    let mut pending = Vec::new();
    let mut warnings = Vec::new();
    let wiped = wiped_by(|| warnings = queue(&mut plan, &mut pending, vec![create(0, 2, 2)]));
    assert_eq!(warnings, [WARN_PICTURE_UPLOAD_INVALID]);
    assert!(pending.is_empty(), "the create is not queued");
    assert_eq!(wiped, 16, "its pixels are wiped");
}

#[test]
fn a_step_past_the_slot_bound_is_dropped() {
    let mut plan = PicturePlan::default();
    let mut pending = Vec::new();
    let past = MAX_PICTURE_TEXTURES;
    let warnings = queue(
        &mut plan,
        &mut pending,
        vec![create(past, 1, 1), release(past)],
    );
    assert_eq!(
        warnings,
        [WARN_PICTURE_UPLOAD_INVALID, WARN_PICTURE_UPLOAD_INVALID]
    );
    assert!(pending.is_empty());
    assert!(plan.take_failed().is_empty(), "no slot to mark");
}

#[test]
fn a_release_of_a_free_slot_is_dropped() {
    let mut plan = PicturePlan::default();
    let mut pending = Vec::new();
    let warnings = queue(&mut plan, &mut pending, vec![release(3)]);
    assert_eq!(warnings, [WARN_PICTURE_UPLOAD_INVALID]);
    assert!(pending.is_empty());
    assert!(plan.take_failed().is_empty(), "a release marks nothing");
}

#[test]
fn sides_past_the_bound_or_zero_are_dropped() {
    let mut plan = PicturePlan::default();
    let mut pending = Vec::new();
    let empty = |slot: u32, width: u32, height: u32| {
        TextureUpload::Picture(PictureUpload::Create {
            slot: TextureSlot::new(slot),
            width,
            height,
            opaque: true,
            pixels: Vec::new(),
        })
    };
    let new = vec![
        create(0, MAX_PICTURE_SIDE_PX + 1, 1),
        create(1, 1, MAX_PICTURE_SIDE_PX + 1),
        empty(2, 0, 5),
        empty(3, u32::MAX, u32::MAX),
    ];
    let warnings = queue(&mut plan, &mut pending, new);
    assert_eq!(warnings, [WARN_PICTURE_UPLOAD_INVALID; 4]);
    assert!(pending.is_empty());
    queue(
        &mut plan,
        &mut pending,
        vec![create(4, MAX_PICTURE_SIDE_PX, 1)],
    );
    assert_eq!(steps(&pending), [(4, true)], "the bound itself is allowed");
}

#[test]
fn a_wrong_length_is_dropped_and_wiped() {
    let mut plan = PicturePlan::default();
    let mut pending = Vec::new();
    let short = TextureUpload::Picture(PictureUpload::Create {
        slot: TextureSlot::new(1),
        width: 2,
        height: 2,
        opaque: false,
        pixels: vec![9; 15],
    });
    let mut warnings = Vec::new();
    let wiped = wiped_by(|| warnings = queue(&mut plan, &mut pending, vec![short]));
    assert_eq!(warnings, [WARN_PICTURE_UPLOAD_INVALID]);
    assert!(pending.is_empty());
    assert_eq!(wiped, 15, "the refused pixels are wiped");
}

#[test]
fn a_create_then_release_cancels_and_wipes() {
    let mut plan = PicturePlan::default();
    let mut pending = Vec::new();
    let mut warnings = Vec::new();
    let wiped = wiped_by(|| {
        warnings = queue(
            &mut plan,
            &mut pending,
            vec![create(2, 2, 1), create(3, 1, 1), release(2)],
        );
    });
    assert_eq!(warnings, [] as [&str; 0], "a cancel warns of nothing");
    assert_eq!(steps(&pending), [(3, true)], "nothing of slot 2 is left");
    assert_eq!(wiped, 8, "the cancelled pixels are wiped");
    // Slot 2 is free again, and a create waiting from an earlier list cancels too.
    queue(&mut plan, &mut pending, vec![create(2, 1, 1)]);
    let warnings = queue(&mut plan, &mut pending, vec![release(2), release(3)]);
    assert_eq!(warnings, [] as [&str; 0]);
    assert!(steps(&pending).is_empty());
}

#[test]
fn a_cancel_undoes_only_the_last_create_of_a_replace() {
    let mut plan = plan_with_used(1);
    let mut pending = Vec::new();
    queue(
        &mut plan,
        &mut pending,
        vec![release(0), create(0, 1, 1), release(0)],
    );
    assert_eq!(
        steps(&pending),
        [(0, false)],
        "the drawn picture is still released"
    );
}

/// A create of `bytes` pixel bytes: 4,096 texels wide.
fn create_of(slot: u32, bytes: usize) -> TextureUpload {
    let rows = u32::try_from(bytes / (4 * MAX_PICTURE_SIDE_PX as usize)).expect("small");
    create(slot, MAX_PICTURE_SIDE_PX, rows)
}

#[test]
fn the_pending_bound_counts_a_buffers_whole_block() {
    // A decoder's buffer, packed in place and truncated, holds its whole block until it is drawn.
    let half = MAX_PENDING_PICTURE_BYTES / 2;
    let mut plan = PicturePlan::default();
    let mut pending = Vec::new();
    queue(&mut plan, &mut pending, vec![create_of(0, half)]);
    let mut pixels = Vec::with_capacity(half + 4);
    pixels.extend_from_slice(&[9; 4]);
    let one_texel = TextureUpload::Picture(PictureUpload::Create {
        slot: TextureSlot::new(1),
        width: 1,
        height: 1,
        opaque: false,
        pixels,
    });
    let warnings = queue(&mut plan, &mut pending, vec![one_texel]);
    assert_eq!(warnings, [WARN_PICTURE_PENDING_FULL]);
}

#[test]
fn pending_bytes_past_the_bound_drop_the_create() {
    let half = MAX_PENDING_PICTURE_BYTES / 2;
    // In one list: two halves fill the bound exactly, and one more texel is past it.
    let mut plan = PicturePlan::default();
    let mut pending = Vec::new();
    let mut warnings = Vec::new();
    let wiped = wiped_by(|| {
        let new = vec![create_of(0, half), create_of(1, half), create(2, 1, 1)];
        warnings = queue(&mut plan, &mut pending, new);
    });
    assert_eq!(warnings, [WARN_PICTURE_PENDING_FULL]);
    assert_eq!(steps(&pending), [(0, true), (1, true)]);
    assert_eq!(wiped, 4, "the refused texel is wiped");
    // Across lists (a skipped frame): the waiting creates still count.
    let mut plan = PicturePlan::default();
    let mut pending = Vec::new();
    queue(
        &mut plan,
        &mut pending,
        vec![create_of(0, half), create_of(1, half)],
    );
    let warnings = queue(&mut plan, &mut pending, vec![create(2, 1, 1)]);
    assert_eq!(warnings, [WARN_PICTURE_PENDING_FULL]);
    // Once they are drawn (the queue emptied), the bound has room again.
    pending.clear();
    let warnings = queue(&mut plan, &mut pending, vec![create(2, 1, 1)]);
    assert_eq!(warnings, [] as [&str; 0]);
}

#[test]
fn a_dropped_create_marks_its_slot_failed() {
    let mut plan = plan_with_used(1);
    let mut pending = Vec::new();
    let half = MAX_PENDING_PICTURE_BYTES / 2;
    let new = vec![
        create(0, 1, 1),
        create(7, 0, 1),
        create_of(8, half),
        create_of(9, half),
        create(10, 1, 1),
        create(11, 1, 1),
    ];
    let warnings = queue(&mut plan, &mut pending, new);
    assert_eq!(warnings.len(), 4);
    let failed: Vec<u32> = plan.take_failed().iter().map(TextureSlot::index).collect();
    assert_eq!(failed, [0, 7, 10, 11]);
    assert!(plan.take_failed().is_empty(), "taken once");
    // A refused create leaves its slot free: a valid create into it later is kept.
    pending.clear();
    queue(&mut plan, &mut pending, vec![create(7, 1, 1)]);
    assert_eq!(steps(&pending), [(7, true)]);
}

#[test]
fn atlas_steps_pass_unchecked() {
    let mut plan = PicturePlan::default();
    let mut pending = vec![TextureUpload::Resize(64)];
    let warnings = queue(&mut plan, &mut pending, vec![TextureUpload::ColorClear]);
    assert_eq!(warnings, [] as [&str; 0]);
    assert_eq!(
        pending,
        [TextureUpload::Resize(64), TextureUpload::ColorClear]
    );
}

#[test]
fn queueing_nothing_allocates_nothing() {
    let mut plan = plan_with_used(3);
    let mut pending = Vec::with_capacity(4);
    pending.push(create(5, 1, 1));
    let ops = crate::alloc_count::heap_ops(|| {
        plan.queue(&mut pending, Vec::new(), &mut |_| {});
        let _ = plan.take_failed();
    });
    assert_eq!(ops, 0);
}
