//! The instance ring: one dynamic vertex buffer of `RING_BYTES`, which the CPU writes and the input
//! assembler reads, split in two halves as the other backends split their rings (learn.microsoft.com:
//! "How to: Use dynamic resources"; "D3D11_MAP").
//!
//! Every map is `WRITE_NO_OVERWRITE`, which "will return a pointer to the old data": the buffer keeps
//! the one memory it was made with. `WRITE_DISCARD` is never used, as it may return "a new region of
//! memory" and leave the old one, with an earlier frame's instances, to the driver, where no later map
//! reaches it. `WRITE_NO_OVERWRITE` asks that nothing a queued draw reads is written, so a frame first
//! waits for the last frame that used its half, by the event query that frame ended after its draws
//! ([`InstanceRing::wait`]). The swap chain's own wait has let that frame finish already.
//!
//! The instances are scene geometry and colours, so a purge and the drop zero the whole buffer, once
//! the GPU has run every queued draw.

use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_VERTEX_BUFFER, D3D11_BUFFER_DESC, D3D11_CPU_ACCESS_WRITE,
    D3D11_MAP_WRITE_NO_OVERWRITE, D3D11_MAPPED_SUBRESOURCE, D3D11_USAGE_DYNAMIC, ID3D11Buffer,
    ID3D11Query,
};

use super::device::Gpu;
use super::gpu_wait::{end_query, event_query, wait_for_query};
use super::{call_error, made};
use crate::backend::{RenderError, wipe};
use crate::draw_plan::GlassForm;
use crate::frame::{FRAMES_IN_FLIGHT, RING_BYTES};
use crate::pack::{Packed, Ring, pack_instances};
use crate::scene::Scene;

/// The ring's size in bytes, as the `u32` a buffer description takes.
const RING_BUFFER_BYTES: u32 = RING_BYTES as u32;

const _: () = assert!(RING_BYTES <= u32::MAX as u64);

/// The ring's buffer, how the packer splits it, and what tells when each half is free.
pub(crate) struct InstanceRing {
    buffer: ID3D11Buffer,
    layout: Ring,
    halves: [Half; FRAMES_IN_FLIGHT as usize],
}

/// One half of the ring.
struct Half {
    /// Ended after the draws of the last frame that used the half.
    drawn: ID3D11Query,
    /// Draws were queued that read the half, and no wait has seen them done.
    in_use: bool,
}

impl Half {
    fn new(gpu: &Gpu) -> Result<Half, RenderError> {
        Ok(Half {
            drawn: event_query(gpu)?,
            in_use: false,
        })
    }
}

/// A mapped ring: writes land inside it or nowhere.
struct Mapped {
    base: *mut u8,
}

impl Mapped {
    /// Copies `bytes` to `offset`. A write that would reach past the ring is dropped: the packer
    /// writes only inside its frame's half (`Ring::slice`), so none is.
    fn write(&mut self, offset: u64, bytes: &[u8]) {
        let fits = offset
            .checked_add(bytes.len() as u64)
            .is_some_and(|end| end <= RING_BYTES);
        debug_assert!(fits, "the packer writes inside the ring");
        if !fits {
            return;
        }
        // SAFETY: `offset + len` is within the `RING_BYTES` the map gave (checked above), valid until
        // the unmap that follows the packing; `bytes` is a separate slice of the packer's.
        unsafe {
            std::ptr::copy_nonoverlapping(
                bytes.as_ptr(),
                self.base.add(offset as usize),
                bytes.len(),
            );
        }
    }
}

impl InstanceRing {
    /// A dynamic vertex buffer of `RING_BYTES` the CPU writes.
    pub(crate) fn new(gpu: &Gpu) -> Result<InstanceRing, RenderError> {
        let desc = D3D11_BUFFER_DESC {
            ByteWidth: RING_BUFFER_BYTES,
            Usage: D3D11_USAGE_DYNAMIC,
            BindFlags: D3D11_BIND_VERTEX_BUFFER.0 as u32,
            CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
            MiscFlags: 0,
            StructureByteStride: 0,
        };
        let mut buffer = None;
        // SAFETY: the description and the out pointer outlive the call; no initial data.
        unsafe { gpu.device.CreateBuffer(&desc, None, Some(&mut buffer)) }.map_err(call_error)?;
        let buffer = made(buffer)?;
        Ok(InstanceRing {
            buffer,
            layout: Ring::new(RING_BYTES, FRAMES_IN_FLIGHT),
            halves: [Half::new(gpu)?, Half::new(gpu)?],
        })
    }

    /// The buffer the draws read.
    pub(crate) fn buffer(&self) -> &ID3D11Buffer {
        &self.buffer
    }

    /// Waits until no queued draw reads half `half`, at most `LATENCY_WAIT_MS`: `Ok(false)` is late.
    pub(crate) fn wait(&mut self, gpu: &Gpu, half: usize) -> Result<bool, RenderError> {
        let half = &mut self.halves[half];
        if half.in_use && !wait_for_query(gpu, &half.drawn)? {
            return Ok(false);
        }
        half.in_use = false;
        Ok(true)
    }

    /// Notes that the draws queued so far read half `half`.
    pub(crate) fn note_drawn(&mut self, gpu: &Gpu, half: usize) {
        let half = &mut self.halves[half];
        end_query(gpu, &half.drawn);
        half.in_use = true;
    }

    /// Packs `scene` into half `half` of the ring, glass surfaces as their fallback quads. Call it
    /// once [`InstanceRing::wait`] said the half is free.
    pub(crate) fn pack(
        &self,
        gpu: &Gpu,
        half: usize,
        scene: &Scene,
    ) -> Result<Packed, RenderError> {
        let mut mapped = self.map(gpu)?;
        let frame = u32::try_from(half).unwrap_or(0);
        let packed = pack_instances(&self.layout, frame, scene, GlassForm::Fallback, |o, b| {
            mapped.write(o, b);
        });
        self.unmap(gpu);
        Ok(packed)
    }

    /// Zeroes the whole ring, both halves. Call it once the GPU has run every queued draw: a draw
    /// still queued would read the zeros.
    pub(crate) fn wipe(&self, gpu: &Gpu) -> Result<(), RenderError> {
        let mapped = self.map(gpu)?;
        // SAFETY: the map gave `RING_BYTES` bytes from `base`, valid until the unmap below, and
        // nothing else reads or writes them meanwhile.
        let bytes = unsafe { std::slice::from_raw_parts_mut(mapped.base, RING_BYTES as usize) };
        wipe(bytes);
        self.unmap(gpu);
        Ok(())
    }

    /// Maps the ring's one memory (see the module's docs).
    fn map(&self, gpu: &Gpu) -> Result<Mapped, RenderError> {
        let map = D3D11_MAP_WRITE_NO_OVERWRITE;
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: a dynamic buffer with CPU write access, mapped whole with a write map type; the out
        // pointer outlives the call.
        unsafe { gpu.context.Map(&self.buffer, 0, map, 0, Some(&mut mapped)) }
            .map_err(call_error)?;
        Ok(Mapped {
            base: mapped.pData.cast(),
        })
    }

    fn unmap(&self, gpu: &Gpu) {
        // SAFETY: the buffer was mapped by `map`, and the `Mapped` that wrote it is not used after.
        unsafe { gpu.context.Unmap(&self.buffer, 0) };
    }

    /// Where the ring's memory is mapped now, and whether every byte of it is zero. For WARP, whose
    /// buffers are the process's own memory.
    #[cfg(test)]
    pub(crate) fn memory(&self, gpu: &Gpu) -> (usize, bool) {
        let mapped = self.map(gpu).expect("mapped");
        // SAFETY: as in `wipe`: the map's `RING_BYTES` bytes, valid until the unmap below.
        let bytes = unsafe { std::slice::from_raw_parts(mapped.base, RING_BYTES as usize) };
        let seen = (mapped.base.addr(), bytes.iter().all(|&byte| byte == 0));
        self.unmap(gpu);
        seen
    }
}
