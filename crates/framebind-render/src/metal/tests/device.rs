//! The device and the shared buffer, on a real Metal device.

use std::panic::AssertUnwindSafe;

use objc2_metal::{MTLBuffer, MTLCommandQueue, MTLSharedEvent};

use super::super::METAL_ALLOCATION_FAILED;
use super::super::device::SharedBuffer;
use super::with_gpu;
use crate::backend::{RenderError, wiped_by};

const SIZE: u64 = 1024;

#[test]
fn a_gpu_has_a_queue_and_an_event() {
    with_gpu(|gpu| {
        assert_eq!(gpu.event.signaledValue(), 0);
        assert!(std::ptr::eq(&*gpu.queue.device(), &*gpu.device));
    });
}

#[test]
fn a_shared_buffer_starts_zeroed_and_takes_writes() {
    with_gpu(|gpu| {
        let mut buffer = SharedBuffer::new(&gpu.device, SIZE).expect("a buffer");
        assert_eq!(buffer.size(), SIZE);
        assert_eq!(buffer.buffer().length(), SIZE as usize);
        // SAFETY: no command buffer was ever submitted.
        assert!(unsafe { buffer.bytes() }.iter().all(|byte| *byte == 0));
        // SAFETY: no command buffer was ever submitted.
        unsafe { buffer.write(8, &[1, 2, 3]) };
        // SAFETY: no command buffer was ever submitted.
        assert_eq!(unsafe { &buffer.bytes()[7..12] }, [0, 1, 2, 3, 0]);
    });
}

#[test]
fn a_zero_sized_buffer_is_refused() {
    with_gpu(|gpu| {
        assert!(matches!(
            SharedBuffer::new(&gpu.device, 0),
            Err(RenderError::Device(METAL_ALLOCATION_FAILED))
        ));
    });
}

#[test]
fn a_write_past_the_end_panics() {
    with_gpu(|gpu| {
        let mut buffer = SharedBuffer::new(&gpu.device, SIZE).expect("a buffer");
        let refused = std::panic::catch_unwind(AssertUnwindSafe(|| {
            // SAFETY: no command buffer was ever submitted.
            unsafe { buffer.write(SIZE - 1, &[1, 2]) };
        }));
        let payload = refused.expect_err("a write past the end panics");
        let message = payload
            .downcast_ref::<&str>()
            .copied()
            .or_else(|| payload.downcast_ref::<String>().map(String::as_str));
        assert_eq!(message, Some("shared buffer write out of bounds"));
        // SAFETY: no command buffer was ever submitted.
        assert!(unsafe { buffer.bytes() }.iter().all(|byte| *byte == 0));
    });
}

#[test]
fn wiping_zeroes_and_counts_the_front() {
    with_gpu(|gpu| {
        let mut buffer = SharedBuffer::new(&gpu.device, SIZE).expect("a buffer");
        // SAFETY: no command buffer was ever submitted.
        unsafe { buffer.write(0, &[9; 32]) };
        // SAFETY: no command buffer was ever submitted.
        let wiped = wiped_by(|| unsafe { buffer.wipe_front(16) });
        assert_eq!(wiped, 16);
        // SAFETY: no command buffer was ever submitted.
        let bytes = unsafe { buffer.bytes() };
        assert!(bytes[..16].iter().all(|byte| *byte == 0));
        assert!(bytes[16..32].iter().all(|byte| *byte == 9));
        // SAFETY: no command buffer was ever submitted.
        let wiped = wiped_by(|| unsafe { buffer.wipe_front(u64::MAX) });
        assert_eq!(wiped, SIZE as usize);
    });
}

#[test]
fn dropping_wipes_every_byte_and_leaking_none() {
    with_gpu(|gpu| {
        let dropped = SharedBuffer::new(&gpu.device, SIZE).expect("a buffer");
        assert_eq!(wiped_by(|| drop(dropped)), SIZE as usize);
        let leaked = SharedBuffer::new(&gpu.device, SIZE).expect("a buffer");
        assert_eq!(wiped_by(|| leaked.leak()), 0);
    });
}
