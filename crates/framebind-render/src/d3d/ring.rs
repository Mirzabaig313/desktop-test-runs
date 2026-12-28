//! The instance ring: one dynamic vertex buffer, with a half for each frame in flight.
//!
//! Every map is `WRITE_NO_OVERWRITE`. `WRITE_DISCARD` may give the buffer new memory and leave the
//! old, with an earlier frame's instances, where no wipe reaches it. `WRITE_NO_OVERWRITE` requires
//! that no queued draw reads what is written, so a frame first waits for the last one that used its
//! half ([`InstanceRing::wait`]).

use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_VERTEX_BUFFER, D3D11_BUFFER_DESC, D3D11_CPU_ACCESS_WRITE,
    D3D11_MAP_WRITE_NO_OVERWRITE, D3D11_MAPPED_SUBRESOURCE, D3D11_USAGE_DYNAMIC, ID3D11Buffer,
    ID3D11Query,
};

use super::device::Gpu;
use super::gpu_wait::{end_query, event_query, wait_for_query};
use super::{call_error, made};
use crate::backend::{RenderError, wipe};
use crate::draw_plan::{GlassForm, PackRequest, Packing, pack_frame};
use crate::frame::{FRAMES_IN_FLIGHT, RING_BYTES};
use crate::geometry::Size;
use crate::pack::opaque::Run;
use crate::pack::{Packed, Ring};
use crate::scene::Scene;

const RING_BUFFER_BYTES: u32 = RING_BYTES as u32;

const _: () = assert!(RING_BYTES <= u32::MAX as u64);

pub(crate) struct InstanceRing {
    buffer: ID3D11Buffer,
    layout: Ring,
    halves: [Half; FRAMES_IN_FLIGHT as usize],
}

struct Half {
    /// Ended after the draws of the last frame that used the half.
    drawn: ID3D11Query,
    /// Queued draws may still read the half.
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

struct Mapped {
    base: *mut u8,
}

impl Mapped {
    /// A write that would reach past the ring is dropped. The packer makes none.
    fn write(&mut self, offset: u64, bytes: &[u8]) {
        let fits = offset
            .checked_add(bytes.len() as u64)
            .is_some_and(|end| end <= RING_BYTES);
        debug_assert!(fits, "the packer writes inside the ring");
        if !fits {
            return;
        }
        // SAFETY: the range is within the `RING_BYTES` of the map (checked above), which is valid
        // until the unmap after the packing. `bytes` is not part of it.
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
        // SAFETY: the description and the out pointer outlive the call.
        unsafe { gpu.device.CreateBuffer(&desc, None, Some(&mut buffer)) }.map_err(call_error)?;
        let buffer = made(buffer)?;
        Ok(InstanceRing {
            buffer,
            layout: Ring::new(RING_BYTES, FRAMES_IN_FLIGHT),
            halves: [Half::new(gpu)?, Half::new(gpu)?],
        })
    }

    pub(crate) fn buffer(&self) -> &ID3D11Buffer {
        &self.buffer
    }

    /// Waits until no queued draw reads `half`. `Ok(false)` is late.
    pub(crate) fn wait(&mut self, gpu: &Gpu, half: usize) -> Result<bool, RenderError> {
        let half = &mut self.halves[half];
        if half.in_use && !wait_for_query(gpu, &half.drawn)? {
            return Ok(false);
        }
        half.in_use = false;
        Ok(true)
    }

    /// Notes that the draws queued so far read `half`.
    pub(crate) fn note_drawn(&mut self, gpu: &Gpu, half: usize) {
        let half = &mut self.halves[half];
        end_query(gpu, &half.drawn);
        half.in_use = true;
    }

    /// The layout of the ring's arrays.
    pub(crate) fn layout(&self) -> &Ring {
        &self.layout
    }

    /// Packs `scene` into `half` as `packing` says, with glass surfaces as their fallback quads. A
    /// split frame writes its runs into `runs`. Call it only once [`InstanceRing::wait`] said the
    /// half is free.
    pub(crate) fn pack(
        &self,
        gpu: &Gpu,
        half: usize,
        (scene, surface): (&Scene, Size),
        packing: Packing,
        runs: &mut Vec<Run>,
    ) -> Result<Packed, RenderError> {
        let mut mapped = self.map(gpu)?;
        let request = PackRequest {
            ring: &self.layout,
            frame: u32::try_from(half).unwrap_or(0),
            scene,
            glass: GlassForm::Fallback,
            packing,
            surface,
        };
        let packed = pack_frame(request, None, |o, b| mapped.write(o, b), runs);
        self.unmap(gpu);
        Ok(packed)
    }

    /// Zeroes both halves. Call it only once the GPU has run every queued draw.
    pub(crate) fn wipe(&self, gpu: &Gpu) -> Result<(), RenderError> {
        let mapped = self.map(gpu)?;
        // SAFETY: the map gave `RING_BYTES` bytes, valid until the unmap below, and nothing else
        // uses them.
        let bytes = unsafe { std::slice::from_raw_parts_mut(mapped.base, RING_BYTES as usize) };
        wipe(bytes);
        self.unmap(gpu);
        Ok(())
    }

    fn map(&self, gpu: &Gpu) -> Result<Mapped, RenderError> {
        let map = D3D11_MAP_WRITE_NO_OVERWRITE;
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: a dynamic buffer with CPU write access. The out pointer outlives the call.
        unsafe { gpu.context.Map(&self.buffer, 0, map, 0, Some(&mut mapped)) }
            .map_err(call_error)?;
        Ok(Mapped {
            base: mapped.pData.cast(),
        })
    }

    fn unmap(&self, gpu: &Gpu) {
        // SAFETY: mapped by `map`, and the `Mapped` is not used after this.
        unsafe { gpu.context.Unmap(&self.buffer, 0) };
    }

    /// Where the ring is mapped, and whether every byte is zero. Only for WARP, whose buffers are
    /// the process's own memory.
    #[cfg(test)]
    pub(crate) fn memory(&self, gpu: &Gpu) -> (usize, bool) {
        let mapped = self.map(gpu).expect("mapped");
        // SAFETY: as in `wipe`.
        let bytes = unsafe { std::slice::from_raw_parts(mapped.base, RING_BYTES as usize) };
        let seen = (mapped.base.addr(), bytes.iter().all(|&byte| byte == 0));
        self.unmap(gpu);
        seen
    }
}
