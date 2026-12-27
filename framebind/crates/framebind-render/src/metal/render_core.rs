//! The core of a Metal renderer: the device, the pipelines, the ring, the staging, the atlases, the
//! pictures, the frame slots and their shared event, the loop and the warnings. It draws into the texture an
//! [`Output`] gives it. `Renderer` is the core plus the off-screen output.

use std::mem::ManuallyDrop;
use std::time::{Duration, Instant};

use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::ProtocolObject;
use objc2_metal::{
    MTLClearColor, MTLCommandBuffer, MTLCommandBufferStatus, MTLCommandEncoder, MTLCommandQueue,
    MTLLoadAction, MTLRenderCommandEncoder, MTLRenderPassDescriptor, MTLSharedEvent,
    MTLStoreAction, MTLTexture, MTLViewport,
};

use super::atlas::{Atlases, encode_clear};
use super::device::{Gpu, SharedBuffer};
use super::encode::{EncodeFrame, encode_draws};
use super::flow::{Begun, BufferState, MetalLoop, MetalOps, slot_ended, slot_idle, slot_ready};
use super::glass::GlassPass;
use super::output::Output;
use super::owed::{self, Texture};
use super::pictures::Pictures;
use super::pipelines::Pipelines;
use super::released::Released;
use super::report::Timing;
use super::staging::ensure_shared;
use super::{
    MAX_TEXTURE_SIDE_PX, METAL_ALLOCATION_FAILED, METAL_COMMAND_FAILED, METAL_WAIT_TIMED_OUT,
    WAIT_TIMEOUT_MS, error_code,
};
use crate::backend::WARN_RING_OVERFLOW;
use crate::backend::{FrameStats, RenderError, TextureUpload};
use crate::color::{Rgba, to_linear_premul};
use crate::damage::{FrameFacts, atlas_uploaded};
use crate::draw_plan::PlannedFrame;
use crate::frame::{FRAMES_IN_FLIGHT, RING_BYTES};
use crate::pack::{Packed, Ring, pack_instances};
use crate::picture_plan::picture_copies;
use crate::scene::{Batch, Scene};
use crate::staging::Staging;
use crate::warnings::WarningLog;

type CommandBuffer = Retained<ProtocolObject<dyn MTLCommandBuffer>>;

/// What a frame slot remembers of its last frame: the event value its command buffer signals,
/// and the command buffer itself until the slot is ready again, so its status and error can be
/// read after the wait.
#[derive(Default)]
pub(super) struct Slot {
    pub(super) value: u64,
    pub(super) buffer: Option<CommandBuffer>,
    /// The frame's glass pass, when it ran one.
    pub(super) glass: Option<GlassWork>,
}

/// The command buffer of a frame's glass pass, committed before the frame's own and signalling the
/// same value on an event of its own.
pub(super) struct GlassWork {
    pub(super) buffer: CommandBuffer,
    /// When the frame was drawn.
    pub(super) drawn: Instant,
    /// It carried the frame's uploads too, so its time is not the glass pass's.
    uploads: bool,
}

#[cfg(test)]
impl GlassWork {
    /// The work of `buffer`, for a test that makes a slot by hand.
    pub(super) fn new(buffer: CommandBuffer, uploads: bool) -> GlassWork {
        GlassWork {
            buffer,
            drawn: Instant::now(),
            uploads,
        }
    }
}

/// Everything a Metal renderer draws with except what it draws into.
pub(super) struct RenderCore {
    // Dropped by `Renderer`'s `Drop::drop` inside its autorelease pool, with the slots' command
    // buffers: the queue's last release purges the device and autoreleases there.
    pub(super) gpu: ManuallyDrop<Gpu>,
    pub(super) pipelines: ManuallyDrop<Pipelines>,
    // The buffers hold drawn pixels and glyph pixels and are wiped when dropped, which is sound
    // only once the GPU is done with them; `Renderer::release(true, ..)` drops them then, and
    // `release(false, ..)` hands them to `owed.rs`, unwiped.
    pub(super) ring: ManuallyDrop<SharedBuffer>,
    pub(super) staging: ManuallyDrop<[Staging<SharedBuffer>; FRAMES_IN_FLIGHT as usize]>,
    pub(super) atlases: ManuallyDrop<Atlases>,
    pub(super) pictures: ManuallyDrop<Pictures>,
    pub(super) glass: ManuallyDrop<GlassPass>,
    /// The textures let go of and not freed, those an earlier renderer could not clear among them.
    pub(super) released: ManuallyDrop<Released>,
    /// The command buffers of clears that did not end in time.
    pub(super) unended: Vec<CommandBuffer>,
    ring_layout: Ring,
    pub(super) flow: MetalLoop,
    pub(super) slots: [Slot; FRAMES_IN_FLIGHT as usize],
    /// The value the next frame's command buffer signals.
    pub(super) next_value: u64,
    /// The slot of the last committed frame.
    pub(super) last: Option<usize>,
    batches: Vec<Batch>,
    pub(super) warnings: WarningLog,
    /// What the frame report holds: the switch, the render time and the GPU time.
    pub(super) timing: Timing,
}

impl RenderCore {
    /// A core over `gpu` and `pipelines`, with the ring `ring` of `RING_BYTES`.
    pub(super) fn new(gpu: Gpu, pipelines: Pipelines, ring: SharedBuffer) -> RenderCore {
        let glass = GlassPass::new(pipelines.format());
        let released = Released::new(owed::take(&gpu.device));
        RenderCore {
            gpu: ManuallyDrop::new(gpu),
            pipelines: ManuallyDrop::new(pipelines),
            ring: ManuallyDrop::new(ring),
            staging: ManuallyDrop::new(Default::default()),
            atlases: ManuallyDrop::new(Atlases::new()),
            pictures: ManuallyDrop::new(Pictures::new()),
            glass: ManuallyDrop::new(glass),
            released: ManuallyDrop::new(released),
            unended: Vec::new(),
            ring_layout: Ring::new(RING_BYTES, FRAMES_IN_FLIGHT),
            flow: MetalLoop::default(),
            slots: Default::default(),
            next_value: 1,
            last: None,
            batches: Vec::new(),
            warnings: WarningLog::default(),
            timing: Timing::default(),
        }
    }

    /// Turns the frame report on or off: on, each wait for a slot's command buffer also reads the
    /// buffer's GPU time (see `Timing::take_buffer`). A committed draw keeps its render time
    /// whether or not the report is on.
    pub(super) fn set_report(&mut self, on: bool) {
        self.timing.set_on(on);
    }

    /// Draws `scene` over `clear` into the texture of `output`. A frame whose slot is late is
    /// skipped with `FenceTimeout` and keeps its uploads for the next frame; one whose output
    /// gives no texture in time is skipped with `AcquireTimeout`, with its uploads kept too.
    pub(super) fn draw(
        &mut self,
        output: &mut dyn Output,
        scene: &Scene,
        uploads: Vec<TextureUpload>,
        clear: Rgba,
    ) -> Result<FrameStats, RenderError> {
        self.queue_uploads(uploads);
        self.with_frame(output, scene, clear, |flow, frame| {
            // Queued above, through the picture plan.
            flow.draw(frame, Vec::new())
        })
    }

    /// Queues `uploads` after the ones no frame has encoded: the picture plan checks the picture
    /// steps (noting each refused step's warning), then the atlases' steps are trimmed. Whether any
    /// upload waits now.
    pub(super) fn queue_uploads(&mut self, uploads: Vec<TextureUpload>) -> bool {
        let warnings = &mut self.warnings;
        let pending = self.flow.pending_mut();
        self.pictures.record().queue_with_atlases(
            pending,
            uploads,
            MAX_TEXTURE_SIDE_PX,
            &mut |kind| warnings.note(kind),
        );
        !pending.is_empty()
    }

    /// Draws the kept `scene` again, with no uploads, when the frame on screen is stale
    /// ([`MetalLoop::redraw`]).
    pub(super) fn redraw(
        &mut self,
        output: &mut dyn Output,
        scene: &Scene,
        clear: Rgba,
    ) -> Result<FrameStats, RenderError> {
        self.with_frame(output, scene, clear, |flow, frame| flow.redraw(frame, true))
    }

    /// Runs `step` of the loop over one frame of `scene`, inside the frame's autorelease pool:
    /// whatever the output took for the frame is let go before the pool ends, on every way the
    /// frame ends.
    fn with_frame<R>(
        &mut self,
        output: &mut dyn Output,
        scene: &Scene,
        clear: Rgba,
        step: impl FnOnce(&mut MetalLoop, &mut SlotFrame<'_>) -> R,
    ) -> R {
        autoreleasepool(|_| {
            self.warnings.next_frame();
            let mut frame = SlotFrame {
                gpu: &self.gpu,
                pipelines: &self.pipelines,
                output: &mut *output,
                texture: None,
                ring: &mut self.ring,
                staging: &mut self.staging,
                atlases: &mut self.atlases,
                pictures: &mut self.pictures,
                glass: &mut self.glass,
                released: &mut self.released,
                ring_layout: &self.ring_layout,
                slots: &mut self.slots,
                next_value: &mut self.next_value,
                last: &mut self.last,
                batches: &mut self.batches,
                warnings: &mut self.warnings,
                timing: &mut self.timing,
                scene,
                clear,
            };
            let result = step(&mut self.flow, &mut frame);
            drop(frame);
            output.end_frame();
            result
        })
    }

    /// Waits for every slot's last frame, each at most [`WAIT_TIMEOUT_MS`]: `Ok` only once each of
    /// them has completed without an error, so what they cleared is cleared. A wait that ends before its frame does is
    /// `Device(METAL_WAIT_TIMED_OUT)`, and a frame that ended in an error is that error.
    pub(super) fn wait_all_slots(&self) -> Result<(), RenderError> {
        for slot in self.slots.iter().filter(|slot| slot.buffer.is_some()) {
            if !wait_for_slot(&self.gpu, slot, Until::Ended)? {
                return Err(RenderError::Device(METAL_WAIT_TIMED_OUT));
            }
        }
        Ok(())
    }

    /// Zeroes the whole instance ring, then each staging slot's last upload.
    ///
    /// # Safety
    /// [`RenderCore::wait_all_slots`] returned `Ok` (or every slot's frame is otherwise known
    /// done): no command buffer reads the ring or a staging buffer.
    pub(super) unsafe fn wipe_ring_and_staging(&mut self) {
        // SAFETY: the GPU is done with the ring (this function's contract), which is
        // `wipe_front`'s duty; it writes through `&mut`, so nothing on the CPU reads it meanwhile.
        unsafe { self.ring.wipe_front(u64::MAX) };
        for slot in self.staging.iter_mut() {
            // SAFETY: the GPU is done with every slot's buffer (this function's contract).
            unsafe { slot.wipe_used() };
        }
    }

    /// Whether the GPU is done with every frame this core committed, waiting at most
    /// [`WAIT_TIMEOUT_MS`] for each slot that keeps a command buffer: a failed buffer counts as
    /// done, and Apple does not say in what order a queue ends the buffers that errored, so the
    /// last slot's end tells nothing about the other's. A command buffer that ended in an error is
    /// done too, also when it never signalled.
    pub(super) fn gpu_is_idle(&self) -> bool {
        self.slots
            .iter()
            .filter(|slot| slot.buffer.is_some())
            .all(|slot| self.slot_is_idle(slot))
    }

    /// Whether the GPU is done with `slot`'s command buffer: the one wait-then-status path, as
    /// [`slot_idle`] reads it.
    pub(super) fn slot_is_idle(&self, slot: &Slot) -> bool {
        slot_idle(&wait_for_slot(&self.gpu, slot, Until::Signalled))
    }

    /// Zeroes `textures` in a command buffer of its own and waits, at most [`WAIT_TIMEOUT_MS`]: `Ok`
    /// only once that buffer has completed without an error, so the textures may be freed. One that did
    /// not end in time is `Device(METAL_WAIT_TIMED_OUT)` and is kept, as it may still use them. Once the
    /// renderer is to have ended (`BackendDeadline::end_by`) it commits nothing and gives that error.
    pub(super) fn clear_now(&mut self, textures: &[Texture]) -> Result<(), RenderError> {
        if textures.is_empty() {
            return Ok(());
        }
        if wait_limit(&self.gpu).is_zero() {
            // The renderer is to have ended: no new work for the GPU, whose end nothing could wait for.
            return Err(RenderError::Device(METAL_WAIT_TIMED_OUT));
        }
        autoreleasepool(|_| {
            let command_buffer = self
                .gpu
                .queue
                .commandBuffer()
                .ok_or(RenderError::Device(METAL_ALLOCATION_FAILED))?;
            for texture in textures {
                encode_clear(&command_buffer, texture)?;
            }
            let value = self.next_value;
            self.next_value += 1;
            command_buffer.encodeSignalEvent_value(self.gpu.event.as_ref(), value);
            command_buffer.commit();
            let ended = wait_for_buffer(
                &self.gpu,
                &self.gpu.event,
                (value, Some(&command_buffer)),
                Until::Ended,
            )?;
            if ended {
                return Ok(());
            }
            self.unended.push(command_buffer);
            Err(RenderError::Device(METAL_WAIT_TIMED_OUT))
        })
    }

    /// The purge's picture step, once [`RenderCore::wait_all_slots`] returned `Ok`: frees what the
    /// frames zeroed, then zeroes and frees, with no frame, what still waits for a clear and the
    /// pictures whose release is still queued because no frame drew it. On an error nothing more is
    /// freed and the releases stay queued: the renderer's drop clears the textures.
    pub(super) fn free_released_pictures(&mut self) -> Result<(), RenderError> {
        (0..self.slots.len()).for_each(|slot| self.released.settle(slot));
        let (mut textures, queued) = self.pictures.queued_releases(self.flow.pending_mut());
        textures.extend(self.released.pending().iter().cloned());
        self.clear_now(&textures)?;
        self.released.free_pending();
        self.pictures.free_queued(queued, self.flow.pending_mut());
        Ok(())
    }

    /// Zeroes the glass pass's targets, waits until the GPU did it and frees them. The next frame with
    /// glass draws and blurs every backdrop again. On an error none is freed: they wait for the next
    /// frame's clear, the purge's or the drop's.
    pub(super) fn release_glass_targets(&mut self) -> Result<(), RenderError> {
        self.glass.retire_all();
        self.released.append(self.glass.retired());
        let textures = self.released.pending().to_vec();
        self.clear_now(&textures)?;
        self.released.free_pending();
        Ok(())
    }

    /// Every texture the core holds, for the renderer's drop.
    pub(super) fn textures(&self) -> Vec<Texture> {
        let held = self.atlases.textures().chain(self.pictures.textures());
        held.chain(self.glass.all_textures())
            .chain(self.released.all())
            .cloned()
            .collect()
    }

    /// The command buffers that may still use the core's textures and buffers.
    pub(super) fn take_running(&mut self) -> Vec<CommandBuffer> {
        let slots = std::mem::take(&mut self.slots);
        let frames = slots
            .into_iter()
            .flat_map(|slot| [slot.buffer, slot.glass.map(|work| work.buffer)]);
        frames.flatten().chain(self.unended.drain(..)).collect()
    }
}

/// The wait of [`wait_for_slot`]: [`WAIT_TIMEOUT_MS`], except where a test shortened it.
fn wait_timeout_ms() -> u64 {
    #[cfg(test)]
    if let Some(shorter) = super::tests::shortened_wait_ms() {
        return shorter;
    }
    WAIT_TIMEOUT_MS
}

/// How long a wait that starts now lasts at most: [`WAIT_TIMEOUT_MS`], cut to the time until the
/// renderer is to have ended.
fn wait_limit(gpu: &Gpu) -> Duration {
    gpu.deadline
        .time_left(Duration::from_millis(wait_timeout_ms()))
}

/// What a wait for a command buffer waits for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Until {
    /// Its event: the GPU has run its commands, and the CPU may use what it read. The status can still
    /// be open then, and turn to an error.
    Signalled,
    /// Its status: it has completed, or failed. What it cleared may be freed only after this.
    Ended,
}

/// How long a wait [`Until::Ended`] rests between two looks at the status of a buffer whose event has
/// signalled: Metal gives no bounded wait for a status.
const STATUS_POLL: Duration = Duration::from_micros(50);

/// Waits for `slot`'s command buffers, each at most [`WAIT_TIMEOUT_MS`]: the glass pass's, when the
/// frame ran one, and the frame's. The slot is ready when both are done. One still running makes it
/// late, whatever the other says, and otherwise the first error is the slot's.
pub(super) fn wait_for_slot(gpu: &Gpu, slot: &Slot, until: Until) -> Result<bool, RenderError> {
    let glass = slot.glass.as_ref().map(|work| &*work.buffer);
    let glass = wait_for_buffer(gpu, &gpu.glass_event, (slot.value, glass), until);
    let frame = (slot.value, slot.buffer.as_deref());
    let frame = wait_for_buffer(gpu, &gpu.event, frame, until);
    if matches!(glass, Ok(false)) || matches!(frame, Ok(false)) {
        return Ok(false);
    }
    glass.and(frame)
}

/// Waits at most [`wait_limit`] for `value` of `event`, then reads the status of the command
/// buffer that signals it, after a timeout too (a failed buffer may never signal), and decides with
/// [`slot_ready`]; [`Until::Ended`] goes on, within the same time, until the status is no longer open,
/// and decides by it alone. With no kept buffer there is none, or it was seen done.
fn wait_for_buffer(
    gpu: &Gpu,
    event: &ProtocolObject<dyn MTLSharedEvent>,
    (value, buffer): (u64, Option<&ProtocolObject<dyn MTLCommandBuffer>>),
    until: Until,
) -> Result<bool, RenderError> {
    let Some(buffer) = buffer else {
        return Ok(true);
    };
    let limit = wait_limit(gpu);
    let end = Instant::now() + limit;
    let limit_ms = u64::try_from(limit.as_millis()).unwrap_or(WAIT_TIMEOUT_MS);
    let signalled = event.waitUntilSignaledValue_timeoutMS(value, limit_ms);
    if until == Until::Signalled {
        return slot_ready(signalled, buffer_state(buffer));
    }
    loop {
        let state = buffer_state(buffer);
        if state != BufferState::Pending || Instant::now() >= end {
            return slot_ended(state);
        }
        std::thread::sleep(STATUS_POLL);
    }
}

/// What a command buffer's status says about its slot.
fn buffer_state(buffer: &ProtocolObject<dyn MTLCommandBuffer>) -> BufferState {
    #[cfg(test)]
    if let Some(told) = super::tests::told_state() {
        return told;
    }
    match buffer.status() {
        MTLCommandBufferStatus::Error => BufferState::Failed(
            buffer
                .error()
                .map_or(METAL_COMMAND_FAILED, |error| error_code(&error)),
        ),
        MTLCommandBufferStatus::Completed => BufferState::Completed,
        _ => BufferState::Pending,
    }
}

/// One frame of [`RenderCore`]: the core's parts other than its loop, the output, and what it
/// draws.
struct SlotFrame<'a> {
    gpu: &'a Gpu,
    pipelines: &'a Pipelines,
    output: &'a mut dyn Output,
    /// The texture `begin` took for this frame, until the render pass uses it.
    texture: Option<Retained<ProtocolObject<dyn MTLTexture>>>,
    ring: &'a mut SharedBuffer,
    staging: &'a mut [Staging<SharedBuffer>; FRAMES_IN_FLIGHT as usize],
    atlases: &'a mut Atlases,
    pictures: &'a mut Pictures,
    glass: &'a mut GlassPass,
    released: &'a mut Released,
    ring_layout: &'a Ring,
    slots: &'a mut [Slot; FRAMES_IN_FLIGHT as usize],
    next_value: &'a mut u64,
    last: &'a mut Option<usize>,
    batches: &'a mut Vec<Batch>,
    warnings: &'a mut WarningLog,
    timing: &'a mut Timing,
    scene: &'a Scene,
    clear: Rgba,
}

impl MetalOps for SlotFrame<'_> {
    fn wait_slot(&mut self, slot: usize) -> Result<bool, RenderError> {
        if self.slots[slot].buffer.is_none() {
            return Ok(true);
        }
        // Freeing what the frame zeroed asks for the buffer's own end; the next use of its ring and
        // staging, which the CPU wipes, asks for the event alone.
        let until = if self.released.waits_for(slot) {
            Until::Ended
        } else {
            Until::Signalled
        };
        let ready = wait_for_slot(self.gpu, &self.slots[slot], until)?;
        if ready {
            self.released.settle(slot);
            // The one place a frame waits for an earlier buffer. The event can signal before the
            // buffer's status is `Completed`, so the timing keeps a buffer that is not yet.
            if let Some(buffer) = self.slots[slot].buffer.take() {
                self.timing.take_buffer(buffer);
            }
            if let Some(work) = self.slots[slot].glass.take()
                && !work.uploads
            {
                let timed = self.glass.is_timed();
                let times = self
                    .timing
                    .take_glass_buffer(work.buffer, work.drawn, timed);
                self.glass.note_times(times, self.warnings);
            }
        }
        Ok(ready)
    }

    fn begin(&mut self) -> Result<Option<Begun>, RenderError> {
        let Some(acquired) = self.output.begin(self.gpu)? else {
            return Ok(None);
        };
        self.texture = Some(acquired.texture);
        Ok(Some(Begun {
            size_differs: acquired.size_differs,
        }))
    }

    fn encode_and_commit(
        &mut self,
        slot: usize,
        uploads: &[TextureUpload],
    ) -> Result<FrameStats, RenderError> {
        let start = Instant::now();
        autoreleasepool(|_| self.encode(slot, uploads, start))?;
        let elapsed = start.elapsed();
        self.timing.note_render(elapsed);
        Ok(FrameStats {
            record_and_submit_us: u32::try_from(elapsed.as_micros()).unwrap_or(u32::MAX),
            ..FrameStats::default()
        })
    }

    fn warn(&mut self, kind: &'static str) {
        self.warnings.note(kind);
    }
}

impl SlotFrame<'_> {
    /// Stages `uploads` in slot `slot`'s staging buffer and encodes the atlas and picture steps, packs the
    /// scene into slot `slot`'s ring range, encodes the render pass, the output's steps after it
    /// and the event signal into one command buffer, and commits it. A frame that blurs a glass
    /// backdrop has a command buffer more, committed first, with the glass pass and those steps,
    /// since the backdrops sample the atlases and the pictures. `now` is the time the frame is drawn at.
    fn encode(
        &mut self,
        slot: usize,
        uploads: &[TextureUpload],
        now: Instant,
    ) -> Result<(), RenderError> {
        let encoded = self.encode_frame(slot, uploads, now);
        if encoded.is_err() {
            // Nothing was committed: the old atlas textures stay current, the new ones go, what was
            // let go still waits for a clear, and no glass target holds what its frame planned.
            self.atlases.discard_staged();
            self.glass.frame_failed();
        }
        encoded
    }

    fn encode_frame(
        &mut self,
        slot: usize,
        uploads: &[TextureUpload],
        now: Instant,
    ) -> Result<(), RenderError> {
        let command_buffer = self.new_command_buffer()?;
        // The loop called `begin` before `encode_and_commit`; a texture it did not leave is one
        // Metal did not make.
        let texture = self
            .texture
            .take()
            .ok_or(RenderError::Device(METAL_ALLOCATION_FAILED))?;
        let facts = FrameFacts {
            surface: self.output.size(),
            clear: self.clear,
            atlas_uploaded: atlas_uploaded(uploads),
        };
        let pictures = || self.pictures.stamps_after(uploads);
        let of = (self.scene, pictures);
        self.glass
            .begin(&self.gpu.device, of, facts, now, self.warnings)?;
        self.released.append(self.glass.retired());
        let glass_buffer = match self.glass.has_backdrops() {
            true => Some(self.new_command_buffer()?),
            false => None,
        };
        let first = glass_buffer.as_ref().unwrap_or(&command_buffer);
        self.encode_uploads(slot, uploads, first)?;
        self.released.encode_clears(first)?;
        let packed = self.pack(slot);
        if packed.dropped {
            self.warnings.note(WARN_RING_OVERFLOW);
        }
        self.scene.batches_into(self.batches);
        let planned =
            self.encode_passes(&command_buffer, glass_buffer.as_deref(), &packed, &texture)?;
        if let Some(kind) = self.pictures.record().note_planned(planned) {
            self.warnings.note(kind);
        }
        self.output.finish(&command_buffer)?;
        let value = *self.next_value;
        if let Some(buffer) = &glass_buffer {
            buffer.encodeSignalEvent_value(self.gpu.glass_event.as_ref(), value);
            buffer.commit();
        }
        command_buffer.encodeSignalEvent_value(self.gpu.event.as_ref(), value);
        command_buffer.commit();
        self.slots[slot] = Slot {
            value,
            buffer: Some(command_buffer),
            glass: glass_buffer.map(|buffer| GlassWork {
                buffer,
                drawn: now,
                uploads: !uploads.is_empty(),
            }),
        };
        *self.next_value += 1;
        *self.last = Some(slot);
        // Committed: the clears of the old atlas textures and of what was let go are queued. The
        // textures stay until this command buffer is seen to have completed.
        self.atlases.commit_staged(slot, self.released);
        self.released.committed(slot);
        self.glass.frame_committed();
        if packed.dropped {
            // The backdrops drew only the instances the ring kept, while the keys hash them all: a
            // later frame must not reuse a blur that lacks some.
            self.glass.forget_backdrops();
        }
        Ok(())
    }

    fn new_command_buffer(&self) -> Result<CommandBuffer, RenderError> {
        self.gpu
            .queue
            .commandBuffer()
            .ok_or(RenderError::Device(METAL_ALLOCATION_FAILED))
    }

    /// The frame's render passes: the glass pass's into `glass_buffer` when the frame has one, then
    /// the one on `texture` into `command_buffer`. Returns what that one found of the pictures.
    fn encode_passes(
        &self,
        command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
        glass_buffer: Option<&ProtocolObject<dyn MTLCommandBuffer>>,
        packed: &Packed,
        texture: &ProtocolObject<dyn MTLTexture>,
    ) -> Result<PlannedFrame, RenderError> {
        let frame = EncodeFrame {
            pipelines: self.pipelines,
            ring: self.ring.buffer(),
            arrays: packed.arrays,
            batches: self.batches,
            viewport: self.output.size(),
            atlases: self.atlases.views(),
            glass: self.glass,
            pictures: &self.scene.pictures,
            picture_slots: self.pictures,
        };
        if let Some(buffer) = glass_buffer {
            self.glass.encode_backdrops(buffer, &frame, self.clear)?;
        }
        self.encode_pass(command_buffer, &frame, texture)
    }

    /// Notes the plans' warnings, wipes what slot `slot`'s last upload staged, stages this
    /// frame's regions, the pictures' pixels after the atlases', and encodes the atlas and picture
    /// steps that copy them out.
    fn encode_uploads(
        &mut self,
        slot: usize,
        uploads: &[TextureUpload],
        command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
    ) -> Result<(), RenderError> {
        let plans = self.atlases.plans(uploads);
        for &warning in plans[0].warnings.iter().chain(&plans[1].warnings) {
            self.warnings.note(warning);
        }
        let pictures = picture_copies(uploads, plans[1].staging_bytes);
        let regions = plans[0].regions.iter().chain(&plans[1].regions);
        let device = &self.gpu.device;
        // SAFETY: `wait_slot(slot)` saw the last frame that used slot `slot` done before this
        // frame was encoded, so no command buffer reads this slot's staging buffer: another
        // slot's buffer, which one may still read, is not touched. `ensure_shared` (called
        // inside this block) drops a replaced buffer under the same wait.
        let staged = unsafe {
            self.staging[slot].stage_into(
                pictures.staging_bytes,
                regions.chain(&pictures.regions),
                |buffer, bytes, shrink| ensure_shared(device, buffer, bytes, shrink),
            )
        }?;
        let staging = staged.map(SharedBuffer::buffer);
        self.atlases
            .encode_uploads(device, command_buffer, &plans, staging)?;
        self.pictures.encode_steps(
            device,
            command_buffer,
            self.released,
            uploads,
            (&pictures, staging),
            self.warnings,
        )
    }

    fn pack(&mut self, slot: usize) -> Packed {
        let ring = &mut *self.ring;
        let write = |offset: u64, bytes: &[u8]| {
            // SAFETY: the packer writes only inside `Ring::slice(slot, ..)`, slot `slot`'s part
            // of the ring, and `wait_slot(slot)` saw the last frame that read that part done
            // before this frame was encoded, so no command buffer reads it. The other slot's
            // part, which a command buffer may still read, is not written.
            unsafe { ring.write(offset, bytes) }
        };
        let glass = self.glass.form();
        pack_instances(self.ring_layout, slot as u32, self.scene, glass, write)
    }

    /// The render pass on `texture`: clear to the clear colour, draw the scene, store. Returns what the
    /// draw plan found of the pictures.
    fn encode_pass(
        &self,
        command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
        frame: &EncodeFrame<'_>,
        texture: &ProtocolObject<dyn MTLTexture>,
    ) -> Result<PlannedFrame, RenderError> {
        let pass = MTLRenderPassDescriptor::renderPassDescriptor();
        // SAFETY: attachment 0 is below Metal's 8 colour attachments, and the array belongs to
        // the descriptor just made.
        let attachment = unsafe { pass.colorAttachments().objectAtIndexedSubscript(0) };
        attachment.setTexture(Some(texture));
        attachment.setLoadAction(MTLLoadAction::Clear);
        attachment.setStoreAction(MTLStoreAction::Store);
        let [red, green, blue, alpha] = to_linear_premul(self.clear).map(f64::from);
        attachment.setClearColor(MTLClearColor {
            red,
            green,
            blue,
            alpha,
        });
        let encoder = command_buffer
            .renderCommandEncoderWithDescriptor(&pass)
            .ok_or(RenderError::Device(METAL_ALLOCATION_FAILED))?;
        let size = frame.viewport;
        encoder.setViewport(MTLViewport {
            originX: 0.0,
            originY: 0.0,
            width: f64::from(size.w),
            height: f64::from(size.h),
            znear: 0.0,
            zfar: 1.0,
        });
        let drawn = encode_draws(&encoder, frame);
        // Ended on an error too: an encoder must end before its command buffer is dropped.
        encoder.endEncoding();
        drawn
    }
}
