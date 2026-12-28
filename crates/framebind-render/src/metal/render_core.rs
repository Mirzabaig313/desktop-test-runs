//! The part of a Metal renderer that does not depend on where the frame goes: device, pipelines,
//! instance ring, staging, atlases, pictures, frame slots and warnings.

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
use super::device::{Device, Gpu, SharedBuffer};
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
use crate::pack::{Packed, Ring, pack_instances, wanted_bytes};
use crate::picture_plan::picture_copies;
use crate::scene::{Batch, Scene};
use crate::staging::Staging;
use crate::warnings::WarningLog;

type CommandBuffer = Retained<ProtocolObject<dyn MTLCommandBuffer>>;

/// The instance buffer of each frame slot.
pub(super) type Rings = [SharedBuffer; FRAMES_IN_FLIGHT as usize];

/// What a slot's instance buffer starts with. A page of text and boxes needs less.
pub(super) const FIRST_RING_BYTES: u64 = 128 << 10;

/// All of them in a renderer whose frames were small.
#[cfg(test)]
pub(super) const FIRST_RINGS_BYTES: u64 = FIRST_RING_BYTES * FRAMES_IN_FLIGHT as u64;

/// What it can grow to: the room the other backends give each frame from the start.
const MAX_RING_BYTES: u64 = RING_BYTES / FRAMES_IN_FLIGHT as u64;

pub(super) fn first_rings(device: &Device) -> Result<Rings, RenderError> {
    let ring = || SharedBuffer::new(device, FIRST_RING_BYTES);
    Ok([ring()?, ring()?])
}

/// The size of a buffer for `wanted` bytes of instances.
fn ring_size(wanted: u64) -> u64 {
    wanted.min(MAX_RING_BYTES).next_power_of_two()
}

/// The last frame of a frame slot: the event value it signals, and its command buffer until the
/// slot is ready again.
#[derive(Default)]
pub(super) struct Slot {
    pub(super) value: u64,
    pub(super) buffer: Option<CommandBuffer>,
    pub(super) glass: Option<GlassWork>,
}

/// The command buffer of a frame's glass pass. It is committed before the frame's own and signals
/// the same value on `Gpu::glass_event`.
pub(super) struct GlassWork {
    pub(super) buffer: CommandBuffer,
    pub(super) drawn: Instant,
    /// The frame brought uploads. A picture's copy runs in this buffer, so its time is not the glass
    /// pass's alone. A frame with only new glyphs is not timed either.
    uploads: bool,
}

#[cfg(test)]
impl GlassWork {
    pub(super) fn new(buffer: CommandBuffer, uploads: bool) -> GlassWork {
        GlassWork {
            buffer,
            drawn: Instant::now(),
            uploads,
        }
    }
}

pub(super) struct RenderCore {
    // `Renderer`'s drop releases it inside its autorelease pool: the queue's last release
    // autoreleases the device.
    pub(super) gpu: ManuallyDrop<Gpu>,
    pub(super) pipelines: ManuallyDrop<Pipelines>,
    // Dropping these wipes them, so they go only in `Renderer::release`.
    pub(super) rings: ManuallyDrop<Rings>,
    pub(super) staging: ManuallyDrop<[Staging<SharedBuffer>; FRAMES_IN_FLIGHT as usize]>,
    pub(super) atlases: ManuallyDrop<Atlases>,
    pub(super) pictures: ManuallyDrop<Pictures>,
    pub(super) glass: ManuallyDrop<GlassPass>,
    /// Textures not yet freed, those an earlier renderer could not clear among them.
    pub(super) released: ManuallyDrop<Released>,
    /// The command buffers of clears that did not end in time.
    pub(super) unended: Vec<CommandBuffer>,
    pub(super) flow: MetalLoop,
    pub(super) slots: [Slot; FRAMES_IN_FLIGHT as usize],
    /// The value the next frame's command buffer signals.
    pub(super) next_value: u64,
    /// The slot of the last committed frame.
    pub(super) last: Option<usize>,
    batches: Vec<Batch>,
    pub(super) warnings: WarningLog,
    pub(super) timing: Timing,
}

impl RenderCore {
    pub(super) fn new(gpu: Gpu, pipelines: Pipelines, rings: Rings) -> RenderCore {
        let glass = GlassPass::new(pipelines.format());
        let released = Released::new(owed::take(&gpu.device));
        RenderCore {
            gpu: ManuallyDrop::new(gpu),
            pipelines: ManuallyDrop::new(pipelines),
            rings: ManuallyDrop::new(rings),
            staging: ManuallyDrop::new(Default::default()),
            atlases: ManuallyDrop::new(Atlases::new()),
            pictures: ManuallyDrop::new(Pictures::new()),
            glass: ManuallyDrop::new(glass),
            released: ManuallyDrop::new(released),
            unended: Vec::new(),
            flow: MetalLoop::default(),
            slots: Default::default(),
            next_value: 1,
            last: None,
            batches: Vec::new(),
            warnings: WarningLog::default(),
            timing: Timing::default(),
        }
    }

    pub(super) fn set_report(&mut self, on: bool) {
        self.timing.set_on(on);
    }

    /// A frame whose slot is late (`FenceTimeout`) or whose output has no texture in time
    /// (`AcquireTimeout`) is skipped, and its uploads wait for the next one.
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

    /// Queues `uploads` after the ones that wait. The picture plan refuses invalid steps with a
    /// warning. Returns whether any upload waits.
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

    /// Draws `scene` again when the frame on screen is stale.
    pub(super) fn redraw(
        &mut self,
        output: &mut dyn Output,
        scene: &Scene,
        clear: Rgba,
    ) -> Result<FrameStats, RenderError> {
        self.with_frame(output, scene, clear, |flow, frame| flow.redraw(frame, true))
    }

    /// Runs `step` over one frame inside an autorelease pool. The output lets go of its texture
    /// before the pool ends, however the frame ends.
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
                rings: &mut self.rings,
                staging: &mut self.staging,
                atlases: &mut self.atlases,
                pictures: &mut self.pictures,
                glass: &mut self.glass,
                released: &mut self.released,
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

    /// `Ok` only once every slot's frame has completed without an error, so what they cleared is
    /// cleared. A late frame is `Device(METAL_WAIT_TIMED_OUT)`, and one that failed is its error.
    pub(super) fn wait_all_slots(&self) -> Result<(), RenderError> {
        for slot in self.slots.iter().filter(|slot| slot.buffer.is_some()) {
            if !wait_for_slot(&self.gpu, slot, Until::Ended)? {
                return Err(RenderError::Device(METAL_WAIT_TIMED_OUT));
            }
        }
        Ok(())
    }

    /// Zeroes the instance buffers and each staging slot's last upload.
    ///
    /// # Safety
    /// No command buffer reads an instance or a staging buffer: [`RenderCore::wait_all_slots`]
    /// returned `Ok`, or every slot's frame is otherwise known to be done.
    pub(super) unsafe fn wipe_ring_and_staging(&mut self) {
        for ring in self.rings.iter_mut() {
            // SAFETY: the GPU is done with every slot's buffer (this function's contract).
            unsafe { ring.wipe_front(u64::MAX) };
        }
        for slot in self.staging.iter_mut() {
            // SAFETY: the GPU is done with every slot's buffer (this function's contract).
            unsafe { slot.wipe_used() };
        }
    }

    /// Zeroes each atlas whose clear or replacement no frame has carried. The CPU writes them, so
    /// this works in the background too, where iOS refuses GPU work.
    ///
    /// # Safety
    /// As [`RenderCore::wipe_ring_and_staging`], for the atlases.
    pub(super) unsafe fn zero_waiting_atlases(&mut self) {
        // SAFETY: the GPU is done with every slot's frame (this function's contract).
        unsafe { self.atlases.zero_waiting(self.flow.pending_mut()) };
    }

    /// Whether the GPU is done with every committed frame. A frame that failed is done, whether or
    /// not it signalled. Each slot is asked: Apple documents no order in which failed buffers end.
    pub(super) fn gpu_is_idle(&self) -> bool {
        self.slots
            .iter()
            .filter(|slot| slot.buffer.is_some())
            .all(|slot| self.slot_is_idle(slot))
    }

    pub(super) fn slot_is_idle(&self, slot: &Slot) -> bool {
        slot_idle(&wait_for_slot(&self.gpu, slot, Until::Signalled))
    }

    /// Zeroes `textures` in a command buffer of its own and waits. `Ok` only once it completed
    /// without an error, so the textures may be freed. A buffer that did not end in time may still
    /// use them, so it is kept. Past the backend's deadline nothing is committed, as nothing could
    /// wait for it.
    pub(super) fn clear_now(&mut self, textures: &[Texture]) -> Result<(), RenderError> {
        if textures.is_empty() {
            return Ok(());
        }
        if wait_limit(&self.gpu).is_zero() {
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

    /// The purge's picture step, after [`RenderCore::wait_all_slots`]. Frees what the frames
    /// zeroed, then zeroes and frees what still waits for a clear and the pictures whose release no
    /// frame drew. On an error nothing more is freed and the releases stay queued.
    pub(super) fn free_released_pictures(&mut self) -> Result<(), RenderError> {
        (0..self.slots.len()).for_each(|slot| self.released.settle(slot));
        let (mut textures, queued) = self.pictures.queued_releases(self.flow.pending_mut());
        textures.extend(self.released.pending().iter().cloned());
        self.clear_now(&textures)?;
        self.released.free_pending();
        self.pictures.free_queued(queued, self.flow.pending_mut());
        Ok(())
    }

    /// Zeroes and frees the glass pass's targets, and the next frame blurs every backdrop again. On
    /// an error the targets wait for the next clear.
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

fn wait_timeout_ms() -> u64 {
    #[cfg(test)]
    if let Some(shorter) = super::tests::shortened_wait_ms() {
        return shorter;
    }
    WAIT_TIMEOUT_MS
}

/// [`WAIT_TIMEOUT_MS`], or the time left until the backend's deadline.
fn wait_limit(gpu: &Gpu) -> Duration {
    gpu.deadline
        .time_left(Duration::from_millis(wait_timeout_ms()))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Until {
    /// The event: the GPU has run the commands, and the CPU may use what they read. The buffer can
    /// still end in an error.
    Signalled,
    /// The status: completed or failed. What the buffer cleared may be freed only after this.
    Ended,
}

/// The pause between two looks at a status, for which Metal has no bounded wait.
const STATUS_POLL: Duration = Duration::from_micros(50);

/// Whether both of the slot's command buffers are done. One that still runs makes the slot late,
/// even when the other failed. Otherwise the first error is the slot's.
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

/// Reads the status after a timeout too, since a failed buffer may never signal. Without a buffer
/// there is nothing to wait for.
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

struct SlotFrame<'a> {
    gpu: &'a Gpu,
    pipelines: &'a Pipelines,
    output: &'a mut dyn Output,
    /// From `begin` until the render pass uses it.
    texture: Option<Retained<ProtocolObject<dyn MTLTexture>>>,
    rings: &'a mut Rings,
    staging: &'a mut [Staging<SharedBuffer>; FRAMES_IN_FLIGHT as usize],
    atlases: &'a mut Atlases,
    pictures: &'a mut Pictures,
    glass: &'a mut GlassPass,
    released: &'a mut Released,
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
        // The instance and the staging buffer are free once the event signals. Textures the frame
        // zeroed are not: the buffer must have completed without an error.
        let until = if self.released.waits_for(slot) {
            Until::Ended
        } else {
            Until::Signalled
        };
        let ready = wait_for_slot(self.gpu, &self.slots[slot], until)?;
        if ready {
            self.released.settle(slot);
            // The event can signal before the status is `Completed`, so the timing keeps a buffer
            // that is not.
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
    /// Encodes the frame and commits it. A frame that blurs a backdrop commits a second command
    /// buffer first. That one also carries the pictures' steps, since the backdrops sample the
    /// pictures. `now` is the time the frame is drawn at.
    fn encode(
        &mut self,
        slot: usize,
        uploads: &[TextureUpload],
        now: Instant,
    ) -> Result<(), RenderError> {
        let encoded = self.encode_frame(slot, uploads, now);
        if encoded.is_err() {
            // Nothing was committed, so the old atlas textures stay current and no glass target
            // holds its plan.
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
        // `begin` ran before this and left the texture.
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
        let buffers = (&*command_buffer, glass_buffer.as_deref());
        let planned = self.encode_passes(slot, buffers, &packed, &texture)?;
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
        // The clears are queued now. The textures stay until this command buffer has completed.
        self.atlases.commit_staged(slot, self.released);
        self.released.committed(slot);
        self.glass.frame_committed();
        if packed.dropped {
            // The keys hash every instance, but the backdrops drew only those the ring kept, so a
            // later frame must not reuse them.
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

    fn encode_passes(
        &self,
        slot: usize,
        (command_buffer, glass_buffer): (
            &ProtocolObject<dyn MTLCommandBuffer>,
            Option<&ProtocolObject<dyn MTLCommandBuffer>>,
        ),
        packed: &Packed,
        texture: &ProtocolObject<dyn MTLTexture>,
    ) -> Result<PlannedFrame, RenderError> {
        let frame = EncodeFrame {
            pipelines: self.pipelines,
            ring: self.rings[slot].buffer(),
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

    /// Writes this frame's glyphs into the atlases, stages its pictures and encodes the steps that
    /// copy them out. Staging wipes what the slot's last upload left.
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
        let device = &self.gpu.device;
        // SAFETY: a plan with a step means that the loop waited for every slot before this frame
        // (`MetalOps::wait_slot`), and this frame is not committed.
        unsafe { self.atlases.write_uploads(device, &plans) }?;
        let pictures = picture_copies(uploads, 0);
        // SAFETY: `wait_slot(slot)` saw the last frame of this slot done, so no command buffer
        // reads its staging buffer, and no other slot's is touched. `ensure_shared` may drop the
        // buffer for the same reason.
        let staged = unsafe {
            self.staging[slot].stage_into(
                pictures.staging_bytes,
                pictures.regions.iter(),
                |buffer, bytes, shrink| ensure_shared(device, buffer, bytes, shrink),
            )
        }?;
        let staging = staged.map(SharedBuffer::buffer);
        self.pictures.encode_steps(
            device,
            command_buffer,
            self.released,
            uploads,
            (&pictures, staging),
            self.warnings,
        )
    }

    /// Writes the frame's instances into the slot's buffer. When Metal makes no larger one, the
    /// instances that do not fit are dropped.
    fn pack(&mut self, slot: usize) -> Packed {
        let glass = self.glass.form();
        let ring = &mut self.rings[slot];
        let size = ring_size(wanted_bytes(self.scene, glass));
        if size > ring.size()
            && let Ok(larger) = SharedBuffer::new(&self.gpu.device, size)
        {
            // The old one is wiped as it drops. `wait_slot(slot)` saw the last frame that read it
            // done.
            *ring = larger;
        }
        let layout = Ring::new(ring.size(), 1);
        let write = |offset: u64, bytes: &[u8]| {
            // SAFETY: `wait_slot(slot)` saw the last frame that read this buffer done, and no other
            // slot's is written.
            unsafe { ring.write(offset, bytes) }
        };
        pack_instances(&layout, 0, self.scene, glass, write)
    }

    fn encode_pass(
        &self,
        command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
        frame: &EncodeFrame<'_>,
        texture: &ProtocolObject<dyn MTLTexture>,
    ) -> Result<PlannedFrame, RenderError> {
        let pass = MTLRenderPassDescriptor::renderPassDescriptor();
        // SAFETY: index 0 is one of the 8 colour attachments Metal has.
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
