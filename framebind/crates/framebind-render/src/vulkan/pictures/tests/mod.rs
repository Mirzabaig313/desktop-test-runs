use std::cell::Cell;

use ash::vk::{self, Handle};

use super::pipelines::PICTURE_DEPTH_LAYOUT;
use super::*;
use crate::backend::Atlas;
use crate::draw_plan::{
    DrawPlan, FrameLayout, PictureTextures, PlannedFrame, Step, WARN_PICTURE_MISSING, plan_draws,
};
use crate::frame::AtlasUse;
use crate::lines::LineRoutes;
use crate::pack::ARRAYS;
use crate::pipelines::{PICTURE_LAYOUT, PipelineSet, U1};
use crate::renderer_config::{RendererConfig, RendererStage, StageChoice};
use crate::scene::{Picture, Scene};
use crate::shaders::{SRGB, UNORM};
use crate::test_support::rect;
use crate::upload_plan::plan_uploads;
use crate::vulkan::HostBuffer;
use crate::vulkan::choices::BackendChoices;

mod purge;

/// One call the slots made on the device, with the fake's number for each texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Call {
    Create {
        id: u32,
        size: [u32; 2],
        format: vk::Format,
        set: u64,
    },
    Copy {
        id: u32,
        offset: u64,
    },
    Clear {
        id: u32,
    },
    ClearNow {
        id: u32,
    },
    Destroy {
        id: u32,
    },
    Wait {
        frame: usize,
    },
}

/// A device that numbers its textures and records every call. Its log has room for every call a
/// test makes, so a steady frame's calls (none) allocate nothing either way.
struct Fake {
    next: u32,
    calls: Vec<Call>,
    refuse_creates: bool,
    /// A one-off clear fails (out of device memory), after recording nothing.
    refuse_clear: bool,
    /// A frame's fence does not signal in time.
    refuse_wait: bool,
}

impl Fake {
    fn new() -> Self {
        Self {
            next: 0,
            calls: Vec::with_capacity(4096),
            refuse_creates: false,
            refuse_clear: false,
            refuse_wait: false,
        }
    }

    /// The set each create of texture `id` was given.
    fn set_of(&self, id: u32) -> Option<u64> {
        self.calls.iter().find_map(|call| match *call {
            Call::Create { id: of, set, .. } if of == id => Some(set),
            _ => None,
        })
    }

    /// The textures made and not destroyed, which each hold one set.
    fn alive(&self) -> usize {
        self.count(|c| matches!(c, Call::Create { .. }))
            - self.count(|c| matches!(c, Call::Destroy { .. }))
    }

    /// The calls that name texture `id`, in order.
    fn of(&self, id: u32) -> Vec<Call> {
        self.calls
            .iter()
            .copied()
            .filter(|call| match *call {
                Call::Create { id: of, .. }
                | Call::Copy { id: of, .. }
                | Call::Clear { id: of }
                | Call::ClearNow { id: of }
                | Call::Destroy { id: of } => of == id,
                Call::Wait { .. } => false,
            })
            .collect()
    }

    fn count(&self, wanted: fn(&Call) -> bool) -> usize {
        self.calls.iter().filter(|call| wanted(call)).count()
    }
}

impl PictureGpu for Fake {
    type Texture = u32;

    unsafe fn create(
        &mut self,
        size: [u32; 2],
        format: vk::Format,
        set: vk::DescriptorSet,
    ) -> Result<u32, vk::Result> {
        assert_ne!(set, vk::DescriptorSet::null(), "a set of the pool");
        if self.refuse_creates {
            return Err(vk::Result::ERROR_OUT_OF_DEVICE_MEMORY);
        }
        let id = self.next;
        self.next += 1;
        self.calls.push(Call::Create {
            id,
            size,
            format,
            set: set.as_raw(),
        });
        Ok(id)
    }

    unsafe fn record_copy(&mut self, texture: &u32, _: [u32; 2], offset: u64) {
        self.calls.push(Call::Copy {
            id: *texture,
            offset,
        });
    }

    unsafe fn record_clear(&mut self, texture: &u32) {
        self.calls.push(Call::Clear { id: *texture });
    }

    unsafe fn clear_now(
        &mut self,
        textures: &mut dyn Iterator<Item = &u32>,
    ) -> Result<(), vk::Result> {
        if self.refuse_clear {
            return Err(vk::Result::ERROR_OUT_OF_DEVICE_MEMORY);
        }
        for texture in textures {
            self.calls.push(Call::ClearNow { id: *texture });
        }
        Ok(())
    }

    unsafe fn destroy(&mut self, texture: u32) {
        self.calls.push(Call::Destroy { id: texture });
    }

    fn wait_frame(&mut self, frame: usize) -> Result<(), vk::Result> {
        self.calls.push(Call::Wait { frame });
        if self.refuse_wait {
            Err(vk::Result::TIMEOUT)
        } else {
            Ok(())
        }
    }
}

/// Slots in `form` with every set of the pool, each a distinct fake handle.
fn slots(form: PictureForm) -> PictureSlots<u32> {
    let mut slots = PictureSlots::new(form);
    let sets: Vec<vk::DescriptorSet> = (1..=u64::from(PICTURE_DESCRIPTOR_SETS))
        .map(vk::DescriptorSet::from_raw)
        .collect();
    slots.give_sets(vk::DescriptorPool::from_raw(7), &sets);
    slots
}

fn create(slot: u32, width: u32, height: u32, byte: u8) -> TextureUpload {
    TextureUpload::Picture(PictureUpload::Create {
        slot: TextureSlot::new(slot),
        width,
        height,
        opaque: false,
        pixels: vec![byte; (width * height * 4) as usize],
    })
}

fn release(slot: u32) -> TextureUpload {
    TextureUpload::Picture(PictureUpload::Release {
        slot: TextureSlot::new(slot),
    })
}

/// One frame of the backend's picture path: the steps queued through the plan, the frame's
/// fence settled, the steps applied with their staging regions. Returns the warnings.
fn frame(
    slots: &mut PictureSlots<u32>,
    gpu: &mut Fake,
    fi: usize,
    steps: Vec<TextureUpload>,
) -> Vec<&'static str> {
    let (warnings, applied) = try_frame(slots, gpu, fi, steps);
    applied.expect("applied");
    warnings
}

/// [`frame`], with what `apply` returned.
fn try_frame(
    slots: &mut PictureSlots<u32>,
    gpu: &mut Fake,
    fi: usize,
    steps: Vec<TextureUpload>,
) -> (Vec<&'static str>, Result<(), RenderError>) {
    let mut warnings = Vec::new();
    let mut pending = Vec::new();
    slots.queue_with_atlases(&mut pending, steps, 4096, &mut |kind| warnings.push(kind));
    let copies = picture_copies(&pending, 0);
    // SAFETY: no device; the fake records the calls.
    let applied = unsafe {
        slots.settle(gpu, fi);
        slots.apply(gpu, fi, &pending, &copies, &mut |kind| warnings.push(kind))
    };
    (warnings, applied)
}

fn held(slots: &PictureSlots<u32>) -> Vec<u32> {
    slots.held().iter().map(TextureSlot::index).collect()
}

#[test]
fn a_create_records_a_copy_from_staging() {
    // A grey atlas region of 3 bytes goes first in the frame's staging buffer, then the picture.
    let mut pending = Vec::new();
    let mut slots = slots(PictureForm::Unorm);
    let mut warn = |kind| panic!("no warning: {kind}");
    let atlas = vec![
        TextureUpload::resize(Atlas::Grey, 8),
        TextureUpload::region(Atlas::Grey, 0, 0, 3, 1, vec![1, 2, 3]),
    ];
    slots.queue(&mut pending, atlas, &mut warn);
    slots.queue(&mut pending, vec![create(5, 2, 2, 0xC7)], &mut warn);
    let grey = plan_uploads(&pending, Atlas::Grey, None, 4096, 0);
    let color = plan_uploads(&pending, Atlas::Color, None, 4096, grey.staging_bytes);
    let copies = picture_copies(&pending, color.staging_bytes);

    let mut memory = vec![0x5A_u8; 64];
    let mut staging = Staging::default();
    // SAFETY: the memory outlives the slot, which only this test reads and writes.
    let mut buffer = Some(unsafe { HostBuffer::over(&mut memory) });
    // SAFETY: no device; the memory stands in for a mapping nothing else reads.
    unsafe {
        stage_frame(&mut staging, [&grey, &color], &copies, |slot, _, _| {
            *slot = buffer.take();
            Ok(())
        })
    }
    .expect("staged");
    let mut gpu = Fake::new();
    // SAFETY: no device; the fake records the calls.
    unsafe { slots.apply(&mut gpu, 0, &pending, &copies, &mut warn) }.expect("applied");
    let [
        Call::Create {
            id: 0,
            size: [2, 2],
            format: vk::Format::R8G8B8A8_UNORM,
            ..
        },
        Call::Copy { id: 0, offset },
    ] = gpu.calls[..]
    else {
        panic!("one create, then its copy: {:?}", gpu.calls);
    };
    assert_eq!(offset, 4, "after the 3 atlas bytes, at a multiple of 4");
    let picture = offset as usize..offset as usize + 16;
    assert_eq!(held(&slots), [5]);
    assert_eq!(
        slots.texture(TextureSlot::new(5)).map(|(_, size)| size),
        Some([2, 2])
    );
    assert!(
        staged(&staging)[picture.clone()].iter().all(|&b| b == 0xC7),
        "the picture is staged"
    );
    // The slot's next use, a frame with no upload, wipes every byte the last one wrote.
    let empty = plan_uploads(&[], Atlas::Grey, None, 4096, 0);
    let none = picture_copies(&[], 0);
    // SAFETY: no device; the buffer over `memory` is the slot's from the first stage.
    unsafe {
        stage_frame(&mut staging, [&empty, &empty], &none, |_, _, _| {
            panic!("no new buffer for no bytes")
        })
    }
    .expect("staged nothing");
    assert!(
        staged(&staging)[picture].iter().all(|&b| b == 0),
        "the slot's next use wipes the picture's staged bytes"
    );
}

/// The bytes of `staging`'s buffer, read through it.
fn staged(staging: &Staging<HostBuffer>) -> &[u8] {
    staging.buffer.as_ref().expect("a buffer").bytes()
}

#[test]
fn a_release_clears_then_frees_after_the_fence() {
    let mut slots = slots(PictureForm::Unorm);
    let mut gpu = Fake::new();
    frame(&mut slots, &mut gpu, 0, vec![create(3, 1, 1, 9)]);
    frame(&mut slots, &mut gpu, 1, vec![release(3)]);
    assert!(held(&slots).is_empty(), "a released slot draws nothing");
    assert_eq!(
        gpu.of(0).last(),
        Some(&Call::Clear { id: 0 }),
        "cleared, not freed"
    );
    // Frame 0's fence says nothing of frame 1, which recorded the clear.
    // SAFETY: no device.
    unsafe { slots.settle(&mut gpu, 0) };
    assert_eq!(gpu.count(|c| matches!(c, Call::Destroy { .. })), 0);
    // SAFETY: no device.
    unsafe { slots.settle(&mut gpu, 1) };
    let calls = gpu.of(0);
    assert_eq!(
        &calls[2..],
        [Call::Clear { id: 0 }, Call::Destroy { id: 0 }],
        "{calls:?}"
    );
    // Its set is free again: the next create takes it (the free sets are a stack).
    frame(&mut slots, &mut gpu, 0, vec![create(4, 1, 1, 9)]);
    assert_eq!(gpu.set_of(1), gpu.set_of(0), "its set is back");
    assert_eq!(gpu.alive(), 1);
}

#[test]
fn the_deferred_list_never_grows_past_its_bound() {
    let mut slots = slots(PictureForm::Srgb);
    let mut gpu = Fake::new();
    let all = || 0..MAX_PICTURE_TEXTURES;
    frame(
        &mut slots,
        &mut gpu,
        0,
        all().map(|s| create(s, 1, 1, 1)).collect(),
    );
    // Frame 1 releases every slot and fills it again; frame 2 releases every slot once more,
    // while frame 1's 128 textures still wait for frame 1's fence.
    let replace: Vec<_> = all()
        .map(release)
        .chain(all().map(|s| create(s, 1, 1, 2)))
        .collect();
    frame(&mut slots, &mut gpu, 1, replace);
    assert_eq!(
        gpu.alive(),
        256,
        "128 live and 128 waiting, every set in use"
    );
    // The second round, applied with its plan made outside the count: the list, made once,
    // never grows, so applying it allocates nothing.
    let mut pending = Vec::new();
    slots.queue(&mut pending, all().map(release).collect(), &mut |_| {});
    let copies = picture_copies(&pending, 0);
    let ops = crate::alloc_count::heap_ops(|| {
        // SAFETY: no device; the fake records the calls in room it holds.
        unsafe {
            slots.settle(&mut gpu, 0);
            slots
                .apply(&mut gpu, 0, &pending, &copies, &mut |_| {})
                .expect("applied");
        }
    });
    assert_eq!(ops, 0, "the deferred list never grew");
    // The first release of the second round found the list full and waited for frame 1 once,
    // which freed frame 1's 128 textures before any of the second round was deferred.
    let waits: Vec<usize> = gpu
        .calls
        .iter()
        .filter_map(|c| match c {
            Call::Wait { frame } => Some(*frame),
            _ => None,
        })
        .collect();
    assert_eq!(waits, [1]);
    let wait_at = gpu
        .calls
        .iter()
        .position(|c| matches!(c, Call::Wait { .. }));
    let destroyed_after = gpu.calls[wait_at.expect("a wait")..]
        .iter()
        .filter(|c| matches!(c, Call::Destroy { id } if *id < MAX_PICTURE_TEXTURES))
        .count();
    assert_eq!(destroyed_after, MAX_PICTURE_TEXTURES as usize);
    assert_eq!(gpu.alive(), MAX_DEFERRED_PICTURES, "frame 0's own 128 wait");
    // They are frame 0's: its fence frees exactly them.
    // SAFETY: no device.
    unsafe { slots.settle(&mut gpu, 0) };
    assert_eq!(gpu.alive(), 0);
}

#[test]
fn the_drop_clears_every_slot() {
    let mut slots = slots(PictureForm::Unorm);
    let mut gpu = Fake::new();
    frame(
        &mut slots,
        &mut gpu,
        0,
        (0..4).map(|s| create(s, 1, 1, 1)).collect(),
    );
    // Slot 2 released: its texture waits for frame 1's fence, which the drop does not wait for.
    frame(&mut slots, &mut gpu, 1, vec![release(2)]);
    // SAFETY: no device; the drop's idle wait stands before these.
    unsafe {
        slots.clear_all(&mut gpu).expect("cleared");
        slots.destroy_all(&mut gpu);
    }
    for id in 0..4 {
        let calls = gpu.of(id);
        let cleared = calls.iter().position(|c| *c == Call::ClearNow { id });
        let destroyed = calls.iter().position(|c| *c == Call::Destroy { id });
        assert!(cleared < destroyed && cleared.is_some(), "{id}: {calls:?}");
    }
    assert!(held(&slots).is_empty());
    assert_eq!(
        gpu.alive(),
        0,
        "every texture, live and deferred, destroyed"
    );
}

#[test]
fn a_lost_device_frees_without_the_clear() {
    let mut slots = slots(PictureForm::Unorm);
    let mut gpu = Fake::new();
    frame(
        &mut slots,
        &mut gpu,
        0,
        (0..3).map(|s| create(s, 1, 1, 1)).collect(),
    );
    frame(&mut slots, &mut gpu, 1, vec![release(1)]);
    gpu.calls.clear();
    // SAFETY: no device; a lost device lets the drop destroy with no submission.
    unsafe { slots.destroy_all(&mut gpu) };
    assert_eq!(gpu.count(|c| matches!(c, Call::Destroy { .. })), 3);
    assert_eq!(gpu.count(|c| matches!(c, Call::ClearNow { .. })), 0);
}

#[test]
fn a_failed_create_is_marked_in_the_frame() {
    let mut slots = slots(PictureForm::Unorm);
    let mut gpu = Fake::new();
    gpu.refuse_creates = true;
    let warnings = frame(&mut slots, &mut gpu, 0, vec![create(7, 2, 1, 3)]);
    assert_eq!(warnings, [WARN_PICTURE_CREATE_FAILED]);
    assert!(held(&slots).is_empty());
    let failed: Vec<u32> = slots.take_failed().iter().map(TextureSlot::index).collect();
    assert_eq!(failed, [7]);
    assert!(slots.take_failed().is_empty(), "taken once");
    // The cache takes a failed slot back with no release, and creates into it again.
    gpu.refuse_creates = false;
    let warnings = frame(&mut slots, &mut gpu, 1, vec![create(7, 2, 1, 3)]);
    assert_eq!(warnings, [] as [&str; 0]);
    assert_eq!(held(&slots), [7]);
    // The refused create gave its set back: the create that worked took the same one, the top
    // of the stack, the pool's last.
    assert_eq!(gpu.set_of(0), Some(u64::from(PICTURE_DESCRIPTOR_SETS)));
    // A picture drawn of a slot never created marks it failed too, and the frame warns once.
    let mut missing = SlotSet::new();
    missing.insert(TextureSlot::new(9));
    let planned = PlannedFrame {
        missing_pictures: missing,
        any_missing: true,
    };
    assert_eq!(slots.note_planned(planned), Some(WARN_PICTURE_MISSING));
    let failed: Vec<u32> = slots.take_failed().iter().map(TextureSlot::index).collect();
    assert_eq!(failed, [9]);
}

#[test]
fn the_srgb_stage_makes_srgb_textures() {
    let form = |config: RendererConfig| BackendChoices::of(&config).picture_form;
    let on = RendererConfig::new().with_stage(RendererStage::PictureSrgbTexture, StageChoice::On);
    assert_eq!(
        form(RendererConfig::new()),
        PictureForm::Unorm,
        "off by default"
    );
    assert_eq!(
        form(on),
        PictureForm::Unorm,
        "no form S without the lab override"
    );
    let lab = on.with_lab_override(true);
    assert_eq!(form(lab), PictureForm::Srgb);
    assert_eq!(
        form(lab.with_stage(RendererStage::PictureSrgbTexture, StageChoice::Off)),
        PictureForm::Unorm
    );
    for (form, format, shaders) in [
        (PictureForm::Unorm, vk::Format::R8G8B8A8_UNORM, UNORM),
        (PictureForm::Srgb, vk::Format::R8G8B8A8_SRGB, SRGB),
    ] {
        let mut slots = slots(form);
        let mut gpu = Fake::new();
        frame(&mut slots, &mut gpu, 0, vec![create(0, 1, 1, 1)]);
        assert!(
            matches!(gpu.calls[0], Call::Create { id: 0, size: [1, 1], format: made, .. } if made == format),
            "{form:?}: {:?}",
            gpu.calls[0]
        );
        let pipelines = PicturePipelines::null(form);
        for (variant, words) in [
            (PictureVariant::Interpolated, shaders.interpolated),
            (PictureVariant::Position, shaders.position),
            (PictureVariant::Clamped, shaders.clamped),
            (PictureVariant::Depth, shaders.depth),
        ] {
            let made = pipelines.words(variant);
            assert_eq!(made.vertex, words.vertex, "{form:?} {variant:?}");
            assert_eq!(made.fragment, words.fragment, "{form:?} {variant:?}");
        }
    }
}

#[test]
fn the_depth_picture_layout_adds_only_the_sequence() {
    // `picture_depth.wgsl` reads the number as location 6, after the base's six inputs.
    let (last, rest) = PICTURE_DEPTH_LAYOUT.attrs.split_last().expect("attributes");
    assert_eq!(rest, PICTURE_LAYOUT.attrs);
    assert_eq!(*last, (U1, 68));
    assert_eq!(PICTURE_DEPTH_LAYOUT.stride, PICTURE_LAYOUT.stride);
    assert_eq!(
        PicturePipelines::layout(PictureVariant::Depth),
        &PICTURE_DEPTH_LAYOUT
    );
    assert_eq!(
        PicturePipelines::layout(PictureVariant::Clamped),
        &PICTURE_LAYOUT
    );
}

/// Three pictures of slots 0, 1 and 0 side by side.
fn pictured_scene() -> Scene {
    let mut scene = Scene::default();
    for (i, slot) in [0, 1, 0].into_iter().enumerate() {
        scene.push_picture(Picture {
            bounds: rect(10.0 * i as f32, 0.0, 8.0, 8.0),
            uv: rect(0.0, 0.0, 2.0, 2.0),
            radii: [0.0; 4],
            opacity: 255,
            texture: TextureSlot::new(slot),
            generation: 1,
            opaque: false,
            secret: false,
        });
    }
    scene
}

/// What the draw plan finds when it draws `scene` with the slots `slots` holds, as the app frame
/// draws it.
fn planned_for(slots: &PictureSlots<u32>, scene: &Scene) -> PlannedFrame {
    let routes = LineRoutes::new();
    let plan = DrawPlan {
        layout: FrameLayout::Plain,
        set: PipelineSet::Clamped,
        atlases: AtlasUse {
            grey: true,
            color: true,
        },
        glass: crate::draw_plan::GlassForm::Fallback,
        counts: [u32::MAX; ARRAYS],
        runs: &[],
        routes: &routes,
        textures: PictureTextures {
            pictures: &scene.pictures,
            held: slots.held(),
        },
    };
    plan_draws(&plan, &scene.batches(), &mut |_| {})
}

#[test]
fn a_steady_frame_with_pictures_allocates_nothing() {
    for form in [PictureForm::Unorm, PictureForm::Srgb] {
        steady_frames_in(form);
    }
}

/// Draws steady frames of a pictured scene in `form`: the backend's per-frame picture path with
/// no upload, pinned at 0 heap operations. It runs what the backend runs that needs no device:
/// the queue of `queue_frame_uploads` (`queue_with_atlases`), the fence's settle, the staging
/// regions and the apply, the draw plan with the slots held, and for each texture step the
/// lookup and the push `carry_out` makes (`texture_push`). `carry_out`'s own Vulkan calls
/// (`vkCmdPushConstants`, `vkCmdBindDescriptorSets`) need a device and are not run.
fn steady_frames_in(form: PictureForm) {
    let mut slots = slots(form);
    let mut gpu = Fake::new();
    frame(
        &mut slots,
        &mut gpu,
        0,
        vec![create(0, 2, 2, 1), create(1, 2, 2, 2)],
    );
    let scene = pictured_scene();
    let batches = scene.batches();
    let routes = LineRoutes::new();
    let mut pending: Vec<TextureUpload> = Vec::new();
    let textures = Cell::new(0);
    let ops = crate::alloc_count::heap_ops(|| {
        for fi in [1, 0, 1, 0] {
            slots.queue_with_atlases(&mut pending, Vec::new(), 4096, &mut |_| {});
            let copies = picture_copies(&pending, 0);
            // SAFETY: no device; the fake records the calls.
            unsafe {
                slots.settle(&mut gpu, fi);
                slots
                    .apply(&mut gpu, fi, &pending, &copies, &mut |_| {})
                    .expect("applied");
            }
            let plan = DrawPlan {
                layout: FrameLayout::Plain,
                set: PipelineSet::Clamped,
                atlases: AtlasUse {
                    grey: true,
                    color: true,
                },
                glass: crate::draw_plan::GlassForm::Fallback,
                counts: [u32::MAX; ARRAYS],
                runs: &[],
                routes: &routes,
                textures: PictureTextures {
                    pictures: &scene.pictures,
                    held: slots.held(),
                },
            };
            let planned = plan_draws(&plan, &batches, &mut |step| {
                if let Step::Texture(slot) = step
                    && let Some((_, size)) = slots.texture(slot)
                {
                    let push = texture_push([400.0, 300.0], size);
                    assert_eq!(push, [400.0, 300.0, 2.0, 2.0]);
                    textures.set(textures.get() + 1);
                }
            });
            assert_eq!(slots.note_planned(planned), None);
            let _ = (
                slots.format(),
                PicturePipelines::null(slots.form()).words(PictureVariant::Clamped),
            );
        }
    });
    assert_eq!(ops, 0, "{form:?}");
    assert_eq!(
        textures.get(),
        4 * 3,
        "{form:?}: slots 0, 1, 0 in each of 4 frames"
    );
    assert_eq!(
        gpu.calls.len(),
        4,
        "{form:?}: the first frame's creates and copies only"
    );
}

/// A frame still in flight samples a released photo, on the screen or under glass, in the fragment stage.
/// No other test fails without this wait, and the validation layer is silent.
#[test]
fn the_clear_of_a_released_picture_waits_for_its_readers() {
    let [reads, clear] = super::gpu::clear_scopes();
    let sampled = vk::PipelineStageFlags::FRAGMENT_SHADER;
    assert_eq!(reads, (sampled, vk::AccessFlags::empty()));
    let written = vk::AccessFlags::TRANSFER_WRITE;
    assert_eq!(clear, (vk::PipelineStageFlags::TRANSFER, written));
}
