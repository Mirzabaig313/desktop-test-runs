use super::*;
use crate::alloc_count::heap_ops;
use crate::backend::{wiped_by, wiped_so_far};
use crate::staging::{KEEP_STAGING_BYTES, STAGING_SHRINK_AFTER_FRAMES};

fn region(offset: u64, data: &[u8]) -> CopyRegion<'_> {
    CopyRegion {
        x: 0,
        y: 0,
        w: data.len() as u32,
        h: 1,
        data,
        offset,
    }
}

/// # Safety
/// As [`HostBuffer::over`].
unsafe fn slot_over(memory: &mut [u8]) -> Staging<HostBuffer> {
    Staging {
        // SAFETY: this function's contract.
        buffer: Some(unsafe { HostBuffer::over(memory) }),
        ..Staging::default()
    }
}

fn keep(_: &mut Option<HostBuffer>, _: u64, _: bool) -> Result<(), RenderError> {
    Ok(())
}

#[test]
fn the_next_use_of_a_slot_wipes_the_last_upload_and_nothing_else() {
    let mut memory = vec![0xAA; 64];
    let (pixels, more) = ([200u8; 10], [100u8; 6]);
    let wiped = {
        // SAFETY: `memory` outlives the slot.
        let mut slot = unsafe { slot_over(&mut memory) };
        // SAFETY: no GPU reads the memory.
        unsafe {
            slot.stage(18, [region(0, &pixels), region(12, &more)].iter(), keep)
                .expect("staged");
        }
        assert_eq!(slot.used, 18);
        wiped_by(|| {
            // SAFETY: as above.
            unsafe { slot.stage(0, [].iter(), keep) }.expect("staged");
        })
    };
    assert_eq!(wiped, 18, "exactly the used range");
    assert_eq!(memory[..18], [0; 18]);
    assert!(memory[18..].iter().all(|&b| b == 0xAA), "past the range");
}

#[test]
fn a_slot_with_no_upload_wipes_nothing() {
    let (mut fresh_memory, mut used_memory) = (vec![0xAA; 32], vec![0xAA; 32]);
    let (fresh_wiped, used_wiped) = {
        // SAFETY: both memories outlive their slots.
        let (mut fresh, mut used) =
            unsafe { (slot_over(&mut fresh_memory), slot_over(&mut used_memory)) };
        // SAFETY: no GPU reads the memory.
        unsafe {
            used.stage(4, [region(0, &[9; 4])].iter(), keep)
                .expect("staged");
        }
        // SAFETY: as above.
        let fresh_wiped = wiped_by(|| unsafe { fresh.wipe_used() });
        // SAFETY: as above.
        let used_wiped = wiped_by(|| unsafe { used.wipe_used() });
        (fresh_wiped, used_wiped)
    };
    assert_eq!(fresh_wiped, 0);
    assert!(fresh_memory.iter().all(|&b| b == 0xAA));
    assert_eq!(used_wiped, 4);
    assert_eq!(used_memory[..4], [0; 4]);
    assert!(used_memory[4..].iter().all(|&b| b == 0xAA));
}

#[test]
fn wiping_every_slot_clears_each_last_upload() {
    let (mut first, mut second) = (vec![0xAA; 32], vec![0xAA; 32]);
    let (wiped, again) = {
        // SAFETY: both memories outlive their slots.
        let mut slots = unsafe { [slot_over(&mut first), slot_over(&mut second)] };
        // SAFETY: no GPU reads the memory.
        unsafe {
            slots[0]
                .stage(3, [region(0, &[1; 3])].iter(), keep)
                .expect("staged");
            slots[1]
                .stage(8, [region(0, &[2; 8])].iter(), keep)
                .expect("staged");
        }
        // SAFETY: as above.
        let wiped = wiped_by(|| unsafe { wipe_used_in_all(slots.iter_mut()) });
        // SAFETY: as above.
        let again = wiped_by(|| unsafe { wipe_used_in_all(slots.iter_mut()) });
        (wiped, again)
    };
    assert_eq!(wiped, 3 + 8);
    assert_eq!(again, 0, "each count went back to 0");
    assert_eq!(first[..3], [0; 3]);
    assert!(first[3..].iter().all(|&b| b == 0xAA));
    assert_eq!(second[..8], [0; 8]);
    assert!(second[8..].iter().all(|&b| b == 0xAA));
}

#[test]
fn a_failed_ensure_counts_nothing() {
    let mut memory = vec![0xAA; 16];
    {
        // SAFETY: `memory` outlives the slot.
        let mut slot = unsafe { slot_over(&mut memory) };
        // SAFETY: no GPU reads the memory.
        unsafe {
            slot.stage(4, [region(0, &[5; 4])].iter(), keep)
                .expect("staged");
            let failed = slot.stage(8, [region(0, &[6; 8])].iter(), |_, _, _| {
                Err(RenderError::Unsupported("test"))
            });
            assert!(failed.is_err());
        }
        assert_eq!(slot.used, 0);
    }
    assert_eq!(memory[..4], [0; 4], "the first upload was wiped first");
    assert!(
        memory[4..].iter().all(|&b| b == 0xAA),
        "the second never written"
    );
}

#[test]
fn the_wipe_allocates_nothing() {
    let mut memory = vec![0xAA; 64];
    let (ops, wiped) = {
        // SAFETY: `memory` outlives the slot.
        let mut slot = unsafe { slot_over(&mut memory) };
        // SAFETY: no GPU reads the memory.
        unsafe {
            slot.stage(16, [region(0, &[3; 16])].iter(), keep)
                .expect("staged");
        }
        let mut wiped = 0;
        let ops = heap_ops(|| {
            wiped = wiped_by(|| {
                for _ in 0..2 {
                    // SAFETY: as above.
                    unsafe { slot.stage(0, [].iter(), keep) }.expect("staged");
                }
            });
        });
        (ops, wiped)
    };
    assert_eq!(ops, 0, "heap operations in two frames after an upload");
    assert_eq!(wiped, 16, "the upload was wiped by the first of them");
    assert_eq!(memory[..16], [0; 16]);
}

#[test]
fn the_wipe_comes_before_the_buffer_is_replaced() {
    let (mut old_memory, mut new_memory) = (vec![0xAA; 16], vec![0u8; 64]);
    let mut seen_by_ensure = None;
    {
        // SAFETY: `old_memory` outlives the slot.
        let mut slot = unsafe { slot_over(&mut old_memory) };
        let new_memory = &mut new_memory;
        let seen = &mut seen_by_ensure;
        // SAFETY: no GPU reads the memory.
        unsafe {
            slot.stage(4, [region(0, &[5; 4])].iter(), keep)
                .expect("staged");
            slot.stage(32, [region(0, &[6; 32])].iter(), |buffer, _, _| {
                let old = buffer.take().expect("the first upload's buffer");
                *seen = Some(old.bytes()[..4].to_vec());
                // SAFETY: `new_memory` outlives the slot.
                *buffer = Some(HostBuffer::over(new_memory));
                Ok(())
            })
            .expect("staged");
        }
        assert_eq!(slot.used, 32);
    }
    assert_eq!(seen_by_ensure, Some(vec![0; 4]), "wiped before the replace");
    assert_eq!(new_memory[..32], [6; 32]);
    assert_eq!(old_memory[..4], [0; 4]);
}

#[test]
fn the_teardown_wipe_comes_after_the_idle_wait() {
    let (mut first, mut second) = (vec![0xAA; 32], vec![0xAA; 32]);
    let (result, wiped, wiped_during_wait) = {
        // SAFETY: both memories outlive their slots.
        let mut slots = unsafe { [slot_over(&mut first), slot_over(&mut second)] };
        // SAFETY: no GPU reads the memory.
        unsafe {
            slots[0]
                .stage(3, [region(0, &[1; 3])].iter(), keep)
                .expect("staged");
            slots[1]
                .stage(8, [region(0, &[2; 8])].iter(), keep)
                .expect("staged");
        }
        let mut wiped_during_wait = None;
        let mut result = Err(0);
        let wiped = wiped_by(|| {
            let wait = || {
                wiped_during_wait = Some(wiped_so_far());
                Ok::<(), i32>(())
            };
            // SAFETY: as above.
            result = unsafe { wipe_all_once_idle(wait, slots.iter_mut()) };
        });
        (result, wiped, wiped_during_wait)
    };
    assert_eq!(result, Ok(()));
    assert_eq!(wiped_during_wait, Some(0), "the wait ran before any wipe");
    assert_eq!(wiped, 3 + 8);
    assert_eq!(first[..3], [0; 3]);
    assert_eq!(second[..8], [0; 8]);
}

#[test]
fn a_failed_idle_wait_wipes_nothing() {
    let mut memory = vec![0xAA; 32];
    let (result, wiped, later) = {
        // SAFETY: `memory` outlives the slot.
        let mut slots = [unsafe { slot_over(&mut memory) }];
        // SAFETY: no GPU reads the memory.
        unsafe {
            slots[0]
                .stage(5, [region(0, &[4; 5])].iter(), keep)
                .expect("staged");
        }
        let mut result = Ok(());
        let wiped = wiped_by(|| {
            // SAFETY: as above.
            result = unsafe { wipe_all_once_idle(|| Err(-4), slots.iter_mut()) };
        });
        // SAFETY: as above.
        let later = wiped_by(|| unsafe { wipe_used_in_all(slots.iter_mut()) });
        (result, wiped, later)
    };
    assert_eq!(result, Err(-4));
    assert_eq!(wiped, 0, "nothing wiped while the GPU may read it");
    assert_eq!(later, 5, "the count was kept");
}

/// A frame with an upload of `bytes` bytes. Records what `ensure` was asked for.
fn frame_with(slot: &mut Staging<HostBuffer>, bytes: u64, asked: &mut Vec<(u64, bool)>) {
    // SAFETY: no GPU reads the memory.
    unsafe {
        slot.stage(bytes, [].iter(), |_, b, shrink| {
            asked.push((b, shrink));
            Ok(())
        })
    }
    .expect("staged");
}

#[test]
fn a_grown_buffer_is_shrunk_after_frames_without_a_large_upload() {
    let large = KEEP_STAGING_BYTES * 16;
    let mut memory = vec![0u8; large as usize];
    let mut asked = Vec::new();
    {
        // SAFETY: `memory` outlives the slot.
        let mut slot = unsafe { slot_over(&mut memory) };
        frame_with(&mut slot, large, &mut asked);
        for _ in 0..STAGING_SHRINK_AFTER_FRAMES - 2 {
            frame_with(&mut slot, 0, &mut asked);
        }
        frame_with(&mut slot, 100, &mut asked);
        frame_with(&mut slot, 100, &mut asked);
        frame_with(&mut slot, 100, &mut asked);
    }
    assert_eq!(
        asked,
        [(large, false), (100, false), (100, true), (100, false)],
        "only the upload at the bound asks, once"
    );

    let mut asked = Vec::new();
    {
        // SAFETY: `memory` outlives the slot.
        let mut slot = unsafe { slot_over(&mut memory) };
        for _ in 0..3 * STAGING_SHRINK_AFTER_FRAMES {
            frame_with(&mut slot, large, &mut asked);
        }
    }
    assert!(
        asked.iter().all(|&(_, shrink)| !shrink),
        "large uploads keep it"
    );
}

#[test]
fn a_small_buffer_is_never_shrunk() {
    let mut memory = vec![0u8; KEEP_STAGING_BYTES as usize];
    let mut asked = Vec::new();
    {
        // SAFETY: `memory` outlives the slot.
        let mut slot = unsafe { slot_over(&mut memory) };
        for _ in 0..2 * STAGING_SHRINK_AFTER_FRAMES {
            frame_with(&mut slot, 100, &mut asked);
        }
    }
    assert!(asked.iter().all(|&(_, shrink)| !shrink));
}
