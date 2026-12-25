//! The purge's picture step, and the frames around it: the background purge of the images spec
//! (its section 6.5) queues a release of every slot, may present the kept scene once with the
//! releases applied, then, the device idle, clears and frees what the releases gave up.

use super::*;

/// The calls that name texture `id`, from its first clear on.
fn from_clear(gpu: &Fake, id: u32) -> Vec<Call> {
    let calls = gpu.of(id);
    let at = calls
        .iter()
        .position(|c| matches!(c, Call::Clear { .. } | Call::ClearNow { .. }));
    at.map_or_else(Vec::new, |at| calls[at..].to_vec())
}

/// Queues a release of each of `slots_to_release` as the purge's `queue_uploads` does, and
/// returns the queue.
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
    // Slots 0 and 1 hold the kept scene's pictures (slots 0, 1, 0).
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
    // The background purge (`presents: 0, keep_last: true`): its releases, then its one present
    // of the kept scene with the releases applied.
    let pending = queue_releases(&mut slots, 0..2);
    let copies = picture_copies(&pending, 0);
    // SAFETY: no device; the fake records the calls.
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
    // Then the purge's picture step, the device idle: every texture cleared, then freed.
    let mut rest = Vec::new();
    // SAFETY: no device; the purge's idle wait stands before this.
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
    // A slot never created is still missing, and a create that came after the releases is not
    // released: a picture of either warns and marks its slot failed.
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
    // The purge's present recorded the releases' clears, then its submit failed (not a lost
    // device), so those clears never ran. The purge's step clears every deferred texture again
    // before it frees it.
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
    // SAFETY: no device; the purge's idle wait stands before this.
    unsafe { slots.purge(&mut gpu, &mut rest) }.expect("purged");
    for id in 0..3 {
        assert_eq!(
            gpu.of(id),
            [Call::ClearNow { id }, Call::Destroy { id }],
            "{id}"
        );
    }
    // After a lost device the drop frees them with no clear.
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
    // SAFETY: no device; a lost device lets the drop destroy with no submission.
    unsafe { slots.destroy_all(&mut gpu) };
    assert_eq!(gpu.count(|c| matches!(c, Call::ClearNow { .. })), 0);
    assert_eq!(gpu.count(|c| matches!(c, Call::Destroy { .. })), 3);
}

#[test]
fn a_purge_clears_and_frees_every_released_slot() {
    // The background's case with no present (no swapchain): every release is still queued.
    let mut slots = slots(PictureForm::Unorm);
    let mut gpu = Fake::new();
    frame(
        &mut slots,
        &mut gpu,
        0,
        (0..5).map(|s| create(s, 1, 1, 1)).collect(),
    );
    // Slot 4 was released by a drawn frame: its texture waits in the deferred list.
    frame(&mut slots, &mut gpu, 1, vec![release(4)]);
    let mut pending = queue_releases(&mut slots, 0..4);
    gpu.calls.clear();
    // SAFETY: no device; the purge's idle wait stands before this.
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
    // They are released, not failed: the kept scene drawn after them warns nothing.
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
    // SAFETY: no device; the purge's idle wait stands before this.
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
    // SAFETY: no device; the purge's idle wait stands before this.
    let purged = unsafe { slots.purge(&mut gpu, &mut pending) };
    assert_eq!(purged, Err(vk::Result::ERROR_OUT_OF_DEVICE_MEMORY));
    assert_eq!(gpu.count(|c| matches!(c, Call::Destroy { .. })), 0);
    assert_eq!(pending.len(), 2, "the releases stay queued");
    assert_eq!(held(&slots), [0, 1], "the live textures stay");
    // The drop then clears and frees all three, the deferred one too.
    gpu.refuse_clear = false;
    // SAFETY: no device; the drop's idle wait stands before these.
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
    // Frame 1 fills the list with 128 entries; frame 0's first release finds it full, and the
    // wait for frame 1's fence times out. The frame fails (the loop is poisoned) and nothing of
    // frame 1 is freed.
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
