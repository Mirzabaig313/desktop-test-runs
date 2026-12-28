//! The purge's picture step and the frames around it.

use super::*;

fn from_clear(gpu: &Fake, id: u32) -> Vec<Call> {
    let calls = gpu.of(id);
    let at = calls
        .iter()
        .position(|c| matches!(c, Call::Clear { .. } | Call::ClearNow { .. }));
    at.map_or_else(Vec::new, |at| calls[at..].to_vec())
}

fn queue_releases(
    slots: &mut PictureSlots<u32>,
    slots_to_release: impl Iterator<Item = u32>,
) -> Vec<TextureUpload> {
    let mut pending = Vec::new();
    let mut warn = |kind| panic!("no warning: {kind}");
    slots.queue_with_atlases(
        &mut pending,
        slots_to_release.map(release).collect(),
        4096,
        &mut warn,
    );
    pending
}

#[test]
fn the_background_present_marks_no_slot_failed() {
    // The slots of `pictured_scene`.
    let mut slots = slots(PictureForm::Unorm);
    let mut gpu = Fake::new();
    frame(
        &mut slots,
        &mut gpu,
        0,
        vec![create(0, 2, 2, 1), create(1, 2, 2, 2)],
    );
    let scene = pictured_scene();
    assert_eq!(slots.note_planned(planned_for(&slots, &scene)), None);
    // The purge's present draws the kept scene with the releases applied.
    let pending = queue_releases(&mut slots, 0..2);
    let copies = picture_copies(&pending, 0);
    // SAFETY: there is no device.
    unsafe {
        slots.settle(&mut gpu, 1);
        slots
            .apply(&mut gpu, 1, &pending, &copies, &mut |kind| {
                panic!("no warning: {kind}")
            })
            .expect("applied");
    }
    let planned = planned_for(&slots, &scene);
    assert!(
        planned.any_missing,
        "the plan drew the released pictures as nothing"
    );
    assert_eq!(slots.note_planned(planned), None, "no PictureMissing");
    assert!(slots.take_failed().is_empty(), "no slot failed");
    let mut rest = Vec::new();
    // SAFETY: there is no device.
    unsafe { slots.purge(&mut gpu, &mut rest) }.expect("purged");
    for id in 0..2 {
        assert_eq!(
            from_clear(&gpu, id),
            [
                Call::Clear { id },
                Call::ClearNow { id },
                Call::Destroy { id }
            ],
            "{id}"
        );
    }
    assert_eq!(gpu.alive(), 0);
    let mut never = Scene::default();
    never.push_picture(Picture {
        texture: TextureSlot::new(9),
        ..scene.pictures[0].item
    });
    assert_eq!(
        slots.note_planned(planned_for(&slots, &never)),
        Some(WARN_PICTURE_MISSING)
    );
    gpu.refuse_creates = true;
    frame(&mut slots, &mut gpu, 0, vec![create(0, 2, 2, 3)]);
    assert_eq!(
        slots.note_planned(planned_for(&slots, &scene)),
        Some(WARN_PICTURE_MISSING),
        "a failed create after the release is missing"
    );
    let failed: Vec<u32> = slots.take_failed().iter().map(TextureSlot::index).collect();
    assert_eq!(failed, [0, 9]);
}

#[test]
fn a_failed_present_still_clears_before_freeing() {
    // The present recorded the clears, but its submit failed, so they never ran.
    let mut slots = slots(PictureForm::Unorm);
    let mut gpu = Fake::new();
    frame(
        &mut slots,
        &mut gpu,
        0,
        (0..3).map(|s| create(s, 1, 1, 1)).collect(),
    );
    frame(&mut slots, &mut gpu, 1, (0..3).map(release).collect());
    gpu.calls.clear();
    let mut rest = Vec::new();
    // SAFETY: there is no device.
    unsafe { slots.purge(&mut gpu, &mut rest) }.expect("purged");
    for id in 0..3 {
        assert_eq!(
            gpu.of(id),
            [Call::ClearNow { id }, Call::Destroy { id }],
            "{id}"
        );
    }
    let mut slots = super::slots(PictureForm::Unorm);
    let mut gpu = Fake::new();
    frame(
        &mut slots,
        &mut gpu,
        0,
        (0..3).map(|s| create(s, 1, 1, 1)).collect(),
    );
    frame(&mut slots, &mut gpu, 1, (0..3).map(release).collect());
    gpu.calls.clear();
    // SAFETY: there is no device.
    unsafe { slots.destroy_all(&mut gpu) };
    assert_eq!(gpu.count(|c| matches!(c, Call::ClearNow { .. })), 0);
    assert_eq!(gpu.count(|c| matches!(c, Call::Destroy { .. })), 3);
}

#[test]
fn a_purge_clears_and_frees_every_released_slot() {
    // No frame was drawn, so every release is still queued.
    let mut slots = slots(PictureForm::Unorm);
    let mut gpu = Fake::new();
    frame(
        &mut slots,
        &mut gpu,
        0,
        (0..5).map(|s| create(s, 1, 1, 1)).collect(),
    );
    // Its texture waits for a fence.
    frame(&mut slots, &mut gpu, 1, vec![release(4)]);
    let mut pending = queue_releases(&mut slots, 0..4);
    gpu.calls.clear();
    // SAFETY: there is no device.
    unsafe { slots.purge(&mut gpu, &mut pending) }.expect("purged");
    for id in 0..5 {
        assert_eq!(
            gpu.of(id),
            [Call::ClearNow { id }, Call::Destroy { id }],
            "{id}"
        );
    }
    assert!(held(&slots).is_empty());
    assert!(pending.is_empty(), "the applied releases leave the queue");
    assert_eq!(
        slots.note_planned(planned_for(&slots, &pictured_scene())),
        None
    );
}

#[test]
fn a_purge_keeps_a_slot_the_core_did_not_release() {
    let mut slots = slots(PictureForm::Unorm);
    let mut gpu = Fake::new();
    frame(
        &mut slots,
        &mut gpu,
        0,
        (0..2).map(|s| create(s, 1, 1, 1)).collect(),
    );
    let mut pending = queue_releases(&mut slots, 0..1);
    gpu.calls.clear();
    // SAFETY: there is no device.
    unsafe { slots.purge(&mut gpu, &mut pending) }.expect("purged");
    assert_eq!(
        gpu.calls,
        [Call::ClearNow { id: 0 }, Call::Destroy { id: 0 }]
    );
    assert_eq!(
        held(&slots),
        [1],
        "a picture created after the releases stays"
    );
}

#[test]
fn a_failed_purge_clear_frees_nothing() {
    let mut slots = slots(PictureForm::Unorm);
    let mut gpu = Fake::new();
    frame(
        &mut slots,
        &mut gpu,
        0,
        (0..3).map(|s| create(s, 1, 1, 1)).collect(),
    );
    frame(&mut slots, &mut gpu, 1, vec![release(2)]);
    let mut pending = queue_releases(&mut slots, 0..2);
    gpu.refuse_clear = true;
    gpu.calls.clear();
    // SAFETY: there is no device.
    let purged = unsafe { slots.purge(&mut gpu, &mut pending) };
    assert_eq!(purged, Err(vk::Result::ERROR_OUT_OF_DEVICE_MEMORY));
    assert_eq!(gpu.count(|c| matches!(c, Call::Destroy { .. })), 0);
    assert_eq!(pending.len(), 2, "the releases stay queued");
    assert_eq!(held(&slots), [0, 1], "the live textures stay");
    // The drop clears and frees all three.
    gpu.refuse_clear = false;
    // SAFETY: there is no device.
    unsafe {
        slots.clear_all(&mut gpu).expect("cleared");
        slots.destroy_all(&mut gpu);
    }
    for id in 0..3 {
        assert_eq!(
            gpu.of(id),
            [Call::ClearNow { id }, Call::Destroy { id }],
            "{id}"
        );
    }
}

#[test]
fn a_failed_full_list_wait_fails_the_frame() {
    // Frame 1 fills the list, and the wait for its fence fails.
    let mut slots = slots(PictureForm::Unorm);
    let mut gpu = Fake::new();
    let all = || 0..MAX_PICTURE_TEXTURES;
    frame(
        &mut slots,
        &mut gpu,
        0,
        all().map(|s| create(s, 1, 1, 1)).collect(),
    );
    let replace: Vec<_> = all()
        .map(release)
        .chain(all().map(|s| create(s, 1, 1, 2)))
        .collect();
    frame(&mut slots, &mut gpu, 1, replace);
    gpu.refuse_wait = true;
    gpu.calls.clear();
    let (_, applied) = try_frame(&mut slots, &mut gpu, 0, all().map(release).collect());
    assert!(
        matches!(applied, Err(RenderError::Device(_))),
        "{applied:?}"
    );
    assert_eq!(gpu.calls.last(), Some(&Call::Wait { frame: 1 }));
    assert_eq!(gpu.count(|c| matches!(c, Call::Destroy { .. })), 0);
}
