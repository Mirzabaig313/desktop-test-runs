//! The instance ring: one dynamic vertex buffer of `RING_BYTES`, which the CPU writes and the input
//! assembler reads, split in two halves as the other backends split their rings (learn.microsoft.com:
//! "How to: Use dynamic resources"; "D3D11_MAP").
//!
//! The frame of half 0 maps it with `WRITE_DISCARD`: Direct3D hands out memory no queued draw reads,
//! and the draws of earlier frames keep theirs. The frame of half 1 maps it with
//! `WRITE_NO_OVERWRITE` and writes only its own half, which no queued draw reads: the draws of the
//! frame before it read half 0 of the same memory.
//!
//! The instances are scene geometry and colours, so a purge and the drop zero the buffer's memory:
//! a map with `WRITE_DISCARD` written with zeros. That memory is the one the next frame gets; memory
//! Direct3D handed out to earlier frames is the driver's, as a texture's copies are.

use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_VERTEX_BUFFER, D3D11_BUFFER_DESC, D3D11_CPU_ACCESS_WRITE, D3D11_MAP,
    D3D11_MAP_WRITE_DISCARD, D3D11_MAP_WRITE_NO_OVERWRITE, D3D11_MAPPED_SUBRESOURCE,
    D3D11_USAGE_DYNAMIC, ID3D11Buffer,
};

use super::device::Gpu;
use super::{call_error, made};
use crate::backend::{RenderError, wipe};
use crate::draw_plan::GlassForm;
use crate::frame::{FRAMES_IN_FLIGHT, RING_BYTES};
use crate::pack::{Packed, Ring, pack_instances};
use crate::scene::Scene;

/// The ring's size in bytes, as the `u32` a buffer description takes.
const RING_BUFFER_BYTES: u32 = RING_BYTES as u32;

const _: () = assert!(RING_BYTES <= u32::MAX as u64);

/// The ring's buffer and how the packer splits it.
pub(crate) struct InstanceRing {
    buffer: ID3D11Buffer,
    layout: Ring,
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
        })
    }

    /// The buffer the draws read.
    pub(crate) fn buffer(&self) -> &ID3D11Buffer {
        &self.buffer
    }

    /// Packs `scene` into half `half` of the ring, mapped as that half's frame maps it, glass
    /// surfaces as their fallback quads.
    pub(crate) fn pack(
        &self,
        gpu: &Gpu,
        half: usize,
        scene: &Scene,
    ) -> Result<Packed, RenderError> {
        let map = if half == 0 {
            D3D11_MAP_WRITE_DISCARD
        } else {
            D3D11_MAP_WRITE_NO_OVERWRITE
        };
        let mut mapped = self.map(gpu, map)?;
        let frame = u32::try_from(half).unwrap_or(0);
        let packed = pack_instances(&self.layout, frame, scene, GlassForm::Fallback, |o, b| {
            mapped.write(o, b);
        });
        self.unmap(gpu);
        Ok(packed)
    }

    /// Zeroes the memory the next frame gets (see the module's docs). Call it once no queued draw
    /// needs the ring's last frame: `WRITE_DISCARD` gives memory no queued draw reads, so it is sound
    /// at any time, and a purge calls it after its wait for the GPU.
    pub(crate) fn wipe(&self, gpu: &Gpu) -> Result<(), RenderError> {
        let mapped = self.map(gpu, D3D11_MAP_WRITE_DISCARD)?;
        // SAFETY: the map gave `RING_BYTES` bytes from `base`, valid until the unmap below, and
        // nothing else reads or writes them meanwhile.
        let bytes = unsafe { std::slice::from_raw_parts_mut(mapped.base, RING_BYTES as usize) };
        wipe(bytes);
        self.unmap(gpu);
        Ok(())
    }

    fn map(&self, gpu: &Gpu, map: D3D11_MAP) -> Result<Mapped, RenderError> {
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
}
