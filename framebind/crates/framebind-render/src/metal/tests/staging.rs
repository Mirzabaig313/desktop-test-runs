//! The staging buffer of a frame slot: when `ensure_shared` replaces a buffer and what the
//! replaced buffer's drop wipes.

use super::super::device::{Gpu, SharedBuffer};
use super::super::staging::ensure_shared;
use super::with_gpu;
use crate::backend::wiped_by;
use crate::staging::KEEP_STAGING_BYTES;

/// A slot holding a buffer of `bytes` bytes, made by `ensure_shared` from none.
fn slot_of(gpu: &Gpu, bytes: u64) -> Option<SharedBuffer> {
    let mut slot = None;
    // SAFETY: the slot holds no buffer, so no command buffer reads one.
    unsafe { ensure_shared(&gpu.device, &mut slot, bytes, false) }.expect("a buffer");
    slot
}

fn size_of_slot(slot: &Option<SharedBuffer>) -> u64 {
    slot.as_ref().expect("the slot holds a buffer").size()
}

#[test]
fn a_larger_upload_replaces_and_wipes_the_buffer() {
    with_gpu(|gpu| {
        let mut slot = slot_of(gpu, 10);
        assert_eq!(size_of_slot(&slot), KEEP_STAGING_BYTES);
        let bigger = KEEP_STAGING_BYTES + 1;
        let wiped = wiped_by(|| {
            // SAFETY: no command buffer was ever submitted.
            unsafe { ensure_shared(&gpu.device, &mut slot, bigger, false) }.expect("a buffer");
        });
        assert_eq!(wiped as u64, KEEP_STAGING_BYTES, "the old buffer");
        assert_eq!(size_of_slot(&slot), bigger.next_power_of_two());
    });
}

#[test]
fn a_buffer_that_fits_is_kept_without_shrink() {
    with_gpu(|gpu| {
        let mut slot = slot_of(gpu, 4 * KEEP_STAGING_BYTES);
        let kept = size_of_slot(&slot);
        let wiped = wiped_by(|| {
            // SAFETY: no command buffer was ever submitted.
            unsafe { ensure_shared(&gpu.device, &mut slot, 10, false) }.expect("kept");
        });
        assert_eq!(wiped, 0);
        assert_eq!(size_of_slot(&slot), kept);
    });
}

#[test]
fn a_large_buffer_is_replaced_and_wiped_with_shrink() {
    with_gpu(|gpu| {
        let mut slot = slot_of(gpu, 4 * KEEP_STAGING_BYTES);
        let large = size_of_slot(&slot);
        assert!(large > KEEP_STAGING_BYTES);
        let wiped = wiped_by(|| {
            // SAFETY: no command buffer was ever submitted.
            unsafe { ensure_shared(&gpu.device, &mut slot, 10, true) }.expect("replaced");
        });
        assert_eq!(wiped as u64, large, "the old buffer");
        assert_eq!(size_of_slot(&slot), KEEP_STAGING_BYTES);
    });
}
