//! The Metal device, its queue and event, and the shared buffers the CPU writes.

use std::sync::Arc;

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_metal::{
    MTLBuffer, MTLCommandQueue, MTLCreateSystemDefaultDevice, MTLDevice, MTLGPUFamily,
    MTLResourceOptions, MTLSharedEvent,
};

use super::METAL_ALLOCATION_FAILED;
use crate::backend::{BackendDeadline, RenderError, wipe};

/// A Metal device.
pub(crate) type Device = ProtocolObject<dyn MTLDevice>;

/// The highest GPU family `apple_family` asks a device about: `MTLGPUFamily::Apple10`, the last
/// one the bindings name. A device of a later family reads as this value.
const TOP_APPLE_FAMILY: u32 = 10;

/// The highest `n` for which `device` supports the GPU family `Apple<n>`, or 0 when it supports none.
pub(crate) fn apple_family(device: &Device) -> u32 {
    (1..=TOP_APPLE_FAMILY)
        .rev()
        .find(|&n| device.supportsFamily(MTLGPUFamily(1000 + n as isize)))
        .unwrap_or(0)
}

/// The device, the one queue every frame goes through and the two events that tell when a frame is
/// done.
pub(crate) struct Gpu {
    pub(crate) device: Retained<Device>,
    pub(crate) queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
    /// Signalled by each frame's command buffer.
    pub(crate) event: Retained<ProtocolObject<dyn MTLSharedEvent>>,
    /// Signalled by the command buffer of a frame's glass pass, which is committed before the frame's:
    /// the frame's own signal does not say that the one before it has ended.
    pub(crate) glass_event: Retained<ProtocolObject<dyn MTLSharedEvent>>,
    /// Shared with the UI thread: when every wait has to have ended.
    pub(crate) deadline: Arc<BackendDeadline>,
}

impl Gpu {
    /// Opens the system's default device. `Unsupported("metal")` when there is none; a queue or
    /// event Metal does not make is `Device(METAL_ALLOCATION_FAILED)`.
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

/// A buffer in shared storage: the CPU and the GPU read and write the same memory.
///
/// The owner drops it only once the GPU is done with it, because dropping wipes every byte.
/// When the GPU may still read it, the owner calls [`SharedBuffer::leak`] instead.
pub(crate) struct SharedBuffer {
    buffer: Retained<ProtocolObject<dyn MTLBuffer>>,
    size: u64,
}

impl SharedBuffer {
    /// A zeroed buffer of `size` bytes. A size of 0 is `Device(METAL_ALLOCATION_FAILED)` without
    /// asking Metal (the debug layer aborts the process on a zero length); so is a size Metal
    /// makes no buffer for (one past what the device allows).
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

    /// The Metal buffer, for binding.
    pub(crate) fn buffer(&self) -> &ProtocolObject<dyn MTLBuffer> {
        &self.buffer
    }

    /// The size in bytes.
    pub(crate) fn size(&self) -> u64 {
        self.size
    }

    fn mapped(&self) -> *mut u8 {
        self.buffer.contents().as_ptr().cast()
    }

    /// The whole buffer as bytes.
    ///
    /// # Safety
    /// No command buffer that is pending or not finished writes the buffer, and none starts
    /// to while the slice lives: the caller waited on the event of the last frame that wrote
    /// it, or for the queue to go idle.
    pub(crate) unsafe fn bytes(&self) -> &[u8] {
        // SAFETY: the mapping holds `size` bytes for as long as `self` lives, and no GPU write
        // races the read (this function's contract). `size` fits `usize`: `new` made the
        // buffer from a `usize` length.
        unsafe { std::slice::from_raw_parts(self.mapped(), self.size as usize) }
    }

    /// Zeroes the first `len` bytes, or all of them when `len` is larger. Allocates nothing.
    ///
    /// # Safety
    /// No command buffer that is pending or not finished reads or writes the first `len` bytes
    /// (as [`SharedBuffer::bytes`]).
    pub(crate) unsafe fn wipe_front(&mut self, len: u64) {
        let len = len.min(self.size) as usize;
        // SAFETY: the range `0..len` is inside the mapping (cut to `size`), which is ours alone
        // while we hold `&mut self`; the GPU does not touch it (this function's contract).
        let bytes = unsafe { std::slice::from_raw_parts_mut(self.mapped(), len) };
        wipe(bytes);
    }

    /// Copies `bytes` to `offset`. The range must lie inside the buffer (checked).
    ///
    /// # Safety
    /// No command buffer that is pending or not finished reads the range (as
    /// [`SharedBuffer::bytes`]): a CPU write that races a GPU read tears.
    pub(crate) unsafe fn write(&mut self, offset: u64, bytes: &[u8]) {
        let end = offset.checked_add(bytes.len() as u64);
        assert!(
            end.is_some_and(|end| end <= self.size),
            "shared buffer write out of bounds"
        );
        // SAFETY: the range is inside the mapping (checked above), which is ours alone while we
        // hold `&mut self`: no slice from `bytes` is alive (it borrows `&self`), and the GPU does
        // not read the range (this function's contract). `bytes` cannot overlap the mapping:
        // the only slice of the mapping this type hands out borrows `self`, which `&mut self`
        // excludes, and separate Metal buffers do not share memory.
        unsafe {
            std::ptr::copy_nonoverlapping(
                bytes.as_ptr(),
                self.mapped().add(offset as usize),
                bytes.len(),
            );
        }
    }

    /// Gives up the buffer without wiping it: the Metal object stays alive for good, so a
    /// command buffer that still reads it finishes. For a buffer the GPU may still use.
    pub(crate) fn leak(self) {
        std::mem::forget(self);
    }
}

impl Drop for SharedBuffer {
    fn drop(&mut self) {
        // SAFETY: the owner drops the buffer only once the GPU is done with it, and calls
        // `leak` otherwise (the type's contract).
        unsafe { self.wipe_front(self.size) };
    }
}
