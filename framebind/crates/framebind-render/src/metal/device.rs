//! The Metal device, its queue and events, and the buffers the CPU writes.

use std::sync::Arc;

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_metal::{
    MTLBuffer, MTLCommandQueue, MTLCreateSystemDefaultDevice, MTLDevice, MTLGPUFamily,
    MTLResourceOptions, MTLSharedEvent,
};

use super::METAL_ALLOCATION_FAILED;
use crate::backend::{BackendDeadline, RenderError, wipe};

pub(crate) type Device = ProtocolObject<dyn MTLDevice>;

/// The last GPU family the bindings name.
const TOP_APPLE_FAMILY: u32 = 10;

/// The highest `n` for which `device` supports the GPU family `Apple<n>`, or 0.
pub(crate) fn apple_family(device: &Device) -> u32 {
    (1..=TOP_APPLE_FAMILY)
        .rev()
        .find(|&n| device.supportsFamily(MTLGPUFamily(1000 + n as isize)))
        .unwrap_or(0)
}

pub(crate) struct Gpu {
    pub(crate) device: Retained<Device>,
    pub(crate) queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
    /// Signalled by each frame's command buffer.
    pub(crate) event: Retained<ProtocolObject<dyn MTLSharedEvent>>,
    /// Signalled by a glass pass's command buffer. The frame's own signal does not say that the
    /// buffer before it has ended.
    pub(crate) glass_event: Retained<ProtocolObject<dyn MTLSharedEvent>>,
    /// Shared with the UI thread: when every wait has to have ended.
    pub(crate) deadline: Arc<BackendDeadline>,
}

impl Gpu {
    /// Opens the system's default device. `Unsupported("metal")` when there is none.
    pub(crate) fn new() -> Result<Gpu, RenderError> {
        let device = MTLCreateSystemDefaultDevice().ok_or(RenderError::Unsupported("metal"))?;
        let queue = device
            .newCommandQueue()
            .ok_or(RenderError::Device(METAL_ALLOCATION_FAILED))?;
        let new_event = || {
            device
                .newSharedEvent()
                .ok_or(RenderError::Device(METAL_ALLOCATION_FAILED))
        };
        let (event, glass_event) = (new_event()?, new_event()?);
        Ok(Gpu {
            device,
            queue,
            event,
            glass_event,
            deadline: Arc::default(),
        })
    }
}

/// A buffer in shared storage, which the CPU and the GPU both see. Dropping it wipes every byte, so
/// the owner drops it only once the GPU is done with it, and calls [`SharedBuffer::leak`]
/// otherwise.
pub(crate) struct SharedBuffer {
    buffer: Retained<ProtocolObject<dyn MTLBuffer>>,
    size: u64,
}

impl SharedBuffer {
    /// A zeroed buffer. A size of 0 is refused here, since Metal's debug layer aborts the process
    /// on it.
    pub(crate) fn new(device: &Device, size: u64) -> Result<SharedBuffer, RenderError> {
        if size == 0 {
            return Err(RenderError::Device(METAL_ALLOCATION_FAILED));
        }
        let length =
            usize::try_from(size).map_err(|_| RenderError::Device(METAL_ALLOCATION_FAILED))?;
        let buffer = device
            .newBufferWithLength_options(length, MTLResourceOptions::StorageModeShared)
            .ok_or(RenderError::Device(METAL_ALLOCATION_FAILED))?;
        Ok(SharedBuffer { buffer, size })
    }

    pub(crate) fn buffer(&self) -> &ProtocolObject<dyn MTLBuffer> {
        &self.buffer
    }

    pub(crate) fn size(&self) -> u64 {
        self.size
    }

    fn mapped(&self) -> *mut u8 {
        self.buffer.contents().as_ptr().cast()
    }

    /// # Safety
    /// No unfinished command buffer writes the buffer, and none starts to while the slice lives.
    pub(crate) unsafe fn bytes(&self) -> &[u8] {
        // SAFETY: the mapping holds `size` bytes for as long as `self` lives, and no GPU write
        // races the read (this function's contract). `size` fits a `usize`: `new` made the buffer
        // from one.
        unsafe { std::slice::from_raw_parts(self.mapped(), self.size as usize) }
    }

    /// Zeroes the first `len` bytes, or all of them when `len` is larger.
    ///
    /// # Safety
    /// No unfinished command buffer reads or writes these bytes.
    pub(crate) unsafe fn wipe_front(&mut self, len: u64) {
        let len = len.min(self.size) as usize;
        // SAFETY: `len` is at most `size`, `&mut self` keeps other CPU access out, and the GPU does
        // not touch the range (this function's contract).
        let bytes = unsafe { std::slice::from_raw_parts_mut(self.mapped(), len) };
        wipe(bytes);
    }

    /// Copies `bytes` to `offset`.
    ///
    /// # Panics
    /// When the range does not lie inside the buffer.
    ///
    /// # Safety
    /// No unfinished command buffer reads the range.
    pub(crate) unsafe fn write(&mut self, offset: u64, bytes: &[u8]) {
        let end = offset.checked_add(bytes.len() as u64);
        assert!(
            end.is_some_and(|end| end <= self.size),
            "shared buffer write out of bounds"
        );
        // SAFETY: the range is inside the mapping (checked above), and the GPU does not read it
        // (this function's contract). `bytes` cannot overlap it: the only slices of the mapping
        // borrow `self`, which `&mut self` excludes.
        unsafe {
            std::ptr::copy_nonoverlapping(
                bytes.as_ptr(),
                self.mapped().add(offset as usize),
                bytes.len(),
            );
        }
    }

    /// Gives up the buffer without wiping or freeing it, for one the GPU may still use.
    pub(crate) fn leak(self) {
        std::mem::forget(self);
    }
}

impl Drop for SharedBuffer {
    fn drop(&mut self) {
        // SAFETY: the owner drops the buffer only once the GPU is done with it (the type's
        // contract).
        unsafe { self.wipe_front(self.size) };
    }
}
